//! The admin routes on the local socket: `pair`, `clients`, `revoke` and `peer`. The daemon owns all
//! credential state; the CLI only asks.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State as AxumState;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

use super::devices::DeviceKind;
use super::{ApiError, Shared, now_ms, parse, peers, short};
use crate::pairing::Pairing;

#[derive(Deserialize, Default)]
struct PairRequest {
    ttl_s: Option<u64>,
    /// The code is for another hub.
    #[serde(default)]
    peer: bool,
}

#[derive(Deserialize)]
struct RevokeRequest {
    id: String,
}

#[derive(Deserialize)]
struct PeerAddRequest {
    payload: String,
}

pub(super) async fn peer_add(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let request: PeerAddRequest = parse(&body)?;
    match peers::add(&sh, &request.payload).await {
        Ok(name) => Ok(Json(json!({ "peer": name }))),
        Err(e) => Err((StatusCode::CONFLICT, e.to_string())),
    }
}

pub(super) async fn peer_list(AxumState(sh): AxumState<Arc<Shared>>) -> Json<Value> {
    Json(json!({ "peers": peers::list(&sh) }))
}

fn failed(e: impl std::fmt::Display) -> ApiError {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

pub(super) async fn pair(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let request: PairRequest = if body.is_empty() {
        PairRequest::default()
    } else {
        parse(&body)?
    };
    let ttl = request.ttl_s.map_or(sh.pair_ttl, Duration::from_secs);
    let addresses = sh.refresh_addresses().await;
    if addresses.is_empty() {
        return Err((
            StatusCode::CONFLICT,
            "no address to put in the payload: pass --address".to_string(),
        ));
    }
    let kind = if request.peer {
        DeviceKind::Peer
    } else {
        DeviceKind::Client
    };
    let (code, expires_ms) = sh.devices().new_code(kind, ttl, now_ms()).map_err(failed)?;
    let pairing = Pairing {
        hub_id: sh.hub.hub_id.clone(),
        machine: sh.hub.machine.clone(),
        addresses,
        fingerprint: sh.fingerprint,
        code: code.clone(),
        peer: request.peer,
    };
    Ok(Json(json!({
        "payload": pairing.to_uri(),
        "code": code,
        "expires_ms": expires_ms,
    })))
}

pub(super) async fn clients(AxumState(sh): AxumState<Arc<Shared>>) -> Json<Value> {
    let connected = sh.connected().clone();
    let clients: Vec<Value> = sh
        .devices()
        .list()
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "kind": d.kind,
                "paired_ms": d.paired_ms,
                "last_seen_ms": d.last_seen_ms,
                "last_addr": d.last_addr,
                "connected": connected.get(&d.id).copied().unwrap_or(0),
            })
        })
        .collect();
    Json(json!({ "clients": clients }))
}

pub(super) async fn revoke(
    AxumState(sh): AxumState<Arc<Shared>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let request: RevokeRequest = parse(&body)?;
    let (revoked, saved) = {
        let mut devices = sh.devices();
        let revoked = devices.revoke(&request.id);
        let saved = if revoked {
            devices.save(&sh.devices_path)
        } else {
            Ok(())
        };
        (revoked, saved)
    };
    if revoked {
        // Open connections must end even when the file couldn't be written.
        let _ = sh.revoked.send(request.id.clone());
        eprintln!("revoked {}", short(&request.id));
    }
    saved.map_err(failed)?;
    Ok(Json(json!({ "revoked": revoked })))
}
