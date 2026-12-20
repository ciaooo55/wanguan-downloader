//! Resolve Google Cast DNS-SD records across packets, scoped to local interfaces.
use super::*;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent};

fn cast_receiver(
    addresses: impl IntoIterator<Item = Ipv4Addr>,
    networks: &[(Ipv4Addr, u8)],
    port: u16,
    id: Option<&str>,
    name: &str,
) -> Option<CastDeviceInfo> {
    let ip = addresses
        .into_iter()
        .filter(|ip| address_is_on_link(networks, *ip))
        .min()?;
    if port == 0 {
        return None;
    }
    let endpoint = format!("{ip}:{port}");
    let id = id
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control))
        .unwrap_or(&endpoint);
    let label: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    Some(CastDeviceInfo {
        id: format!("chromecast:{id}"),
        label: format!(
            "Chromecast · {}",
            if label.is_empty() { &endpoint } else { &label }
        ),
        location: format!("https://{endpoint}"),
        control_url: endpoint,
        service_type: "chromecast".into(),
    })
}

pub(super) fn discover_chromecasts(scan: &Discovery, tx: mpsc::Sender<CastDeviceInfo>) {
    let networks = lan_ipv4_networks();
    if networks.is_empty() || !scan.active() {
        return;
    }
    let Ok(daemon) = ServiceDaemon::new() else {
        return;
    };
    let interfaces = networks
        .iter()
        .map(|(ip, _)| IfKind::Addr((*ip).into()))
        .collect::<Vec<_>>();
    let events = daemon
        .disable_interface(IfKind::All)
        .and_then(|_| daemon.enable_interface(interfaces))
        .and_then(|_| daemon.browse("_googlecast._tcp.local."));
    if let Ok(events) = events {
        let mut seen = HashSet::new();
        while scan.active() && !events.is_disconnected() && seen.len() < 256 {
            let Ok(event) = events.recv_timeout(Duration::from_millis(60)) else {
                continue;
            };
            if let ServiceEvent::ServiceResolved(info) = event {
                let name = info.get_property_val_str("fn").unwrap_or_else(|| {
                    info.get_fullname()
                        .trim_end_matches("._googlecast._tcp.local.")
                });
                if let Some(device) = cast_receiver(
                    info.get_addresses_v4(),
                    &networks,
                    info.get_port(),
                    info.get_property_val_str("id"),
                    name,
                ) {
                    if seen.insert(device.id.clone()) && tx.send(device).is_err() {
                        break;
                    }
                }
            }
        }
    }
    let _ = daemon.shutdown();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choose_only_on_link_addresses_and_keep_the_receivers_stable_id() {
        let networks = [(Ipv4Addr::new(192, 168, 1, 4), 24)];
        let local = Ipv4Addr::new(192, 168, 1, 20);
        let remote = Ipv4Addr::new(10, 0, 0, 2);
        assert!(cast_receiver([remote], &networks, 8009, None, "Kitchen").is_none());
        let device =
            cast_receiver([remote, local], &networks, 8009, Some("abc"), "Kitchen").unwrap();
        assert_eq!(device.id, "chromecast:abc");
        assert_eq!(device.control_url, "192.168.1.20:8009");
        assert!(device.label.contains("Kitchen"));
    }
}
