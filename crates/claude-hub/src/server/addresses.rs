//! The addresses clients are told to try, in priority order.
//!
//! Configured addresses are used as given. With none configured the hub detects them: the private
//! IPv4 addresses of its LAN interfaces, then Tailscale's name and IPv4 address when Tailscale runs.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use serde_json::Value;

const SKIPPED_PREFIXES: [&str; 5] = ["docker", "br-", "veth", "virbr", "tailscale"];
const TAILSCALE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    pub name: String,
    pub ip: IpAddr,
    pub up: bool,
}

/// The address list for the payload. `configured` entries win and are kept in order; without any,
/// the detected LAN addresses and then Tailscale's are used. Each entry is `host:port`, with IPv6
/// in brackets.
pub fn resolve(
    configured: &[String],
    port: u16,
    ifaces: &[Iface],
    tailscale_json: Option<&str>,
) -> Vec<String> {
    let configured: Vec<String> = configured
        .iter()
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
        .map(|a| with_port(a, port))
        .collect();
    if !configured.is_empty() {
        return configured;
    }

    let mut out: Vec<String> = ifaces
        .iter()
        .filter(|i| i.up && is_lan(i))
        .map(|i| SocketAddr::new(i.ip, port).to_string())
        .collect();
    if let Some((name, ip)) = tailscale_json.and_then(parse_tailscale) {
        out.push(format!("{name}:{port}"));
        out.push(format!("{ip}:{port}"));
    }
    out
}

fn is_lan(iface: &Iface) -> bool {
    let IpAddr::V4(ip) = iface.ip else {
        return false;
    };
    ip.is_private()
        && !SKIPPED_PREFIXES
            .iter()
            .any(|prefix| iface.name.starts_with(prefix))
}

/// Adds `port` to an address that has none: `host`, an IPv4 or IPv6 address (bare or in brackets).
fn with_port(address: &str, port: u16) -> String {
    if address.parse::<SocketAddr>().is_ok() {
        return address.to_string();
    }
    if let Ok(ip) = address.parse::<IpAddr>() {
        return SocketAddr::new(ip, port).to_string();
    }
    if address.starts_with('[') && address.ends_with(']') {
        return format!("{address}:{port}");
    }
    match address.split_once(':') {
        Some((_, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
            address.to_string()
        }
        _ => format!("{address}:{port}"),
    }
}

/// `Self.DNSName` (without its trailing dot) and the first IPv4 of `Self.TailscaleIPs`.
fn parse_tailscale(json: &str) -> Option<(String, String)> {
    let value: Value = serde_json::from_str(json).ok()?;
    let this = value.get("Self")?;
    let name = this
        .get("DNSName")?
        .as_str()?
        .trim_end_matches('.')
        .to_string();
    let ip = this
        .get("TailscaleIPs")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok())?
        .to_string();
    if name.is_empty() {
        return None;
    }
    Some((name, ip))
}

pub fn read_interfaces() -> Vec<Iface> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| Iface {
            up: i.is_oper_up(),
            ip: i.ip(),
            name: i.name,
        })
        .collect()
}

/// The output of `tailscale status --json`, or None when it isn't installed, fails or takes over 2 s.
pub async fn tailscale_status() -> Option<String> {
    let run = tokio::process::Command::new("tailscale")
        .args(["status", "--json"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(TAILSCALE_TIMEOUT, run)
        .await
        .ok()?
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Resolves with the real interfaces and Tailscale (only asked when nothing is configured).
pub async fn detect(configured: &[String], port: u16) -> Vec<String> {
    let tailscale = if configured.iter().any(|a| !a.trim().is_empty()) {
        None
    } else {
        tailscale_status().await
    };
    resolve(configured, port, &read_interfaces(), tailscale.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(name: &str, ip: &str, up: bool) -> Iface {
        Iface {
            name: name.into(),
            ip: ip.parse().unwrap(),
            up,
        }
    }

    // Shape of `tailscale status --json`, cut down to what matters.
    const TAILSCALE: &str = r#"{
        "Version": "1.80.0",
        "BackendState": "Running",
        "Self": {
            "ID": "n123",
            "HostName": "box",
            "DNSName": "box.tail1234.ts.net.",
            "TailscaleIPs": ["fd7a:115c:a1e0::1", "100.101.102.103"],
            "Online": true
        },
        "Peer": {}
    }"#;

    #[test]
    fn configured_addresses_keep_their_order_and_get_ports() {
        let configured: Vec<String> = [
            "box.ts.net",
            "192.168.1.5",
            "10.0.0.2:5000",
            "fd7a::1",
            "[fd7a::2]",
            "[fd7a::3]:9",
            "host:81",
            "  ",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            resolve(
                &configured,
                47810,
                &[iface("eth0", "192.168.9.9", true)],
                Some(TAILSCALE)
            ),
            [
                "box.ts.net:47810",
                "192.168.1.5:47810",
                "10.0.0.2:5000",
                "[fd7a::1]:47810",
                "[fd7a::2]:47810",
                "[fd7a::3]:9",
                "host:81",
            ]
        );
    }

    #[test]
    fn detection_skips_loopback_docker_down_and_public_addresses() {
        let ifaces = [
            iface("lo", "127.0.0.1", true),
            iface("docker0", "172.17.0.1", true),
            iface("br-abc123", "172.18.0.1", true),
            iface("veth1", "10.9.9.9", true),
            iface("virbr0", "192.168.122.1", true),
            iface("tailscale0", "10.1.1.1", true),
            iface("wlan0", "192.168.1.5", false),
            iface("wan0", "203.0.113.7", true),
            iface("eth0", "192.168.1.20", true),
            iface("eth0", "fe80::1", true),
            iface("eth1", "10.0.0.8", true),
            iface("eth2", "172.16.4.4", true),
        ];
        assert_eq!(
            resolve(&[], 47810, &ifaces, None),
            ["192.168.1.20:47810", "10.0.0.8:47810", "172.16.4.4:47810"]
        );
    }

    #[test]
    fn tailscale_comes_after_the_lan_as_name_then_ipv4() {
        let ifaces = [iface("eth0", "192.168.1.20", true)];
        assert_eq!(
            resolve(&[], 47810, &ifaces, Some(TAILSCALE)),
            [
                "192.168.1.20:47810",
                "box.tail1234.ts.net:47810",
                "100.101.102.103:47810"
            ]
        );
    }

    #[test]
    fn no_tailscale_when_its_json_is_absent_or_garbled() {
        let ifaces = [iface("eth0", "192.168.1.20", true)];
        let lan = ["192.168.1.20:47810"];
        assert_eq!(resolve(&[], 47810, &ifaces, None), lan);
        for bad in [
            "",
            "not json",
            "{}",
            r#"{"Self": {}}"#,
            r#"{"Self": {"DNSName": "x.ts.net.", "TailscaleIPs": ["fd7a::1"]}}"#,
            r#"{"Self": {"DNSName": ".", "TailscaleIPs": ["100.1.1.1"]}}"#,
        ] {
            assert_eq!(resolve(&[], 47810, &ifaces, Some(bad)), lan, "{bad}");
        }
    }
}
