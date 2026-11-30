use claude_notify::reachability::{Reachability, check, from_status_json};
use jiff::Timestamp;
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("fixtures/tailscale-status.json");

/// The fixture with the phone's peer entry changed by `edit`.
fn with_phone(edit: impl FnOnce(&mut Value)) -> String {
    let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
    let peer = v["Peer"]
        .as_object_mut()
        .unwrap()
        .values_mut()
        .find(|p| p["HostName"] == "Cepheus")
        .unwrap();
    edit(peer);
    v.to_string()
}

#[test]
fn offline_with_last_seen() {
    let r = from_status_json(FIXTURE, "cepheus");
    assert_eq!(
        r,
        Reachability::Offline {
            last_seen: Some("2026-11-20T22:31:41.1Z".parse::<Timestamp>().unwrap())
        }
    );
}

#[test]
fn online() {
    let json = with_phone(|p| p["Online"] = json!(true));
    assert_eq!(from_status_json(&json, "cepheus"), Reachability::Online);
}

#[test]
fn matches_host_name_ignoring_case() {
    let json = with_phone(|p| {
        p["Online"] = json!(true);
        p["DNSName"] = json!("phone.tailexample.ts.net.");
    });
    assert_eq!(from_status_json(&json, "CEPHEUS"), Reachability::Online);
}

#[test]
fn matches_dns_label() {
    let json = with_phone(|p| {
        p["Online"] = json!(true);
        p["HostName"] = json!("Pixel 9");
    });
    assert_eq!(from_status_json(&json, "cepheus"), Reachability::Online);
}

#[test]
fn zero_last_seen_is_none() {
    let json = with_phone(|p| p["LastSeen"] = json!("0001-01-01T00:00:00Z"));
    assert_eq!(
        from_status_json(&json, "cepheus"),
        Reachability::Offline { last_seen: None }
    );
}

#[test]
fn missing_last_seen_is_none() {
    let json = with_phone(|p| {
        p.as_object_mut().unwrap().remove("LastSeen");
    });
    assert_eq!(
        from_status_json(&json, "cepheus"),
        Reachability::Offline { last_seen: None }
    );
}

#[test]
fn self_is_not_a_peer() {
    assert!(matches!(
        from_status_json(FIXTURE, "jupiter"),
        Reachability::Unknown { .. }
    ));
}

#[test]
fn unknown_peer() {
    let r = from_status_json(FIXTURE, "luna");
    assert_eq!(
        r,
        Reachability::Unknown {
            reason: "no tailscale peer named luna".into()
        }
    );
}

#[test]
fn no_peers_at_all() {
    let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
    v["Peer"] = Value::Null;
    assert!(matches!(
        from_status_json(&v.to_string(), "cepheus"),
        Reachability::Unknown { .. }
    ));
}

#[test]
fn tailscale_not_running() {
    let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
    v["BackendState"] = json!("Stopped");
    assert_eq!(
        from_status_json(&v.to_string(), "cepheus"),
        Reachability::Unknown {
            reason: "tailscale is Stopped".into()
        }
    );
}

#[test]
fn garbage_is_unknown() {
    assert!(matches!(
        from_status_json("not json", "cepheus"),
        Reachability::Unknown { .. }
    ));
}

#[test]
fn duplicate_names_prefer_online() {
    let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut twin = v["Peer"]
        .as_object()
        .unwrap()
        .values()
        .find(|p| p["HostName"] == "Cepheus")
        .unwrap()
        .clone();
    twin["Online"] = json!(true);
    twin["LastSeen"] = json!("2026-01-01T00:00:00Z");
    v["Peer"]["nodekey:3333"] = twin;
    assert_eq!(
        from_status_json(&v.to_string(), "cepheus"),
        Reachability::Online
    );
}

#[test]
fn no_phone_configured() {
    assert_eq!(
        check(None),
        Reachability::Unknown {
            reason: "no phone configured".into()
        }
    );
}

#[test]
fn serialises_with_a_state_tag() {
    let r = Reachability::Offline {
        last_seen: Some("2026-11-20T22:31:41Z".parse().unwrap()),
    };
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({"state": "offline", "last_seen": "2026-11-20T22:31:41Z"})
    );
    assert_eq!(
        serde_json::to_value(Reachability::Online).unwrap(),
        json!({"state": "online"})
    );
}
