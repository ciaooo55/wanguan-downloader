import type { MediaResource, MediaVariant } from './resources'
import { formatBitrate } from './format'

export type ResourceFilterCategory = 'all' | 'stream' | 'video' | 'audio' | 'file'

const AUDIO_EXT = /\.(?:aac|flac|m4a|mp3|oga|ogg|opus|wav)$/i
const VIDEO_EXT = /\.(?:avi|m4v|mkv|mov|mp4|webm)$/i

function pathnameSuffix(url: string): string {
  try {
    const match = new URL(url).pathname.match(/(\.[a-z0-9]{1,10})$/i)
    return match?.[1]?.toLowerCase() || ''
  } catch {
    return ''
  }
}

export function classifyResourceCategory(item: Pick<MediaResource, 'kind' | 'mimeType' | 'url'>): Exclude<ResourceFilterCategory, 'all'> {
  if (item.kind === 'hls' || item.kind === 'dash') return 'stream'
  if (item.kind === 'file') return 'file'
  const mime = (item.mimeType || '').toLowerCase()
  const suffix = pathnameSuffix(item.url)
  if (mime.startsWith('audio/') || AUDIO_EXT.test(suffix)) return 'audio'
  if (mime.startsWith('video/') || VIDEO_EXT.test(suffix)) return 'video'
  return 'video'
}

export function filterPopupResources(
  items: MediaResource[],
  category: ResourceFilterCategory,
  query: string,
): MediaResource[] {
  const needle = query.trim().toLowerCase()
  return items.filter(item => {
    if (category !== 'all' && classifyResourceCategory(item) !== category) return false
    if (!needle) return true
    let host = ''
    try { host = new URL(item.url).host } catch {}
    const variantTokens = (item.variants || []).flatMap(variant => [
      variant.quality,
      variant.height ? `${variant.height}p` : '',
      variant.width && variant.height ? `${variant.width}x${variant.height}` : '',
    ])
    const haystack = [
      item.title,
      item.filename,
      item.url,
      item.quality,
      item.height ? `${item.height}p` : '',
      item.kind,
      host,
      ...variantTokens,
    ]
      .filter(Boolean)
      .join(' ')
      .toLowerCase()
    return haystack.includes(needle)
  })
}

export function countPopupCategories(items: MediaResource[]): Record<ResourceFilterCategory, number> {
  const counts: Record<ResourceFilterCategory, number> = {
    all: items.length,
    stream: 0,
    video: 0,
    audio: 0,
    file: 0,
  }
  for (const item of items) {
    counts[classifyResourceCategory(item)] += 1
  }
  return counts
}

export function compactQualityLabel(variant: MediaVariant): string {
  const raw = String(variant.quality || '').replace(/^最高\s*/, '').trim()
  const height = Number(variant.height || 0)
  if (/^2160p$/i.test(raw) || (!raw && height >= 2160)) return '4K'
  if (/^1440p$/i.test(raw) || (!raw && height >= 1440)) return '2K'
  if (raw) return raw.replace(/^(\d{3,4})p(\d*)$/i, (_, h, fps) => `${h}P${fps}`)
  if (height > 0) return `${height}P`
  return variant.bandwidth ? formatBitrate(variant.bandwidth) : '线路'
}

export interface QuickQualityPill {
  variant: MediaVariant
  label: string
}

function effectiveVariantHeight(variant: MediaVariant): number {
  const explicit = Number(variant.height || 0)
  if (explicit > 0) return explicit
  const raw = String(variant.quality || '').replace(/^最高\s*/, '').trim()
  if (/^4k$/i.test(raw)) return 2160
  if (/^2k$/i.test(raw)) return 1440
  const matched = raw.match(/(\d{3,4})p/i)
  return matched ? Number(matched[1]) : 0
}

/**
 * Pick up to `maxCount` quick-select variants, deduplicating variants that share
 * the same canonical selection key, preferring one per distinct height while
 * keeping strict descending (height, bandwidth) order and unique labels.
 */
export function selectQuickQualityPills(
  variants: MediaVariant[],
  maxCount = 4,
  keyOf?: (variant: MediaVariant) => string,
): QuickQualityPill[] {
  if (maxCount <= 0 || !variants.length) return []
  const sorted = [...variants].sort(
    (a, b) => effectiveVariantHeight(b) - effectiveVariantHeight(a) || (b.bandwidth || 0) - (a.bandwidth || 0),
  )
  const unique: MediaVariant[] = []
  const seenKeys = new Set<string>()
  for (const variant of sorted) {
    if (keyOf) {
      const key = keyOf(variant)
      if (seenKeys.has(key)) continue
      seenKeys.add(key)
    }
    unique.push(variant)
  }

  const picked: MediaVariant[] = []
  const seenHeights = new Set<number>()
  for (const variant of unique) {
    const height = effectiveVariantHeight(variant)
    if (height > 0 && !seenHeights.has(height)) {
      seenHeights.add(height)
      picked.push(variant)
      if (picked.length >= maxCount) break
    }
  }
  if (picked.length < maxCount) {
    for (const variant of unique) {
      if (picked.includes(variant)) continue
      picked.push(variant)
      if (picked.length >= maxCount) break
    }
  }
  // Keep final pills in strict descending (height, bandwidth) order.
  picked.sort(
    (a, b) => effectiveVariantHeight(b) - effectiveVariantHeight(a) || (b.bandwidth || 0) - (a.bandwidth || 0),
  )

  const baseLabels = picked.map(compactQualityLabel)
  const baseCounts = new Map<string, number>()
  for (const label of baseLabels) baseCounts.set(label, (baseCounts.get(label) || 0) + 1)

  // Step 1: for colliding resolution/quality labels, disambiguate with compact bitrate
  // only when the base label is not already a bitrate string.
  const bitrateLike = /^\d+(?:\.\d+)?\s*[KMGT]?bps$/i
  const step1Labels = picked.map((variant, index) => {
    const base = baseLabels[index]
    if ((baseCounts.get(base) || 0) <= 1) return base
    if (!bitrateLike.test(base) && variant.bandwidth) {
      return `${base} ${formatBitrate(variant.bandwidth).replace(/\s+/g, '')}`
    }
    return base
  })

  // Step 2: if any labels still collide (e.g. same height + same bitrate, or same
  // heightless bitrate), append deterministic #1, #2, ... suffixes.
  const finalCounts = new Map<string, number>()
  for (const label of step1Labels) finalCounts.set(label, (finalCounts.get(label) || 0) + 1)
  const seenFinal = new Map<string, number>()
  return picked.map((variant, index) => {
    const candidate = step1Labels[index]
    if ((finalCounts.get(candidate) || 0) > 1) {
      const n = (seenFinal.get(candidate) || 0) + 1
      seenFinal.set(candidate, n)
      return { variant, label: `${candidate} #${n}` }
    }
    return { variant, label: candidate }
  })
}
