import { replayableRequestHeaders } from './resources'

export type ManifestFetcher = (url: string, init: RequestInit) => Promise<Response>

export interface ManifestRequestHeaders {
  requestHeaders?: Record<string, string>
  /** Supplied by the background only after associating a resource with its page. */
  inspectionHeaders?: Record<string, string>
}

export interface ManifestRequestContext extends ManifestRequestHeaders {
  url: string
  /** Aborted when the owning page is replaced or closed, including body reads. */
  signal?: AbortSignal
  /** Return the target's complete identity; this replaces the base headers. */
  requestContextForUrl?: (url: string) => Promise<ManifestRequestHeaders>
}

function inspectionHeaders(
  values: Record<string, string> | undefined,
  contextual: Record<string, string> = {},
): Record<string, string> {
  // The extension's own manifest fetch stays inside the browser that sent these.
  const headers = replayableRequestHeaders(values, true)
  for (const name of Object.keys(headers)) {
    if (name === 'user-agent' || name.startsWith('sec-')) delete headers[name]
  }
  // Context can only augment these headers, with the same injection/size bounds
  // for HLS master/rendition requests and DASH requests.
  for (const [rawName, rawValue] of Object.entries(contextual)) {
    const name = String(rawName || '').trim().toLowerCase()
    const value = String(rawValue || '').trim()
    if (!['referer', 'origin', 'cookie'].includes(name) || !value || /[\r\n]/.test(value) || value.length > 32 * 1024) continue
    headers[name] = value
  }
  return headers
}

/** Resolve each rendition's identity before a bounded, best-effort inspection. */
export function createManifestFetcher(
  context: ManifestRequestContext,
  fetcher: ManifestFetcher = (url, init) => fetch(url, init),
): (url: string) => Promise<Response> {
  return async url => {
    context.signal?.throwIfAborted()
    let scoped: ManifestRequestHeaders
    if (context.requestContextForUrl) scoped = await context.requestContextForUrl(url)
    else {
      const sameOrigin = new URL(url).origin === new URL(context.url).origin
      scoped = {
        requestHeaders: sameOrigin ? context.requestHeaders : Object.fromEntries(
          Object.entries(context.requestHeaders || {}).filter(([name]) =>
            ['accept', 'accept-language', 'referer', 'origin'].includes(name.toLowerCase())),
        ),
        inspectionHeaders: Object.fromEntries(Object.entries(context.inspectionHeaders || {})
          .filter(([name]) => name.toLowerCase() !== 'cookie' || url === context.url)),
      }
    }
    context.signal?.throwIfAborted()
    const headers = inspectionHeaders(scoped.requestHeaders, scoped.inspectionHeaders)
    const fallbackHeaders = inspectionHeaders(scoped.requestHeaders)
    const hasContext = JSON.stringify(headers) !== JSON.stringify(fallbackHeaders)
    // Observed URLs are already final. Never forward custom tokens through an
    // unseen redirect; the browser's next observation can identify that target.
    const timeout = AbortSignal.timeout(5_000)
    const signal = context.signal ? AbortSignal.any([context.signal, timeout]) : timeout
    const init = { credentials: 'omit' as const, redirect: 'error' as const, headers, signal }
    let response: Response
    try {
      response = await fetcher(url, init)
    } catch (error) {
      if (!hasContext || signal.aborted) throw error
      response = await fetcher(url, { ...init, headers: fallbackHeaders })
    }
    if (!response.ok) {
      try { await response.body?.cancel() } catch {}
    }
    return response
  }
}

/** Estimate complete VOD bytes only when both metadata values are usable. */
export function estimatedManifestBytes(duration: number | undefined, bandwidth: number | undefined): number | undefined {
  if (!Number.isFinite(duration) || (duration || 0) <= 0
    || !Number.isFinite(bandwidth) || (bandwidth || 0) <= 0) return undefined
  const bytes = (duration || 0) * (bandwidth || 0) / 8
  return Number.isFinite(bytes) && bytes > 0 ? Math.round(bytes) : undefined
}

function isPrivateIpv4(host: string): boolean {
  const parts = host.split('.')
  if (parts.length !== 4) return false
  const nums = parts.map(part => (/^\d+$/.test(part) ? Number(part) : Number.NaN))
  if (nums.some(n => !Number.isInteger(n) || n < 0 || n > 255)) return false
  const [a, b, c] = nums
  return a === 0
    || a === 10
    || a === 127
    || (a === 100 && b >= 64 && b <= 127)
    || (a === 169 && b === 254)
    || (a === 172 && b >= 16 && b <= 31)
    || (a === 192 && b === 0 && (c === 0 || c === 2))
    || (a === 192 && b === 168)
    || (a === 198 && (b === 18 || b === 19))
    || (a === 198 && b === 51 && c === 100)
    || (a === 203 && b === 0 && c === 113)
    || a >= 224
}

function parseIpv6Hextets(raw: string): number[] | undefined {
  // Strip IPv6 zone ID if present (e.g. fe80::1%eth0).
  const host = raw.split('%', 1)[0]
  if (!host.includes(':')) return undefined
  const doubleColon = host.split('::')
  if (doubleColon.length > 2) return undefined
  const parseSide = (side: string, allowIpv4Tail: boolean): number[] | undefined => {
    if (!side) return []
    const tokens = side.split(':')
    const out: number[] = []
    for (let i = 0; i < tokens.length; i += 1) {
      const token = tokens[i]
      if (allowIpv4Tail && i === tokens.length - 1 && token.includes('.')) {
        const parts = token.split('.')
        if (parts.length !== 4) return undefined
        const nums = parts.map(p => (/^\d+$/.test(p) ? Number(p) : Number.NaN))
        if (nums.some(n => !Number.isInteger(n) || n < 0 || n > 255)) return undefined
        out.push((nums[0] << 8) | nums[1], (nums[2] << 8) | nums[3])
      } else {
        if (!/^[0-9a-f]{1,4}$/.test(token)) return undefined
        out.push(Number.parseInt(token, 16))
      }
    }
    return out
  }
  if (doubleColon.length === 1) {
    const groups = parseSide(doubleColon[0], true)
    return groups && groups.length === 8 ? groups : undefined
  }
  const left = parseSide(doubleColon[0], false)
  const right = parseSide(doubleColon[1], true)
  if (!left || !right || left.length + right.length >= 8) return undefined
  const zeros = new Array<number>(8 - left.length - right.length).fill(0)
  return [...left, ...zeros, ...right]
}

function hextetsToIpv4(hi: number, lo: number): string {
  return `${(hi >> 8) & 0xff}.${hi & 0xff}.${(lo >> 8) & 0xff}.${lo & 0xff}`
}

export function isPrivateOrLocalHost(hostname: string): boolean {
  const host = String(hostname || '').trim().toLowerCase().replace(/^\[|\]$/g, '').replace(/\.+$/, '')
  if (!host) return true
  if (
    host === 'localhost'
    || host.endsWith('.localhost')
    || host.endsWith('.local')
    || host.endsWith('.internal')
    || host.endsWith('.home.arpa')
  ) return true
  if (!host.includes('.') && !host.includes(':')) return true
  if (isPrivateIpv4(host)) return true
  if (host.includes(':')) {
    const g = parseIpv6Hextets(host)
    if (!g) return true
    const [g0, g1, g2, g3, g4, g5, g6, g7] = g
    // Unspecified (::), loopback (::1), and deprecated IPv4-compatible IPv6 (::/96, e.g. ::7f00:1)
    if (g0 === 0 && g1 === 0 && g2 === 0 && g3 === 0 && g4 === 0 && g5 === 0) {
      return true
    }
    // IPv4-mapped (::ffff:0:0/96)
    if (g0 === 0 && g1 === 0 && g2 === 0 && g3 === 0 && g4 === 0 && g5 === 0xffff) {
      return isPrivateIpv4(hextetsToIpv4(g6, g7))
    }
    // IPv4-translated (::ffff:0:0:0/96)
    if (g0 === 0 && g1 === 0 && g2 === 0 && g3 === 0 && g4 === 0xffff && g5 === 0) {
      return isPrivateIpv4(hextetsToIpv4(g6, g7))
    }
    // NAT64 well-known / local-use prefixes (64:ff9b::/96 and 64:ff9b:1::/48)
    if (g0 === 0x0064 && g1 === 0xff9b && (g2 === 0 || g2 === 1)) return true
    // Discard-only (0100::/64) and documentation (2001:db8::/32)
    if (g0 === 0x0100 && g1 === 0 && g2 === 0 && g3 === 0) return true
    if (g0 === 0x2001 && g1 === 0x0db8) return true
    // Unique local (fc00::/7), link-local (fe80::/10), deprecated site-local (fec0::/10), multicast (ff00::/8)
    if ((g0 & 0xfe00) === 0xfc00) return true
    if ((g0 & 0xffc0) === 0xfe80) return true
    if ((g0 & 0xffc0) === 0xfec0) return true
    if ((g0 & 0xff00) === 0xff00) return true
  }
  return false
}

/**
 * Guard background manifest fetches against public-page-to-LAN/loopback SSRF.
 * Local pages (e.g., localhost dev servers) may still inspect local manifests.
 */
export function isSafeInspectionTarget(targetUrl: string, sourceUrl = ''): boolean {
  let target: URL
  try {
    target = new URL(targetUrl)
  } catch {
    return false
  }
  if (target.protocol !== 'http:' && target.protocol !== 'https:') return false
  if (!isPrivateOrLocalHost(target.hostname)) return true
  try {
    const source = new URL(sourceUrl)
    return (source.protocol === 'http:' || source.protocol === 'https:') && isPrivateOrLocalHost(source.hostname)
  } catch {
    return false
  }
}
