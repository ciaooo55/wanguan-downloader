import { withDeadline } from './asyncDeadline'

type SendMessage = (message: Record<string, unknown>) => Promise<any>

function evaluateHandoffStatusResponse(response: any): { settled: true; accepted: boolean } | { settled: false } {
  if (!response?.ok) throw new Error(response?.error || '无法读取下载确认状态')
  const status = response.handoff?.status
  if (status === 'accepted') return { settled: true, accepted: true }
  if (status === 'rejected' || status === 'canceled') return { settled: true, accepted: false }
  if (status !== 'pending') throw new Error(response.handoff?.presentation_error || '下载确认已失效，请重试')
  if (response.handoff?.presentation === 'fallback' || response.handoff?.presentation === 'failed' || response.handoff?.presentation_ok === false) {
    throw new Error(response.handoff?.presentation_error || '无法显示下载确认窗口，请打开主程序后重试')
  }
  return { settled: false }
}

interface PendingWaiter {
  handoffId: string
  deadline: number
  resolve: (accepted: boolean) => void
  reject: (reason: Error) => void
}

/**
 * 协调多个并发待确认下载的状态轮询：同一时刻最多只占用 1 条 Native Host 串行请求，
 * 避免批量下载确认时同时发起数十上百条并发 `handoff-status` 打满 64 槽队列。
 */
export function createDownloadConfirmationPoller(send: SendMessage) {
  const waiters = new Map<string, PendingWaiter[]>()
  let loopRunning = false
  let loopScheduled = false

  const scheduleLoop = () => {
    if (loopRunning || loopScheduled || waiters.size === 0) return
    loopScheduled = true
    queueMicrotask(() => {
      loopScheduled = false
      void runLoop()
    })
  }

  const settleId = (handoffId: string, outcome: { accepted: boolean } | { error: Error }) => {
    const entries = waiters.get(handoffId)
    if (!entries) return
    waiters.delete(handoffId)
    for (const waiter of entries) {
      if ('accepted' in outcome) waiter.resolve(outcome.accepted)
      else waiter.reject(outcome.error)
    }
  }

  const expireWaiters = (now: number) => {
    for (const [handoffId, entries] of waiters) {
      const remaining: PendingWaiter[] = []
      for (const waiter of entries) {
        if (now >= waiter.deadline) {
          waiter.reject(new Error('尚未确认下载，请在桌面窗口处理后重试'))
        } else {
          remaining.push(waiter)
        }
      }
      if (remaining.length) waiters.set(handoffId, remaining)
      else waiters.delete(handoffId)
    }
  }

  const pollSingle = async (handoffId: string) => {
    try {
      const response = await withDeadline(send({ type: 'handoff-status', handoffId }), 3_000, '下载器响应超时，请重试')
      const evaluated = evaluateHandoffStatusResponse(response)
      if (evaluated.settled) settleId(handoffId, { accepted: evaluated.accepted })
    } catch (reason) {
      settleId(handoffId, { error: reason instanceof Error ? reason : new Error(String(reason || '无法读取下载确认状态')) })
    }
  }

  const runLoop = async () => {
    if (loopRunning) return
    loopRunning = true
    try {
      while (waiters.size > 0) {
        expireWaiters(Date.now())
        const ids = [...waiters.keys()]
        if (ids.length === 0) break

        if (ids.length === 1) {
          await pollSingle(ids[0])
        } else {
          const serverBudgetMs = Math.min(20_000, Math.max(4_000, ids.length * 400))
          const batchBudgetMs = serverBudgetMs + 4_000
          let usedBatch = false
          try {
            const batchResponse = await withDeadline(
              send({ type: 'handoff-status-batch', handoffIds: ids, budgetMs: serverBudgetMs }),
              batchBudgetMs,
              '下载器响应超时，请重试',
            )
            if (batchResponse && typeof batchResponse === 'object' && batchResponse.ok === false) {
              throw new Error(String(batchResponse.error || '无法读取下载确认状态'))
            }
            if (batchResponse && typeof batchResponse === 'object' && batchResponse.ok === true && batchResponse.results && typeof batchResponse.results === 'object') {
              usedBatch = true
              const results = batchResponse.results as Record<string, any>
              const polledPending: string[] = []
              for (const id of ids) {
                if (!waiters.has(id)) continue
                const itemResponse = results[id]
                if (!itemResponse) continue
                try {
                  const evaluated = evaluateHandoffStatusResponse(itemResponse)
                  if (evaluated.settled) settleId(id, { accepted: evaluated.accepted })
                  else polledPending.push(id)
                } catch (reason) {
                  settleId(id, { error: reason instanceof Error ? reason : new Error(String(reason || '无法读取下载确认状态')) })
                }
              }
              // Rotate polled-but-still-pending IDs behind any omitted tail IDs so >200 or
              // budget-capped batches make fair round-robin progress without tail starvation.
              for (const id of polledPending) {
                const entries = waiters.get(id)
                if (entries) {
                  waiters.delete(id)
                  waiters.set(id, entries)
                }
              }
            }
          } catch (reason) {
            const error = reason instanceof Error ? reason : new Error(String(reason || '无法读取下载确认状态'))
            for (const id of ids) settleId(id, { error })
            usedBatch = true
          }
          if (!usedBatch) {
            for (const id of ids) {
              if (!waiters.has(id)) continue
              await pollSingle(id)
            }
          }
        }
        if (waiters.size > 0) {
          await new Promise(resolve => setTimeout(resolve, 600))
        }
      }
    } finally {
      loopRunning = false
      if (waiters.size > 0) scheduleLoop()
    }
  }

  return {
    wait(handoffId: string): Promise<boolean> {
      if (!handoffId) return Promise.reject(new Error('桌面端未返回下载确认请求'))
      return new Promise<boolean>((resolve, reject) => {
        const list = waiters.get(handoffId) || []
        list.push({ handoffId, deadline: Date.now() + 125_000, resolve, reject })
        waiters.set(handoffId, list)
        scheduleLoop()
      })
    },
  }
}

// 网页按钮和工具栏弹窗都等桌面确认，不能把“请求已收到”显示成“已下载”。
export async function waitForDownloadConfirmation(
  send: SendMessage,
  handoffId: string,
): Promise<boolean> {
  if (!handoffId) throw new Error('桌面端未返回下载确认请求')
  const deadline = Date.now() + 125_000
  while (Date.now() < deadline) {
    const response = await withDeadline(send({ type: 'handoff-status', handoffId }), 3_000, '下载器响应超时，请重试')
    const evaluated = evaluateHandoffStatusResponse(response)
    if (evaluated.settled) return evaluated.accepted
    await new Promise(resolve => setTimeout(resolve, 600))
  }
  throw new Error('尚未确认下载，请在桌面窗口处理后重试')
}
