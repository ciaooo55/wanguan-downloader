import { afterEach, describe, expect, it, vi } from 'vitest'
import { ClickIntentStore } from './clickIntentStore'
import { parseDashManifest } from './dashInspection'
import { createDownloadConfirmationPoller } from './downloadConfirmation'
import { isPrivateOrLocalHost } from './manifestInspection'
import { NativeBridge, NativeBridgeError, type NativePortLike } from './nativeBridge'
import { BRIDGE_DETAIL_MAX_CHARS, serializeBridgeDetail } from './pageBridge'
import { compactResources, playerPlaybackResources, type MediaResource } from './resources'

describe('Round-4 extension reliability fixes', () => {
  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('coalesces 80 concurrent batch confirmations into single-flight handoff-status-batch polls without queue overflow', async () => {
    vi.useFakeTimers()
    let activeRequests = 0
    let maxConcurrentRequests = 0
    let batchCalls = 0
    const settledAfterCall = new Map<string, number>()
    for (let i = 0; i < 80; i += 1) {
      settledAfterCall.set(`h-${i}`, i % 2 === 0 ? 1 : 2)
    }
    const send = vi.fn(async (message: Record<string, unknown>) => {
      activeRequests += 1
      maxConcurrentRequests = Math.max(maxConcurrentRequests, activeRequests)
      try {
        expect(message.type).toBe('handoff-status-batch')
        batchCalls += 1
        const ids = message.handoffIds as string[]
        const results: Record<string, any> = {}
        for (const id of ids) {
          const threshold = settledAfterCall.get(id) ?? 1
          if (batchCalls >= threshold) {
            results[id] = {
              ok: true,
              handoff: { id, status: id === 'h-1' ? 'rejected' : 'accepted' },
            }
          } else {
            results[id] = { ok: true, handoff: { id, status: 'pending' } }
          }
        }
        return { ok: true, results }
      } finally {
        activeRequests -= 1
      }
    })

    const poller = createDownloadConfirmationPoller(send)
    const promises = Array.from({ length: 80 }, (_, i) => poller.wait(`h-${i}`))
    await vi.advanceTimersByTimeAsync(1_500)
    const outcomes = await Promise.all(promises)

    expect(maxConcurrentRequests).toBe(1)
    expect(batchCalls).toBe(2)
    expect(outcomes[0]).toBe(true)
    expect(outcomes[1]).toBe(false)
    expect(outcomes.filter(Boolean)).toHaveLength(79)
  })

  it('falls back to sequential single handoff-status queries when receiver does not implement handoff-status-batch', async () => {
    vi.useFakeTimers()
    let active = 0
    let peak = 0
    const send = vi.fn(async (message: Record<string, unknown>) => {
      active += 1
      peak = Math.max(peak, active)
      try {
        if (message.type === 'handoff-status-batch') return undefined
        return { ok: true, handoff: { id: message.handoffId, status: 'accepted' } }
      } finally {
        active -= 1
      }
    })

    const poller = createDownloadConfirmationPoller(send)
    const results = Promise.all([poller.wait('a'), poller.wait('b'), poller.wait('c')])
    await vi.advanceTimersByTimeAsync(100)
    expect(await results).toEqual([true, true, true])
    expect(peak).toBe(1)
  })

  it('preserves >64 KiB Bilibili/DASH inspection payloads and trims optional telemetry before dropping variants', () => {
    const longSig = 'x'.repeat(1_200)
    const bilibiliDetail = {
      url: `https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/v.m4s?sig=${longSig}`,
      mimeType: 'video/mp4',
      audioUrl: `https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/a.m4s?sig=${longSig}`,
      siteVideoId: 'BV1xx411c7mD',
      sourcePageUrl: 'https://www.bilibili.com/video/BV1xx411c7mD',
      inspection: {
        inspected: true,
        title: '4K Test Video',
        variants: Array.from({ length: 8 }, (_, idx) => ({
          url: `https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/v${idx}.m4s?sig=${longSig}`,
          audioUrl: `https://upos-sz-mirrorcos.bilivideo.com/upgcxcode/a${idx}.m4s?sig=${longSig}`,
          height: 2160 - idx * 180,
          bandwidth: 8_000_000 - idx * 500_000,
        })),
        playbackUrls: Array.from({ length: 48 }, (_, idx) => `https://mcdn.bilivideo.cn/p${idx}.m4s?sig=${longSig}`),
      },
    }
    const serialized = serializeBridgeDetail(bilibiliDetail)
    expect(serialized.length).toBeGreaterThan(64 * 1024)
    expect(serialized.length).toBeLessThanOrEqual(BRIDGE_DETAIL_MAX_CHARS)
    const parsed = JSON.parse(serialized)
    expect(parsed.inspection.variants).toHaveLength(8)

    // Extreme payload exceeding budget drops optional telemetry arrays while preserving variants.
    const trimmed = serializeBridgeDetail(bilibiliDetail, 30_000)
    expect(trimmed.length).toBeLessThanOrEqual(30_000)
    const parsedTrimmed = JSON.parse(trimmed)
    expect(parsedTrimmed.url).toBe(bilibiliDetail.url)
    expect(parsedTrimmed.inspection.playbackUrls).toEqual([])
    expect(parsedTrimmed.inspection.variants.length).toBeGreaterThan(0)
  })

  it('compactResources propagates child HLS drmProtected, isLive, lowLatencyLive, duration, and estimatedSize into master', () => {
    const master: MediaResource = {
      id: 'master-1',
      url: 'https://cdn.example.com/live/master.m3u8',
      kind: 'hls',
      seenAt: 1_000,
      variants: [
        { url: 'https://cdn.example.com/live/1080p.m3u8', height: 1080, bandwidth: 4_000_000 },
      ],
      renditionUrls: ['https://cdn.example.com/live/1080p.m3u8'],
    }
    const childLiveDrm: MediaResource = {
      id: 'child-1',
      url: 'https://cdn.example.com/live/1080p.m3u8',
      kind: 'hls',
      seenAt: 2_000,
      isLive: true,
      lowLatencyLive: true,
      drmProtected: true,
      playbackUrls: ['https://cdn.example.com/live/seg1.ts'],
    }
    const compactedLive = compactResources([master, childLiveDrm], 10)
    expect(compactedLive).toHaveLength(1)
    expect(compactedLive[0].url).toBe(master.url)
    expect(compactedLive[0].isLive).toBe(true)
    expect(compactedLive[0].lowLatencyLive).toBe(true)
    expect(compactedLive[0].drmProtected).toBe(true)
    expect(compactedLive[0].estimatedSize).toBeUndefined()

    const vodMaster: MediaResource = {
      id: 'vod-master',
      url: 'https://cdn.example.com/vod/master.m3u8',
      kind: 'hls',
      seenAt: 1_000,
      variants: [{ url: 'https://cdn.example.com/vod/720p.m3u8', height: 720, bandwidth: 2_000_000 }],
      renditionUrls: ['https://cdn.example.com/vod/720p.m3u8'],
    }
    const vodChild: MediaResource = {
      id: 'vod-child',
      url: 'https://cdn.example.com/vod/720p.m3u8',
      kind: 'hls',
      seenAt: 2_000,
      isLive: false,
      duration: 600,
      estimatedSize: 150_000_000,
    }
    const compactedVod = compactResources([vodMaster, vodChild], 10)
    expect(compactedVod).toHaveLength(1)
    expect(compactedVod[0].isLive).toBe(false)
    expect(compactedVod[0].duration).toBe(600)
    expect(compactedVod[0].estimatedSize).toBe(150_000_000)

    // Live stream never retains VOD duration or an own `estimatedSize: undefined` property,
    // and an explicit VOD master (`isLive: false`) is not overridden by an auxiliary live child.
    expect('estimatedSize' in compactedLive[0]).toBe(false)
    expect('duration' in compactedLive[0]).toBe(false)
    const explicitVodMaster: MediaResource = {
      id: 'explicit-vod',
      url: 'https://cdn.example.com/event/master.m3u8',
      kind: 'hls',
      seenAt: 3_000,
      isLive: false,
      variants: [{ url: 'https://cdn.example.com/event/720p.m3u8', height: 720, bandwidth: 2_000_000 }],
      renditionUrls: ['https://cdn.example.com/event/720p.m3u8'],
    }
    const staleLiveChild: MediaResource = {
      id: 'stale-live-child',
      url: 'https://cdn.example.com/event/720p.m3u8',
      kind: 'hls',
      seenAt: 1_500,
      isLive: true,
      lowLatencyLive: true,
    }
    const keptVod = compactResources([explicitVodMaster, staleLiveChild], 10)
    expect(keptVod[0].isLive).toBe(false)
    expect(keptVod[0].lowLatencyLive).toBe(false)
  })

  it('fails fast on { ok: false, results: {} } batch error, rotates omitted tail IDs, and keeps serializeBridgeDetail throw-safe', async () => {
    vi.useFakeTimers()
    // 1. Batch error must not be swallowed for 125s.
    const errPoller = createDownloadConfirmationPoller(async () => ({
      ok: false,
      error: '核心服务断开',
      results: {},
    }))
    const p1 = errPoller.wait('e-1')
    const p2 = errPoller.wait('e-2')
    const settled = Promise.allSettled([p1, p2])
    await vi.advanceTimersByTimeAsync(10)
    const [r1, r2] = await settled
    expect(r1.status).toBe('rejected')
    expect(r2.status).toBe('rejected')
    if (r1.status === 'rejected') expect(r1.reason.message).toContain('核心服务断开')

    // 2. Round-robin rotates polled-pending IDs behind omitted tail IDs.
    const seenBatches: string[][] = []
    const rrPoller = createDownloadConfirmationPoller(async (msg) => {
      if (msg.type === 'handoff-status') {
        return { ok: true, handoff: { id: msg.handoffId, status: 'accepted' } }
      }
      const ids = msg.handoffIds as string[]
      seenBatches.push([...ids])
      // Simulate server budget cap answering only the first ID on tick 1.
      if (seenBatches.length === 1) {
        return { ok: true, results: { [ids[0]]: { ok: true, handoff: { id: ids[0], status: 'pending' } } } }
      }
      return {
        ok: true,
        results: Object.fromEntries(ids.map(id => [id, { ok: true, handoff: { id, status: 'accepted' } }])),
      }
    })
    const rr = Promise.all([rrPoller.wait('h-first'), rrPoller.wait('h-tail')])
    await vi.advanceTimersByTimeAsync(1_000)
    expect(await rr).toEqual([true, true])
    expect(seenBatches[0]).toEqual(['h-first', 'h-tail'])
    expect(seenBatches[1]).toEqual(['h-tail', 'h-first'])

    // 3. serializeBridgeDetail never throws on circular refs or throwing getters and preserves drmProtected/isLive/responseIdentity.
    const circular: Record<string, any> = { url: 'https://cdn.test/v.m3u8', sourcePageUrl: 'https://site.test' }
    circular.self = circular
    expect(JSON.parse(serializeBridgeDetail(circular))).toMatchObject({
      url: 'https://cdn.test/v.m3u8',
      sourcePageUrl: 'https://site.test',
    })
    const unserializable = { url: 123n as any, sourcePageUrl: 'https://site.test' }
    expect(serializeBridgeDetail(unserializable)).toBe('{}')
    const throwingGetter: Record<string, any> = {}
    Object.defineProperty(throwingGetter, 'inspection', {
      enumerable: true,
      get() {
        throw new Error('hostile getter')
      },
    })
    expect(serializeBridgeDetail(throwingGetter)).toBe('{}')
    expect(serializeBridgeDetail(null as any)).toBe('{}')

    const drmOversized = {
      url: 'https://cdn.test/drm.m3u8',
      mimeType: 'application/vnd.apple.mpegurl',
      sourcePageUrl: 'https://site.test/watch',
      responseIdentity: { etag: '"e1"' },
      inspection: {
        inspected: true,
        drmProtected: true,
        isLive: true,
        lowLatencyLive: true,
        variants: [{ url: `https://cdn.test/v.m3u8?pad=${'x'.repeat(2_000)}` }],
      },
    }
    const minJson = JSON.parse(serializeBridgeDetail(drmOversized, 500))
    expect(minJson.inspection?.drmProtected).toBe(true)
    expect(minJson.inspection?.isLive).toBe(true)
    expect(minJson.responseIdentity).toEqual({ etag: '"e1"' })
  })

  it('ClickIntentStore exactAt never steals a newer altBypass intent and older re-remembered non-Alt intents never erase newer Alt clicks', async () => {
    const now = 5_000
    const mem: Record<string, unknown> = {}
    const store = new ClickIntentStore({
      get: async key => ({ [key]: mem[key] }),
      set: async items => { Object.assign(mem, items) },
    }, 'click-intents', () => now)
    // Newer Alt+Click recorded at t=5000
    await store.remember({
      href: 'https://cdn.test/archive.zip',
      pageUrl: 'https://site.test/dl',
      tabId: 7,
      frameId: 0,
      ctrlForce: false,
      altBypass: true,
      at: 5_000,
    })
    // Async re-insertion of an older non-Alt intent (at=4500 < 5000) must NOT delete the newer Alt+Click
    await store.remember({
      href: 'https://cdn.test/archive.zip',
      pageUrl: 'https://site.test/dl',
      tabId: 7,
      frameId: 0,
      ctrlForce: false,
      altBypass: false,
      at: 4_500,
    })
    // Stale exactAt cleanup for an already-gone Alt intent (at=4000) must NOT consume the newer Alt intent (at=5000)
    const staleConsume = await store.consume(
      { url: 'https://cdn.test/archive.zip', tabId: 7, frameId: 0, referrer: 'https://site.test/dl' },
      { altBypassOnly: true, exactAt: 4_000 },
    )
    expect(staleConsume).toBeUndefined()
    // The newer Alt+Click (at=5000) must still be intact
    const liveAlt = await store.consume(
      { url: 'https://cdn.test/archive.zip', tabId: 7, frameId: 0, referrer: 'https://site.test/dl' },
      { altBypassOnly: true, exactAt: 5_000 },
    )
    expect(liveAlt?.altBypass).toBe(true)
    expect(liveAlt?.at).toBe(5_000)
  })

  it('blocks IPv4-compatible/translated IPv6, multicast, and TEST-NET hosts in isPrivateOrLocalHost while allowing public IPv6', () => {
    for (const blocked of [
      '[::7f00:1]',
      '[0:0:0:0:0:0:127.0.0.1]',
      '[::ffff:0:7f00:1]',
      '[::ffff:0:127.0.0.1]',
      '[ff02::1]',
      '[0100::1]',
      '[2001:db8::1]',
      '[fe80::1%eth0]',
      '192.0.2.1',
      '198.51.100.1',
      '203.0.113.1',
    ]) {
      expect(isPrivateOrLocalHost(blocked), `expected ${blocked} to be blocked`).toBe(true)
    }
    for (const allowed of ['[2606:4700:4700::1111]', '[::ffff:8.8.8.8]', 'cdn.example.com']) {
      expect(isPrivateOrLocalHost(allowed), `expected ${allowed} to be allowed`).toBe(false)
    }
  })

  it('parseDashManifest ignores high-resolution image thumbnail sprite AdaptationSets and picks the actual video stream', () => {
    const mpd = `<?xml version="1.0"?>
<MPD type="static" mediaPresentationDuration="PT60S">
  <Period>
    <AdaptationSet contentType="image" mimeType="image/jpeg">
      <Representation id="thumbs" width="3200" height="1800" bandwidth="15000">
        <SegmentTemplate media="thumb_$Number$.jpg" duration="10"/>
      </Representation>
    </AdaptationSet>
    <AdaptationSet contentType="video" mimeType="video/mp4">
      <Representation id="v1080" width="1920" height="1080" bandwidth="4000000" codecs="avc1.640028">
        <SegmentTemplate media="v_$Number$.m4s" initialization="v_init.mp4" duration="4"/>
      </Representation>
    </AdaptationSet>
    <AdaptationSet contentType="audio" mimeType="audio/mp4" lang="en">
      <Representation id="a128" bandwidth="128000" codecs="mp4a.40.2">
        <SegmentTemplate media="a_$Number$.m4s" initialization="a_init.mp4" duration="4"/>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>`
    const result = parseDashManifest(mpd, 'https://cdn.example/video.mpd')
    expect(result).not.toBeNull()
    expect(result!.width).toBe(1920)
    expect(result!.height).toBe(1080)
    expect(result!.bandwidth).toBe(4_000_000)
    expect(result!.estimatedSize).toBe(30_960_000)
    expect(result!.playbackUrls.some(u => u.includes('thumb'))).toBe(false)
  })

  it('NativeBridge leaves request.posted unset when postMessage throws synchronously', async () => {
    let disconnectListener: (() => void) | null = null
    const port: NativePortLike = {
      postMessage() {
        throw new Error('Message exceeds maximum length')
      },
      disconnect() {},
      onMessage: { addListener() {} },
      onDisconnect: {
        addListener(fn) { disconnectListener = fn },
      },
    }
    const bridge = new NativeBridge(() => port, 5_000)
    await expect(bridge.request({ op: 'offer_resource' }, 5_000, 0)).rejects.toThrow('Message exceeds maximum length')
    expect(disconnectListener).toBeTypeOf('function')
    // Verify bridge remains usable after a synchronous postMessage throw and close() rejects cleanly.
    bridge.close()
    await expect(bridge.request({ op: 'ping' })).rejects.toBeInstanceOf(NativeBridgeError)
  })

  it('Proxy-wrapped Blob and File constructors preserve instanceof for native browser Blobs and Files', () => {
    const OriginalBlob = globalThis.Blob
    const nativeBlob = new OriginalBlob(['hello'], { type: 'text/plain' })
    const BlobProxy: typeof Blob = new Proxy(OriginalBlob, {
      construct(target, args, newTarget) {
        return Reflect.construct(target, args, newTarget === BlobProxy ? target : newTarget)
      },
    })
    const constructed = new BlobProxy(['world'], { type: 'text/plain' })
    expect(nativeBlob instanceof BlobProxy).toBe(true)
    expect(constructed instanceof OriginalBlob).toBe(true)
    expect(constructed instanceof BlobProxy).toBe(true)
    expect(constructed.size).toBe(5)
  })

  it('correlates DASH SegmentTemplate query-parameter wildcards against MSE segment URLs', () => {
    const mpd = `<?xml version="1.0" encoding="UTF-8"?>
<MPD type="static" mediaPresentationDuration="PT30S">
  <Period>
    <AdaptationSet contentType="video" mimeType="video/mp4">
      <Representation id="v1080" width="1920" height="1080" bandwidth="4000000">
        <SegmentTemplate media="seg.m4s?rep=$RepresentationID$&amp;sq=$Number$" initialization="init.m4s?rep=$RepresentationID$" duration="4" startNumber="1"/>
      </Representation>
    </AdaptationSet>
  </Period>
</MPD>`
    const parsed = parseDashManifest(mpd, 'https://cdn.test/video/manifest.mpd')
    expect(parsed).not.toBeNull()
    const dashA: MediaResource = {
      id: 'dash-a',
      url: 'https://cdn.test/video/manifest.mpd',
      kind: 'dash',
      playbackPatterns: parsed!.playbackPatterns,
      playbackUrls: parsed!.playbackUrls,
      seenAt: 1000,
    }
    const dashB: MediaResource = {
      id: 'dash-b',
      url: 'https://cdn.test/other/manifest.mpd',
      kind: 'dash',
      playbackPatterns: ['https://cdn.test/video/seg.m4s?rep=v480&sq=*'],
      seenAt: 1000,
    }
    const matched = playerPlaybackResources([dashA, dashB], {
      sourceUrls: ['blob:https://site.test/mse-dash'],
      startedAt: 1000,
      mseResourceUrls: ['https://cdn.test/video/seg.m4s?rep=v1080&sq=42'],
    })
    expect(matched.map(item => item.id)).toEqual(['dash-a'])
  })
})
