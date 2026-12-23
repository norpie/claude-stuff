//! The client side of the hub protocol: pinned TLS, address racing, pairing, token rotation and
//! reconnecting with catch-up. Nothing here needs the `server` feature.

use std::collections::VecDeque;
use std::future::Future;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use futures_util::stream::FuturesUnordered;
use futures_util::{SinkExt, StreamExt};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};
use serde::{Deserialize, Serialize};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::pairing::{Fingerprint, Pairing};
use crate::protocol::{ClientMsg, HubInfo, Resume, ServerMsg};

pub const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);
pub const STAGGER: Duration = Duration::from_millis(300);
pub const GRACE: Duration = Duration::from_millis(300);
const FIRST_REPLY_TIMEOUT: Duration = Duration::from_secs(10);
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
/// A connected client pings after this long without hearing from the hub...
pub const PING_AFTER: Duration = Duration::from_secs(10);
/// ...and counts the connection dead when nothing at all arrives this long after the ping.
pub const PONG_WAIT: Duration = Duration::from_secs(15);

/// Above tungstenite's 16 MiB frame default, so a hub's large snapshot is slow rather than refused.
pub const MAX_MESSAGE: usize = 64 << 20;

pub type Ws = WebSocketStream<TlsStream<TcpStream>>;

pub fn fingerprint_of(cert_der: &[u8]) -> Fingerprint {
    let digest = ring::digest::digest(&ring::digest::SHA256, cert_der);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    Fingerprint(out)
}

/// Accepts exactly one certificate, by the SHA-256 of its DER. Names, issuers and dates are not
/// looked at, but the handshake signatures are checked, so the peer must hold the certificate's key.
#[derive(Debug)]
pub struct PinnedVerifier {
    fingerprint: Fingerprint,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinnedVerifier {
    pub fn new(fingerprint: Fingerprint) -> PinnedVerifier {
        PinnedVerifier {
            fingerprint,
            algorithms: rustls::crypto::ring::default_provider().signature_verification_algorithms,
        }
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if fingerprint_of(end_entity.as_ref()) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// A TLS client configuration that trusts only `fingerprint`, with ring as the crypto provider.
pub fn client_config(fingerprint: Fingerprint) -> anyhow::Result<Arc<rustls::ClientConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .context("no usable TLS protocol version")?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedVerifier::new(fingerprint)))
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// Tries `addresses` in priority order, starting the next every `stagger` while none has connected.
/// A success is taken at once when every earlier address has failed; otherwise it waits up to `grace`
/// more for an earlier one, then takes the earliest success. The attempts that lose are dropped.
/// With no success, returns every error in address order.
pub async fn race<T, E, F, Fut>(
    addresses: &[String],
    stagger: Duration,
    grace: Duration,
    connect: F,
) -> Result<(String, T), Vec<(String, E)>>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let n = addresses.len();
    let mut running = FuturesUnordered::new();
    let mut started = 0;
    let mut failed = vec![false; n];
    let mut errors: Vec<(usize, E)> = Vec::new();
    let mut best: Option<(usize, T)> = None;
    let mut next_start = Instant::now();
    let mut deadline: Option<Instant> = None;

    loop {
        if let Some((index, _)) = &best
            && failed[..*index].iter().all(|f| *f)
        {
            break;
        }
        if best.is_none() && started == n && running.is_empty() {
            errors.sort_by_key(|(i, _)| *i);
            return Err(errors
                .into_iter()
                .map(|(i, e)| (addresses[i].clone(), e))
                .collect());
        }

        let start_due = best.is_none() && started < n;
        if start_due && running.is_empty() {
            next_start = Instant::now();
        }
        tokio::select! {
            () = tokio::time::sleep_until(next_start), if start_due => {
                let index = started;
                let attempt = connect(addresses[index].clone());
                running.push(async move { (index, attempt.await) });
                started += 1;
                next_start = Instant::now() + stagger;
            }
            Some((index, result)) = running.next() => match result {
                Ok(value) => {
                    if best.as_ref().is_none_or(|(b, _)| index < *b) {
                        best = Some((index, value));
                    }
                    deadline.get_or_insert_with(|| Instant::now() + grace);
                }
                Err(error) => {
                    failed[index] = true;
                    errors.push((index, error));
                }
            },
            () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => break,
        }
    }
    let (index, value) = best.expect("the loop only ends with a success");
    Ok((addresses[index].clone(), value))
}

fn host_of(address: &str) -> &str {
    if let Some(rest) = address.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    address.rsplit_once(':').map_or(address, |(host, _)| host)
}

/// TCP, pinned TLS and the WebSocket upgrade to `wss://<address>/ws`, within [`ATTEMPT_TIMEOUT`].
pub async fn connect_one(address: &str, fingerprint: Fingerprint) -> anyhow::Result<Ws> {
    let attempt = async {
        let tcp = TcpStream::connect(address).await.context("connect")?;
        tcp.set_nodelay(true).ok();
        let name = ServerName::try_from(host_of(address).to_string())
            .map_err(|e| anyhow!("bad host in {address}: {e}"))?;
        let tls = TlsConnector::from(client_config(fingerprint)?)
            .connect(name, tcp)
            .await
            .context("TLS handshake")?;
        let config = WebSocketConfig::default()
            .max_frame_size(Some(MAX_MESSAGE))
            .max_message_size(Some(MAX_MESSAGE));
        let (ws, _) = tokio_tungstenite::client_async_with_config(
            format!("wss://{address}/ws"),
            tls,
            Some(config),
        )
        .await
        .context("WebSocket upgrade")?;
        anyhow::Ok(ws)
    };
    tokio::time::timeout(ATTEMPT_TIMEOUT, attempt)
        .await
        .map_err(|_| anyhow!("timed out"))?
}

async fn race_connect(
    addresses: &[String],
    fingerprint: Fingerprint,
) -> anyhow::Result<(String, Ws)> {
    race(addresses, STAGGER, GRACE, |address| async move {
        connect_one(&address, fingerprint).await
    })
    .await
    .map_err(|errors| {
        let list: Vec<String> = errors.iter().map(|(a, e)| format!("{a}: {e:#}")).collect();
        anyhow!("no address answered ({})", list.join("; "))
    })
}

/// What a device keeps between runs to reach and trust its hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub hub_id: String,
    pub machine: String,
    /// In priority order.
    pub addresses: Vec<String>,
    pub fingerprint: Fingerprint,
    pub device_id: String,
    pub token: String,
}

impl Credentials {
    pub fn load(path: &Path) -> anyhow::Result<Credentials> {
        let bytes =
            std::fs::read(path).with_context(|| format!("can't read {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("bad {}", path.display()))
    }

    /// Temp file in the same directory, fsync, rename; mode 0600.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let name = path
            .file_name()
            .context("path has no file name")?
            .to_string_lossy();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("can't create {}", dir.display()))?;
        }
        let tmp = path.with_file_name(format!(".{name}.tmp"));
        let bytes = serde_json::to_vec_pretty(self)?;
        let result = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            std::fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result.with_context(|| format!("can't write {}", path.display()))
    }
}

/// The list to save after a login: the hub's, in its order, with the address this connection used
/// added last when the hub didn't name it. An empty list from the hub (an older hub, or one that
/// found no address) changes nothing.
pub fn updated_addresses(saved: &[String], from_hub: &[String], used: &str) -> Vec<String> {
    if from_hub.is_empty() {
        return saved.to_vec();
    }
    let mut out = from_hub.to_vec();
    if !out.iter().any(|a| a == used) {
        out.push(used.to_string());
    }
    out
}

/// An open, authenticated connection: what `pair` leaves behind.
pub struct Connection {
    pub ws: Ws,
    pub address: String,
    pub hub: HubInfo,
}

async fn send(ws: &mut Ws, msg: &ClientMsg) -> anyhow::Result<()> {
    let text = serde_json::to_string(msg)?;
    ws.send(Message::text(text)).await.context("send")
}

/// The next message from the hub, `None` when the connection ended.
async fn receive(ws: &mut Ws) -> anyhow::Result<Option<ServerMsg>> {
    while let Some(frame) = ws.next().await {
        match frame.context("receive")? {
            Message::Text(text) => {
                if let Ok(msg) = serde_json::from_str::<ServerMsg>(text.as_str()) {
                    return Ok(Some(msg));
                }
            }
            Message::Close(_) => return Ok(None),
            _ => {}
        }
    }
    Ok(None)
}

async fn first_reply(ws: &mut Ws) -> anyhow::Result<ServerMsg> {
    match tokio::time::timeout(FIRST_REPLY_TIMEOUT, receive(ws)).await {
        Err(_) => bail!("the hub didn't answer"),
        Ok(Err(e)) => Err(e),
        Ok(Ok(None)) => bail!("the hub closed the connection"),
        Ok(Ok(Some(msg))) => Ok(msg),
    }
}

/// Pairs with the hub in `pairing` under the device name `name`. Returns the credentials to keep
/// (save them before anything else) and the open connection.
pub async fn pair(pairing: &Pairing, name: &str) -> anyhow::Result<(Credentials, Connection)> {
    let (address, mut ws) = race_connect(&pairing.addresses, pairing.fingerprint).await?;
    send(
        &mut ws,
        &ClientMsg::Pair {
            code: pairing.code.clone(),
            name: name.to_string(),
        },
    )
    .await?;
    match first_reply(&mut ws).await? {
        ServerMsg::Welcome {
            device_id,
            token,
            hub,
            ..
        } => {
            let credentials = Credentials {
                hub_id: pairing.hub_id.clone(),
                machine: pairing.machine.clone(),
                addresses: pairing.addresses.clone(),
                fingerprint: pairing.fingerprint,
                device_id,
                token,
            };
            Ok((credentials, Connection { ws, address, hub }))
        }
        ServerMsg::Refused { reason } => bail!("the hub refused the pairing: {reason}"),
        _ => bail!("unexpected answer to the pairing"),
    }
}

#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Update {
    Connected {
        address: String,
    },
    Message(ServerMsg),
    Disconnected {
        error: String,
        retry_in: Duration,
    },
    /// Final: `next` keeps returning it.
    Refused {
        reason: String,
    },
}

type SaveFn = Box<dyn FnMut(&Credentials) -> anyhow::Result<()> + Send>;

/// A connection that keeps itself up: it races the addresses, authenticates, saves each new token
/// and the hub's current addresses before passing anything on, and reconnects with the last event
/// number it saw. While `next` is being awaited on an open connection it pings a quiet hub and
/// drops a connection that stays silent; nothing runs between calls or while disconnected.
pub struct Client {
    credentials: Credentials,
    save: SaveFn,
    ws: Option<Ws>,
    /// When the last frame of any kind arrived, and when the ping sent since then went out.
    heard: Instant,
    pinged: Option<Instant>,
    ping_after: Duration,
    pong_wait: Duration,
    run_id: Option<String>,
    seq: Option<u64>,
    queue: VecDeque<Update>,
    wait: Option<Duration>,
    backoff: Duration,
    refused: Option<String>,
    outbox: mpsc::UnboundedSender<ClientMsg>,
    outgoing: mpsc::UnboundedReceiver<ClientMsg>,
}

impl Client {
    pub fn new(
        credentials: Credentials,
        save: impl FnMut(&Credentials) -> anyhow::Result<()> + Send + 'static,
    ) -> Client {
        let (outbox, outgoing) = mpsc::unbounded_channel();
        Client {
            credentials,
            save: Box::new(save),
            ws: None,
            heard: Instant::now(),
            pinged: None,
            ping_after: PING_AFTER,
            pong_wait: PONG_WAIT,
            run_id: None,
            seq: None,
            queue: VecDeque::new(),
            wait: None,
            backoff: BACKOFF_START,
            refused: None,
            outbox,
            outgoing,
        }
    }

    /// A client that starts on the connection `pair` made.
    pub fn with_connection(
        credentials: Credentials,
        connection: Connection,
        save: impl FnMut(&Credentials) -> anyhow::Result<()> + Send + 'static,
    ) -> Client {
        let mut client = Client::new(credentials, save);
        client.run_id = Some(connection.hub.run_id);
        client.ws = Some(connection.ws);
        client.heard = Instant::now();
        client.queue.push_back(Update::Connected {
            address: connection.address,
        });
        client
    }

    pub fn credentials(&self) -> &Credentials {
        &self.credentials
    }

    /// Replaces [`PING_AFTER`] and [`PONG_WAIT`].
    pub fn set_keepalive(&mut self, ping_after: Duration, pong_wait: Duration) {
        self.ping_after = ping_after;
        self.pong_wait = pong_wait;
    }

    /// A sender for messages to the hub, such as `ClientMsg::Answer`. They go out while `next` is
    /// waiting on a connection; ones sent while disconnected wait for the next connection.
    pub fn outbox(&self) -> mpsc::UnboundedSender<ClientMsg> {
        self.outbox.clone()
    }

    /// Drops the connection now; the next `next` reconnects without waiting.
    pub fn disconnect(&mut self) {
        self.ws = None;
        self.wait = None;
        self.queue.clear();
    }

    /// Forgets the messages from [`Client::outbox`] that haven't gone out, for a sender that has
    /// already counted them as failed.
    pub fn clear_outbox(&mut self) {
        while self.outgoing.try_recv().is_ok() {}
    }

    fn lost(&mut self, error: impl Into<String>) -> Update {
        self.ws = None;
        self.queue.clear();
        let retry_in = self.backoff;
        self.wait = Some(retry_in);
        self.backoff = (self.backoff * 2).min(BACKOFF_MAX);
        Update::Disconnected {
            error: error.into(),
            retry_in,
        }
    }

    fn refuse(&mut self, reason: String) -> Update {
        self.ws = None;
        self.queue.clear();
        self.refused = Some(reason.clone());
        Update::Refused { reason }
    }

    fn note(&mut self, msg: &ServerMsg) {
        match msg {
            ServerMsg::Snapshot { hub, seq, .. } => {
                self.run_id = Some(hub.run_id.clone());
                self.seq = Some(*seq);
            }
            ServerMsg::Resumed { from_seq, .. } => self.seq = Some(*from_seq),
            ServerMsg::Event { seq, .. } => self.seq = Some(*seq),
            ServerMsg::Welcome { .. }
            | ServerMsg::Refused { .. }
            | ServerMsg::AnswerResult { .. }
            | ServerMsg::Command(_)
            | ServerMsg::History(_)
            | ServerMsg::Roots(_)
            | ServerMsg::Folder(_)
            | ServerMsg::FolderCreated(_)
            | ServerMsg::Start(_)
            | ServerMsg::Projects(_)
            | ServerMsg::ProjectSessions(_)
            | ServerMsg::SlashCommands(_)
            | ServerMsg::Image(_)
            | ServerMsg::QueueFile(_)
            | ServerMsg::Watching { .. }
            | ServerMsg::Queue(_)
            | ServerMsg::QueueChanged { .. }
            | ServerMsg::QueueResult { .. }
            | ServerMsg::GitLog(_)
            | ServerMsg::GitCommit(_)
            | ServerMsg::GitStatus(_)
            | ServerMsg::GitDiff(_)
            | ServerMsg::Usage(_)
            | ServerMsg::Locks(_)
            | ServerMsg::Peer { .. } => {}
        }
    }

    async fn connect(&mut self) -> Update {
        if let Some(delay) = self.wait.take() {
            tokio::time::sleep(delay).await;
        }
        let creds = &self.credentials;
        let (address, mut ws) = match race_connect(&creds.addresses, creds.fingerprint).await {
            Ok(connected) => connected,
            Err(e) => return self.lost(format!("{e:#}")),
        };
        let resume = self
            .run_id
            .clone()
            .zip(self.seq)
            .map(|(run_id, seq)| Resume { run_id, seq });
        let auth = ClientMsg::Auth {
            token: creds.token.clone(),
            resume,
        };
        if let Err(e) = send(&mut ws, &auth).await {
            return self.lost(format!("{e:#}"));
        }
        let welcome = match first_reply(&mut ws).await {
            Ok(ServerMsg::Refused { reason }) => return self.refuse(reason),
            Ok(welcome @ ServerMsg::Welcome { .. }) => welcome,
            Ok(_) => return self.lost("unexpected answer to the login"),
            Err(e) => return self.lost(format!("{e:#}")),
        };
        let ServerMsg::Welcome {
            device_id,
            token,
            hub,
            addresses,
        } = &welcome
        else {
            unreachable!("matched above");
        };
        let mut updated = self.credentials.clone();
        updated.device_id = device_id.clone();
        updated.token = token.clone();
        updated.addresses = updated_addresses(&updated.addresses, addresses, &address);
        if let Err(e) = (self.save)(&updated) {
            return self.lost(format!("can't save the new token: {e:#}"));
        }
        self.credentials = updated;
        if self.run_id.as_deref() != Some(hub.run_id.as_str()) {
            self.seq = None;
        }
        self.run_id = Some(hub.run_id.clone());
        self.backoff = BACKOFF_START;
        self.ws = Some(ws);
        self.heard = Instant::now();
        self.pinged = None;
        self.queue.push_back(Update::Message(welcome));
        Update::Connected { address }
    }

    pub async fn next(&mut self) -> Update {
        if let Some(reason) = &self.refused {
            return Update::Refused {
                reason: reason.clone(),
            };
        }
        if let Some(update) = self.queue.pop_front() {
            return update;
        }
        let Some(ws) = self.ws.as_mut() else {
            return self.connect().await;
        };
        let received = loop {
            let timer = match self.pinged {
                Some(at) => at + self.pong_wait,
                None => self.heard + self.ping_after,
            };
            tokio::select! {
                // First, so frames that arrived while nobody was polling count before the timer.
                biased;
                frame = ws.next() => {
                    self.heard = Instant::now();
                    self.pinged = None;
                    match frame {
                        None => break Ok(None),
                        Some(Err(e)) => break Err(anyhow::Error::new(e).context("receive")),
                        Some(Ok(Message::Close(_))) => break Ok(None),
                        Some(Ok(Message::Text(text))) => {
                            if let Ok(msg) = serde_json::from_str::<ServerMsg>(text.as_str()) {
                                break Ok(Some(msg));
                            }
                        }
                        Some(Ok(_)) => {}
                    }
                }
                Some(message) = self.outgoing.recv() => {
                    if let Err(e) = send(ws, &message).await {
                        return self.lost(format!("{e:#}"));
                    }
                }
                () = tokio::time::sleep_until(timer) => {
                    if self.pinged.is_some() {
                        return self.lost("the hub stopped answering");
                    }
                    if let Err(e) = ws.send(Message::Ping(Vec::new().into())).await {
                        return self.lost(format!("ping: {e:#}"));
                    }
                    self.pinged = Some(Instant::now());
                }
            }
        };
        match received {
            Ok(Some(ServerMsg::Refused { reason })) => self.refuse(reason),
            Ok(Some(msg)) => {
                self.note(&msg);
                Update::Message(msg)
            }
            Ok(None) => self.lost("the hub closed the connection"),
            Err(e) => self.lost(format!("{e:#}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;

    // ---- race, with fake connectors and paused time ----

    fn addrs(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    /// A connector where each address answers after a delay with a result.
    fn fake(
        script: Vec<(&'static str, u64, bool)>,
    ) -> impl Fn(String) -> std::pin::Pin<Box<dyn Future<Output = Result<String, String>>>> {
        move |address: String| {
            let entry = script.iter().find(|(a, _, _)| *a == address).copied();
            Box::pin(async move {
                let (_, ms, ok) = entry.expect("unknown address");
                if ms == u64::MAX {
                    std::future::pending::<()>().await;
                }
                tokio::time::sleep(Duration::from_millis(ms)).await;
                if ok {
                    Ok(format!("conn-{address}"))
                } else {
                    Err(format!("err-{address}"))
                }
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_wins_when_it_answers() {
        let connect = fake(vec![("a", 10, true), ("b", 0, true)]);
        let (address, value) = race(&addrs(&["a", "b"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!((address.as_str(), value.as_str()), ("a", "conn-a"));
    }

    #[tokio::test(start_paused = true)]
    async fn the_second_is_taken_when_the_first_hangs() {
        let start = Instant::now();
        let connect = fake(vec![("a", u64::MAX, true), ("b", 50, true)]);
        let (address, _) = race(&addrs(&["a", "b"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!(address, "b");
        // b started at 300 ms, answered at 350, and the grace for a ran to 650.
        assert_eq!(start.elapsed(), Duration::from_millis(650));
    }

    #[tokio::test(start_paused = true)]
    async fn a_success_is_taken_at_once_when_the_earlier_ones_failed() {
        let start = Instant::now();
        // a fails at 100 and b starts then (nothing was running); c starts at 400 and answers
        // first; b answers at 450 and, with a failed, is taken at once.
        let connect = fake(vec![("a", 100, false), ("b", 350, true), ("c", 0, true)]);
        let (address, _) = race(&addrs(&["a", "b", "c"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!(address, "b");
        assert_eq!(start.elapsed(), Duration::from_millis(450));
    }

    #[tokio::test(start_paused = true)]
    async fn the_next_address_starts_at_once_when_every_started_one_has_failed() {
        let start = Instant::now();
        let connect = fake(vec![("a", 10, false), ("b", 5, true)]);
        let (address, _) = race(&addrs(&["a", "b"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!(address, "b");
        assert_eq!(start.elapsed(), Duration::from_millis(15));

        // With one still running, the stagger applies.
        let start = Instant::now();
        let connect = fake(vec![
            ("a", u64::MAX, true),
            ("b", 10, false),
            ("c", 0, true),
        ]);
        let (address, _) = race(&addrs(&["a", "b", "c"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!(address, "c");
        // b starts at 300 and fails at 310; a still runs, so c waits for its stagger (600),
        // answers at once, and the grace for the hung a ends at 900.
        assert_eq!(start.elapsed(), Duration::from_millis(900));
    }

    #[tokio::test(start_paused = true)]
    async fn the_earliest_success_wins_within_the_grace() {
        let start = Instant::now();
        // b answers at 300, a at 500: inside b's grace (to 600), so a is kept.
        let connect = fake(vec![("a", 500, true), ("b", 0, true)]);
        let (address, _) = race(&addrs(&["a", "b"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!(address, "a");
        assert_eq!(start.elapsed(), Duration::from_millis(500));
    }

    #[tokio::test(start_paused = true)]
    async fn a_later_success_is_not_waited_for_past_the_grace() {
        let start = Instant::now();
        let connect = fake(vec![("a", 700, true), ("b", 0, true)]);
        let (address, _) = race(&addrs(&["a", "b"]), STAGGER, GRACE, connect)
            .await
            .unwrap();
        assert_eq!(address, "b");
        assert_eq!(start.elapsed(), Duration::from_millis(600));
    }

    #[tokio::test(start_paused = true)]
    async fn when_all_fail_every_error_comes_back_in_order() {
        let connect = fake(vec![("a", 900, false), ("b", 0, false), ("c", 5, false)]);
        let errors = race(&addrs(&["a", "b", "c"]), STAGGER, GRACE, connect)
            .await
            .unwrap_err();
        assert_eq!(
            errors,
            [
                ("a".to_string(), "err-a".to_string()),
                ("b".to_string(), "err-b".to_string()),
                ("c".to_string(), "err-c".to_string()),
            ]
        );
        let none: Result<(String, String), _> = race(&[], STAGGER, GRACE, fake(vec![])).await;
        assert!(none.unwrap_err().is_empty());
    }

    // ---- the verifier, against loopback TLS servers ----

    struct TestCert {
        der: Vec<u8>,
        key: Vec<u8>,
    }

    fn cert(name: &str) -> TestCert {
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec![name.to_string()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        TestCert {
            der: cert.der().to_vec(),
            key: key.serialize_der(),
        }
    }

    fn acceptor(cert: &TestCert) -> TlsAcceptor {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(cert.der.clone())],
                rustls::pki_types::PrivateKeyDer::Pkcs8(
                    rustls::pki_types::PrivatePkcs8KeyDer::from(cert.key.clone()),
                ),
            )
            .unwrap();
        TlsAcceptor::from(Arc::new(config))
    }

    /// Accepts WebSocket connections over TLS and hands each to `handle`.
    async fn serve_ws<F, Fut>(cert: &TestCert, handle: F) -> String
    where
        F: Fn(
                tokio_tungstenite::WebSocketStream<tokio_rustls::server::TlsStream<TcpStream>>,
            ) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let acceptor = acceptor(cert);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let Ok(tls) = acceptor.accept(tcp).await else {
                    continue;
                };
                if let Ok(ws) = tokio_tungstenite::accept_async(tls).await {
                    handle(ws).await;
                }
            }
        });
        address
    }

    #[tokio::test]
    async fn the_pinned_certificate_connects_even_under_another_name() {
        let hub = cert("some-other-name.example");
        let address = serve_ws(&hub, |_ws| async {}).await;
        connect_one(&address, fingerprint_of(&hub.der))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn another_certificate_is_refused() {
        let hub = cert("localhost");
        let other = cert("localhost");
        let address = serve_ws(&hub, |_ws| async {}).await;
        let Err(error) = connect_one(&address, fingerprint_of(&other.der)).await else {
            panic!("a different certificate must be refused");
        };
        assert!(format!("{error:#}").contains("TLS handshake"), "{error:#}");
    }

    // ---- credentials ----

    fn credentials() -> Credentials {
        Credentials {
            hub_id: "h".into(),
            machine: "box".into(),
            addresses: vec!["10.0.0.2:47810".into()],
            fingerprint: Fingerprint([7; 32]),
            device_id: "d".into(),
            token: "t0".into(),
        }
    }

    #[test]
    fn credentials_round_trip_with_mode_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/creds.json");
        credentials().save(&path).unwrap();
        let mut again = credentials();
        again.token = "t1".into();
        again.save(&path).unwrap();
        assert_eq!(Credentials::load(&path).unwrap(), again);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }

    // ---- the client, against a fake hub ----

    fn hub_info(run_id: &str) -> HubInfo {
        HubInfo {
            machine: "box".into(),
            hub_id: "h".into(),
            run_id: run_id.into(),
            started_ms: 0,
            version: "0".into(),
            features: Vec::new(),
        }
    }

    #[tokio::test]
    async fn the_client_saves_each_token_first_and_resumes_with_the_last_seq() {
        let hub = cert("localhost");
        let logins: Arc<Mutex<Vec<ClientMsg>>> = Arc::default();
        let seen = logins.clone();
        let address = serve_ws(&hub, move |mut ws| {
            let seen = seen.clone();
            async move {
                let Ok(Some(Message::Text(text))) = ws.next().await.transpose() else {
                    return;
                };
                let login: ClientMsg = serde_json::from_str(text.as_str()).unwrap();
                let n = {
                    let mut seen = seen.lock().unwrap();
                    seen.push(login);
                    seen.len()
                };
                let reply = ServerMsg::Welcome {
                    device_id: "d".into(),
                    token: format!("t{n}"),
                    hub: hub_info("run-1"),
                    addresses: Vec::new(),
                };
                let event = ServerMsg::Event {
                    seq: 5 + n as u64,
                    event: crate::protocol::Event::SessionRemoved {
                        session_id: "s".into(),
                    },
                };
                for msg in [reply, event] {
                    let text = serde_json::to_string(&msg).unwrap();
                    ws.send(Message::text(text)).await.unwrap();
                }
                // Keep the connection open until the client drops it.
                while ws.next().await.is_some() {}
            }
        })
        .await;

        let saved: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = saved.clone();
        let mut creds = credentials();
        creds.addresses = vec![address];
        creds.fingerprint = fingerprint_of(&hub.der);
        let mut client = Client::new(creds, move |c| {
            log.lock().unwrap().push(c.token.clone());
            Ok(())
        });

        assert!(matches!(client.next().await, Update::Connected { .. }));
        assert_eq!(
            *saved.lock().unwrap(),
            ["t1"],
            "saved before Welcome is passed on"
        );
        assert!(matches!(
            client.next().await,
            Update::Message(ServerMsg::Welcome { .. })
        ));
        assert!(matches!(
            client.next().await,
            Update::Message(ServerMsg::Event { seq: 6, .. })
        ));
        client.disconnect();
        assert!(matches!(client.next().await, Update::Connected { .. }));
        assert_eq!(*saved.lock().unwrap(), ["t1", "t2"]);
        assert_eq!(client.credentials().token, "t2");

        let logins = logins.lock().unwrap();
        assert_eq!(
            logins[0],
            ClientMsg::Auth {
                token: "t0".into(),
                resume: None
            }
        );
        assert_eq!(
            logins[1],
            ClientMsg::Auth {
                token: "t1".into(),
                resume: Some(Resume {
                    run_id: "run-1".into(),
                    seq: 6
                })
            }
        );
    }

    #[tokio::test]
    async fn a_failed_save_is_a_disconnect_and_a_refusal_is_final() {
        let hub = cert("localhost");
        let address = serve_ws(&hub, |mut ws| async move {
            let _ = ws.next().await;
            let msg = ServerMsg::Refused {
                reason: "revoked".into(),
            };
            let _ = ws
                .send(Message::text(serde_json::to_string(&msg).unwrap()))
                .await;
        })
        .await;
        let mut creds = credentials();
        creds.addresses = vec![address];
        creds.fingerprint = fingerprint_of(&hub.der);
        let mut client = Client::new(creds, |_| Ok(()));
        for _ in 0..2 {
            assert_eq!(
                client.next().await,
                Update::Refused {
                    reason: "revoked".into()
                }
            );
        }

        let welcome_hub = cert("localhost");
        let address = serve_ws(&welcome_hub, |mut ws| async move {
            let _ = ws.next().await;
            let msg = ServerMsg::Welcome {
                device_id: "d".into(),
                token: "new".into(),
                hub: hub_info("r"),
                addresses: Vec::new(),
            };
            let _ = ws
                .send(Message::text(serde_json::to_string(&msg).unwrap()))
                .await;
        })
        .await;
        let mut creds = credentials();
        creds.addresses = vec![address];
        creds.fingerprint = fingerprint_of(&welcome_hub.der);
        let mut client = Client::new(creds, |_| Err(anyhow!("disk full")));
        let Update::Disconnected { error, retry_in } = client.next().await else {
            panic!("expected a disconnect");
        };
        assert!(error.contains("disk full"), "{error}");
        assert_eq!(retry_in, Duration::from_secs(1));
        assert_eq!(client.credentials().token, "t0", "the old token stays");
    }

    #[test]
    fn the_saved_addresses_follow_the_hub() {
        let saved = addrs(&["10.0.0.2:47810", "box.ts.net:47810"]);
        let hub = addrs(&["10.0.0.9:47810", "box.ts.net:47810"]);
        assert_eq!(
            updated_addresses(&saved, &hub, "box.ts.net:47810"),
            hub,
            "the hub's list, in its order"
        );
        assert_eq!(
            updated_addresses(&saved, &hub, "10.0.0.2:47810"),
            addrs(&["10.0.0.9:47810", "box.ts.net:47810", "10.0.0.2:47810"]),
            "the address that worked is kept, last"
        );
        assert_eq!(
            updated_addresses(&saved, &[], "10.0.0.2:47810"),
            saved,
            "an empty list from the hub changes nothing"
        );
    }

    /// A fake hub that welcomes each login with `addresses`, then either reads (and so answers
    /// pings) or, for the logins `silent` picks, holds the socket without reading.
    async fn welcoming_hub(
        hub: &TestCert,
        addresses: Vec<String>,
        silent: impl Fn(usize) -> bool + Send + Sync + 'static,
    ) -> (String, Arc<Mutex<usize>>) {
        let logins: Arc<Mutex<usize>> = Arc::default();
        let count = logins.clone();
        let silent = Arc::new(silent);
        let address = serve_ws(hub, move |mut ws| {
            let count = count.clone();
            let addresses = addresses.clone();
            let silent = silent.clone();
            async move {
                let _ = ws.next().await;
                let n = {
                    let mut count = count.lock().unwrap();
                    *count += 1;
                    *count
                };
                let reply = ServerMsg::Welcome {
                    device_id: "d".into(),
                    token: format!("t{n}"),
                    hub: hub_info("run-1"),
                    addresses,
                };
                let _ = ws
                    .send(Message::text(serde_json::to_string(&reply).unwrap()))
                    .await;
                tokio::spawn(async move {
                    if silent(n) {
                        tokio::time::sleep(Duration::from_secs(30)).await;
                    } else {
                        while ws.next().await.is_some() {}
                    }
                });
            }
        })
        .await;
        (address, logins)
    }

    #[tokio::test]
    async fn the_client_saves_the_hubs_addresses_on_login() {
        let hub = cert("localhost");
        let (address, _) = welcoming_hub(&hub, addrs(&["10.9.9.9:47810"]), |_| false).await;
        let saved: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
        let log = saved.clone();
        let mut creds = credentials();
        creds.addresses = vec![address.clone()];
        creds.fingerprint = fingerprint_of(&hub.der);
        let mut client = Client::new(creds, move |c| {
            log.lock().unwrap().push(c.addresses.clone());
            Ok(())
        });
        assert!(matches!(client.next().await, Update::Connected { .. }));
        let want = vec!["10.9.9.9:47810".to_string(), address];
        assert_eq!(*saved.lock().unwrap(), vec![want.clone()]);
        assert_eq!(client.credentials().addresses, want);
    }

    #[tokio::test]
    async fn a_silent_hub_is_dropped_and_reconnected_and_a_live_one_kept() {
        let hub = cert("localhost");
        let (address, logins) = welcoming_hub(&hub, Vec::new(), |n| n == 1).await;
        let mut creds = credentials();
        creds.addresses = vec![address];
        creds.fingerprint = fingerprint_of(&hub.der);
        let mut client = Client::new(creds, |_| Ok(()));
        client.set_keepalive(Duration::from_millis(100), Duration::from_millis(200));

        assert!(matches!(client.next().await, Update::Connected { .. }));
        assert!(matches!(
            client.next().await,
            Update::Message(ServerMsg::Welcome { .. })
        ));
        let start = std::time::Instant::now();
        let Update::Disconnected { error, .. } = client.next().await else {
            panic!("expected the silent connection to be dropped");
        };
        assert!(error.contains("stopped answering"), "{error}");
        let waited = start.elapsed();
        assert!(
            waited >= Duration::from_millis(300) && waited < Duration::from_secs(2),
            "{waited:?}"
        );

        assert!(matches!(client.next().await, Update::Connected { .. }));
        assert!(matches!(
            client.next().await,
            Update::Message(ServerMsg::Welcome { .. })
        ));
        assert_eq!(*logins.lock().unwrap(), 2);
        // The second login reads, so it answers the pings: a second passes with nothing to report.
        let quiet = tokio::time::timeout(Duration::from_secs(1), client.next()).await;
        assert!(quiet.is_err(), "the live connection was dropped: {quiet:?}");
        assert_eq!(*logins.lock().unwrap(), 2);
    }
}
