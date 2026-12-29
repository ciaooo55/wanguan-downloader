//! Network scope.

use super::*;

pub(crate) fn is_always_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.octets()[0] == 0
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_always_forbidden_ip(IpAddr::V4(v4));
            }
            let segments = v6.segments();
            // RFC 6052 well-known NAT64 (64:ff9b::/96) and RFC 8215 local-use NAT64 (64:ff9b:1::/48).
            if segments[0] == 0x0064 && segments[1] == 0xff9b {
                if segments[2] == 0x0001 {
                    return true;
                }
                if segments[2..6] == [0, 0, 0, 0] {
                    let embedded = std::net::Ipv4Addr::new(
                        (segments[6] >> 8) as u8,
                        segments[6] as u8,
                        (segments[7] >> 8) as u8,
                        segments[7] as u8,
                    );
                    return is_always_forbidden_ip(IpAddr::V4(embedded));
                }
            }
            // Deprecated IPv4-compatible IPv6 addresses (::a.b.c.d), preserving ::1 loopback.
            if segments[0..6] == [0, 0, 0, 0, 0, 0]
                && segments[6..8] != [0, 0]
                && segments[6..8] != [0, 1]
            {
                let embedded = std::net::Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    segments[6] as u8,
                    (segments[7] >> 8) as u8,
                    segments[7] as u8,
                );
                return is_always_forbidden_ip(IpAddr::V4(embedded));
            }
            v6.is_unicast_link_local() || v6.is_unspecified() || v6.is_multicast()
        }
    }
}

pub(crate) fn is_ambiguous_ip_host(host: &str) -> bool {
    let name = host.trim_end_matches('.').trim_matches(['[', ']']);
    // Some transports accept legacy numeric, hex, short IPv4, or scoped IPv6 spellings.
    name.parse::<IpAddr>().is_err()
        && (name.contains('%')
            || (!name.is_empty()
                && name.split('.').all(|part| {
                    !part.is_empty()
                        && (part.bytes().all(|b| b.is_ascii_digit())
                            || part
                                .strip_prefix("0x")
                                .or_else(|| part.strip_prefix("0X"))
                                .is_some_and(|n| {
                                    !n.is_empty() && n.bytes().all(|b| b.is_ascii_hexdigit())
                                }))
                })))
}

pub(super) fn validate_download_destination(job: &Job, url: &str) -> Result<(), EngineError> {
    if job.installer_download && !crate::updater::installer_url_allowed(url) {
        return Err(EngineError::Failed(
            "Installer redirect outside trusted GitHub release hosts".into(),
        ));
    }
    let allowed_hosts = crate::net_policy::active_allowed_hosts();
    if !job.installer_download
        && !allowed_hosts.trim().is_empty()
        && !crate::net_policy::url_allowed(url, &allowed_hosts)
    {
        return Err(EngineError::Failed("下载地址不在允许的域名范围内".into()));
    }
    let (host, _) = crate::net_policy::url_host_port(url);
    let trimmed_host = host.trim_matches(['[', ']']);
    if is_ambiguous_ip_host(&host)
        || trimmed_host
            .parse::<IpAddr>()
            .is_ok_and(is_always_forbidden_ip)
    {
        if public_entry(&job.url) {
            return Err(EngineError::Failed(
                "public URL cannot target a private network".into(),
            ));
        }
        return Err(EngineError::Failed("下载地址属于链路本地或受限网段".into()));
    }
    Ok(())
}

#[cfg(test)]
pub(super) static TEST_DNS_OVERRIDES: std::sync::OnceLock<Mutex<HashMap<String, Vec<IpAddr>>>> =
    std::sync::OnceLock::new();

#[cfg(test)]
pub(super) type SystemProxyOverrideList = Vec<(String, Result<Option<String>, String>)>;

#[cfg(test)]
pub(super) static TEST_SYSTEM_PROXY_OVERRIDES: std::sync::OnceLock<Mutex<SystemProxyOverrideList>> =
    std::sync::OnceLock::new();

pub(super) fn resolve_socket_addrs(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    #[cfg(test)]
    if let Some(store) = TEST_DNS_OVERRIDES.get() {
        let key = host.trim_end_matches('.').to_ascii_lowercase();
        if let Some(ips) = store
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .cloned()
        {
            return Ok(ips
                .into_iter()
                .map(|ip| SocketAddr::new(ip, port))
                .collect());
        }
    }
    (host, port).to_socket_addrs().map(Iterator::collect)
}

#[cfg_attr(not(windows), allow(unused_variables))]
pub(super) fn lookup_http_system_proxy(
    url: &str,
    check: impl Fn() -> Result<(), String>,
) -> Result<Option<String>, String> {
    check()?;
    #[cfg(test)]
    if let Some(store) = TEST_SYSTEM_PROXY_OVERRIDES.get() {
        if let Some((_, result)) = store
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .find(|(prefix, _)| url.starts_with(prefix))
            .cloned()
        {
            return result;
        }
    }
    #[cfg(windows)]
    {
        crate::proxy_tunnel::resolve_system_proxy(url, check)
    }
    #[cfg(not(windows))]
    {
        Ok(None)
    }
}

pub(super) fn system_route_is_direct(
    url: &str,
    check: impl Fn() -> Result<(), EngineError>,
) -> Result<bool, EngineError> {
    check()?;
    let lookup = lookup_http_system_proxy(url, || check().map_err(|error| error.to_string()));
    check()?;
    match lookup {
        // Explicit upstream proxy selected by Windows/PAC.
        Ok(Some(_)) => Ok(false),
        // Explicit DIRECT (no system proxy / bypassed): enforce NetworkScope DNS + pinning.
        Ok(None) => Ok(true),
        // Fail closed when system proxy or PAC resolution fails or encounters an
        // unsupported proxy scheme so WinHTTP/curl never leaks DNS or downgrades to direct.
        Err(error) => Err(EngineError::Failed(error)),
    }
}

#[derive(Clone)]
pub(crate) enum NetworkScope {
    Public,
    Local,
    // A user-selected DNS name with only private answers. Its own connections
    // must stay private even if DNS changes after classification.
    LocalDns(String),
}

thread_local! {
    static NETWORK_SCOPE: std::cell::RefCell<Option<NetworkScope>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn media_network_scope() -> Option<NetworkScope> {
    NETWORK_SCOPE.with_borrow(Clone::clone)
}

pub(crate) fn set_media_network_scope(scope: Option<NetworkScope>) -> impl Drop {
    struct Restore(
        Option<NetworkScope>,
        std::marker::PhantomData<std::rc::Rc<()>>,
    );
    impl Drop for Restore {
        fn drop(&mut self) {
            NETWORK_SCOPE.set(self.0.take());
        }
    }
    Restore(NETWORK_SCOPE.replace(scope), std::marker::PhantomData)
}

fn is_reserved_v4(v4: std::net::Ipv4Addr) -> bool {
    v4.octets()[0] >= 240
}

// Deliberately keep RFC 2544 (`198.18.0.0/15`) and CGNAT (`100.64.0.0/10`) out of
// `private_address`: Windows TUN proxies (Clash / Mihomo / sing-box) resolve public
// hostnames to Fake-IPs in `198.18.0.0/15` (and some TUN setups use `100.64.0.0/10`).
// Treating them as private would misclassify public domains as `LocalDns` and break
// downloads or disable public-entry SSRF checks under Fake-IP TUN mode.
pub(super) fn private_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.octets()[0] == 0
                || is_reserved_v4(v4)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return private_address(IpAddr::V4(v4));
            }
            let segments = v6.segments();
            // RFC 6052 well-known NAT64 (64:ff9b::/96) and RFC 8215 local-use NAT64 (64:ff9b:1::/48).
            if segments[0] == 0x0064 && segments[1] == 0xff9b {
                if segments[2] == 0x0001 {
                    return true;
                }
                if segments[2..6] == [0, 0, 0, 0] {
                    let embedded = std::net::Ipv4Addr::new(
                        (segments[6] >> 8) as u8,
                        segments[6] as u8,
                        (segments[7] >> 8) as u8,
                        segments[7] as u8,
                    );
                    return private_address(IpAddr::V4(embedded));
                }
            }
            // Deprecated IPv4-compatible IPv6 addresses (::a.b.c.d).
            if segments[0..6] == [0, 0, 0, 0, 0, 0]
                && segments[6..8] != [0, 0]
                && segments[6..8] != [0, 1]
            {
                let embedded = std::net::Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    segments[6] as u8,
                    (segments[7] >> 8) as u8,
                    segments[7] as u8,
                );
                return private_address(IpAddr::V4(embedded));
            }
            let is_site_local = (segments[0] & 0xffc0) == 0xfec0;
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || is_site_local
        }
    }
}

pub(super) fn local_host(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return private_address(ip);
    }
    let host = host.to_ascii_lowercase();
    host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local")
}

pub(crate) fn public_entry(url: &str) -> bool {
    media_network_scope().map_or_else(
        || !parse_http_url(url).is_ok_and(|u| local_host(&u.host)),
        |scope| matches!(scope, NetworkScope::Public),
    )
}

pub(crate) fn entry_network_scope(url: &str, proxy: &str) -> NetworkScope {
    if let Some(scope) = media_network_scope() {
        return scope;
    }
    let effective_proxy = crate::net_policy::resolve_context_proxy(url, proxy);
    let Ok(parsed) = parse_http_url(url) else {
        return NetworkScope::Public;
    };
    if local_host(&parsed.host) {
        return NetworkScope::Local;
    }
    let resolves_direct = match proxy_route(&effective_proxy) {
        Ok(ProxyRoute::Direct) => true,
        Ok(ProxyRoute::System) => system_route_is_direct(url, || Ok(())).unwrap_or(false),
        Ok(ProxyRoute::Manual(_)) | Err(_) => false,
    };
    if resolves_direct
        && parsed
            .host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_err()
        && !is_ambiguous_ip_host(&parsed.host)
    {
        if let Ok(addresses) = resolve_socket_addrs(&parsed.host, parsed.port) {
            if !addresses.is_empty()
                && addresses
                    .iter()
                    .all(|addr| private_address(addr.ip()) && !is_always_forbidden_ip(addr.ip()))
            {
                return NetworkScope::LocalDns(parsed.host);
            }
        }
    }
    NetworkScope::Public
}

impl NetworkScope {
    #[cfg(test)]
    pub(super) fn destination(
        &self,
        parsed: &ParsedUrl,
        proxy: &str,
    ) -> Result<Vec<SocketAddr>, EngineError> {
        let scheme = if parsed.https { "https" } else { "http" };
        let url = format!("{scheme}://{}{}", host_header(parsed), parsed.path);
        self.destination_for_url(&url, parsed, proxy, || Ok(()))
    }

    pub(super) fn destination_for_url(
        &self,
        url: &str,
        parsed: &ParsedUrl,
        proxy: &str,
        check: impl Fn() -> Result<(), EngineError>,
    ) -> Result<Vec<SocketAddr>, EngineError> {
        let route = proxy_route(proxy)?;
        let is_direct = match route {
            ProxyRoute::Direct => true,
            ProxyRoute::Manual(_) => false,
            ProxyRoute::System => system_route_is_direct(url, check)?,
        };
        let trimmed_host = parsed.host.trim_matches(['[', ']']);
        let public = match self {
            Self::Public => {
                validate_public_host(&parsed.host)?;
                if !is_direct && !parsed.host.is_ascii() {
                    return Err(EngineError::Failed(
                        "proxied international host must use Punycode".into(),
                    ));
                }
                Some(true)
            }
            Self::LocalDns(host) if parsed.host.eq_ignore_ascii_case(host) => Some(false),
            Self::LocalDns(_) => {
                validate_public_host(&parsed.host)?;
                if !is_direct && !parsed.host.is_ascii() {
                    return Err(EngineError::Failed(
                        "proxied international host must use Punycode".into(),
                    ));
                }
                Some(true)
            }
            Self::Local => None,
        };
        if is_ambiguous_ip_host(&parsed.host)
            || trimmed_host
                .parse::<IpAddr>()
                .is_ok_and(is_always_forbidden_ip)
        {
            return Err(EngineError::Failed("下载地址属于链路本地或受限网段".into()));
        }
        if !is_direct || trimmed_host.parse::<IpAddr>().is_ok() {
            return Ok(Vec::new());
        }
        let resolved = resolve_socket_addrs(&parsed.host, parsed.port)
            .map_err(|e| EngineError::Failed(e.to_string()))?;
        let addresses: Vec<_> = match public {
            Some(public) => resolved
                .into_iter()
                .filter(|addr| {
                    !is_always_forbidden_ip(addr.ip()) && private_address(addr.ip()) != public
                })
                .collect(),
            None => resolved
                .into_iter()
                .filter(|addr| !is_always_forbidden_ip(addr.ip()))
                .collect(),
        };
        if addresses.is_empty() {
            return Err(EngineError::Failed(
                "DNS returned no address in the permitted network".into(),
            ));
        }
        Ok(addresses)
    }
}

pub(super) fn validate_public_host(host: &str) -> Result<(), EngineError> {
    if local_host(host) || is_ambiguous_ip_host(host) {
        return Err(EngineError::Failed(
            "public URL cannot target a private network".into(),
        ));
    }
    Ok(())
}

pub(crate) fn validate_media_target(public_only: bool, url: &str) -> Result<(), String> {
    if public_only && !url.is_empty() {
        let target = parse_http_url(url).map_err(|e| e.to_string())?;
        validate_public_host(&target.host).map_err(|e| e.to_string())?;
    }
    Ok(())
}
