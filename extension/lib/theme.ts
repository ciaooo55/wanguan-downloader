import palette from './palette.css?raw'

export type ThemePreference = 'auto' | 'dark' | 'light'
export type ResolvedTheme = 'dark' | 'light'

export const THEME_STORAGE_KEY = 'themePreference'
export const RESOLVED_THEME_STORAGE_KEY = 'wanguan_resolved_theme'

export const THEME_TOKENS_CSS = palette

/**
 * Base primitives shared by popup and in-page panels.
 *
 * 悬停只改变颜色，保持紧凑列表里的按钮位置稳定；按压给一次短缩放。
 */
export const THEME_BASE_CSS = `
.wanguan-button{display:inline-flex;align-items:center;justify-content:center;gap:6px;height:32px;padding:0 12px;border:1px solid transparent;border-radius:var(--radius);background:var(--surface-3);color:var(--text);cursor:pointer;font:600 13px/1 -apple-system,BlinkMacSystemFont,"Segoe UI Variable Text","Segoe UI","Microsoft YaHei UI",system-ui,sans-serif;letter-spacing:0;white-space:nowrap;transition:background-color .16s ease,color .16s ease,border-color .16s ease,box-shadow .16s ease,transform .12s ease}
.wanguan-button:hover:not(:disabled){background:color-mix(in srgb,var(--primary) 12%,var(--surface-3))}
.wanguan-button:disabled{opacity:.45;cursor:default}
.wanguan-button.busy:disabled{opacity:1;cursor:progress}
.wanguan-button.primary{background:var(--primary);color:var(--on-primary);box-shadow:none}
.wanguan-button.primary:hover:not(:disabled){background:var(--primary-hover);box-shadow:none}
.wanguan-button.subtle{background:transparent;color:var(--muted)}
.wanguan-button.subtle:hover:not(:disabled){background:var(--surface-hover);color:var(--text)}
.wanguan-button:active:not(:disabled){transform:scale(.975)}.wanguan-button.primary:active:not(:disabled){background:var(--primary-pressed)}.wanguan-button.subtle:active:not(:disabled){background:var(--surface-3)}
.wanguan-button.active{background:color-mix(in srgb,var(--green) 16%,var(--surface-3));color:var(--green-ink);border-color:color-mix(in srgb,var(--green) 36%,transparent)}
.wanguan-button.active:hover:not(:disabled){background:color-mix(in srgb,var(--green) 22%,var(--surface-3))}
.wanguan-button:focus-visible{outline:2px solid var(--focus-ring);outline-offset:2px}
.wanguan-icon{display:inline-flex;align-items:center;justify-content:center;width:15px;height:15px;flex:none}
.wanguan-icon svg{display:block;width:100%;height:100%;fill:none;stroke:currentColor;stroke-linecap:round;stroke-linejoin:round;stroke-width:1.8}
.wanguan-button.primary .wanguan-icon{width:14px;height:14px}
.wanguan-button.busy .wanguan-icon{animation:wanguan-spin .8s linear infinite}
@keyframes wanguan-spin{to{transform:rotate(360deg)}}
@media (prefers-reduced-motion: reduce) {
  *, *::before, *::after { transition: none !important; animation: none !important; }
  button { transform: none !important; }
}
.wanguan-select{height:30px;border:1px solid var(--control-border);border-radius:var(--radius);background:var(--surface-2);color:var(--text);font:12.5px -apple-system,BlinkMacSystemFont,"Segoe UI Variable Text","Segoe UI",system-ui,sans-serif;-webkit-appearance:none;appearance:none;padding:0 26px 0 9px;background-image:linear-gradient(45deg,transparent calc(50% - .75px),var(--muted) calc(50% - .75px),var(--muted) calc(50% + .75px),transparent calc(50% + .75px)),linear-gradient(135deg,transparent calc(50% - .75px),var(--muted) calc(50% - .75px),var(--muted) calc(50% + .75px),transparent calc(50% + .75px));background-position:calc(100% - 16px) 55%,calc(100% - 11px) 55%;background-size:5px 5px;background-repeat:no-repeat;cursor:pointer;text-overflow:ellipsis;transition:border-color .14s ease,background-color .14s ease}
.wanguan-select:hover:not(:disabled){border-color:var(--primary);background-color:var(--surface)}
.wanguan-select:disabled{opacity:.55;cursor:default}
.wanguan-select option{background:var(--surface);color:var(--text)}
.wanguan-badge{display:inline-grid;place-items:center;min-width:20px;height:20px;padding:0 7px;border-radius:var(--radius-pill);background:color-mix(in srgb,var(--primary) 20%,var(--surface-2));color:var(--primary-ink);font:700 11.5px -apple-system,BlinkMacSystemFont,"Segoe UI Variable Text","Segoe UI",system-ui,sans-serif;font-variant-numeric:tabular-nums}
`

export function resolveTheme(preference: ThemePreference, systemDark: boolean): ResolvedTheme {
  if (preference === 'dark' || preference === 'light') return preference
  return systemDark ? 'dark' : 'light'
}

export function normalizeThemePreference(value: unknown): ThemePreference {
  return value === 'dark' || value === 'light' ? value : 'auto'
}

export function readCachedResolvedTheme(
  storage?: Pick<Storage, 'getItem'> | null,
): ResolvedTheme | null {
  try {
    const target = storage === undefined ? globalThis.localStorage : storage
    if (!target || typeof target.getItem !== 'function') return null
    const cached = target.getItem(RESOLVED_THEME_STORAGE_KEY)
    return cached === 'dark' || cached === 'light' ? cached : null
  } catch {
    return null
  }
}

export function writeCachedResolvedTheme(
  resolved: ResolvedTheme,
  storage?: Pick<Storage, 'setItem'> | null,
): void {
  try {
    const target = storage === undefined ? globalThis.localStorage : storage
    if (!target || typeof target.setItem !== 'function') return
    target.setItem(RESOLVED_THEME_STORAGE_KEY, resolved)
  } catch {
    // Sandboxed frames or disabled Web Storage fall back to async storage.local.
  }
}

/**
 * Stamp the resolved theme on a surface root and keep it in sync with the
 * system scheme while the preference is 'auto'. Returns a cleanup function.
 */
export function applyTheme(
  root: HTMLElement,
  preference: ThemePreference,
  matchMediaFn: (query: string) => MediaQueryList = query => window.matchMedia(query),
  onResolve?: (resolved: ResolvedTheme) => void,
): () => void {
  const media = matchMediaFn('(prefers-color-scheme: dark)')
  const stamp = () => {
    const resolved = resolveTheme(preference, media.matches)
    root.setAttribute('data-wanguan-theme', resolved)
    onResolve?.(resolved)
  }
  stamp()
  if (preference !== 'auto') return () => {}
  media.addEventListener('change', stamp)
  return () => media.removeEventListener('change', stamp)
}
