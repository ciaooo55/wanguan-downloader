import { browser } from 'wxt/browser'
import { localDownloadIntentUrl } from '../lib/resources'
import { encodeLocalExport } from '../lib/localExport'
import { isDirectDownloadLink } from '../lib/directLink'
import { interceptDownload } from '../lib/takeover'
import { isolatedBridgeEvents, randomNonce, startIsolatedBridge } from '../lib/pageBridge'
import {
  DOWNLOAD_CONTROL_WINDOW_MS,
  isForceTakeoverKey,
  isLikelyDownloadControl,
  linkOpensNewTab,
  resolveClickedLinkHref,
  resolveDownloadTarget,
  resolveFormDownloadUrl,
  resolveTakeoverClickModifiers,
  shouldTrackDownloadIntent,
} from '../lib/clickIntent'

function isHtmlLink(value: EventTarget | undefined): value is HTMLAnchorElement | HTMLAreaElement {
  return value instanceof HTMLAnchorElement || value instanceof HTMLAreaElement
}

function isSvgLink(value: EventTarget | undefined): value is SVGAElement {
  return typeof SVGAElement !== 'undefined' && value instanceof SVGAElement
}

function attribute(element: Element | undefined, name: string): string {
  return element?.getAttribute(name)?.trim() || ''
}

async function intercept(message: Record<string, unknown> & { requestId: string }) {
  const result = await interceptDownload(message, payload => browser.runtime.sendMessage(payload))
  if (result === 'disconnected') {
    // Both message channels are down, so the usual background notification cannot reach this page.
    const notice = document.createElement('div')
    notice.setAttribute('role', 'alert')
    notice.textContent = 'Wanguan Downloader 连接中断。请先检查下载列表，确认没有任务后可按住 Alt 再点击，用浏览器下载。'
    notice.style.cssText = 'position:fixed;bottom:16px;right:16px;z-index:2147483647;padding:12px;border-radius:8px;background:Canvas;color:CanvasText;box-shadow:0 2px 10px #0004;font:14px system-ui;max-width:360px'
    document.documentElement.append(notice)
    setTimeout(() => notice.remove(), 8000)
  }
  return result
}

export default defineContentScript({
  matches: ['<all_urls>'],
  allFrames: true,
  matchAboutBlank: true,
  matchOriginAsFallback: true,
  runAt: 'document_start',
  main(ctx) {
    // Before any page script: adopt the MAIN hook's window-event nonce for content.ts.
    startIsolatedBridge()
    let linkSettings = { enabled: false, minimumBytes: 0 }
    void browser.storage.local.get(['enabled', 'minimumBytes']).then(values => {
      linkSettings = { enabled: values.enabled !== false, minimumBytes: Number(values.minimumBytes || 0) }
    }).catch(() => undefined)
    const onSettingsChanged = (changes: Record<string, { newValue?: unknown }>, area: string) => {
      if (area !== 'local') return
      if (changes.enabled) linkSettings.enabled = changes.enabled.newValue !== false
      if (changes.minimumBytes) linkSettings.minimumBytes = Number(changes.minimumBytes.newValue || 0)
    }
    browser.storage.onChanged.addListener(onSettingsChanged)
    ctx.onInvalidated(() => browser.storage.onChanged.removeListener(onSettingsChanged))
    let insertHeld = false
    ctx.addEventListener(window, 'keydown', (event: KeyboardEvent) => {
      if (!event.isTrusted) return
      if (isForceTakeoverKey(event)) insertHeld = true
    }, { capture: true })
    ctx.addEventListener(window, 'keyup', (event: KeyboardEvent) => {
      if (!event.isTrusted) return
      if (isForceTakeoverKey(event)) insertHeld = false
    }, { capture: true })
    ctx.addEventListener(window, 'blur', () => {
      insertHeld = false
    })
    ctx.addEventListener(document, 'visibilitychange', () => {
      if (document.visibilityState !== 'visible') insertHeld = false
    })
    let lastIntent = { key: '', at: 0 }
    let lastTrustedClick = { at: 0, alt: false, ctrl: false }
    let listeningForExport = false
    let downloadControl = false
    let exportsRemaining = 0
    const recentClick = () => {
      const age = Date.now() - lastTrustedClick.at
      return age >= 0 && (age <= 1_500
        || (downloadControl && age <= DOWNLOAD_CONTROL_WINDOW_MS && navigator.userActivation.isActive))
    }
    const rememberLocalClick = async (url: string, { alt, ctrl }: { alt: boolean, ctrl: boolean }) => {
      try {
        const href = await localDownloadIntentUrl(url)
        const key = `${href}:${alt}:${ctrl}`
        if (lastIntent.key === key && Date.now() - lastIntent.at < 1_500) return
        lastIntent = { key, at: Date.now() }
        await browser.runtime.sendMessage({
          type: 'click-intent', href, pageUrl: location.href,
          altBypass: alt, ctrlForce: ctrl, generic: false, controlHint: true,
        })
      } catch {}
    }
    const onLocalExport = (event: Event) => {
      if (!exportsRemaining || !recentClick() || !/^https?:$/.test(location.protocol)) return
      let source: string, filename: string
      try {
        const raw = (event as CustomEvent<string>).detail
        const detail = event.cancelable ? JSON.parse(raw) : { href: raw }
        source = detail.source
        filename = detail.filename
        if (lastTrustedClick.alt || !source) {
          const href = detail.href || source
          const { alt, ctrl } = lastTrustedClick
          if ((alt || ctrl) && typeof href === 'string' && /^(blob:|data:)/i.test(href)) {
            void rememberLocalClick(href, { alt, ctrl })
          }
          return
        }
        if (!lastTrustedClick.ctrl && !linkSettings.enabled) return
        if (typeof source !== 'string' || typeof filename !== 'string'
          || !(source.startsWith('data:') || (source.startsWith('blob:') && new URL(source).origin === location.origin))) return
      } catch {
        return
      }
      exportsRemaining--
      event.preventDefault()
      const ctrlForce = lastTrustedClick.ctrl
      const fallback = async () => {
        // The replacement link has its own identity. Do not re-import it onCreated.
        await rememberLocalClick(source, { alt: true, ctrl: false })
        const link = document.createElement('a')
        link.href = source
        link.download = filename
        HTMLElement.prototype.click.call(link)
      }
      void (async () => {
        const payload = await encodeLocalExport(source).catch(() => null)
        if (!payload) return fallback()
        const outcome = await intercept({
          type: 'intercept-local-export', requestId: `export:${randomNonce()}`, filename, ctrlForce, ...payload,
          url: source.startsWith('blob:') ? source : 'data:application/octet-stream,',
        })
        if (outcome === 'browser') return fallback()
      })()
    }
    let listeningForTarget = false
    let awaitingTarget = false
    const recordIntent = (event: MouseEvent) => {
      if (event.button !== 0) return
      const { altBypass, ctrlForce } = resolveTakeoverClickModifiers({
        altKey: event.altKey,
        insertHeld,
      })
      if (event.isTrusted) {
        if (!listeningForExport) {
          ctx.addEventListener(window, isolatedBridgeEvents().localExport, onLocalExport)
          listeningForExport = true
        }
        if (event.type === 'pointerdown') lastIntent.key = ''
        downloadControl = false
        exportsRemaining = 1
        lastTrustedClick = { at: Date.now(), alt: altBypass, ctrl: ctrlForce }
        awaitingTarget = false
      }
      const path = event.composedPath()
      const link = path.find(value => isHtmlLink(value) || isSvgLink(value)) as
        | HTMLAnchorElement
        | HTMLAreaElement
        | SVGAElement
        | undefined
      const control = path.find(value => value instanceof HTMLElement
        && value.matches('button, input[type="button"], input[type="submit"], [role="button"], [role="menuitem"], [role="menuitemcheckbox"], [role="menuitemradio"], [data-download-url], [data-file-url], [data-export-url]')) as HTMLElement | undefined
      if (!link && !control) return
      const htmlLink = isHtmlLink(link) ? link : undefined
      const svgLink = isSvgLink(link) ? link : undefined
      const localHref = htmlLink?.href || ''
      if (/^(blob:|data:)/i.test(localHref) && htmlLink?.hasAttribute('download')) {
        // 导出按钮常在可信点击中调用隐藏 a.click()；绑定真实本地 URL，避免缺失 referrer 时丢掉来源和 Alt。
        if (!event.isTrusted && !recentClick()) return
        void rememberLocalClick(localHref, lastTrustedClick)
        return
      }
      if (!event.isTrusted) return
      const directHref = resolveClickedLinkHref({
        htmlHref: htmlLink?.href || '',
        htmlHrefAttribute: htmlLink ? attribute(htmlLink, 'href') : '',
        svgHrefAttribute: svgLink ? attribute(svgLink, 'href') : '',
        svgXlinkHref: svgLink ? attribute(svgLink, 'xlink:href') : '',
        svgBaseVal: svgLink?.href?.baseVal || '',
        baseUrl: document.baseURI,
      })
      const rawDownloadHref = attribute(htmlLink, 'data-download-url')
        || attribute(control, 'data-download-url')
        || attribute(htmlLink, 'data-file-url')
        || attribute(control, 'data-file-url')
        || attribute(htmlLink, 'data-export-url')
        || attribute(control, 'data-export-url')
        || ''
      const rawHintedHref = attribute(htmlLink, 'data-url')
        || attribute(htmlLink, 'data-href')
        || attribute(control, 'data-url')
        || attribute(control, 'data-href')
        || ''
      const formOwner = (control && 'form' in control ? (control as HTMLButtonElement | HTMLInputElement).form : null)
        || control?.closest('form')
        || htmlLink?.closest('form')
        || null
      const formActionHref = resolveFormDownloadUrl(
        formOwner?.getAttribute('action') || '',
        attribute(control, 'formaction'),
        document.baseURI,
      )
      const downloadHref = resolveDownloadTarget(rawDownloadHref, document.baseURI)
      const hintedHref = resolveDownloadTarget(rawHintedHref, document.baseURI) || formActionHref
      const controlHints = [
        htmlLink?.textContent,
        htmlLink?.getAttribute('aria-label'),
        htmlLink?.getAttribute('title'),
        htmlLink?.getAttribute('name'),
        htmlLink?.id,
        htmlLink instanceof HTMLAnchorElement || htmlLink instanceof HTMLAreaElement ? htmlLink.className : '',
        htmlLink?.getAttribute('data-testid'),
        htmlLink?.hasAttribute('download') ? 'download' : '',
        svgLink?.textContent,
        svgLink?.getAttribute('aria-label'),
        svgLink?.getAttribute('title'),
        control?.textContent,
        control?.getAttribute('aria-label'),
        control?.getAttribute('title'),
        control?.getAttribute('name'),
        control?.getAttribute('value'),
        control?.id,
        control?.className,
        control?.getAttribute('data-testid'),
      ]
      const downloadHint = isLikelyDownloadControl(controlHints)
      const explicitDownloadTarget = Boolean(htmlLink?.hasAttribute('download') || downloadHref)
      if (!shouldTrackDownloadIntent({
        directHref,
        hintedHref: downloadHref || hintedHref,
        altBypass,
        ctrlForce,
        explicitDownloadTarget,
        hints: controlHints,
      })) return
      const href = downloadHref || directHref || hintedHref
      downloadControl = !href && downloadHint
      // One explicit export button can generate a small batch of files.
      if (downloadControl) exportsRemaining = 8
      awaitingTarget = import.meta.env.FIREFOX && downloadControl
      if (awaitingTarget && !listeningForTarget) {
        listeningForTarget = true
        ctx.addEventListener(window, isolatedBridgeEvents().download, (event: Event) => {
          if (!awaitingTarget || !recentClick()) return
          let target: { href?: unknown, filename?: unknown }
          try {
            target = JSON.parse((event as CustomEvent<string>).detail)
          } catch {
            return
          }
          if (typeof target?.href !== 'string' || typeof target.filename !== 'string') return
          awaitingTarget = false
          void browser.runtime.sendMessage({
            type: 'scripted-download-target', href: target.href, filename: target.filename, pageUrl: location.href,
          }).catch(() => undefined)
        })
      }
      const intentKey = [href, location.href, altBypass ? 1 : 0, ctrlForce ? 1 : 0, downloadHint ? 1 : 0].join('|')
      const now = Date.now()
      // A pointerdown followed by click describes one user action. Deduplicate
      // only the paired click so a fresh pointerdown (e.g. a second Alt+Click
      // on the same link) always records its own intent. Keyboard activation
      // has no pointerdown and still reaches the click listener normally.
      if (event.type === 'click' && lastIntent.key === intentKey && now - lastIntent.at < 1_500) return
      lastIntent = { key: intentKey, at: now }
      const targetValue = htmlLink && typeof htmlLink.target === 'string'
        ? htmlLink.target
        : svgLink?.target?.baseVal || ''
      void browser.runtime.sendMessage({
        type: 'click-intent',
        href,
        pageUrl: location.href,
        altBypass,
        ctrlForce,
        generic: !href,
        opensNewTab: linkOpensNewTab(targetValue),
        controlHint: downloadHint,
        downloadAttribute: Boolean(htmlLink?.hasAttribute('download')),
        filename: htmlLink?.getAttribute('download') || '',
      }).catch(() => undefined)
    }
    // Many download controls start navigation from pointerdown or tear down the
    // document before their click handler returns. Record strong intent at the
    // earliest trusted phase so onHeadersReceived can present immediately.
    ctx.addEventListener(window, 'pointerdown', recordIntent, { capture: true })
    ctx.addEventListener(window, 'click', recordIntent, { capture: true })
    // 在冒泡末端接管：网页可能先取消默认导航，生成附件地址或更新签名链接。
    ctx.addEventListener(window, 'click', (event: MouseEvent) => {
      const { altBypass, ctrlForce } = resolveTakeoverClickModifiers({
        altKey: event.altKey,
        insertHeld,
      })
      const allowPreempt = import.meta.env.CHROME && ((linkSettings.enabled && linkSettings.minimumBytes <= 0) || ctrlForce)
      if (!allowPreempt || !event.isTrusted || !event.cancelable || event.defaultPrevented
        || event.button !== 0 || altBypass || event.shiftKey || event.metaKey || event.ctrlKey) return
      const link = event.composedPath().find(isHtmlLink)
      if (!link || !isDirectDownloadLink(link.href, location.href, link.hasAttribute('download'))) return
      const href = link.href
      const pageUrl = location.href
      const target = link.target || '_self'
      const filename = link.getAttribute('download')
      event.preventDefault()
      const fallback = async (preserveLocal = false) => {
        // 本次交接未发生；若需浏览器带 Cookie 完成再导入，不设 altBypass，让 downloads.onCreated 走本地导入。
        await browser.runtime.sendMessage({
          type: 'click-intent',
          href,
          pageUrl,
          altBypass: !preserveLocal,
          ctrlForce: Boolean(ctrlForce),
          opensNewTab: linkOpensNewTab(target),
          ...(preserveLocal ? { downloadAttribute: filename !== null, filename: filename || '' } : {}),
        }).catch(() => undefined)
        const original = document.createElement('a')
        original.href = href
        original.target = target
        original.rel = link.rel
        original.referrerPolicy = link.referrerPolicy
        if (filename !== null) original.setAttribute('download', filename)
        original.hidden = true
        document.documentElement.append(original)
        original.click()
        original.remove()
      }
      void intercept({
        type: 'intercept-download-link', requestId: `download:${randomNonce()}`, href, pageUrl, filename,
        downloadAttribute: filename !== null,
        ctrlForce,
      }).then(outcome => {
        if (outcome === 'browser' || outcome === 'import') return fallback(outcome === 'import')
      })
    })
  },
})
