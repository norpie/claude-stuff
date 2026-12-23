//! Pairing codes, device tokens and revocation as plain logic: no I/O except `load` and `save`, and
//! no clock (every method takes `now_ms`).
//!
//! A device has a `current` and a `pending` token hash. A connect with the pending token promotes it
//! (the old current stops working) and issues a new pending one; a connect with the current token
//! issues a new pending one in place of the last. So a reply lost on the way never leaves the client
//! with a token the hub has already dropped. A client logs in on one connection at a time, so a
//! login on a connection older than the device's last one was given up on, and changes nothing:
//! its new token would replace the one the client holds. Only hashes are stored.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, bail};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use super::config::write_atomic;

const MAX_NAME_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    BadCode,
    BadToken,
    /// The device has logged in on a newer connection.
    Superseded,
    /// A peer's name isn't a machine name.
    BadName,
}

impl Refusal {
    /// The `reason` of `ServerMsg::Refused`.
    pub fn as_str(self) -> &'static str {
        match self {
            Refusal::BadCode => "bad_code",
            Refusal::BadToken => "bad_token",
            Refusal::Superseded => "superseded",
            Refusal::BadName => "bad_name",
        }
    }
}

/// What a device may do, set by the code it paired with and never by the device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// Everything the protocol offers: the board, transcripts and commands.
    #[default]
    Client,
    /// Another hub: `Peer` frames and nothing else.
    Peer,
}

impl DeviceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Client => "client",
            DeviceKind::Peer => "peer",
        }
    }
}

/// A peer's name goes into file names and into the tag around its messages.
pub fn is_peer_name(name: &str) -> bool {
    (1..=MAX_NAME_CHARS).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub paired_ms: u64,
    pub last_seen_ms: u64,
    pub last_addr: String,
    /// SHA-256 of the token the client last proved it holds, as hex.
    pub current: String,
    pub pending: Option<String>,
    /// Not written: the list the device is saved in says it.
    #[serde(default, skip_serializing)]
    pub kind: DeviceKind,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    devices: Vec<Device>,
    /// A list of its own, so that a hub from before peers doesn't know their tokens: among
    /// `devices` it would take one for a client's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    peers: Vec<Device>,
}

pub struct Devices {
    devices: Vec<Device>,
    /// Pairing code to its expiry and the kind of device it makes. Memory only.
    codes: HashMap<String, (u64, DeviceKind)>,
    /// The newest connection each device logged in on. Memory only.
    logged_in_on: HashMap<String, u64>,
    closed: bool,
}

impl Default for Devices {
    fn default() -> Self {
        Devices::new()
    }
}

pub fn random_bytes<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut out = [0u8; N];
    SystemRandom::new()
        .fill(&mut out)
        .map_err(|_| anyhow::anyhow!("the system random generator failed"))?;
    Ok(out)
}

pub fn random_hex(bytes: usize) -> anyhow::Result<String> {
    let mut buf = vec![0u8; bytes];
    SystemRandom::new()
        .fill(&mut buf)
        .map_err(|_| anyhow::anyhow!("the system random generator failed"))?;
    Ok(hex(&buf))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash_token(token: &str) -> String {
    hex(digest::digest(&digest::SHA256, token.as_bytes()).as_ref())
}

/// 10 random bytes as 16 lowercase base32 characters (a-z, 2-7).
fn base32(bytes: &[u8; 10]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(16);
    let mut bits = 0u32;
    let mut have = 0;
    for &byte in bytes {
        bits = bits << 8 | u32::from(byte);
        have += 8;
        while have >= 5 {
            have -= 5;
            out.push(char::from(ALPHABET[(bits >> have & 31) as usize]));
        }
    }
    out
}

impl Devices {
    pub fn new() -> Devices {
        Devices {
            devices: Vec::new(),
            codes: HashMap::new(),
            logged_in_on: HashMap::new(),
            closed: false,
        }
    }

    /// A missing file is no devices.
    pub fn load(path: &Path) -> anyhow::Result<Devices> {
        let mut devices = Devices::new();
        match std::fs::read(path) {
            Ok(bytes) => {
                let file: File = serde_json::from_slice(&bytes)
                    .with_context(|| format!("bad {}", path.display()))?;
                devices.devices = file.devices;
                devices
                    .devices
                    .extend(file.peers.into_iter().map(|d| Device {
                        kind: DeviceKind::Peer,
                        ..d
                    }));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("can't read {}", path.display())),
        }
        Ok(devices)
    }

    /// Makes every later `save` fail, so a hub that has stopped can't write over its successor's file.
    pub fn close(&mut self) {
        self.closed = true;
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if self.closed {
            bail!("the hub has stopped");
        }
        let (peers, devices) = self
            .devices
            .iter()
            .cloned()
            .partition(|d| d.kind == DeviceKind::Peer);
        let file = serde_json::to_vec_pretty(&File { devices, peers })?;
        write_atomic(path, &file, 0o600)
    }

    pub fn list(&self) -> &[Device] {
        &self.devices
    }

    /// Puts back a list taken with `list`, after a change that couldn't be saved.
    pub fn restore(&mut self, devices: Vec<Device>) {
        self.devices = devices;
    }

    /// A one-time code and its expiry in ms. Expired codes are forgotten on the way.
    pub fn new_code(
        &mut self,
        kind: DeviceKind,
        ttl: Duration,
        now_ms: u64,
    ) -> anyhow::Result<(String, u64)> {
        self.codes.retain(|_, (expires, _)| *expires > now_ms);
        let code = base32(&random_bytes::<10>()?);
        let expires = now_ms.saturating_add(ttl.as_millis() as u64);
        self.codes.insert(code.clone(), (expires, kind));
        Ok((code, expires))
    }

    fn token() -> Result<String, Refusal> {
        // A failing system generator is not something a client can fix; treat it as a bad request.
        random_hex(32).map_err(|_| Refusal::BadToken)
    }

    /// Spends `code` (whether or not it was right in the rest) and makes a device with a first token.
    /// A peer takes the place of an earlier peer of its name. Returns (device id, token).
    pub fn pair(
        &mut self,
        code: &str,
        name: &str,
        addr: &str,
        now_ms: u64,
    ) -> Result<(String, String), Refusal> {
        let (expires, kind) = self.codes.remove(code).ok_or(Refusal::BadCode)?;
        if expires <= now_ms {
            return Err(Refusal::BadCode);
        }
        let name: String = match kind {
            DeviceKind::Client => match name.trim() {
                "" => "unnamed".to_string(),
                name => name.chars().take(MAX_NAME_CHARS).collect(),
            },
            DeviceKind::Peer if is_peer_name(name) => name.to_string(),
            DeviceKind::Peer => return Err(Refusal::BadName),
        };
        let id = random_hex(8).map_err(|_| Refusal::BadCode)?;
        let token = Self::token()?;
        if kind == DeviceKind::Peer {
            self.devices
                .retain(|d| d.kind != DeviceKind::Peer || d.name != name);
        }
        self.devices.push(Device {
            kind,
            id: id.clone(),
            name,
            paired_ms: now_ms,
            last_seen_ms: now_ms,
            last_addr: addr.to_string(),
            current: hash_token(&token),
            pending: None,
        });
        Ok((id, token))
    }

    /// Checks `token` and returns (device id, the token to use next). `connection` numbers the
    /// hub's connections in the order they were accepted.
    pub fn auth(
        &mut self,
        token: &str,
        connection: u64,
        addr: &str,
        now_ms: u64,
    ) -> Result<(String, String), Refusal> {
        let hash = hash_token(token);
        let next = Self::token()?;
        let device = self
            .devices
            .iter_mut()
            .find(|d| d.pending.as_deref() == Some(hash.as_str()) || d.current == hash)
            .ok_or(Refusal::BadToken)?;
        let newest = self.logged_in_on.entry(device.id.clone()).or_default();
        if connection < *newest {
            return Err(Refusal::Superseded);
        }
        *newest = connection;
        if device.pending.as_deref() == Some(hash.as_str()) {
            device.current = hash;
        }
        device.pending = Some(hash_token(&next));
        device.last_seen_ms = now_ms;
        device.last_addr = addr.to_string();
        Ok((device.id.clone(), next))
    }

    /// Updates when and from where a device was last seen; false for an unknown id.
    pub fn seen(&mut self, id: &str, addr: &str, now_ms: u64) -> bool {
        match self.devices.iter_mut().find(|d| d.id == id) {
            Some(device) => {
                device.last_seen_ms = now_ms;
                device.last_addr = addr.to_string();
                true
            }
            None => false,
        }
    }

    pub fn revoke(&mut self, id: &str) -> bool {
        let before = self.devices.len();
        self.devices.retain(|d| d.id != id);
        self.devices.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: Duration = Duration::from_secs(300);

    fn paired() -> (Devices, String, String) {
        let mut devices = Devices::new();
        let (code, _) = devices.new_code(DeviceKind::Client, TTL, 1000).unwrap();
        let (id, token) = devices.pair(&code, "phone", "10.0.0.2:1", 1000).unwrap();
        (devices, id, token)
    }

    #[test]
    fn a_code_is_16_base32_characters() {
        let (code, expires) = Devices::new().new_code(DeviceKind::Client, TTL, 5).unwrap();
        assert_eq!(code.len(), 16);
        assert!(code.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7')));
        assert_eq!(expires, 300_005);
        assert_eq!(base32(&[0xff; 10]), "7777777777777777");
        assert_eq!(base32(&[0; 10]), "aaaaaaaaaaaaaaaa");
    }

    #[test]
    fn a_code_works_once() {
        let mut d = Devices::new();
        let (code, _) = d.new_code(DeviceKind::Client, TTL, 0).unwrap();
        assert!(d.pair(&code, "a", "x", 1).is_ok());
        assert_eq!(d.pair(&code, "b", "x", 2).unwrap_err(), Refusal::BadCode);
        assert_eq!(d.list().len(), 1);
    }

    #[test]
    fn a_code_expires_and_a_made_up_one_fails() {
        let mut d = Devices::new();
        let (code, expires) = d.new_code(DeviceKind::Client, TTL, 0).unwrap();
        assert_eq!(
            d.pair(&code, "a", "x", expires).unwrap_err(),
            Refusal::BadCode
        );
        assert_eq!(d.pair(&code, "a", "x", 1).unwrap_err(), Refusal::BadCode);
        assert_eq!(
            d.pair("aaaaaaaaaaaaaaaa", "a", "x", 1).unwrap_err(),
            Refusal::BadCode
        );
        let (code, expires) = d.new_code(DeviceKind::Client, TTL, 10).unwrap();
        assert!(d.pair(&code, "a", "x", expires - 1).is_ok());
    }

    #[test]
    fn a_name_is_trimmed_capped_and_never_empty() {
        let mut d = Devices::new();
        for (name, want) in [
            ("  pixel  ", "pixel".to_string()),
            ("   ", "unnamed".to_string()),
            (&"x".repeat(200), "x".repeat(64)),
        ] {
            let (code, _) = d.new_code(DeviceKind::Client, TTL, 0).unwrap();
            let (id, _) = d.pair(&code, name, "a", 1).unwrap();
            let device = d.list().iter().find(|dev| dev.id == id).unwrap();
            assert_eq!(device.name, want);
        }
    }

    #[test]
    fn the_pending_token_promotes_and_kills_the_old_current() {
        let (mut d, id, t0) = paired();
        let (id1, t1) = d.auth(&t0, 2000, "a1", 2000).unwrap();
        assert_eq!(id1, id);
        // t1 is pending, t0 still current.
        let (_, t2) = d.auth(&t1, 3000, "a2", 3000).unwrap();
        // t1 is now current; t0 is dead.
        assert_eq!(
            d.auth(&t0, 4000, "a3", 4000).unwrap_err(),
            Refusal::BadToken
        );
        // Using the current t1 again issues a new pending token, replacing t2.
        assert!(d.auth(&t1, 5000, "a4", 5000).is_ok());
        assert_eq!(
            d.auth(&t2, 6000, "a5", 6000).unwrap_err(),
            Refusal::BadToken
        );
    }

    #[test]
    fn a_lost_reply_keeps_working_and_only_the_last_pending_counts() {
        let (mut d, _, t0) = paired();
        let (_, lost) = d.auth(&t0, 2000, "a", 2000).unwrap();
        let (_, kept) = d.auth(&t0, 3000, "a", 3000).unwrap();
        assert_ne!(lost, kept);
        // The reply carrying `lost` never reached the client, and `kept` replaced it.
        assert_eq!(
            d.auth(&lost, 4000, "a", 4000).unwrap_err(),
            Refusal::BadToken
        );
        assert!(d.auth(&kept, 5000, "a", 5000).is_ok());
        assert_eq!(
            d.list()[0].pending.iter().count(),
            1,
            "one pending hash at a time"
        );
    }

    #[test]
    fn a_login_on_an_older_connection_changes_nothing() {
        let (mut d, _, t0) = paired();
        let (_, t1) = d.auth(&t0, 1, "a", 2000).unwrap();
        // The client gave up on connection 2 and logged in on 3, which the hub handled first.
        let (_, t2) = d.auth(&t1, 3, "a", 3000).unwrap();
        let before = d.list().to_vec();
        assert_eq!(d.auth(&t1, 2, "a", 3001).unwrap_err(), Refusal::Superseded);
        assert_eq!(d.list(), before);
        assert!(d.auth(&t2, 4, "a", 4000).is_ok());
    }

    #[test]
    fn a_closed_list_is_not_written() {
        let (mut d, _, _) = paired();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clients.json");
        d.close();
        assert!(d.save(&path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn an_unknown_token_is_refused() {
        let (mut d, _, _) = paired();
        assert_eq!(d.auth("nope", 1, "a", 1).unwrap_err(), Refusal::BadToken);
        assert_eq!(d.auth("", 1, "a", 1).unwrap_err(), Refusal::BadToken);
    }

    #[test]
    fn revoking_kills_both_tokens() {
        let (mut d, id, t0) = paired();
        let (_, t1) = d.auth(&t0, 2000, "a", 2000).unwrap();
        assert!(d.revoke(&id));
        assert!(!d.revoke(&id));
        assert_eq!(d.auth(&t0, 3000, "a", 3000).unwrap_err(), Refusal::BadToken);
        assert_eq!(d.auth(&t1, 3000, "a", 3000).unwrap_err(), Refusal::BadToken);
        assert!(d.list().is_empty());
    }

    #[test]
    fn seen_and_auth_record_the_last_address() {
        let (mut d, id, t0) = paired();
        assert_eq!(d.list()[0].last_addr, "10.0.0.2:1");
        d.auth(&t0, 2000, "10.0.0.3:9", 2000).unwrap();
        assert_eq!(d.list()[0].last_addr, "10.0.0.3:9");
        assert_eq!(d.list()[0].last_seen_ms, 2000);
        assert!(d.seen(&id, "10.0.0.4:9", 3000));
        assert_eq!(d.list()[0].last_seen_ms, 3000);
        assert!(!d.seen("nobody", "x", 1));
    }

    #[test]
    fn the_saved_file_holds_hashes_and_loads_back_equal() {
        let (mut d, _, t0) = paired();
        let (_, t1) = d.auth(&t0, 2000, "a", 2000).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clients.json");
        d.save(&path).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&t0) && !text.contains(&t1));
        assert!(text.contains(&hash_token(&t0)) && text.contains(&hash_token(&t1)));

        let back = Devices::load(&path).unwrap();
        assert_eq!(back.list(), d.list());
        let mut back = back;
        assert!(back.auth(&t1, 3000, "a", 3000).is_ok());

        let missing = Devices::load(&dir.path().join("none.json")).unwrap();
        assert!(missing.list().is_empty());
    }

    #[test]
    fn codes_are_not_saved() {
        let mut d = Devices::new();
        let (code, _) = d.new_code(DeviceKind::Client, TTL, 0).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.json");
        d.save(&path).unwrap();
        let mut back = Devices::load(&path).unwrap();
        assert_eq!(back.pair(&code, "a", "x", 1).unwrap_err(), Refusal::BadCode);
    }

    fn pair_as(d: &mut Devices, kind: DeviceKind, name: &str) -> Result<String, Refusal> {
        let (code, _) = d.new_code(kind, TTL, 0).unwrap();
        d.pair(&code, name, "a", 1).map(|(id, _)| id)
    }

    #[test]
    fn a_device_is_of_the_kind_its_code_was_made_for() {
        let mut d = Devices::new();
        pair_as(&mut d, DeviceKind::Client, "phone").unwrap();
        pair_as(&mut d, DeviceKind::Peer, "mars").unwrap();
        let kinds: Vec<DeviceKind> = d.list().iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [DeviceKind::Client, DeviceKind::Peer]);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clients.json");
        d.save(&path).unwrap();
        assert_eq!(Devices::load(&path).unwrap().list(), d.list());
        let mut file: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        // A client is written as it was before there were kinds, and a file from then loads.
        assert!(file["devices"][0].get("kind").is_none());
        assert!(file["peers"][0].get("kind").is_none());
        file.as_object_mut().unwrap().remove("peers");
        std::fs::write(&path, file.to_string()).unwrap();
        assert_eq!(
            Devices::load(&path).unwrap().list()[0].kind,
            DeviceKind::Client
        );
    }

    #[test]
    fn a_hub_from_before_peers_does_not_know_a_peers_token() {
        // `clients.json` as the hubs before peers read and write it.
        #[derive(Serialize, Deserialize)]
        struct OldDevice {
            id: String,
            name: String,
            paired_ms: u64,
            last_seen_ms: u64,
            last_addr: String,
            current: String,
            pending: Option<String>,
        }
        #[derive(Serialize, Deserialize)]
        struct OldFile {
            devices: Vec<OldDevice>,
        }

        let mut d = Devices::new();
        let phone = pair_as(&mut d, DeviceKind::Client, "phone").unwrap();
        let (code, _) = d.new_code(DeviceKind::Peer, TTL, 0).unwrap();
        let (_, token) = d.pair(&code, "mars", "a", 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clients.json");
        d.save(&path).unwrap();

        let old: OldFile = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let ids: Vec<&str> = old.devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, [&phone]);
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let mut back = Devices::load(&path).unwrap();
        assert_eq!(back.auth(&token, 1, "a", 2).unwrap_err(), Refusal::BadToken);
    }

    #[test]
    fn a_peers_name_is_a_machine_name() {
        let mut d = Devices::new();
        for bad in ["", " mars", "my laptop", "a/b", "büro", &"x".repeat(65)] {
            assert_eq!(
                pair_as(&mut d, DeviceKind::Peer, bad).unwrap_err(),
                Refusal::BadName,
                "{bad:?}"
            );
        }
        assert!(d.list().is_empty());
        for good in ["mars", "box.local_2-a", &"x".repeat(64)] {
            pair_as(&mut d, DeviceKind::Peer, good).unwrap();
        }
    }

    #[test]
    fn a_peer_paired_again_replaces_the_old_one_and_no_client() {
        let mut d = Devices::new();
        let client = pair_as(&mut d, DeviceKind::Client, "mars").unwrap();
        let old = pair_as(&mut d, DeviceKind::Peer, "mars").unwrap();
        let other = pair_as(&mut d, DeviceKind::Peer, "venus").unwrap();
        let new = pair_as(&mut d, DeviceKind::Peer, "mars").unwrap();
        assert_ne!(old, new);
        let ids: Vec<&str> = d.list().iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, [&client, &other, &new]);
        pair_as(&mut d, DeviceKind::Client, "mars").unwrap();
        assert_eq!(d.list().len(), 4);
    }
}
