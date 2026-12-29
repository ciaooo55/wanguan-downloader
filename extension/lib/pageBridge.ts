/**
 * Window events between the MAIN-world hook and the isolated-world content
 * scripts. Page scripts can dispatch and observe window events, so every bridge
 * event type carries a random nonce the page never sees:
 *
 * - The MAIN hook creates the nonce at document_start, before any page script,
 *   and hands it over once: a broadcast, plus at most one reply to a request.
 * - The isolated takeover script (also document_start) adopts the first nonce
 *   and, when it adopted the broadcast, spends the single reply itself, so no
 *   later page script can ask for it. Both run before page scripts; either may
 *   run first.
 * - Isolated scripts of one extension share a global, so content.ts (document_end)
 *   reads the adopted nonce from there.
 */

const HELLO = '__wanguan_bridge_hello__'
const HELLO_REQUEST = '__wanguan_bridge_request__'
const NONCE_KEY = Symbol.for('wanguan.page-bridge-nonce')
const NONCE_PATTERN = /^[0-9a-f]{32}$/

export interface PageBridgeEvents {
  /** MAIN -> isolated: a media resource observed by the page hooks. */
  resource: string
  /** MAIN -> isolated: a MediaSource / blob ownership observation. */
  mse: string
  /** MAIN -> isolated: a script activated a download anchor, possibly off-DOM. */
  download: string
  localExport: string
  /** MAIN -> isolated: an open ShadowRoot was attached (dispatched on its host). */
  shadow: string
  /** MAIN -> both: an SPA history navigation. */
  navigation: string
  /** isolated -> MAIN: re-send buffered observations. */
  replay: string
}

export function randomNonce(): string {
  return [...crypto.getRandomValues(new Uint8Array(16))]
    .map(value => value.toString(16).padStart(2, '0'))
    .join('')
}

export function pageBridgeEvents(nonce: string): PageBridgeEvents {
  return {
    resource: `__wanguan_resource__:${nonce}`,
    mse: `__wanguan_mse__:${nonce}`,
    download: `__wanguan_download__:${nonce}`,
    localExport: `__wanguan_export__:${nonce}`,
    shadow: `__wanguan_shadow__:${nonce}`,
    navigation: `__wanguan_navigation__:${nonce}`,
    replay: `__wanguan_replay__:${nonce}`,
  }
}

/**
 * MAIN world, document_start. Returns the bridge event names and a dispatcher
 * bound to the original EventTarget/CustomEvent, captured before page scripts
 * can wrap them to read event types.
 */
export function startMainBridge(): {
  events: PageBridgeEvents
  dispatch: (target: EventTarget, type: string, init?: CustomEventInit<string>) => boolean
} {
  const nativeDispatch = EventTarget.prototype.dispatchEvent
  const NativeCustomEvent = CustomEvent
  const dispatch = (target: EventTarget, type: string, init?: CustomEventInit<string>) => {
    return nativeDispatch.call(target, new NativeCustomEvent(type, init))
  }
  const nonce = randomNonce()
  let replied = false
  const hello = (kind: 'broadcast' | 'reply') =>
    dispatch(window, HELLO, { detail: JSON.stringify({ nonce, kind }) })
  window.addEventListener(HELLO_REQUEST, () => {
    if (replied) return
    replied = true
    hello('reply')
  })
  hello('broadcast')
  return { events: pageBridgeEvents(nonce), dispatch }
}

/** Isolated world, document_start: adopt the MAIN hook's nonce. */
export function startIsolatedBridge(): void {
  const shared = globalThis as Record<symbol, unknown>
  shared[NONCE_KEY] = ''
  const onHello = (event: Event) => {
    if (shared[NONCE_KEY]) return
    let parsed: { nonce?: unknown, kind?: unknown }
    try {
      parsed = JSON.parse(String((event as CustomEvent).detail))
    } catch {
      return
    }
    if (typeof parsed?.nonce !== 'string' || !NONCE_PATTERN.test(parsed.nonce)) return
    shared[NONCE_KEY] = parsed.nonce
    window.removeEventListener(HELLO, onHello)
    // Spend MAIN's single reply so a page script cannot request the nonce later.
    if (parsed.kind === 'broadcast') window.dispatchEvent(new Event(HELLO_REQUEST))
  }
  window.addEventListener(HELLO, onHello)
  window.dispatchEvent(new Event(HELLO_REQUEST))
}

/**
 * Isolated world: the bridge event names. Without an adopted nonce (the hook
 * never ran in this frame) the names use a fresh random nonce nobody else knows,
 * so no page-forged event is accepted.
 */
export function isolatedBridgeEvents(): PageBridgeEvents {
  const nonce = (globalThis as Record<symbol, unknown>)[NONCE_KEY]
  return pageBridgeEvents(typeof nonce === 'string' && nonce ? nonce : randomNonce())
}

export const BRIDGE_DETAIL_MAX_CHARS = 512 * 1024

/**
 * Serializes a MAIN -> isolated resource detail payload while ensuring it stays
 * within `maxChars` (so real-world Bilibili playinfo or signed DASH/HLS ladders
 * are never silently dropped on the receiver side). Optional telemetry arrays
 * are progressively trimmed first; primary `url`, `audioUrl`, `variants`,
 * `drmProtected`, and `isLive` metadata are preserved.
 */
export function serializeBridgeDetail(
  detail: Record<string, any>,
  maxChars = BRIDGE_DETAIL_MAX_CHARS - 1024,
): string {
  const safeStringify = (value: unknown): string | null => {
    try {
      const encoded = JSON.stringify(value)
      return typeof encoded === 'string' ? encoded : null
    } catch {
      return null
    }
  }
  try {
    if (!detail || typeof detail !== 'object') return '{}'
    const direct = safeStringify(detail)
    if (direct !== null && direct.length <= maxChars) return direct
    const inspection = detail.inspection && typeof detail.inspection === 'object'
      ? { ...detail.inspection }
      : undefined
    const trimmed: Record<string, any> = inspection ? { ...detail, inspection } : { ...detail }
    if (inspection) {
      for (const field of ['playbackUrlHashes', 'playbackPatterns', 'playbackUrls', 'renditionUrls', 'audioTracks'] as const) {
        if (Array.isArray(inspection[field]) && inspection[field].length > 0) {
          inspection[field] = []
          const candidate = safeStringify(trimmed)
          if (candidate !== null && candidate.length <= maxChars) return candidate
        }
      }
      if (Array.isArray(inspection.variants) && inspection.variants.length > 0) {
        let variants = [...inspection.variants]
        while (variants.length > 0) {
          variants = variants.length === 1 ? [] : variants.slice(0, Math.ceil(variants.length / 2))
          inspection.variants = variants
          const candidate = safeStringify(trimmed)
          if (candidate !== null && candidate.length <= maxChars) return candidate
        }
      }
    }
    const minimalInspection = inspection
      ? {
        ...(inspection.inspected !== undefined ? { inspected: inspection.inspected } : {}),
        ...(inspection.drmProtected !== undefined ? { drmProtected: inspection.drmProtected } : {}),
        ...(inspection.isLive !== undefined ? { isLive: inspection.isLive } : {}),
        ...(inspection.lowLatencyLive !== undefined ? { lowLatencyLive: inspection.lowLatencyLive } : {}),
        ...(inspection.duration !== undefined ? { duration: inspection.duration } : {}),
        ...(inspection.manifestType !== undefined ? { manifestType: inspection.manifestType } : {}),
      }
      : undefined
    const minimal = safeStringify({
      url: detail.url,
      mimeType: detail.mimeType,
      ...(detail.audioUrl ? { audioUrl: detail.audioUrl } : {}),
      ...(detail.siteVideoId !== undefined ? { siteVideoId: detail.siteVideoId } : {}),
      ...(detail.responseIdentity ? { responseIdentity: detail.responseIdentity } : {}),
      ...(minimalInspection && Object.keys(minimalInspection).length > 0 ? { inspection: minimalInspection } : {}),
      sourcePageUrl: detail.sourcePageUrl,
    })
    return minimal !== null && minimal.length <= maxChars ? minimal : '{}'
  } catch {
    return '{}'
  }
}
