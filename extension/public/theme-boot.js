try {
  const cached = localStorage.getItem('wanguan_resolved_theme')
  const resolved = cached === 'dark' || cached === 'light'
    ? cached
    : (window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')
  document.documentElement.setAttribute('data-wanguan-theme', resolved)
} catch {}
