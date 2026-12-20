fn valid_url_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUrlAuthority<'a> {
    pub scheme: String,
    pub userinfo: Option<&'a str>,
    pub raw_hostport: &'a str,
    pub host: String,
    pub ipv6: bool,
    pub port: Option<u16>,
}

impl ParsedUrlAuthority<'_> {
    pub fn bracketed_host(&self) -> String {
        if self.ipv6 {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    pub fn hostport(&self) -> String {
        match (self.ipv6, self.port) {
            (true, Some(port)) => format!("[{}]:{port}", self.host),
            (true, None) => format!("[{}]", self.host),
            (false, Some(port)) => format!("{}:{port}", self.host),
            (false, None) => self.host.clone(),
        }
    }
}

pub fn parse_nonzero_port(raw: &str) -> Option<u16> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u16>().ok().filter(|&port| port != 0)
}

pub fn trim_url_outer(url: &str) -> &str {
    url.trim().trim_start_matches('\u{feff}').trim()
}

pub fn parse_url_authority(url: &str) -> Option<ParsedUrlAuthority<'_>> {
    let trimmed = trim_url_outer(url);
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let (raw_scheme, rest) = trimmed.split_once("://")?;
    if !valid_url_scheme(raw_scheme) {
        return None;
    }
    let scheme = raw_scheme.to_ascii_lowercase();
    let (userinfo, raw_hostport, hostport) = if matches!(scheme.as_str(), "ftp" | "ftps" | "sftp") {
        let authority = rest.split('/').next().unwrap_or("");
        let (userinfo, raw_hostport) = match authority.rfind('@') {
            Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
            None => (None, authority),
        };
        let stripped = raw_hostport.split(['?', '#']).next().unwrap_or("");
        (userinfo, raw_hostport, stripped)
    } else {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let (userinfo, raw_hostport) = match authority.rfind('@') {
            Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
            None => (None, authority),
        };
        (userinfo, raw_hostport, raw_hostport)
    };
    if hostport.is_empty() || hostport.chars().any(char::is_whitespace) {
        return None;
    }
    if let Some(after_bracket) = hostport.strip_prefix('[') {
        let (ipv6_str, tail) = after_bracket.split_once(']')?;
        let ip = ipv6_str.parse::<std::net::Ipv6Addr>().ok()?;
        let port = if tail.is_empty() {
            None
        } else {
            Some(parse_nonzero_port(tail.strip_prefix(':')?)?)
        };
        return Some(ParsedUrlAuthority {
            scheme,
            userinfo,
            raw_hostport,
            host: ip.to_string(),
            ipv6: true,
            port,
        });
    }
    let (raw_host, port) = if let Some((h, p)) = hostport.rsplit_once(':') {
        if h.contains(':') {
            return None;
        }
        (h, Some(parse_nonzero_port(p)?))
    } else {
        (hostport, None)
    };
    let host = raw_host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host
            .chars()
            .any(|ch| matches!(ch, '@' | '?' | '#' | '/' | '\\' | '[' | ']' | ':'))
    {
        return None;
    }
    Some(ParsedUrlAuthority {
        scheme,
        userinfo,
        raw_hostport,
        host,
        ipv6: false,
        port,
    })
}
