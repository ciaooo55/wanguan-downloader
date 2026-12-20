//! LAN-restricted media push (DLNA SSDP search + AVTransport).

mod network;
pub use network::device_lan_ipv4;
pub use network::endpoint_lan_ipv4;
pub use network::is_lan_host;
pub use network::is_lan_ipv4;
pub use network::lan_ipv4_networks;
pub use network::preferred_lan_ipv4;
pub use network::primary_lan_ipv4;
pub use network::routed_lan_ipv4;
pub use network::tun_mode_active;
use network::*;
mod tvbox;
pub use tvbox::push_tvbox;
use tvbox::*;
mod session;
pub use session::control_session;
pub use session::last_device_label;
pub use session::last_session_status;
pub use session::remember_lan_share;
pub use session::remember_tvbox;
pub(crate) use session::session_generation;
use session::*;
mod dlna;
pub use dlna::parse_device_description;
pub use dlna::parse_ssdp_location;
use dlna::*;
mod lan_http;
use lan_http::*;
mod mdns;
use mdns::*;
mod cast_wire;
pub use cast_wire::decode_cast_payload;
pub use cast_wire::encode_cast_message;
mod chromecast;
use chromecast::*;

use crate::playback::MediaServer;
use crate::CastDeviceInfo;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex, OnceLock,
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CastPlaybackStatus {
    pub label: String,
    pub device_kind: String,
    pub supported_actions: Vec<String>,
    pub playing: bool,
    pub paused: bool,
    pub position_seconds: u64,
    pub duration_seconds: u64,
    pub position_available: bool,
    pub state: String,
}

#[derive(Default)]
struct DeviceCache {
    devices: Vec<CastDeviceInfo>,
    active: Option<(u64, Arc<AtomicBool>)>,
}

fn device_cache() -> &'static Mutex<DeviceCache> {
    static CACHE: OnceLock<Mutex<DeviceCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn lan_media_url(
    server: &MediaServer,
    token: &str,
    advertise_host: &str,
) -> Result<String, String> {
    if advertise_host == "127.0.0.1" || advertise_host == "localhost" {
        return Ok(server.cast_url_for(token, "127.0.0.1"));
    }
    if !is_lan_host(advertise_host) {
        return Err("cast host must be a private LAN address".into());
    }
    Ok(server.cast_url_for(token, advertise_host))
}

pub fn ssdp_notify(location: &str) -> Result<(), String> {
    if location.contains('\r') || location.contains('\n') || !location.starts_with("http://") {
        return Err("投屏通告地址无效".into());
    }
    let body = format!(
        "NOTIFY * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nNT: upnp:rootdevice\r\nNTS: ssdp:alive\r\nLOCATION: {location}\r\nUSN: uuid:wanguan::upnp:rootdevice\r\nCACHE-CONTROL: max-age=30\r\n\r\n"
    );
    let mut sent = false;
    for interface in discovery_interface_addresses() {
        let Ok(socket) = UdpSocket::bind((interface, 0)) else {
            continue;
        };
        if interface != Ipv4Addr::UNSPECIFIED {
            let _ = set_multicast_interface(&socket, interface);
        }
        sent |= socket
            .send_to(body.as_bytes(), "239.255.255.250:1900")
            .is_ok();
    }
    sent.then_some(())
        .ok_or_else(|| "投屏通告未能通过物理局域网发送".to_string())
}

fn cached_device(id: &str) -> Option<CastDeviceInfo> {
    device_cache()
        .lock()
        .ok()?
        .devices
        .iter()
        .find(|d| d.id == id || d.control_url == id)
        .cloned()
}

/// 电视使用 SSDP 和 mDNS，TVBox 单独探测推送服务。
#[derive(Debug, PartialEq, Eq)]
struct DiscoveryPlan {
    television: bool,
    tvbox_sweep: bool,
}

fn discovery_scan_plan(mode: &str) -> DiscoveryPlan {
    let normalized = mode.trim().to_ascii_lowercase();
    DiscoveryPlan {
        television: normalized != "tvbox",
        tvbox_sweep: normalized != "cast",
    }
}

pub(crate) struct Discovery {
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
}

impl Discovery {
    pub(crate) fn start(id: u64, timeout: Duration) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut cache = device_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, previous)) = cache.active.replace((id, cancelled.clone())) {
            previous.store(true, Ordering::Release);
        }
        cache.devices.clear();
        Self {
            cancelled,
            deadline: Instant::now() + timeout,
        }
    }

    pub(crate) fn cancel(id: u64) {
        let mut cache = device_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, token)) = cache.active.take_if(|(running, _)| *running == id) {
            token.store(true, Ordering::Release);
        }
    }

    fn active(&self) -> bool {
        !self.cancelled.load(Ordering::Acquire) && Instant::now() < self.deadline
    }

    // Publish only after the corresponding receiver can be selected for playback.
    pub(crate) fn remember(&self, device: &CastDeviceInfo) -> bool {
        let mut cache = device_cache().lock().unwrap_or_else(|e| e.into_inner());
        if self.cancelled.load(Ordering::Acquire)
            || cache
                .devices
                .iter()
                .any(|d| d.id == device.id || d.control_url == device.control_url)
        {
            return false;
        }
        cache.devices.push(device.clone());
        true
    }

    pub(crate) fn search(&self, mode: &str, mut found: impl FnMut(CastDeviceInfo)) {
        if std::env::var_os("WANGUAN_CAST_NULL").is_some() || !self.active() {
            return;
        }
        let plan = discovery_scan_plan(mode);
        thread::scope(|scope| {
            let (tx, rx) = mpsc::channel();
            if plan.television {
                let dlna = tx.clone();
                scope.spawn(move || discover_dlna(self, dlna));
                let cast = tx.clone();
                scope.spawn(move || discover_chromecasts(self, cast));
            }
            if plan.tvbox_sweep {
                let tvbox = tx.clone();
                scope.spawn(move || discover_tvboxes(self, tvbox));
            }
            drop(tx);
            for device in rx {
                if self.cancelled.load(Ordering::Acquire) {
                    break;
                }
                if self.remember(&device) {
                    found(device);
                }
            }
        });
    }

    pub(crate) fn collect(&self, mode: &str) -> Vec<CastDeviceInfo> {
        let mut devices = Vec::new();
        self.search(mode, |device| devices.push(device));
        devices.sort_by(|a, b| a.label.cmp(&b.label).then(a.id.cmp(&b.id)));
        devices
    }
}

pub fn discover_devices_for_mode(
    timeout: Duration,
    mode: &str,
) -> Result<Vec<CastDeviceInfo>, String> {
    Ok(Discovery::start(0, timeout).collect(mode))
}

pub fn play_on_device(device_id: &str, media_url: &str, title: &str) -> Result<String, String> {
    let device = cached_device(device_id).ok_or_else(|| "请先扫描并选择投屏设备".to_string())?;
    if device.service_type == "tvbox" || device.id.starts_with("tvbox:") {
        push_tvbox(&device.control_url, media_url, title)?;
        remember_last_device(device.clone());
        return Ok(device.label);
    }
    if device.service_type == "chromecast" || device.id.starts_with("chromecast:") {
        chromecast_play(&device.control_url, media_url, title)?;
        remember_last_device(device.clone());
        return Ok(device.label);
    }
    av_transport_action(
        &device,
        "SetAVTransportURI",
        &[
            ("InstanceID", "0"),
            ("CurrentURI", media_url),
            ("CurrentURIMetaData", &didl_lite(media_url, title)),
        ],
    )?;
    av_transport_action(&device, "Play", &[("InstanceID", "0"), ("Speed", "1")])?;
    remember_last_device(device.clone());
    Ok(device.label)
}

fn split_http_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| "投屏只允许明文 HTTP 局域网控制".to_string())?;
    if rest.chars().any(char::is_control) {
        return Err("投屏控制地址无效".into());
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = if path.is_empty() {
        "/".into()
    } else {
        format!("/{path}")
    };
    if authority.contains([' ', '\t']) || path.contains([' ', '\t', '\r', '\n']) {
        return Err("投屏控制地址无效".into());
    }
    let (host, port) = if let Some((host, port)) = authority.split_once(':') {
        let port = port
            .parse::<u16>()
            .map_err(|_| "投屏控制端口无效".to_string())?;
        (host.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };
    if port == 0 || host.parse::<Ipv4Addr>().is_err() {
        return Err("投屏设备地址或端口无效".into());
    }
    Ok((host, port, path))
}

fn didl_lite(url: &str, title: &str) -> String {
    let mime = chromecast_mime(url, title);
    let class = if mime.starts_with("audio/") {
        "object.item.audioItem"
    } else {
        "object.item.videoItem"
    };
    let title = xml_escape(title);
    let url = xml_escape(url);
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"><item id=\"0\" parentID=\"-1\" restricted=\"1\"><dc:title>{title}</dc:title><upnp:class>{class}</upnp:class><res protocolInfo=\"http-get:*:{mime}:*\">{url}</res></item></DIDL-Lite>"
    )
}

pub(crate) fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn soap_name_ok(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '.' | '-' | '_'))
}

fn xml_local(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let start = xml.find(&open)?;
    let after = &xml[start..];
    let inner_start = after.find('>')? + 1;
    let rest = &after[inner_start..];
    let end = rest.find(&close)?;
    Some(rest[..end].trim().to_string())
}

fn origin_of(url: &str) -> String {
    if let Some(scheme) = url.find("://") {
        let after = &url[scheme + 3..];
        let host_end = after
            .find('/')
            .map(|index| scheme + 3 + index)
            .unwrap_or(url.len());
        url[..host_end].to_string()
    } else {
        url.to_string()
    }
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1)?;
    Some(rest.split(['/', ':']).next()?.to_string())
}

fn resolve_url(base: &str, reference: &str) -> String {
    if reference.starts_with("http://") || reference.starts_with("https://") {
        return reference.to_string();
    }
    if reference.starts_with('/') {
        return format!("{}{reference}", origin_of(base));
    }
    let dir = if base == origin_of(base) {
        base
    } else {
        base.rsplit_once('/').map(|(left, _)| left).unwrap_or(base)
    };
    format!("{dir}/{reference}")
}

fn same_device_host(base: &str, url: &str) -> bool {
    matches!((split_http_url(base), split_http_url(url)), (Ok((a, _, _)), Ok((b, _, _))) if a == b)
}

pub(crate) fn is_lan_url(url: &str) -> bool {
    split_http_url(url).is_ok_and(|(host, _, _)| is_lan_host(&host))
}

const CAST_NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const CAST_NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const CAST_NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const CAST_NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
const CAST_APP_DEFAULT_MEDIA: &str = "CC1AD845";

#[cfg(test)]
mod tests;
