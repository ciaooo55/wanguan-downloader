import { describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

/*
 * Popup 按钮级联守卫
 * ------------------
 * `entrypoints/popup/main.ts` 在运行时把 `THEME_BASE_CSS`
 * append 到 `document.head` **末尾**；而 `style.css` 是构建产物里的一个 `<link>`。
 * 于是同特异性下，theme.ts 的通用按钮规则是"后来者胜"，会整块盖掉 style.css 里
 * 只写单类的变体规则。
 *
 * 这不是假想：`.push-button` / `.cast-button`（TVBox 推送、投屏）此前只写了单类，
 * 用 headless Chromium 按真实注入顺序实测，两个按钮渲染成
 * `rgb(43,48,53)` + `rgb(244,245,246)` —— 和普通 `.wanguan-button` 完全同色，
 * 紫色底、紫色 ink 全被盖掉，紫色语义提示整个失效；只有把注入顺序反过来才恢复预期。
 *
 * 修法：在 popup 里与 `.wanguan-button` 并用的变体一律写成 `.wanguan-button.push-button`
 * 这种带基类前缀的形式（(0,2,0)），任何注入顺序下都胜出。下面两条断言把这件事钉住：
 * 一条钉具体按钮，一条钉通用不变量。
 */

const extensionRoot = fileURLToPath(new URL('../', import.meta.url))
const popupCss = readFileSync(`${extensionRoot}/entrypoints/popup/style.css`, 'utf8')

/** Split a sheet into `selector -> declarations`, mirroring how the cascade merges them. */
function rules(css: string): Map<string, string> {
  const out = new Map<string, string>()
  const sheet = css.replace(/\/\*[\s\S]*?\*\//g, ' ')
  for (const match of sheet.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    for (const selector of match[1].split(',')) {
      const key = selector.trim()
      if (!key) continue
      out.set(key, `${out.get(key) ?? ''} ${match[2]}`)
    }
  }
  return out
}

describe('popup button cascade', () => {
  it('keeps secondary push/cast variants specific enough to survive injection order', () => {
    // TVBox 推送 / 投屏：静息态保持中性克制，避免与主下载按钮抢夺焦点；
    // 悬停态仍显露紫色语义反馈，且特异性高于 THEME_BASE_CSS 的通用按钮规则。
    for (const variant of ['push-button', 'cast-button']) {
      const rest = rules(popupCss).get(`.wanguan-button.${variant}`)
      const hover = rules(popupCss).get(`.wanguan-button.${variant}:hover:not(:disabled)`)
      expect(rest, `${variant} rest rule`).toBeDefined()
      expect(hover, `${variant} hover rule`).toBeDefined()
      expect(rest).toMatch(/border:\s*1px solid var\(--border\)/)
      expect(rest).toMatch(/background:\s*var\(--surface\)/)
      expect(rest).toMatch(/color:\s*var\(--text\)/)
      expect(hover).toMatch(/background:\s*var\(--purple\)/)
      expect(hover).toMatch(/color:\s*var\(--on-primary\)/)
    }
  })

  it('never re-declares a `.wanguan-button` property from a single-class selector', () => {
    // 通用不变量：popup 里任何碰到 `.wanguan-button` 的选择器，都必须至少再带一个类，
    // 否则它和 theme.ts 的同名通用规则特异性相同，胜负只取决于注入顺序。
    // 现有的 `.controls .wanguan-button` / `.article-actions .wanguan-button` /
    // `.header-actions .wanguan-button.subtle` 都满足这条。
    for (const selector of rules(popupCss).keys()) {
      if (!selector.includes('.wanguan-button')) continue
      const classes = selector.match(/\.[\w-]+/g) ?? []
      expect(classes.length, `${selector} 需要再带一个类来抬高特异性`).toBeGreaterThan(1)
    }
  })

  it('gives every popup button a keyboard focus ring', () => {
    // 原生选择框与手写按钮都需可见焦点；实底按钮额外留出间隙。
    expect(popupCss).toContain('button:focus-visible { outline: 2px solid var(--primary); outline-offset: 1px; }')
    expect(rules(popupCss).get('.update-notice button:focus-visible')).toContain('outline-offset: 2px')
    expect(rules(popupCss).get('select:focus-visible')).toContain('outline: 2px solid var(--primary)')
  })

  it('preserves queued/done/retry state styling on quality chips inside .article-actions', () => {
    const map = rules(popupCss)
    expect(map.get('.article-actions .quality-chip[data-selected=true][data-state=queued]')).toMatch(/color:\s*var\(--green-ink\)/)
    expect(map.get('.article-actions .quality-chip[data-selected=true][data-state=done]')).toMatch(/color:\s*var\(--green-ink\)/)
    expect(map.get('.article-actions .quality-chip[data-selected=true][data-state=retry]')).toMatch(/color:\s*var\(--red-ink\)/)
  })

  it('keeps hover/active feedback on already-selected tabs, filter chips, and quick-setting pills', () => {
    const map = rules(popupCss)
    expect(map.get('.view-tab[aria-selected=true]:hover')).toMatch(/background:/)
    expect(map.get('.view-tab[aria-selected=true]:active')).toMatch(/transform:\s*scale\(/)
    expect(map.get('.filter-chip[aria-pressed=true]:hover')).toMatch(/background:/)
    expect(map.get('.quick-setting-pill[aria-pressed=true]:active:not(:disabled)')).toMatch(/background:\s*var\(--surface-3\)/)
  })
})
