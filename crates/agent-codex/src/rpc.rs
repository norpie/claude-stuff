//! `codex app-server`'s protocol: one JSON object per line, requests both ways, no `"jsonrpc"`
//! field.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

pub const METHOD_NOT_FOUND: i64 = -32601;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    /// The server's answer to a call it didn't carry out.
    Server { code: i64, message: String },
    /// The connection ended before the answer.
    Closed,
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Server { code, message } => write!(f, "{message} ({code})"),
            Self::Closed => f.write_str("the connection to the app server is closed"),
        }
    }
}

impl std::error::Error for RpcError {}

/// What the reader task hands on, in the order the lines arrive. No method may block.
pub trait Handler: Send + 'static {
    fn notification(&mut self, method: &str, params: Value);
    /// A request of the server's: the response to send now, or `None` to send one later with
    /// [`Rpc::respond`].
    fn request(
        &mut self,
        id: &Value,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, RpcError>>;
    /// The stream ended.
    fn closed(&mut self, reason: &str);
}

type Reply = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;
/// The calls waiting for their replies; `None` once the connection is closed.
type Pending = Arc<Mutex<Option<HashMap<u64, Reply>>>>;

pub struct Rpc {
    /// `None` once the input was closed.
    out: Mutex<Option<mpsc::UnboundedSender<String>>>,
    pending: Pending,
    next_id: AtomicU64,
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
}

impl Drop for Rpc {
    fn drop(&mut self) {
        self.reader.abort();
        self.writer.abort();
    }
}

impl Rpc {
    pub fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        handler: impl Handler,
    ) -> Self {
        let (out, lines) = mpsc::unbounded_channel();
        let pending: Pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let writer = tokio::spawn(write(writer, lines, pending.clone()));
        let reader = tokio::spawn(read(reader, handler, out.downgrade(), pending.clone()));
        Self {
            out: Mutex::new(Some(out)),
            pending,
            next_id: AtomicU64::new(1),
            reader,
            writer,
        }
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.call_then(method, params, |result| result).await
    }

    /// A call whose result goes through `then` in the reader task, before the next line is read.
    pub async fn call_then<T: Send + 'static>(
        &self,
        method: &str,
        params: Value,
        then: impl FnOnce(Value) -> T + Send + 'static,
    ) -> Result<T, RpcError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let reply: Reply = Box::new(move |result| {
            // The caller may have given up.
            let _ = tx.send(result.map(then));
        });
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .ok_or(RpcError::Closed)?
            .insert(id, reply);
        self.send(&json!({ "id": id, "method": method, "params": params }))?;
        rx.await.map_err(|_| RpcError::Closed)?
    }

    pub fn notify(&self, method: &str) -> Result<(), RpcError> {
        self.send(&json!({ "method": method }))
    }

    /// Answers a request of the server's.
    pub fn respond(&self, id: &Value, result: Result<Value, RpcError>) -> Result<(), RpcError> {
        self.send(&response(id, result))
    }

    /// The connection ended or its input was closed: no call will be answered any more.
    pub fn is_closed(&self) -> bool {
        let answered = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let input = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        answered.is_none() || input.is_none()
    }

    /// Ends the server's input, once what was already sent is written.
    pub fn close_input(&self) {
        self.out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    fn send(&self, message: &Value) -> Result<(), RpcError> {
        self.out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .ok_or(RpcError::Closed)?
            .send(format!("{message}\n"))
            .map_err(|_| RpcError::Closed)
    }
}

fn response(id: &Value, result: Result<Value, RpcError>) -> Value {
    match result {
        Ok(result) => json!({ "id": id, "result": result }),
        Err(RpcError::Server { code, message }) => {
            json!({ "id": id, "error": { "code": code, "message": message } })
        }
        Err(e) => json!({ "id": id, "error": { "code": -32603, "message": e.to_string() } }),
    }
}

/// Dropping the calls' replies fails them.
fn fail_all(pending: &Pending) {
    let calls = pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    drop(calls);
}

async fn write(
    mut writer: impl AsyncWrite + Unpin,
    mut lines: mpsc::UnboundedReceiver<String>,
    pending: Pending,
) {
    while let Some(line) = lines.recv().await {
        let written = async {
            writer.write_all(line.as_bytes()).await?;
            writer.flush().await
        };
        if let Err(e) = written.await {
            tracing::warn!("writing to the app server failed: {e}");
            fail_all(&pending);
            return;
        }
    }
    if let Err(e) = writer.shutdown().await {
        tracing::warn!("closing the app server's input failed: {e}");
    }
}

async fn read(
    reader: impl AsyncRead + Unpin,
    mut handler: impl Handler,
    out: mpsc::WeakUnboundedSender<String>,
    pending: Pending,
) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let reason = loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) => break "the app server closed its output".to_string(),
            Ok(_) => {}
            Err(e) => break format!("reading from the app server failed: {e}"),
        }
        let mut message: Value = match serde_json::from_slice(&line) {
            Ok(message) => message,
            Err(e) => {
                tracing::warn!("skipped a line that isn't JSON: {e}");
                continue;
            }
        };
        let id = message.get("id").cloned();
        let params = message["params"].take();
        match (message["method"].as_str().map(String::from), id) {
            (Some(method), None) => handler.notification(&method, params),
            (Some(method), Some(id)) => {
                if let Some(result) = handler.request(&id, &method, params)
                    && let Some(out) = out.upgrade()
                {
                    // A writer that is gone has failed the calls already.
                    let _ = out.send(format!("{}\n", response(&id, result)));
                }
            }
            (None, Some(id)) => {
                let reply = id.as_u64().and_then(|id| {
                    pending
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .as_mut()?
                        .remove(&id)
                });
                let Some(reply) = reply else {
                    tracing::warn!("a reply to no call: {id}");
                    continue;
                };
                reply(match message.get("error") {
                    Some(error) => Err(RpcError::Server {
                        code: error["code"].as_i64().unwrap_or_default(),
                        message: error["message"].as_str().unwrap_or_default().to_string(),
                    }),
                    None => Ok(message["result"].take()),
                });
            }
            (None, None) => tracing::warn!("skipped a line that is no message"),
        }
    };
    // Sessions hear of the end before the calls fail.
    handler.closed(&reason);
    fail_all(&pending);
}
