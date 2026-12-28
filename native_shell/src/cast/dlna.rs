//! Dlna.

use super::*;

pub(super) fn dlna_status(device: &CastDeviceInfo) -> CastPlaybackStatus {
    let position_response =
        av_transport_action_response(device, "GetPositionInfo", &[("InstanceID", "0")]);
    let transport_response =
        av_transport_action_response(device, "GetTransportInfo", &[("InstanceID", "0")]);
    let position_seconds = position_response
        .as_ref()
        .ok()
        .and_then(|body| xml_local(body, "RelTime"))
        .and_then(|value| parse_duration(&value));
    let duration_seconds = position_response
        .as_ref()
        .ok()
        .and_then(|body| xml_local(body, "TrackDuration"))
        .and_then(|value| parse_duration(&value))
        .unwrap_or(0);
    let state = transport_response
        .as_ref()
        .ok()
        .and_then(|body| xml_local(body, "CurrentTransportState"))
        .unwrap_or_else(|| "UNKNOWN".into())
        .to_ascii_uppercase();
    CastPlaybackStatus {
        label: device.label.clone(),
        device_kind: "dlna".into(),
        supported_actions: supported_actions(device),
        playing: matches!(state.as_str(), "PLAYING" | "TRANSITIONING"),
        paused: state == "PAUSED_PLAYBACK",
        position_seconds: position_seconds.unwrap_or(0),
        duration_seconds,
        position_available: position_seconds.is_some(),
        state,
    }
}

pub(super) fn dlna_control(
    device: &CastDeviceInfo,
    action: &str,
) -> Result<CastPlaybackStatus, String> {
    let (action, seconds) = parse_control_action(action);
    match action {
        "play" => av_transport_action(device, "Play", &[("InstanceID", "0"), ("Speed", "1")])?,
        "pause" => av_transport_action(device, "Pause", &[("InstanceID", "0")])?,
        "stop" => av_transport_action(device, "Stop", &[("InstanceID", "0")])?,
        "seek" | "seek_to" => {
            let current = if action == "seek" {
                dlna_status(device).position_seconds as i64
            } else {
                0
            };
            let target = if action == "seek" {
                current.saturating_add(seconds).max(0)
            } else {
                seconds.max(0)
            } as u64;
            let target = format_duration(target);
            av_transport_action(
                device,
                "Seek",
                &[
                    ("InstanceID", "0"),
                    ("Unit", "REL_TIME"),
                    ("Target", &target),
                ],
            )?;
        }
        "status" => {}
        _ => return Err(format!("不支持的投屏控制操作: {action}")),
    }
    let mut status = dlna_status(device);
    if action == "stop" {
        status.playing = false;
        status.paused = false;
        status.state = "STOPPED".into();
    }
    Ok(status)
}

pub fn parse_ssdp_location(response: &str) -> Option<String> {
    for line in response.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("location") {
            let location = value.trim();
            if location.starts_with("http://") || location.starts_with("https://") {
                return Some(location.to_string());
            }
        }
    }
    None
}

pub fn parse_device_description(xml: &str, location: &str) -> Option<CastDeviceInfo> {
    let cleaned = xml.trim_matches(|ch: char| ch.is_whitespace() || ch == '\0' || ch == '\u{feff}');
    let build_info = |friendly: String,
                      url_base: String,
                      service_type: String,
                      control: String|
     -> Option<CastDeviceInfo> {
        let control_url = resolve_url(&url_base, &control);
        // 描述可以选择同一设备上的其他端口，但不能指定另一台主机。
        let host = split_http_url(&control_url).ok()?.0;
        if !same_device_host(location, &control_url) {
            return None;
        }
        Some(CastDeviceInfo {
            id: format!("dlna:{control_url}"),
            label: if friendly.trim().is_empty() {
                host
            } else {
                friendly.trim().chars().take(160).collect()
            },
            location: location.to_string(),
            control_url,
            service_type,
        })
    };
    let options = roxmltree::ParsingOptions {
        nodes_limit: 50_000,
        ..Default::default()
    };
    if let Ok(doc) = roxmltree::Document::parse_with_options(cleaned, options) {
        let text_of = |scope: roxmltree::Node<'_, '_>, local_name: &str| -> Option<String> {
            scope.descendants().find_map(|node| {
                if node.is_element() && node.tag_name().name().eq_ignore_ascii_case(local_name) {
                    let text: String = node
                        .children()
                        .filter(|child| child.is_text())
                        .filter_map(|child| child.text())
                        .collect();
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
                None
            })
        };
        let root = doc.root_element();
        let friendly = text_of(root, "friendlyName").unwrap_or_else(|| "DLNA 设备".into());
        // 部分电视/Android DLNA 渲染器会输出空 <URLBase></URLBase>，此时必须回退到 SSDP Location。
        let url_base = text_of(root, "URLBase").unwrap_or_else(|| location.to_string());
        for service in root.descendants().filter(|node| {
            node.is_element() && node.tag_name().name().eq_ignore_ascii_case("service")
        }) {
            let service_type = text_of(service, "serviceType").unwrap_or_default();
            let control = text_of(service, "controlURL").unwrap_or_default();
            if service_type.contains("AVTransport") && !control.is_empty() {
                return build_info(friendly, url_base, service_type, control);
            }
        }
        return None;
    }
    // 兼容部分厂商固件输出的非规范 XML（例如未转义的 &）。
    let friendly = xml_local(cleaned, "friendlyName")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "DLNA 设备".into());
    let url_base = xml_local(cleaned, "URLBase")
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| location.to_string());
    let mut rest = cleaned;
    while let Some(start) = rest.find("<service") {
        let after = &rest[start..];
        let end = after.find("</service>").or_else(|| after.find("/>"))?;
        let block = &after[..end];
        let service_type = xml_local(block, "serviceType").unwrap_or_default();
        let control = xml_local(block, "controlURL").unwrap_or_default();
        if service_type.contains("AVTransport") && !control.is_empty() {
            return build_info(friendly, url_base, service_type, control);
        }
        rest = &after[end.saturating_add(1)..];
    }
    None
}

fn ssdp_search_on(interface: Ipv4Addr, scan: &Discovery, tx: mpsc::Sender<String>) {
    let socket = match UdpSocket::bind((interface, 0)) {
        Ok(socket) => socket,
        Err(_) => return,
    };
    let _ = socket.set_nonblocking(true);
    let _ = set_multicast_interface(&socket, interface);
    let targets = [
        "urn:schemas-upnp-org:device:MediaRenderer:1",
        "urn:schemas-upnp-org:service:AVTransport:1",
        "ssdp:all",
    ];
    for _ in 0..2 {
        if !scan.active() {
            return;
        }
        for target in targets {
            let body = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {target}\r\nUSER-AGENT: Wanguan/1 UPnP/1.1\r\n\r\n"
            );
            let _ = socket.send_to(body.as_bytes(), "239.255.255.250:1900");
        }
        thread::sleep(Duration::from_millis(25));
    }
    let mut locations = Vec::new();
    let mut buf = [0u8; 2048];
    while scan.active() {
        match socket.recv_from(&mut buf) {
            Ok((count, sender)) => {
                if let Some(location) = parse_ssdp_location(&String::from_utf8_lossy(&buf[..count]))
                {
                    if split_http_url(&location).is_ok_and(|(host, _, _)| {
                        host.parse::<IpAddr>().ok() == Some(sender.ip()) && is_lan_host(&host)
                    }) && !locations.contains(&location)
                    {
                        if tx.send(location.clone()).is_err() {
                            break;
                        }
                        locations.push(location);
                        if locations.len() >= 64 {
                            break;
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(8));
            }
            Err(_) => break,
        }
    }
}

// Resolve descriptions as SSDP packets arrive. All interfaces share a bounded
// set of readers; a sleeping TV cannot hold up other receivers.
pub(super) fn discover_dlna(scan: &Discovery, devices: mpsc::Sender<CastDeviceInfo>) {
    let (tx, rx) = mpsc::channel::<String>();
    let pending = Mutex::new(rx.into_iter().filter({
        let mut seen = HashSet::new();
        move |location| seen.insert(location.clone())
    }));
    thread::scope(|scope| {
        for interface in discovery_interface_addresses() {
            let locations = tx.clone();
            scope.spawn(move || ssdp_search_on(interface, scan, locations));
        }
        drop(tx);
        let pending = &pending;
        for _ in 0..4 {
            let devices = devices.clone();
            scope.spawn(move || {
                while scan.active() {
                    let Some(url) = pending.lock().ok().and_then(|mut items| items.next()) else {
                        break;
                    };
                    if !scan.active() {
                        break;
                    }
                    if let Some(device) = describe_device(&url, scan.deadline) {
                        if devices.send(device).is_err() {
                            break;
                        }
                    }
                }
            });
        }
    });
}

pub(super) const MAX_CAST_DESCRIPTION_BYTES: usize = 1024 * 1024;
pub(super) const MAX_CAST_SOAP_RESPONSE_BYTES: usize = 256 * 1024;

pub(super) fn describe_device(location: &str, deadline: Instant) -> Option<CastDeviceInfo> {
    let (body, final_url) = http_get_lan(location, MAX_CAST_DESCRIPTION_BYTES, deadline).ok()?;
    parse_device_description(&String::from_utf8_lossy(&body), &final_url)
}

pub(super) fn av_transport_action(
    device: &CastDeviceInfo,
    action: &str,
    args: &[(&str, &str)],
) -> Result<(), String> {
    av_transport_action_response(device, action, args).map(|_| ())
}

pub(super) fn av_transport_action_response(
    device: &CastDeviceInfo,
    action: &str,
    args: &[(&str, &str)],
) -> Result<String, String> {
    if !is_lan_url(&device.control_url) {
        return Err("投屏控制地址必须是局域网".into());
    }
    let service = if device.service_type.is_empty() || !soap_name_ok(&device.service_type) {
        "urn:schemas-upnp-org:service:AVTransport:1"
    } else {
        device.service_type.as_str()
    };
    if !soap_name_ok(action) {
        return Err("投屏动作无效".into());
    }
    let mut inner = String::new();
    for (name, value) in args {
        inner.push_str(&format!("<{name}>{}</{name}>", xml_escape(value)));
    }
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{inner}</u:{action}></s:Body></s:Envelope>"
    );
    let soap_action = format!("\"{service}#{action}\"");
    let response = http_post_lan(&device.control_url, &soap_action, &body)?;
    if response.contains("s:Fault") || response.contains("UPnPError") {
        return Err(format!("投屏设备拒绝 {action}"));
    }
    Ok(response)
}

pub(super) fn http_post_lan(url: &str, soap_action: &str, body: &str) -> Result<String, String> {
    let (host, port, path) = split_http_url(url)?;
    if !is_lan_host(&host) {
        return Err("投屏控制地址必须是局域网".into());
    }
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|error| format!("cast address: {error}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
        .map_err(|error| error.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(6))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(4))).ok();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nSOAPACTION: {soap_action}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|error| error.to_string())?;
    let (status, _, body) = read_lan_http_response(
        &mut stream,
        Duration::from_secs(6),
        MAX_CAST_SOAP_RESPONSE_BYTES,
    )?;
    if !(200..=299).contains(&status) {
        return Err(format!("投屏设备返回 HTTP {status}"));
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}
