const MAX_SITE_RULES = 256

// A bare domain covers its subdomains. A leading ! is an exception for a
// subtree, so changing one site never requires deleting a shared parent rule.
export function normalizeSiteRules(values: unknown, normalize: (value: string) => string): string[] {
  if (!Array.isArray(values)) return []
  const rules = new Map<string, string>()
  for (const value of values) {
    const raw = String(value || '').trim()
    const except = raw.startsWith('!')
    const host = normalize(except ? raw.slice(1) : raw)
    if (!host || host.startsWith('!')) continue
    rules.set(host, except ? `!${host}` : host)
    if (rules.size === MAX_SITE_RULES) break
  }
  return [...rules.values()]
}

export function siteRule(host: string, rules: string[], exactSingleLabel = false): boolean | undefined {
  let longest = 0
  let match
  for (const rule of rules) {
    const except = rule.startsWith('!')
    const domain = except ? rule.slice(1) : rule
    if (domain.length <= longest) continue
    if (host === domain || ((!exactSingleLabel || domain.includes('.')) && host.endsWith(`.${domain}`))) {
      longest = domain.length
      match = !except
    }
  }
  return match
}

export function toggleSiteRule(host: string, rules: string[], exactSingleLabel = false): string[] {
  const enabled = !siteRule(host, rules, exactSingleLabel)
  const next = rules.filter(rule => rule !== host && rule !== `!${host}`)
  if (enabled !== Boolean(siteRule(host, next, exactSingleLabel))) {
    if (next.length >= MAX_SITE_RULES) throw new Error('站点规则已满，请先移除不再需要的规则。')
    next.push(enabled ? host : `!${host}`)
  }
  return next
}
