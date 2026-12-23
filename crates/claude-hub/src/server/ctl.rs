//! What the CLI's `pair`, `clients` and `peer` need: a small client for the admin routes on the local
//! socket, the pairing QR code and the clients table.

use std::path::Path;

use anyhow::{Context, anyhow, bail};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::devices::DeviceKind;
use crate::protocol::{PeerInfo, PeerStatus};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PairReply {
    pub payload: String,
    pub code: String,
    pub expires_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ClientRow {
    pub id: String,
    pub name: String,
    /// A client when the running hub is older than peers.
    #[serde(default)]
    pub kind: DeviceKind,
    pub paired_ms: u64,
    pub last_seen_ms: u64,
    pub last_addr: String,
    pub connected: u32,
}

/// One request. A status other than 200 is an error carrying the body.
async fn request(
    socket: &Path,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> anyhow::Result<Value> {
    let (status, body) = exchange(socket, method, path, body).await?;
    if status != 200 {
        bail!("the hub answered {status}: {}", body.trim());
    }
    serde_json::from_str(&body).context("the hub's answer isn't JSON")
}

/// One request with `Connection: close`: the status and the body.
async fn exchange(
    socket: &Path,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> anyhow::Result<(u16, String)> {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: hub\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = UnixStream::connect(socket).await.with_context(|| {
        format!(
            "no hub answers on {} (is `claude-hub serve` running?)",
            socket.display()
        )
    })?;
    stream.write_all(request.as_bytes()).await?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    let text = String::from_utf8(raw).context("the hub's answer isn't text")?;
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow!("the hub's answer is cut short"))?;
    let status: u16 = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("the hub's answer has no status"))?;
    Ok((status, body.to_string()))
}

/// A peer route's answer: a refusal is the hub's own message.
async fn peer_request(socket: &Path, method: &str, body: Option<Value>) -> anyhow::Result<Value> {
    match exchange(socket, method, "/admin/peer", body).await? {
        (200, body) => serde_json::from_str(&body).context("the hub's answer isn't JSON"),
        (404, _) => bail!("the running hub doesn't know peers: restart it and try again"),
        (_, body) => bail!("{}", body.trim()),
    }
}

/// Returns the name of the machine added.
pub async fn peer_add(socket: &Path, payload: &str) -> anyhow::Result<String> {
    let reply = peer_request(socket, "POST", Some(json!({ "payload": payload }))).await?;
    serde_json::from_value(reply["peer"].clone()).context("unexpected peer answer")
}

pub async fn peers(socket: &Path) -> anyhow::Result<Vec<PeerInfo>> {
    let reply = peer_request(socket, "GET", None).await?;
    serde_json::from_value(reply["peers"].clone()).context("unexpected peers answer")
}

/// The `peer list` listing, a line per peer.
pub fn peers_lines(peers: &[PeerInfo]) -> Vec<String> {
    if peers.is_empty() {
        return vec!["no peers".to_string()];
    }
    peers
        .iter()
        .map(|p| {
            let status = match p.status {
                PeerStatus::Connected => "connected",
                PeerStatus::Unreachable => "unreachable",
                PeerStatus::Refused => "refused (pair again)",
                PeerStatus::NotPaired => "not paired",
            };
            let mut line = format!("{} {status}", p.name);
            if p.orchestrator {
                line.push_str(", orchestrator running");
            }
            if let Some(error) = &p.error {
                line.push_str(&format!(": {error}"));
            }
            line
        })
        .collect()
}

pub async fn pair(socket: &Path, ttl_s: Option<u64>, peer: bool) -> anyhow::Result<PairReply> {
    let mut body = ttl_s.map_or_else(|| json!({}), |ttl| json!({ "ttl_s": ttl }));
    if peer {
        body["peer"] = json!(true);
    }
    let reply = request(socket, "POST", "/admin/pair", Some(body)).await?;
    serde_json::from_value(reply).context("unexpected pairing answer")
}

pub async fn clients(socket: &Path) -> anyhow::Result<Vec<ClientRow>> {
    let reply = request(socket, "GET", "/admin/clients", None).await?;
    serde_json::from_value(reply["clients"].clone()).context("unexpected clients answer")
}

pub async fn revoke(socket: &Path, id: &str) -> anyhow::Result<bool> {
    let reply = request(socket, "POST", "/admin/revoke", Some(json!({ "id": id }))).await?;
    Ok(reply["revoked"].as_bool().unwrap_or(false))
}

/// The device `query` names: an exact id, a unique id prefix, or an exact name.
pub fn find_client<'a>(rows: &'a [ClientRow], query: &str) -> anyhow::Result<&'a ClientRow> {
    if let Some(row) = rows.iter().find(|r| r.id == query) {
        return Ok(row);
    }
    let by_prefix: Vec<&ClientRow> = rows.iter().filter(|r| r.id.starts_with(query)).collect();
    let by_name: Vec<&ClientRow> = rows.iter().filter(|r| r.name == query).collect();
    let matches = if by_prefix.is_empty() {
        by_name
    } else {
        by_prefix
    };
    match matches.as_slice() {
        [] => bail!("no paired device matches `{query}`"),
        [one] => Ok(one),
        many => {
            let ids: Vec<&str> = many.iter().map(|r| short(&r.id)).collect();
            bail!(
                "`{query}` matches {} devices ({}): use more of the id",
                many.len(),
                ids.join(", ")
            )
        }
    }
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn when(ms: u64, tz: &TimeZone) -> String {
    match Timestamp::from_millisecond(ms as i64) {
        Ok(ts) => ts
            .to_zoned(tz.clone())
            .strftime("%Y-%m-%d %H:%M")
            .to_string(),
        Err(_) => "-".to_string(),
    }
}

/// The `clients` listing: a header and one line per device, columns padded.
pub fn clients_table(rows: &[ClientRow], tz: &TimeZone) -> Vec<String> {
    if rows.is_empty() {
        return vec!["no paired devices".to_string()];
    }
    let mut table = vec![[
        "ID".to_string(),
        "NAME".to_string(),
        "KIND".to_string(),
        "PAIRED".to_string(),
        "LAST SEEN".to_string(),
        "LAST ADDRESS".to_string(),
        "CONNECTED".to_string(),
    ]];
    for row in rows {
        table.push([
            short(&row.id).to_string(),
            row.name.clone(),
            row.kind.as_str().to_string(),
            when(row.paired_ms, tz),
            when(row.last_seen_ms, tz),
            row.last_addr.clone(),
            if row.connected == 0 {
                "no".to_string()
            } else {
                format!("yes ({})", row.connected)
            },
        ]);
    }
    let widths: Vec<usize> = (0..7)
        .map(|c| {
            table
                .iter()
                .map(|r| r[c].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    table
        .iter()
        .map(|r| {
            let cells: Vec<String> = r
                .iter()
                .zip(&widths)
                .map(|(cell, w)| format!("{cell:<w$}"))
                .collect();
            cells.join("  ").trim_end().to_string()
        })
        .collect()
}

/// The QR code of `text` as terminal text, two modules per character row, with a quiet zone. For a
/// dark terminal: the code's dark modules are the background and its light ones are filled blocks.
pub fn qr_text(text: &str) -> anyhow::Result<String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|e| anyhow!("the payload doesn't fit a QR code: {e}"))?;
    Ok(code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .quiet_zone(true)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str, connected: u32) -> ClientRow {
        ClientRow {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Client,
            paired_ms: 1_700_000_000_000,
            last_seen_ms: 1_700_000_060_000,
            last_addr: "192.168.1.5:5555".into(),
            connected,
        }
    }

    #[test]
    fn the_table_lists_devices_with_padded_columns() {
        let rows = [
            row("0123456789abcdef", "phone", 1),
            ClientRow {
                kind: DeviceKind::Peer,
                ..row("fedcba9876543210", "a much longer name", 0)
            },
        ];
        assert_eq!(
            clients_table(&rows, &TimeZone::UTC),
            [
                "ID        NAME                KIND    PAIRED            LAST SEEN         LAST ADDRESS      CONNECTED",
                "01234567  phone               client  2023-11-14 22:13  2023-11-14 22:14  192.168.1.5:5555  yes (1)",
                "fedcba98  a much longer name  peer    2023-11-14 22:13  2023-11-14 22:14  192.168.1.5:5555  no",
            ]
        );
        assert_eq!(clients_table(&[], &TimeZone::UTC), ["no paired devices"]);
    }

    #[test]
    fn a_device_is_found_by_id_prefix_or_name() {
        let rows = [
            row("aa11111111111111", "phone", 0),
            row("aa22222222222222", "tablet", 0),
            row("bb33333333333333", "phone", 0),
        ];
        assert_eq!(
            find_client(&rows, "aa11111111111111").unwrap().name,
            "phone"
        );
        assert_eq!(find_client(&rows, "aa2").unwrap().name, "tablet");
        assert_eq!(find_client(&rows, "tablet").unwrap().id, "aa22222222222222");
        let ambiguous = find_client(&rows, "aa").unwrap_err().to_string();
        assert!(ambiguous.contains("2 devices"), "{ambiguous}");
        let twice = find_client(&rows, "phone").unwrap_err().to_string();
        assert!(twice.contains("2 devices"), "{twice}");
        assert!(find_client(&rows, "zz").is_err());
    }

    #[test]
    fn the_qr_text_is_non_empty_and_roughly_square() {
        let payload = "claude-hub://pair?v=1&id=0123456789abcdef&m=box&fp=00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff&c=abcdefghijklmnop&a=192.168.1.5%3A47810";
        let text = qr_text(payload).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let width = lines[0].chars().count();
        assert!(lines.iter().all(|l| l.chars().count() == width));
        assert!(width >= 25 && lines.len() >= 10, "{width}x{}", lines.len());
        // Each character row is two modules tall and about half as wide as tall in pixels.
        let ratio = width as f64 / (lines.len() * 2) as f64;
        assert!((0.9..1.1).contains(&ratio), "{ratio}");
        assert!(text.contains('\u{2588}') && text.contains(' '));
    }
}
