//! Import a desktop download from a copied cURL command.

use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct CurlDownload {
    pub url: String,
    pub method: String,
    pub body: String,
    pub referer: String,
    pub origin: String,
    pub cookie: String,
    pub user_agent: String,
    pub headers: BTreeMap<String, String>,
}

pub fn parse_curl_command(command: &str) -> Result<Option<CurlDownload>, String> {
    let args = tokenize(command)?;
    if args.first().is_none_or(|first| {
        !first.eq_ignore_ascii_case("curl") && !first.eq_ignore_ascii_case("curl.exe")
    }) {
        return Ok(None);
    }
    let mut url = String::new();
    let mut method = "GET".to_string();
    let mut body = String::new();
    let mut headers = BTreeMap::new();
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        let (option_owned, inline_value): (String, Option<String>) = if arg.starts_with("--") {
            if let Some((name, value)) = arg.split_once('=') {
                (name.to_string(), Some(value.to_string()))
            } else {
                (arg.clone(), None)
            }
        } else if arg.len() > 2 && arg.starts_with('-') {
            // Scan bundled short flags (e.g. `-sx http://...`, `-sF ...`, `-sm 30`) so
            // leading boolean flags like `-s`/`-L`/`-k` cannot mask rejected or value options.
            let mut matched = None;
            for (offset, ch) in arg[1..].char_indices() {
                if matches!(
                    ch,
                    'X' | 'H'
                        | 'A'
                        | 'e'
                        | 'b'
                        | 'u'
                        | 'd'
                        | 'o'
                        | 'x'
                        | 'U'
                        | 'F'
                        | 'T'
                        | 'K'
                        | 'E'
                        | 'm'
                        | 'r'
                        | 'w'
                        | 'D'
                        | 'c'
                        | 'Y'
                        | 'y'
                ) {
                    let rest = &arg[1 + offset + ch.len_utf8()..];
                    matched = Some((
                        format!("-{ch}"),
                        (!rest.is_empty()).then(|| rest.to_string()),
                    ));
                    break;
                }
            }
            matched.unwrap_or_else(|| (arg.clone(), None))
        } else {
            (arg.clone(), None)
        };
        let option = option_owned.as_str();
        let is_rejected_routing = matches!(
            option,
            "-x" | "--proxy"
                | "--socks4"
                | "--socks4a"
                | "--socks5"
                | "--socks5-hostname"
                | "--preproxy"
                | "--noproxy"
                | "-U"
                | "--proxy-user"
                | "--resolve"
                | "--connect-to"
                | "--doh-url"
                | "--interface"
        );
        let is_rejected_payload_or_config = matches!(
            option,
            "--data-urlencode"
                | "--json"
                | "-F"
                | "--form"
                | "--form-string"
                | "-T"
                | "--upload-file"
                | "-K"
                | "--config"
                | "-E"
                | "--cert"
                | "--key"
        );
        let is_benign_value_flag = matches!(
            option,
            "-o" | "--output"
                | "-m"
                | "--max-time"
                | "--connect-timeout"
                | "--max-redirs"
                | "--retry"
                | "--retry-delay"
                | "--retry-max-time"
                | "--limit-rate"
                | "--speed-limit"
                | "--speed-time"
                | "-Y"
                | "-y"
                | "-r"
                | "--range"
                | "-w"
                | "--write-out"
                | "-D"
                | "--dump-header"
                | "-c"
                | "--cookie-jar"
        );
        if option == "--url"
            || option == "-X"
            || option == "--request"
            || option == "-H"
            || option == "--header"
            || option == "-A"
            || option == "--user-agent"
            || option == "-e"
            || option == "--referer"
            || option == "-b"
            || option == "--cookie"
            || option == "-u"
            || option == "--user"
            || option == "-d"
            || option == "--data"
            || option == "--data-ascii"
            || option == "--data-raw"
            || option == "--data-binary"
            || is_rejected_routing
            || is_rejected_payload_or_config
            || is_benign_value_flag
        {
            if is_rejected_routing {
                return Err(format!(
                    "暂不支持导入 cURL 代理/路由选项 {option}；拒绝静默改变请求路由"
                ));
            }
            if is_rejected_payload_or_config {
                return Err(format!(
                    "暂不支持导入 cURL 选项 {option}；拒绝静默改变请求体或证书配置"
                ));
            }
            let value = if let Some(value) = inline_value {
                index += 1;
                value
            } else {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| format!("{option} 缺少参数"))?
                    .clone();
                index += 2;
                value
            };
            match option {
                "--url" => url = value,
                "-X" | "--request" => method = value.to_ascii_uppercase(),
                "-H" | "--header" => {
                    if let Some((name, header)) = value.split_once(':') {
                        headers.insert(name.trim().to_ascii_lowercase(), header.trim().to_string());
                    }
                }
                "-A" | "--user-agent" => {
                    headers.insert("user-agent".into(), value);
                }
                "-e" | "--referer" => {
                    headers.insert("referer".into(), value);
                }
                "-b" | "--cookie" => {
                    if !value.contains('=') {
                        return Err(
                            "cURL -b/--cookie 文件导入暂不支持；请使用内联 name=value Cookie"
                                .into(),
                        );
                    }
                    headers.insert("cookie".into(), value);
                }
                "-u" | "--user" => {
                    if !value.contains(':') {
                        return Err(
                            "cURL -u/--user 必须包含 user:password；导入器无法交互询问密码".into(),
                        );
                    }
                    headers.insert("authorization".into(), basic_auth(&value));
                }
                "-d" | "--data" | "--data-ascii" | "--data-raw" | "--data-binary" => {
                    if option != "--data-raw" && value.starts_with('@') {
                        return Err("不能导入引用本机文件的 cURL 请求体".into());
                    }
                    if !body.is_empty() {
                        body.push('&');
                    }
                    body.push_str(&value);
                    if method == "GET" {
                        method = "POST".into();
                    }
                }
                _ => {}
            }
            continue;
        }
        if arg.starts_with('-') {
            index += 1;
            continue;
        }
        if url.is_empty() {
            url = arg.clone();
        }
        index += 1;
    }
    if !crate::http_engine::http_fetch_url_allowed(&url) {
        return Err("cURL 命令中没有有效的 HTTP(S) 地址".into());
    }
    if body.chars().any(|ch| ch.is_control()) {
        return Err("cURL 请求体不能包含控制字符".into());
    }
    headers.retain(|key, value| {
        !key.chars().any(|ch| ch.is_control() || ch == ':')
            && !value.chars().any(|ch| ch.is_control())
    });
    if !body.is_empty() && !headers.contains_key("content-type") {
        headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
    }
    let referer = headers.remove("referer").unwrap_or_default();
    let origin = headers.remove("origin").unwrap_or_default();
    let cookie = headers.remove("cookie").unwrap_or_default();
    let user_agent = headers.remove("user-agent").unwrap_or_default();
    headers.remove("content-length");
    headers.remove("range");
    if !method.eq_ignore_ascii_case("POST") {
        // 浏览器 DevTools 复制的 cURL 常带缓存校验头，GET/HEAD 转发会触发 304 空体失败。
        for key in [
            "if-none-match",
            "if-modified-since",
            "if-match",
            "if-unmodified-since",
            "if-range",
        ] {
            headers.remove(key);
        }
    }
    Ok(Some(CurlDownload {
        url,
        method,
        body,
        referer,
        origin,
        cookie,
        user_agent,
        headers,
    }))
}

fn basic_auth(value: &str) -> String {
    format!("Basic {}", STANDARD.encode(value.as_bytes()))
}

fn tokenize(command: &str) -> Result<Vec<String>, String> {
    let flattened = command.replace("\\\r\n", " ").replace("\\\n", " ");
    let mut values = Vec::new();
    let mut value = String::new();
    let mut has_token = false;
    let mut quote = '\0';
    let mut escaped = false;
    for char in flattened.chars() {
        if escaped {
            value.push(char);
            has_token = true;
            escaped = false;
            continue;
        }
        if char == '\\' && quote != '\'' {
            escaped = true;
            has_token = true;
            continue;
        }
        if quote != '\0' {
            if char == quote {
                quote = '\0';
            } else {
                value.push(char);
            }
            continue;
        }
        if char == '"' || char == '\'' {
            quote = char;
            has_token = true;
            continue;
        }
        if char.is_whitespace() {
            if has_token {
                values.push(std::mem::take(&mut value));
                has_token = false;
            }
            continue;
        }
        value.push(char);
        has_token = true;
    }
    if quote != '\0' {
        return Err("cURL 命令的引号没有闭合".into());
    }
    if has_token {
        values.push(value);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_post_with_headers() {
        let parsed = parse_curl_command(
            r#"curl -X POST -H "Cookie: a=1" -e https://ref.test -d "q=1" https://cdn.test/file.bin"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.url, "https://cdn.test/file.bin");
        assert_eq!(parsed.cookie, "a=1");
        assert_eq!(parsed.referer, "https://ref.test");
        assert_eq!(parsed.body, "q=1");
    }

    #[test]
    fn parses_long_options_with_inline_values() {
        let parsed = parse_curl_command(
            r#"curl --request=POST --header="Origin: https://app.test" --cookie=session=abc --data-raw=q=1 --url=https://cdn.test/form"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.url, "https://cdn.test/form");
        assert_eq!(parsed.origin, "https://app.test");
        assert_eq!(parsed.cookie, "session=abc");
        assert_eq!(parsed.body, "q=1");
    }

    #[test]
    fn joins_repeated_data_options_like_curl() {
        let parsed = parse_curl_command(
            r#"curl -d "name=daniel" --data-raw "skill=lousy" https://cdn.test/form"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.body, "name=daniel&skill=lousy");
    }

    #[test]
    fn data_raw_keeps_a_leading_at_sign_literal() {
        let parsed = parse_curl_command(r#"curl --data-raw "@literal" https://cdn.test/form"#)
            .unwrap()
            .unwrap();
        assert_eq!(parsed.method, "POST");
        assert_eq!(parsed.body, "@literal");
    }

    #[test]
    fn rejects_cookie_files_instead_of_sending_filename_as_cookie() {
        assert!(parse_curl_command("curl -b cookies.txt https://cdn.test/private").is_err());
        assert!(parse_curl_command("curl --cookie=cookies.txt https://cdn.test/private").is_err());
        let parsed = parse_curl_command("curl -b session=abc https://cdn.test/private")
            .unwrap()
            .unwrap();
        assert_eq!(parsed.cookie, "session=abc");
    }

    #[test]
    fn rejects_user_without_noninteractive_password() {
        assert!(parse_curl_command("curl -u alice https://cdn.test/private").is_err());
        assert!(parse_curl_command("curl --user=alice https://cdn.test/private").is_err());
        let parsed = parse_curl_command("curl -u alice:secret https://cdn.test/private")
            .unwrap()
            .unwrap();
        assert_eq!(
            parsed.headers.get("authorization").map(String::as_str),
            Some("Basic YWxpY2U6c2VjcmV0")
        );
    }

    #[test]
    fn rejects_data_urlencode_instead_of_sending_wrong_body() {
        let error = parse_curl_command(r#"curl --data-urlencode "q=a b" https://cdn.test/form"#)
            .unwrap_err();
        assert!(error.contains("--data-urlencode"));
        assert!(parse_curl_command("curl --data-urlencode=q%3Da https://cdn.test/form").is_err());
    }

    #[test]
    fn rejects_proxy_options_instead_of_misrouting() {
        assert!(
            parse_curl_command("curl --proxy http://proxy.test:8080 https://cdn.test/file")
                .is_err()
        );
        assert!(
            parse_curl_command("curl -x http://proxy.test:8080 https://cdn.test/file").is_err()
        );
        assert!(
            parse_curl_command("curl --proxy=http://proxy.test:8080 https://cdn.test/file")
                .is_err()
        );
    }

    #[test]
    fn rejects_crlf_in_url() {
        assert!(parse_curl_command("curl \"http://cdn.test/x\r\nHost: evil\"").is_err());
        let parsed = parse_curl_command("curl -H \"X-A: 1\0Host: evil\" https://cdn.test/x")
            .unwrap()
            .unwrap();
        assert!(!parsed.headers.contains_key("x-a"));
    }

    #[test]
    fn ignores_plain_text() {
        assert_eq!(
            parse_curl_command("https://cdn.test/file.bin").unwrap(),
            None
        );
    }

    #[test]
    fn strips_cache_validators_from_get_but_preserves_post_preconditions() {
        let get_cmd = concat!(
            r#"curl "https://cdn.test/video.m3u8" "#,
            r#"-H "If-None-Match: \"abc\"" "#,
            r#"-H "If-Modified-Since: Wed, 21 Oct 2015 07:28:00 GMT" "#,
            r#"-H "If-Match: \"def\"" "#,
            r#"-H "If-Unmodified-Since: Wed, 21 Oct 2015 07:28:00 GMT" "#,
            r#"-H "If-Range: \"abc\"" "#,
            r#"-H "X-Keep: 1""#
        );
        let parsed = parse_curl_command(get_cmd).unwrap().unwrap();
        assert_eq!(parsed.method, "GET");
        for removed in [
            "if-none-match",
            "if-modified-since",
            "if-match",
            "if-unmodified-since",
            "if-range",
        ] {
            assert!(!parsed.headers.contains_key(removed), "{removed}");
        }
        assert_eq!(parsed.headers.get("x-keep").map(String::as_str), Some("1"));

        let post_cmd = r#"curl -X POST -d "a=1" -H "If-None-Match: *" "https://cdn.test/submit""#;
        let post = parse_curl_command(post_cmd).unwrap().unwrap();
        assert_eq!(post.method, "POST");
        assert_eq!(
            post.headers.get("if-none-match").map(String::as_str),
            Some("*")
        );
    }

    #[test]
    fn rejects_socks_routing_upload_and_consumes_benign_value_flags() {
        for rejected in [
            "curl https://cdn.test/a.bin --socks5 127.0.0.1:1080",
            "curl https://cdn.test/a.bin --socks5-hostname 127.0.0.1:1080",
            "curl https://cdn.test/a.bin --resolve cdn.test:443:1.2.3.4",
            "curl https://cdn.test/a.bin --connect-to ::proxy.test:8443",
            "curl https://cdn.test/a.bin --doh-url https://dns.test/dns-query",
            "curl https://cdn.test/a.bin -F file=@/etc/passwd",
            "curl https://cdn.test/a.bin -T secret.txt",
            "curl https://cdn.test/a.bin -K config.txt",
            "curl https://cdn.test/a.bin --json '{\"a\":1}'",
            "curl https://cdn.test/a.bin -U user:pass",
            "curl https://cdn.test/a.bin -sx http://127.0.0.1:8080",
            "curl https://cdn.test/a.bin -sF file=@/etc/passwd",
            "curl https://cdn.test/a.bin -sK config.txt",
            "curl https://cdn.test/a.bin -sT secret.txt",
            "curl https://cdn.test/a.bin -sE client.pem",
            "curl https://cdn.test/a.bin -sU user:pass",
        ] {
            assert!(
                parse_curl_command(rejected).is_err(),
                "expected rejection for: {rejected}"
            );
        }
        let parsed = parse_curl_command(
            "curl -sm 30 --connect-timeout 10 --retry 3 --limit-rate 1M https://cdn.test/a.bin",
        )
        .unwrap()
        .unwrap();
        assert_eq!(parsed.url, "https://cdn.test/a.bin");
        assert_eq!(parsed.method, "GET");

        let ascii = parse_curl_command("curl --data-ascii 'k=v' https://cdn.test/post")
            .unwrap()
            .unwrap();
        assert_eq!(ascii.method, "POST");
        assert_eq!(ascii.body, "k=v");
    }
}
