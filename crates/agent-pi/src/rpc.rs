//! `pi --mode rpc`'s protocol: one JSON object per line. Commands are matched to their responses
//! by id; every other object the process writes is an event.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RpcError {
    /// Pi's answer to a command it didn't carry out.
    Refused { command: String, message: String },
    /// The connection ended before the answer.
    Closed,
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { command, message } => write!(f, "{command} was refused: {message}"),
            Self::Closed => f.write_str("the connection to pi is closed"),
        }
    }
}

impl std::error::Error for RpcError {}

/// What the reader task hands on, in the order the lines arrive. No method may block.
pub trait Handler: Send + 'static {
    /// An object that isn't a response.
    fn event(&mut self, message: Value);
    /// The stream ended.
    fn closed(&mut self, reason: &str);
}

/// Gets the response's `data`.
type Reply = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;

struct Core {
    /// `None` once the input was closed.
    out: Mutex<Option<mpsc::UnboundedSender<String>>>,
    /// The commands waiting for their responses; `None` once the connection is closed.
    pending: Mutex<Option<HashMap<String, Reply>>>,
    next_id: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends commands; the handler and the calls' `then`s hold one.
#[derive(Clone)]
pub struct Client(Arc<Core>);

impl Client {
    /// Sends a command with these fields. `then` gets its result in the reader task, before the
    /// next line is read; it isn't called when this returns an error, nor from within this.
    pub fn start<T: Send + 'static>(
        &self,
        command: &str,
        fields: Value,
        then: impl FnOnce(Result<Value, RpcError>) -> T + Send + 'static,
    ) -> Result<oneshot::Receiver<T>, RpcError> {
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let (tx, rx) = oneshot::channel();
        let reply: Reply = Box::new(move |result| {
            // The caller may have given up.
            let _ = tx.send(then(result));
        });
        let mut message = match fields {
            Value::Object(fields) => fields,
            _ => Map::new(),
        };
        message.insert("id".into(), json!(id));
        message.insert("type".into(), json!(command));
        lock(&self.0.pending)
            .as_mut()
            .ok_or(RpcError::Closed)?
            .insert(id.clone(), reply);
        if let Err(e) = self.send(&Value::Object(message)) {
            // Dropped outside the lock.
            let reply = lock(&self.0.pending).as_mut().and_then(|p| p.remove(&id));
            drop(reply);
            return Err(e);
        }
        Ok(rx)
    }

    pub async fn call_then<T: Send + 'static>(
        &self,
        command: &str,
        fields: Value,
        then: impl FnOnce(Result<Value, RpcError>) -> T + Send + 'static,
    ) -> Result<T, RpcError> {
        self.start(command, fields, then)?
            .await
            .map_err(|_| RpcError::Closed)
    }

    /// The `data` of the command's response; null when it has none.
    pub async fn call(&self, command: &str, fields: Value) -> Result<Value, RpcError> {
        self.call_then(command, fields, |result| result).await?
    }

    /// Writes a message that has no response.
    pub fn send(&self, message: &Value) -> Result<(), RpcError> {
        lock(&self.0.out)
            .as_ref()
            .ok_or(RpcError::Closed)?
            .send(format!("{message}\n"))
            .map_err(|_| RpcError::Closed)
    }

    /// Ends the process's input, once what was already sent is written.
    pub fn close_input(&self) {
        lock(&self.0.out).take();
    }

    fn fail_all(&self) {
        let calls = lock(&self.0.pending).take();
        for reply in calls.into_iter().flat_map(HashMap::into_values) {
            reply(Err(RpcError::Closed));
        }
    }
}

/// The connection's tasks; dropping it ends them.
pub struct Rpc {
    client: Client,
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
}

impl Drop for Rpc {
    fn drop(&mut self) {
        self.reader.abort();
        self.writer.abort();
        self.client.close_input();
        // The replies may hold what holds this connection's client.
        let calls = lock(&self.client.0.pending).take();
        drop(calls);
    }
}

impl Rpc {
    pub fn new<H: Handler>(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        handler: impl FnOnce(Client) -> H,
    ) -> Self {
        let (out, lines) = mpsc::unbounded_channel();
        let client = Client(Arc::new(Core {
            out: Mutex::new(Some(out)),
            pending: Mutex::new(Some(HashMap::new())),
            next_id: AtomicU64::new(1),
        }));
        let handler = handler(client.clone());
        let writer = tokio::spawn(write(writer, lines, client.clone()));
        let reader = tokio::spawn(read(reader, handler, client.clone()));
        Self {
            client,
            reader,
            writer,
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }
}

async fn write(
    mut writer: impl AsyncWrite + Unpin,
    mut lines: mpsc::UnboundedReceiver<String>,
    client: Client,
) {
    while let Some(line) = lines.recv().await {
        let written = async {
            writer.write_all(line.as_bytes()).await?;
            writer.flush().await
        };
        if let Err(e) = written.await {
            tracing::warn!("writing to pi failed: {e}");
            client.fail_all();
            return;
        }
    }
    if let Err(e) = writer.shutdown().await {
        tracing::warn!("closing pi's input failed: {e}");
    }
}

async fn read(reader: impl AsyncRead + Unpin, mut handler: impl Handler, client: Client) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let reason = loop {
        line.clear();
        match reader.read_until(b'\n', &mut line).await {
            Ok(0) => break "pi closed its output".to_string(),
            Ok(_) => {}
            Err(e) => break format!("reading from pi failed: {e}"),
        }
        let mut message: Value = match serde_json::from_slice(&line) {
            Ok(message @ Value::Object(_)) => message,
            _ => {
                tracing::warn!(
                    "skipped a line that isn't a JSON object: {}",
                    String::from_utf8_lossy(&line).trim_end()
                );
                continue;
            }
        };
        if message["type"] != "response" {
            handler.event(message);
            continue;
        }
        let reply = message["id"]
            .as_str()
            .and_then(|id| lock(&client.0.pending).as_mut()?.remove(id));
        let Some(reply) = reply else {
            tracing::warn!("a response to no command: {message}");
            continue;
        };
        reply(if message["success"] == true {
            Ok(message["data"].take())
        } else {
            Err(RpcError::Refused {
                command: message["command"].as_str().unwrap_or_default().to_string(),
                message: message["error"].as_str().unwrap_or_default().to_string(),
            })
        });
    };
    // The session hears of the end before the calls fail.
    handler.closed(&reason);
    client.fail_all();
}
