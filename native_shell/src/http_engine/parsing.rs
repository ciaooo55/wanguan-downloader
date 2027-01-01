//! Parsing.

use super::*;

pub(super) struct ParsedUrl {
    pub(super) https: bool,
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) path: String,
}

pub(super) fn is_wire_header_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

pub(super) fn header_is_wire_safe(key: &str, value: &str) -> bool {
    !key.is_empty()
        && key.bytes().all(is_wire_header_tchar)
        && !value.chars().any(|ch| ch.is_control() && ch != '\t')
}

pub(super) fn header_forbidden_on_wire(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "host"
            | "content-length"
            | "connection"
            | "range"
            | "if-range"
            | "accept-encoding"
            | "transfer-encoding"
            | "te"
            | "upgrade"
            | "trailer"
            | "keep-alive"
            | "proxy-connection"
            | "proxy-authorization"
    )
}

pub(super) fn header_allowed_on_request(key: &str, value: &str, method: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    if !method.eq_ignore_ascii_case("POST")
        && matches!(lower.as_str(), "if-none-match" | "if-modified-since")
    {
        return false;
    }
    if MEDIA_CANCELED.with(|slot| slot.borrow().is_some())
        && matches!(
            lower.as_str(),
            "if-none-match" | "if-modified-since" | "if-match" | "if-unmodified-since"
        )
    {
        return false;
    }
    header_is_wire_safe(key, value) && !header_forbidden_on_wire(key)
}

pub(super) fn header_token_ok(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_control)
}

pub use wanguan_client::request_validation::{
    http_fetch_url_allowed, remote_resource_url_allowed, sanitize_http_method,
};

pub(super) fn parse_http_url(raw: &str) -> Result<ParsedUrl, EngineError> {
    let raw = raw.trim();
    if !http_fetch_url_allowed(raw) {
        return Err(EngineError::Failed("url must be http(s)".into()));
    }
    let lower = raw.to_ascii_lowercase();
    let (https, prefix_len) = if lower.starts_with("https://") {
        (true, "https://".len())
    } else if lower.starts_with("http://") {
        (false, "http://".len())
    } else {
        return Err(EngineError::Failed("invalid URL scheme".into()));
    };
    let rest = raw[prefix_len..]
        .split_once('#')
        .map(|(head, _)| head)
        .unwrap_or(&raw[prefix_len..]);
    let authority_end = [rest.find('/'), rest.find('?')]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(rest.len());
    let (hostport, request_target) = rest.split_at(authority_end);
    // Socket hostnames are bare; HTTP authorities/WinHTTP retain brackets.
    // Canonicalize literals so equivalent IPv6 spellings share an origin.
    let (host, port) = if let Some(literal) = hostport.strip_prefix('[') {
        let (address, suffix) = literal
            .split_once(']')
            .ok_or_else(|| EngineError::Failed("invalid IPv6 host".into()))?;
        let host = ipv6_host(
            address
                .parse::<Ipv6Addr>()
                .map_err(|_| EngineError::Failed("invalid IPv6 host".into()))?,
        );
        let port = if suffix.is_empty() {
            None
        } else {
            Some(
                suffix
                    .strip_prefix(':')
                    .ok_or_else(|| EngineError::Failed("invalid IPv6 authority".into()))?,
            )
        };
        (host, port)
    } else if let Some((host, port)) = hostport.rsplit_once(':') {
        if host.contains([':', '[', ']']) {
            return Err(EngineError::Failed("invalid url host".into()));
        }
        (host.to_string(), Some(port))
    } else {
        if hostport.contains(['[', ']']) {
            return Err(EngineError::Failed("invalid url host".into()));
        }
        (hostport.to_string(), None)
    };
    let port = match port {
        Some(port) if !port.is_empty() && port.bytes().all(|ch| ch.is_ascii_digit()) => port
            .parse::<u16>()
            .map_err(|_| EngineError::Failed("invalid port".into()))?,
        Some(_) => return Err(EngineError::Failed("invalid port".into())),
        None => {
            if https {
                443
            } else {
                80
            }
        }
    };
    if host.is_empty()
        || host
            .chars()
            .any(|ch| ch.is_ascii_whitespace() || matches!(ch, '/' | '\\' | '\0' | '#' | '?' | '@'))
    {
        return Err(EngineError::Failed("url host missing".into()));
    }
    if request_target
        .chars()
        .any(|ch| ch.is_ascii_control() || ch == ' ')
    {
        return Err(EngineError::Failed("url path invalid".into()));
    }
    Ok(ParsedUrl {
        https,
        host,
        port,
        path: if request_target.starts_with('?') {
            format!("/{request_target}")
        } else if request_target.is_empty() {
            "/".into()
        } else {
            request_target.into()
        },
    })
}

pub(super) fn host_header(parsed: &ParsedUrl) -> String {
    let default_port = if parsed.https { 443 } else { 80 };
    if parsed.port == default_port {
        uri_host(&parsed.host)
    } else {
        format!("{}:{}", uri_host(&parsed.host), parsed.port)
    }
}

pub(super) fn uri_host(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

pub(crate) fn ipv6_host(address: Ipv6Addr) -> String {
    // Browser URL origins serialize mapped addresses as hexadecimal pieces.
    if address.to_ipv4_mapped().is_some() {
        let segments = address.segments();
        format!("::ffff:{:x}:{:x}", segments[6], segments[7])
    } else {
        address.to_string()
    }
}

pub(super) fn header_value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (key, value) = line.split_once(':')?;
    if key.trim().eq_ignore_ascii_case(name) {
        Some(value.trim())
    } else {
        None
    }
}

pub(super) fn record_download_type(job: &Job, status: u16, headers: &str) {
    static RESPONSE_META_LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    if !matches!(status, 200 | 206) || job.output.as_os_str().is_empty() {
        return;
    }
    let value = |name| {
        headers
            .lines()
            .filter_map(|line| header_value(line, name))
            .next_back()
            .unwrap_or("")
            .trim()
    };
    let incoming_type = value("Content-Type");
    let incoming_disposition = value("Content-Disposition");
    let current_key = checkpoint_key(job);
    let target = job.progress.with_extension("response.json");
    let _guard = RESPONSE_META_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|err| err.into_inner());
    let existing: Option<serde_json::Value> = fs::read(&target)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let existing_type = existing
        .as_ref()
        .and_then(|value| value.get("content_type"))
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let existing_disposition = existing
        .as_ref()
        .and_then(|value| value.get("content_disposition"))
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let existing_key = existing
        .as_ref()
        .and_then(|value| value.get("resource_key"))
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let is_generic_type = |value: &str| {
        let base = value.split(';').next().unwrap_or("").trim();
        base.is_empty() || base.eq_ignore_ascii_case("application/octet-stream")
    };
    let is_error_page_type = |value: &str| {
        let base = value.split(';').next().unwrap_or("").trim();
        base.eq_ignore_ascii_case("text/html") || base.eq_ignore_ascii_case("application/xhtml+xml")
    };
    // Only merge with prior metadata on 206 partial-range responses for the exact same
    // resource_key, and never preserve a stale HTML login/error page type over a range transfer.
    let can_merge =
        status == 206 && !existing_key.is_empty() && existing_key == current_key.as_ref();
    let final_type = if can_merge
        && (incoming_type.is_empty()
            || (!is_generic_type(existing_type)
                && !is_error_page_type(existing_type)
                && is_generic_type(incoming_type)))
    {
        existing_type
    } else {
        incoming_type
    };
    let final_disposition = if can_merge && incoming_disposition.is_empty() {
        existing_disposition
    } else {
        incoming_disposition
    };
    if existing.is_some()
        && existing_key == current_key.as_ref()
        && final_type == existing_type
        && final_disposition == existing_disposition
    {
        return;
    }
    let metadata = serde_json::json!({
        "resource_key": current_key.as_ref(),
        "content_type": final_type,
        "content_disposition": final_disposition,
    });
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = job
        .progress
        .with_extension(format!("response.json.{}.{seq}.tmp", std::process::id()));
    if fs::write(&temp, metadata.to_string()).is_ok() {
        if crate::atomic_replace::replace_file(&temp, &target).is_err() {
            let _ = fs::remove_file(&temp);
        }
    } else {
        let _ = fs::remove_file(&temp);
    }
}

#[derive(Default)]
pub(super) struct HeaderMeta {
    pub(super) location: Option<String>,
    pub(super) content_length: Option<u64>,
    pub(super) content_type: String,
    pub(super) content_range: Option<String>,
    pub(super) retry_after: Option<Duration>,
    pub(super) etag: String,
    pub(super) last_modified: String,
    pub(super) accept_ranges: bool,
    pub(super) chunked: bool,
    pub(super) content_encoding: bool,
}

pub(super) fn parse_header_meta(head: &str) -> Result<HeaderMeta, EngineError> {
    let mut meta = HeaderMeta::default();
    for line in head.lines() {
        if let Some(value) = header_value(line, "Location") {
            meta.location = Some(value.to_string());
        }
        if let Some(value) = header_value(line, "Content-Length") {
            for field in value.split(',') {
                let length = http_decimal(field.trim())
                    .ok_or_else(|| EngineError::Failed("invalid Content-Length".into()))?;
                if meta
                    .content_length
                    .is_some_and(|previous| previous != length)
                {
                    return Err(EngineError::Failed("conflicting Content-Length".into()));
                }
                meta.content_length = Some(length);
            }
        }
        if let Some(value) = header_value(line, "Content-Type") {
            meta.content_type = value.to_string();
        }
        if let Some(value) = header_value(line, "Content-Range") {
            if meta.content_range.replace(value.to_string()).is_some() {
                return Err(EngineError::Failed("multiple Content-Range fields".into()));
            }
        }
        if let Some(value) = header_value(line, "ETag") {
            if !meta.etag.is_empty() && value != meta.etag {
                return Err(EngineError::Failed("conflicting ETag".into()));
            }
            meta.etag = value.to_string();
        }
        if let Some(value) = header_value(line, "Last-Modified") {
            if !meta.last_modified.is_empty() && value != meta.last_modified {
                return Err(EngineError::Failed("conflicting Last-Modified".into()));
            }
            meta.last_modified = value.to_string();
        }
        if let Some(value) = header_value(line, "Retry-After") {
            // 支持 delta-seconds；无效值保留现有本地退避，不猜测日期格式。
            meta.retry_after = value.parse::<u64>().ok().map(Duration::from_secs);
        }
        if let Some(value) = header_value(line, "Accept-Ranges") {
            meta.accept_ranges = value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("bytes"));
        }
        if let Some(value) = header_value(line, "Transfer-Encoding") {
            if meta.chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(EngineError::Failed("unsupported Transfer-Encoding".into()));
            }
            meta.chunked = true;
        }
        if let Some(value) = header_value(line, "Content-Encoding") {
            // `identity` and an empty value describe the unchanged entity.
            meta.content_encoding |=
                !value.trim().is_empty() && !value.trim().eq_ignore_ascii_case("identity");
        }
    }
    if meta.chunked && meta.content_length.is_some() {
        return Err(EngineError::Failed(
            "conflicting HTTP response framing".into(),
        ));
    }
    Ok(meta)
}

pub(super) fn http_decimal(value: &str) -> Option<u64> {
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub(super) fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let mut text = value.trim();
    if text
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bytes"))
    {
        text = text[5..].strip_prefix(' ')?.trim_start();
    }
    let (range, total_text) = text.split_once('/')?;
    let (start_text, end_text) = range.split_once('-')?;
    let start = http_decimal(start_text.trim())?;
    let end = http_decimal(end_text.trim())?;
    let total_text = total_text.trim();
    let total = if total_text == "*" {
        None
    } else {
        Some(http_decimal(total_text)?)
    };
    if end < start {
        return None;
    }
    if let Some(total) = total {
        if total == 0 || end >= total {
            return None;
        }
    }
    Some((start, end, total))
}

pub(super) fn require_content_range_start(
    header: Option<&str>,
    expected_start: u64,
) -> Result<(), EngineError> {
    match parse_content_range(header.unwrap_or("")) {
        Some((start, _, _)) if start == expected_start => Ok(()),
        Some((start, _, _)) => Err(EngineError::RangeUnsupported(format!(
            "Content-Range start {start} != {expected_start}"
        ))),
        None => Err(EngineError::RangeUnsupported(
            "Range response missing valid Content-Range".into(),
        )),
    }
}

pub(super) fn require_content_range_total(
    header: Option<&str>,
    expected_total: u64,
) -> Result<(), EngineError> {
    if expected_total == 0 {
        return Ok(());
    }
    match parse_content_range(header.unwrap_or("")) {
        Some((_, _, Some(total))) if total == expected_total => Ok(()),
        Some((_, _, Some(total))) => Err(EngineError::RangeUnsupported(format!(
            "Content-Range total {total} != {expected_total}"
        ))),
        Some((_, _, None)) => Err(EngineError::RangeUnsupported(
            "Content-Range total missing".into(),
        )),
        None => Err(EngineError::RangeUnsupported(
            "Range response missing valid Content-Range".into(),
        )),
    }
}

pub(super) fn require_response_identity(
    job: &Job,
    response: &FetchResult,
) -> Result<(), EngineError> {
    let etag = strong_etag(&job.etag);
    let received_etag = response.etag.trim();
    // If-Range 响应可省略表示元数据，但不能用明确冲突的 ETag 或 Last-Modified 拼接已保存的字节。
    // 当强 ETag 存在且响应返回了匹配的强 ETag 时（RFC 9110 §8.8.3.2），以强 ETag 为准，
    // 不因多源 CDN 节点间 Last-Modified 轻微偏差误断续传。
    if header_token_ok(&etag) && !received_etag.is_empty() {
        if received_etag != etag {
            return Err(EngineError::RangeUnsupported(
                "resource identity changed: ETag differs from the saved download".into(),
            ));
        }
        return Ok(());
    }
    let expected_lm = job.last_modified.trim();
    let received_lm = response.last_modified.trim();
    if header_token_ok(expected_lm) && !received_lm.is_empty() && received_lm != expected_lm {
        return Err(EngineError::RangeUnsupported(
            "resource identity changed: Last-Modified differs from the saved download".into(),
        ));
    }
    Ok(())
}

pub(super) fn full_entity_length(response: &FetchResult) -> Result<Option<u64>, EngineError> {
    if response.content_encoding {
        return Err(EngineError::Failed("unexpected Content-Encoding".into()));
    }
    if response.status == 206 {
        let range = response
            .content_range
            .as_deref()
            .and_then(parse_content_range);
        if let Some((0, end, Some(total))) = range {
            if end + 1 == total && response.content_length.is_none_or(|len| len == total) {
                return Ok(Some(total));
            }
        }
        return Err(EngineError::RangeUnsupported(
            "incomplete full entity Content-Range".into(),
        ));
    }
    Ok(response.content_length)
}

pub(super) fn request_method(job: &Job) -> &'static str {
    let method = job.method.trim();
    if method.eq_ignore_ascii_case("POST") {
        "POST"
    } else if method.eq_ignore_ascii_case("HEAD") {
        "HEAD"
    } else {
        "GET"
    }
}

pub(crate) const MAX_POST_BODY_BYTES: u64 = 64 * 1024 * 1024;

pub(super) fn validate_post_body_path(job: &Job) -> Result<(), EngineError> {
    if !request_method(job).eq_ignore_ascii_case("POST") || job.body_path.as_os_str().is_empty() {
        return Ok(());
    }
    if job.body_path.as_os_str() == "-" {
        return Err(EngineError::Failed(
            "HTTP request body path must be a regular file".into(),
        ));
    }
    let meta =
        fs::symlink_metadata(&job.body_path).map_err(|err| EngineError::Failed(err.to_string()))?;
    if !meta.is_file() {
        return Err(EngineError::Failed(
            "HTTP request body path must be a regular file".into(),
        ));
    }
    if meta.len() > MAX_POST_BODY_BYTES {
        return Err(EngineError::Failed(
            "HTTP request body exceeds size limit".into(),
        ));
    }
    Ok(())
}

pub(super) fn post_body(job: &Job) -> Result<Vec<u8>, EngineError> {
    if !request_method(job).eq_ignore_ascii_case("POST") || job.body_path.as_os_str().is_empty() {
        return Ok(Vec::new());
    }
    validate_post_body_path(job)?;
    let file =
        fs::File::open(&job.body_path).map_err(|err| EngineError::Failed(err.to_string()))?;
    let mut body = Vec::new();
    file.take(MAX_POST_BODY_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|err| EngineError::Failed(err.to_string()))?;
    if body.len() as u64 > MAX_POST_BODY_BYTES {
        return Err(EngineError::Failed(
            "HTTP request body exceeds size limit".into(),
        ));
    }
    Ok(body)
}

pub(super) fn curl_request_args(job: &Job, headers: &HashMap<String, String>) -> Vec<OsString> {
    let mut args = Vec::new();
    match request_method(job) {
        "POST" => {
            args.push(OsString::from("--request"));
            args.push(OsString::from("POST"));
            args.push(OsString::from("--data-binary"));
            if job.body_path.as_os_str().is_empty() {
                args.push(OsString::new());
            } else {
                let mut body = OsString::from("@");
                body.push(&job.body_path);
                args.push(body);
            }
            // --data-binary otherwise invents application/x-www-form-urlencoded.
            // Preserve native/raw semantics when the caller did not set a type.
            if !headers
                .keys()
                .any(|key| key.eq_ignore_ascii_case("content-type"))
            {
                args.push(OsString::from("-H"));
                args.push(OsString::from("Content-Type:"));
            }
        }
        "HEAD" => {
            // `-X HEAD` does not give curl HEAD response semantics; --head does.
            args.push(OsString::from("--head"));
        }
        _ => {}
    }
    args
}

pub(super) fn range_validator(job: &Job) -> String {
    let etag = strong_etag(&job.etag);
    if header_token_ok(&etag) {
        return etag;
    }
    let modified = job.last_modified.trim().to_string();
    if header_token_ok(&modified) {
        modified
    } else {
        String::new()
    }
}

pub(super) fn resolve_location(current: &ParsedUrl, location: &str) -> String {
    let location = location.trim();
    if location.is_empty()
        || location.contains('\r')
        || location.contains('\n')
        || location.contains('\0')
    {
        return String::new();
    }
    let scheme = if current.https { "https" } else { "http" };
    let lower = location.to_ascii_lowercase();
    if current.https && lower.starts_with("http://") {
        return String::new();
    }
    let target = if lower.starts_with("http://") || lower.starts_with("https://") {
        location.to_string()
    } else if has_absolute_scheme(location) {
        return String::new();
    } else if let Some(rest) = location.strip_prefix("//") {
        format!("{scheme}://{rest}")
    } else {
        let origin = format!("{scheme}://{}", host_header(current));
        let base_path = current.path.split('?').next().unwrap_or("/");
        if location.starts_with('/') {
            format!("{origin}{location}")
        } else if location.starts_with('?') {
            format!("{origin}{base_path}{location}")
        } else if location.starts_with('#') {
            format!("{origin}{}{location}", current.path)
        } else {
            let dir = base_path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
            format!("{origin}{dir}/{location}")
        }
    };
    // RFC 3986: only the path participates in dot-segment removal. Preserve
    // authority, query bytes and percent escapes for signed request identities.
    let Some(scheme_sep) = target.find("://") else {
        return String::new();
    };
    let authority_start = scheme_sep + 3;
    let path_start = target[authority_start..]
        .find(['/', '?', '#'])
        .map(|index| authority_start + index)
        .unwrap_or(target.len());
    let path_end = target[path_start..]
        .find(['?', '#'])
        .map(|index| path_start + index)
        .unwrap_or(target.len());
    format!(
        "{}{}{}",
        &target[..path_start],
        crate::harvest::normalize_url_path(&target[path_start..path_end]),
        &target[path_end..]
    )
}

pub(crate) fn has_absolute_scheme(reference: &str) -> bool {
    let bytes = reference.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphabetic) {
        return false;
    }
    let mut index = 1;
    while index < bytes.len()
        && (bytes[index].is_ascii_alphanumeric() || matches!(bytes[index], b'+' | b'.' | b'-'))
    {
        index += 1;
    }
    bytes.get(index) == Some(&b':')
}
