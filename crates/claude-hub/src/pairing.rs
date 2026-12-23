//! The pairing payload: what `claude-hub pair` shows as a QR code and as text, and what a client
//! parses to pair.
//!
//! It is a URI, so a phone camera can hand it to the app:
//!
//! ```text
//! claude-hub://pair?v=1&id=<hub id>&m=<machine>&fp=<fingerprint>&c=<code>&a=<address>&a=<address>...
//! ```
//!
//! - `v`: the format version, 1.
//! - `id`: the hub's id.
//! - `m`: the hub's machine name (optional when parsing).
//! - `fp`: the SHA-256 of the hub's certificate (DER) as 64 lowercase hex characters.
//! - `c`: the one-time pairing code.
//! - `a`: one per address, in priority order, as `host:port` (IPv6 as `[addr]:port`).
//! - `k`: `peer` when the code is for another hub rather than a client; left out otherwise. It only
//!   tells the dialling side what it holds: the hub keeps the kind with the code.
//!
//! Values are percent-encoded: everything but `A-Z a-z 0-9 - . _ ~` becomes `%XX` over its UTF-8
//! bytes. A parser ignores parameters it doesn't know and refuses a missing `id`, `fp`, `c` or `a`,
//! a `v` other than 1, and a malformed `fp`.

use std::fmt::{self, Write as _};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

const PREFIX: &str = "claude-hub://pair";

/// A certificate's SHA-256, written as 64 lowercase hex characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint(pub [u8; 32]);

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl FromStr for Fingerprint {
    type Err = PairingError;

    fn from_str(s: &str) -> Result<Self, PairingError> {
        let bytes = s.as_bytes();
        if bytes.len() != 64 {
            return Err(PairingError::BadFingerprint);
        }
        let digit = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let mut out = [0u8; 32];
        for (i, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
            match (digit(pair[0]), digit(pair[1])) {
                (Some(hi), Some(lo)) => out[i] = hi << 4 | lo,
                _ => return Err(PairingError::BadFingerprint),
            }
        }
        Ok(Fingerprint(out))
    }
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingError {
    NotAPairingUri,
    BadVersion,
    Missing(&'static str),
    BadFingerprint,
    BadEncoding,
}

impl fmt::Display for PairingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAPairingUri => write!(f, "not a claude-hub pairing payload"),
            Self::BadVersion => write!(f, "unsupported pairing payload version"),
            Self::Missing(name) => write!(f, "pairing payload has no `{name}`"),
            Self::BadFingerprint => write!(f, "malformed certificate fingerprint"),
            Self::BadEncoding => write!(f, "malformed percent-encoding in pairing payload"),
        }
    }
}

impl std::error::Error for PairingError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub hub_id: String,
    pub machine: String,
    /// In priority order.
    pub addresses: Vec<String>,
    pub fingerprint: Fingerprint,
    pub code: String,
    /// The code pairs another hub.
    pub peer: bool,
}

impl Pairing {
    pub fn to_uri(&self) -> String {
        let mut out = format!("{PREFIX}?v=1&id={}", encode(&self.hub_id));
        let _ = write!(
            out,
            "&m={}&fp={}&c={}",
            encode(&self.machine),
            self.fingerprint,
            encode(&self.code)
        );
        if self.peer {
            out.push_str("&k=peer");
        }
        for address in &self.addresses {
            let _ = write!(out, "&a={}", encode(address));
        }
        out
    }

    pub fn parse(text: &str) -> Result<Pairing, PairingError> {
        let query = text
            .trim()
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.strip_prefix('?'))
            .ok_or(PairingError::NotAPairingUri)?;

        let (mut version, mut id, mut machine, mut fp, mut code) = (None, None, None, None, None);
        let mut addresses = Vec::new();
        let mut kind = None;
        for part in query.split('&') {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            match key {
                "v" | "id" | "m" | "fp" | "c" | "a" | "k" => {}
                _ => continue,
            }
            let value = decode(value)?;
            match key {
                "v" => version = version.or(Some(value)),
                "id" => id = id.or(Some(value)),
                "m" => machine = machine.or(Some(value)),
                "fp" => fp = fp.or(Some(value)),
                "c" => code = code.or(Some(value)),
                "k" => kind = kind.or(Some(value)),
                _ if !value.is_empty() => addresses.push(value),
                _ => {}
            }
        }

        if version.as_deref() != Some("1") {
            return Err(PairingError::BadVersion);
        }
        let required = |value: Option<String>, name| {
            value
                .filter(|v| !v.is_empty())
                .ok_or(PairingError::Missing(name))
        };
        let hub_id = required(id, "id")?;
        let fingerprint = required(fp, "fp")?.parse()?;
        let code = required(code, "c")?;
        if addresses.is_empty() {
            return Err(PairingError::Missing("a"));
        }
        Ok(Pairing {
            hub_id,
            machine: machine.unwrap_or_default(),
            addresses,
            fingerprint,
            code,
            peer: kind.as_deref() == Some("peer"),
        })
    }
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn decode(text: &str) -> Result<String, PairingError> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).ok_or(PairingError::BadEncoding)?;
            let hex = std::str::from_utf8(hex).map_err(|_| PairingError::BadEncoding)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| PairingError::BadEncoding)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| PairingError::BadEncoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn sample() -> Pairing {
        Pairing {
            hub_id: "0123456789abcdef".into(),
            machine: "büro box & co".into(),
            addresses: vec![
                "192.168.1.5:47810".into(),
                "[fd7a:115c::1]:47810".into(),
                "box.tail1234.ts.net:47810".into(),
            ],
            fingerprint: FP.parse().unwrap(),
            code: "abcdefghijklmnop".into(),
            peer: false,
        }
    }

    #[test]
    fn a_peer_payload_says_so_and_any_other_does_not() {
        let client = sample();
        assert!(!client.to_uri().contains("&k="));
        assert!(!Pairing::parse(&client.to_uri()).unwrap().peer);
        let peer = Pairing {
            peer: true,
            ..client.clone()
        };
        assert!(peer.to_uri().contains("&k=peer&"));
        assert_eq!(Pairing::parse(&peer.to_uri()).unwrap(), peer);
        let other = format!("{}&k=tablet", client.to_uri());
        assert!(!Pairing::parse(&other).unwrap().peer);
    }

    #[test]
    fn round_trips_with_escapes_and_ipv6() {
        let pairing = sample();
        let uri = pairing.to_uri();
        assert!(uri.starts_with(
            "claude-hub://pair?v=1&id=0123456789abcdef&m=b%C3%BCro%20box%20%26%20co&"
        ));
        assert!(uri.contains("&a=%5Bfd7a%3A115c%3A%3A1%5D%3A47810"));
        assert_eq!(Pairing::parse(&uri).unwrap(), pairing);
    }

    #[test]
    fn parses_a_hand_written_uri() {
        let uri = format!(
            "claude-hub://pair?v=1&id=h1&m=my%20pc&fp={FP}&c=code1&a=10.0.0.2%3A47810&a=[::1]:1"
        );
        let pairing = Pairing::parse(&format!("  {uri}\n")).unwrap();
        assert_eq!(pairing.hub_id, "h1");
        assert_eq!(pairing.machine, "my pc");
        assert_eq!(pairing.code, "code1");
        assert_eq!(pairing.addresses, ["10.0.0.2:47810", "[::1]:1"]);
        assert_eq!(pairing.fingerprint.to_string(), FP);
    }

    #[test]
    fn ignores_unknown_parameters_and_keeps_address_order() {
        let uri =
            format!("claude-hub://pair?x=1&v=1&a=b:2&id=h&fp={FP}&future=%FF&c=c&a=a:1&a=c:3");
        let pairing = Pairing::parse(&uri).unwrap();
        assert_eq!(pairing.addresses, ["b:2", "a:1", "c:3"]);
        assert_eq!(pairing.machine, "");
    }

    #[test]
    fn refuses_what_it_should() {
        // `drop` names a parameter to leave out ("" keeps all).
        let build = |drop: &str, v: &str, fp: &str| {
            let parts = [("v", v), ("id", "h"), ("fp", fp), ("c", "c"), ("a", "a:1")];
            let query: Vec<String> = parts
                .iter()
                .filter(|(k, _)| *k != drop)
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            format!("claude-hub://pair?{}", query.join("&"))
        };
        assert!(Pairing::parse(&build("", "1", FP)).is_ok());
        for name in ["id", "fp", "c", "a"] {
            assert_eq!(
                Pairing::parse(&build(name, "1", FP)),
                Err(PairingError::Missing(name))
            );
        }
        assert_eq!(
            Pairing::parse(&build("v", "1", FP)),
            Err(PairingError::BadVersion)
        );
        assert_eq!(
            Pairing::parse(&build("", "2", FP)),
            Err(PairingError::BadVersion)
        );
        let upper = FP.to_uppercase();
        let short = &FP[..62];
        let nonhex = format!("{}zz", &FP[..62]);
        for bad in ["abc", upper.as_str(), short, nonhex.as_str()] {
            assert_eq!(
                Pairing::parse(&build("", "1", bad)),
                Err(PairingError::BadFingerprint),
                "{bad}"
            );
        }
        assert_eq!(
            Pairing::parse("https://example.com"),
            Err(PairingError::NotAPairingUri)
        );
        assert_eq!(
            Pairing::parse(&format!("{}&m=%zz", build("", "1", FP))),
            Err(PairingError::BadEncoding)
        );
    }

    #[test]
    fn fingerprint_serde_is_the_hex_string() {
        let fp: Fingerprint = FP.parse().unwrap();
        assert_eq!(serde_json::to_string(&fp).unwrap(), format!("\"{FP}\""));
        let back: Fingerprint = serde_json::from_str(&format!("\"{FP}\"")).unwrap();
        assert_eq!(back, fp);
        assert!(serde_json::from_str::<Fingerprint>("\"12\"").is_err());
    }
}
