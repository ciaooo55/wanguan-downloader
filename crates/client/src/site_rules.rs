//! Per-host download rules. Secrets stay in the credential vault and are
//! referenced by `credential_ref`; the serialized rule list is UI-safe.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteRule {
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub speed_limit_kib: u32,
    #[serde(default)]
    pub concurrency: u32,
    #[serde(default)]
    pub proxy: String,
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub referer: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub credential_ref: String,
}

impl Default for SiteRule {
    fn default() -> Self {
        Self {
            host: String::new(),
            enabled: true,
            speed_limit_kib: 0,
            concurrency: 0,
            proxy: String::new(),
            proxy_mode: default_proxy_mode(),
            download_dir: String::new(),
            user_agent: String::new(),
            referer: String::new(),
            origin: String::new(),
            credential_ref: String::new(),
        }
    }
}

fn default_proxy_mode() -> String {
    "inherit".into()
}

fn default_true() -> bool {
    true
}

pub fn parse_site_rules(raw: &str) -> Vec<SiteRule> {
    let text = raw.trim();
    if text.is_empty() {
        return Vec::new();
    }
    if let Ok(rules) = serde_json::from_str::<Vec<SiteRule>>(text) {
        return rules.into_iter().filter_map(sanitize_rule).collect();
    }
    Vec::new()
}

fn sanitize_rule(mut rule: SiteRule) -> Option<SiteRule> {
    rule.host = rule.host.trim().to_ascii_lowercase();
    if site_rule_match_host(&rule.host).is_empty() || !setting_text_ok(&rule.host) {
        return None;
    }
    if !setting_text_ok(&rule.proxy) {
        rule.proxy.clear();
    }
    if !setting_text_ok(&rule.download_dir) {
        rule.download_dir.clear();
    }
    if !setting_text_ok(&rule.user_agent) {
        rule.user_agent.clear();
    }
    if !setting_text_ok(&rule.referer) {
        rule.referer.clear();
    }
    if !setting_text_ok(&rule.origin) {
        rule.origin.clear();
    }
    if !setting_text_ok(&rule.credential_ref) {
        rule.credential_ref.clear();
    }
    if !matches!(
        rule.proxy_mode.as_str(),
        "inherit" | "direct" | "system" | "manual"
    ) {
        return None;
    }
    if rule.proxy_mode != "manual" {
        rule.proxy.clear();
    }
    Some(rule)
}

pub fn setting_text_ok(value: &str) -> bool {
    !value.chars().any(char::is_control)
}

pub fn site_rule_match_host(host: &str) -> String {
    let trimmed = host
        .trim()
        .strip_prefix("*.")
        .unwrap_or(host.trim())
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if let Some(address) = trimmed
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
    {
        if let Ok(ip) = address.parse::<std::net::Ipv6Addr>() {
            return format!("[{ip}]");
        }
    }
    trimmed
}

pub fn host_of(url: &str) -> String {
    if let Some(auth) = crate::url_authority::parse_url_authority(url) {
        return auth.bracketed_host();
    }
    let trimmed = url.trim();
    if trimmed.contains("://") || trimmed.contains(':') || trimmed.chars().any(char::is_control) {
        return String::new();
    }
    trimmed
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub fn matching_rule<'a>(rules: &'a [SiteRule], url: &str) -> Option<&'a SiteRule> {
    let host = host_of(url);
    rules
        .iter()
        .filter(|rule| rule.enabled)
        .filter_map(|rule| {
            let needle = site_rule_match_host(&rule.host);
            (!needle.is_empty() && (host == needle || host.ends_with(&format!(".{needle}"))))
                .then_some((needle.len(), rule))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, rule)| rule)
}
