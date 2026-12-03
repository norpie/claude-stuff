//! The hub's identity: its id and its self-signed certificate, made on first start and kept in the
//! state directory.

use std::path::Path;
use std::sync::Arc;

use anyhow::Context;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::config::{ensure_private_dir, write_atomic};
use super::devices::random_hex;
use crate::pairing::Fingerprint;

pub struct HubKeys {
    /// The persistent id in the pairing payload (16 hex characters).
    pub hub_id: String,
    pub cert_der: Vec<u8>,
    pub key_der: Vec<u8>,
    /// SHA-256 of `cert_der`.
    pub fingerprint: Fingerprint,
}

pub fn fingerprint_of(cert_der: &[u8]) -> Fingerprint {
    let digest = ring::digest::digest(&ring::digest::SHA256, cert_der);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    Fingerprint(out)
}

impl HubKeys {
    /// Reads `hub-id`, `cert.der` and `key.der` from `state_dir`, making whichever is missing. A
    /// certificate and key are made together, so one without the other is replaced as a pair.
    pub fn load_or_create(state_dir: &Path, machine: &str) -> anyhow::Result<HubKeys> {
        ensure_private_dir(state_dir)?;

        let id_path = state_dir.join("hub-id");
        let hub_id = match std::fs::read_to_string(&id_path) {
            Ok(text) if is_hub_id(text.trim()) => text.trim().to_string(),
            _ => {
                let id = random_hex(8)?;
                write_atomic(&id_path, id.as_bytes(), 0o600)?;
                id
            }
        };

        let cert_path = state_dir.join("cert.der");
        let key_path = state_dir.join("key.der");
        let (cert_der, key_der) = match (std::fs::read(&cert_path), std::fs::read(&key_path)) {
            (Ok(cert), Ok(key)) if !cert.is_empty() && !key.is_empty() => (cert, key),
            _ => {
                let (cert, key) = make_certificate(machine)?;
                write_atomic(&key_path, &key, 0o600)?;
                write_atomic(&cert_path, &cert, 0o644)?;
                (cert, key)
            }
        };
        let fingerprint = fingerprint_of(&cert_der);
        Ok(HubKeys {
            hub_id,
            cert_der,
            key_der,
            fingerprint,
        })
    }

    pub fn server_config(&self) -> anyhow::Result<Arc<rustls::ServerConfig>> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .context("no usable TLS protocol version")?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(self.cert_der.clone())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_der.clone())),
            )
            .context("the stored certificate and key don't fit")?;
        Ok(Arc::new(config))
    }
}

fn is_hub_id(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A self-signed ECDSA P-256 certificate with CN `claude-hub <machine>`; returns (cert, key) DER.
fn make_certificate(machine: &str) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let key = rcgen::KeyPair::generate().context("can't make a key")?;
    let mut params = rcgen::CertificateParams::new(Vec::<String>::new())
        .context("can't make certificate parameters")?;
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, format!("claude-hub {machine}"));
    let cert = params
        .self_signed(&key)
        .context("can't sign the certificate")?;
    Ok((cert.der().to_vec(), key.serialize_der()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn keys_are_made_once_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let first = HubKeys::load_or_create(&state, "box").unwrap();
        let second = HubKeys::load_or_create(&state, "other-name").unwrap();
        assert_eq!(first.hub_id, second.hub_id);
        assert_eq!(first.hub_id.len(), 16);
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_eq!(first.cert_der, second.cert_der);
        assert_eq!(first.key_der, second.key_der);
    }

    #[test]
    fn the_fingerprint_is_the_sha256_of_cert_der() {
        let dir = tempfile::tempdir().unwrap();
        let keys = HubKeys::load_or_create(dir.path(), "box").unwrap();
        let on_disk = std::fs::read(dir.path().join("cert.der")).unwrap();
        assert_eq!(on_disk, keys.cert_der);
        let digest = ring::digest::digest(&ring::digest::SHA256, &on_disk);
        assert_eq!(keys.fingerprint.0.as_slice(), digest.as_ref());
        assert_eq!(keys.fingerprint.to_string().len(), 64);
    }

    #[test]
    fn the_key_file_is_private_and_a_server_config_builds() {
        let dir = tempfile::tempdir().unwrap();
        let keys = HubKeys::load_or_create(dir.path(), "box").unwrap();
        let mode = |name: &str| {
            std::fs::metadata(dir.path().join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("key.der"), 0o600);
        assert_eq!(mode("hub-id"), 0o600);
        keys.server_config().unwrap();
    }

    #[test]
    fn different_dirs_give_different_identities() {
        let a = HubKeys::load_or_create(tempfile::tempdir().unwrap().path(), "box").unwrap();
        let b = HubKeys::load_or_create(tempfile::tempdir().unwrap().path(), "box").unwrap();
        assert_ne!(a.hub_id, b.hub_id);
        assert_ne!(a.fingerprint, b.fingerprint);
    }
}
