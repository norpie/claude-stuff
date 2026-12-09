//! Dictation: the speech model, downloaded on request into the app's private storage, kept
//! there, and deleted on request. Android is the only place the model is used, so `available` is
//! true only there. `DictationPlugin` in `gen/android` records the microphone and runs the model;
//! [`start`], [`stop`] and [`cancel_recording`] drive it.
//!
//! The state is read from disk: a file is installed when it sits at its final name with its
//! size, and a download in progress is the `.part` files' lengths. A download resumes from them.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Emitter, Runtime, State};

use crate::keepalive::log;

/// Progress goes to the page no more often than this.
const EMIT_EVERY: Duration = Duration::from_millis(250);

/// How long [`Dictation::delete`] waits for the download thread to stop.
const DELETE_WAIT: Duration = Duration::from_secs(2);

const CHUNK: usize = 64 * 1024;

/// One file of the model: its name, size in bytes and lowercase hex SHA-256.
#[derive(Debug, Clone)]
pub struct ModelFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// A model to fetch: where its files are served from and what they must be.
#[derive(Debug, Clone)]
pub struct Model {
    /// The directory under the dictation folder that holds the files.
    pub dir: String,
    /// The URL the file names are appended to, ending in `/`.
    pub base_url: String,
    pub files: Vec<ModelFile>,
}

impl Model {
    /// Parakeet TDT 0.6B v2, int8, as sherpa-onnx reads it.
    pub fn parakeet() -> Model {
        let file = |name: &str, size, sha256: &str| ModelFile {
            name: name.into(),
            size,
            sha256: sha256.into(),
        };
        Model {
            dir: "parakeet-tdt-0.6b-v2-int8".into(),
            base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/main/".into(),
            files: vec![
                file(
                    "encoder.int8.onnx",
                    652_282_309,
                    "92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b",
                ),
                file(
                    "decoder.int8.onnx",
                    7_257_753,
                    "4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41",
                ),
                file(
                    "joiner.int8.onnx",
                    1_739_080,
                    "77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428",
                ),
                file(
                    "tokens.txt",
                    9_384,
                    "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d",
                ),
            ],
        }
    }
}

/// What the page shows: the model's state on disk and the download running now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub available: bool,
    pub installed: bool,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub downloading: bool,
    /// Why the last download stopped, in words; cleared when the next one starts.
    pub error: Option<String>,
}

struct Running {
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    running: Option<Running>,
    error: Option<String>,
}

struct Inner {
    /// The model's own directory.
    dir: PathBuf,
    model: Model,
    available: bool,
    emit: Box<dyn Fn(Status) + Send + Sync>,
    state: Mutex<Shared>,
}

/// The model's download. Cheap to clone; all clones are the same download.
#[derive(Clone)]
pub struct Dictation(Arc<Inner>);

/// Why a file's download stopped.
enum Stop {
    Cancelled,
    Failed(String),
}

impl Dictation {
    /// `root` is the dictation folder in the data directory; `emit` gets the status as it
    /// changes.
    pub fn new(
        root: &Path,
        model: Model,
        available: bool,
        emit: impl Fn(Status) + Send + Sync + 'static,
    ) -> Dictation {
        Dictation(Arc::new(Inner {
            dir: root.join(&model.dir),
            model,
            available,
            emit: Box::new(emit),
            state: Mutex::new(Shared::default()),
        }))
    }

    /// The model's directory, where the recognizer reads its files.
    pub fn dir(&self) -> &Path {
        &self.0.dir
    }

    pub fn status(&self) -> Status {
        self.0.status()
    }

    /// Starts fetching the missing files on a thread. Does nothing if a download is running.
    pub fn download(&self) {
        let mut state = self.0.lock();
        if state.running.is_some() {
            return;
        }
        state.error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        let inner = Arc::clone(&self.0);
        let flag = Arc::clone(&cancel);
        let handle = std::thread::spawn(move || inner.run(&flag));
        state.running = Some(Running {
            cancel,
            handle: Some(handle),
        });
        drop(state);
        self.0.emit_status();
    }

    /// Stops the running download after its current chunk; the parts stay for a resume.
    pub fn cancel(&self) {
        if let Some(running) = &self.0.lock().running {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Cancels any download, waits for it to end and removes the model's files. Blocks.
    pub fn delete(&self) -> Result<(), String> {
        let handle = {
            let mut state = self.0.lock();
            state.running.as_mut().and_then(|r| {
                r.cancel.store(true, Ordering::Relaxed);
                r.handle.take()
            })
        };
        if let Some(handle) = handle {
            // A read stalled on a dead connection can't see the cancel; don't wait for it.
            let start = Instant::now();
            while !handle.is_finished() && start.elapsed() < DELETE_WAIT {
                std::thread::sleep(Duration::from_millis(10));
            }
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                log("dictation: the download didn't stop in time, removing its files anyway");
            }
        }
        self.0.lock().running = None;
        let removed = match fs::remove_dir_all(&self.0.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("couldn't remove the speech model: {e}"))
            }
            _ => Ok(()),
        };
        self.0.lock().error = None;
        self.0.emit_status();
        removed
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn status(&self) -> Status {
        let (downloading, error) = {
            let state = self.lock();
            (state.running.is_some(), state.error.clone())
        };
        let mut installed = true;
        let mut bytes_done = 0;
        for file in &self.model.files {
            if len(&self.dir.join(&file.name)) == Some(file.size) {
                bytes_done += file.size;
                continue;
            }
            installed = false;
            bytes_done += len(&part_path(&self.dir, &file.name)).map_or(0, |n| n.min(file.size));
        }
        Status {
            available: self.available,
            installed,
            bytes_total: self.model.files.iter().map(|f| f.size).sum(),
            bytes_done,
            downloading,
            error,
        }
    }

    fn emit_status(&self) {
        (self.emit)(self.status());
    }

    /// The download thread: each missing file in turn, then the state is settled.
    fn run(&self, cancel: &Arc<AtomicBool>) {
        let result = self.fetch_all(cancel);
        let cancelled = cancel.load(Ordering::Relaxed);
        let mut state = self.lock();
        if let Err(Stop::Failed(message)) = result
            && !cancelled
        {
            state.error = Some(message);
        }
        // A delete that gave up waiting has already cleared this download, and a new one may be
        // running by now.
        let ours = state
            .running
            .as_ref()
            .is_some_and(|r| Arc::ptr_eq(&r.cancel, cancel));
        if ours {
            state.running = None;
        }
        drop(state);
        if ours {
            self.emit_status();
        }
    }

    fn fetch_all(&self, cancel: &AtomicBool) -> Result<(), Stop> {
        fs::create_dir_all(&self.dir)
            .map_err(|e| Stop::Failed(format!("couldn't make the model's folder: {e}")))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build()
            .into();
        let mut last_emit = Instant::now();
        for file in &self.model.files {
            if cancel.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            if len(&self.dir.join(&file.name)) == Some(file.size) {
                continue;
            }
            self.fetch(&agent, file, cancel, &mut last_emit)
                .map_err(|stop| match stop {
                    Stop::Failed(e) => Stop::Failed(format!("{}: {e}", file.name)),
                    Stop::Cancelled => Stop::Cancelled,
                })?;
        }
        Ok(())
    }

    /// Fetches one file to its `.part`, resuming from the part's length, checks it and renames it.
    fn fetch(
        &self,
        agent: &ureq::Agent,
        file: &ModelFile,
        cancel: &AtomicBool,
        last_emit: &mut Instant,
    ) -> Result<(), Stop> {
        let part = part_path(&self.dir, &file.name);
        let write_failed =
            |e: std::io::Error| Stop::Failed(format!("couldn't write the file: {e}"));
        let download_failed =
            |e: &dyn std::fmt::Display| Stop::Failed(format!("download failed: {e}"));

        let mut have = len(&part).unwrap_or(0);
        if have > file.size {
            let _ = fs::remove_file(&part);
            have = 0;
        }
        let mut hasher = Sha256::new();
        if have > 0 {
            hash_file(&part, &mut hasher)
                .map_err(|e| Stop::Failed(format!("couldn't read the partial file: {e}")))?;
        }

        if have < file.size {
            let url = format!("{}{}", self.model.base_url, file.name);
            let mut request = agent.get(&url);
            if have > 0 {
                request = request.header("Range", format!("bytes={have}-"));
            }
            let response = request.call().map_err(|e| download_failed(&e))?;
            log(&format!(
                "dictation: {} from byte {have}: response {}",
                file.name,
                response.status()
            ));
            let mut out = if have > 0 && response.status() == 206 {
                OpenOptions::new().append(true).open(&part)
            } else {
                // A 200 sends the whole file, whatever was asked.
                hasher = Sha256::new();
                File::create(&part)
            }
            .map_err(write_failed)?;
            let mut body = response.into_body().into_reader();
            let mut buf = vec![0; CHUNK];
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Stop::Cancelled);
                }
                let n = body.read(&mut buf).map_err(|e| download_failed(&e))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                out.write_all(&buf[..n]).map_err(write_failed)?;
                if last_emit.elapsed() >= EMIT_EVERY {
                    *last_emit = Instant::now();
                    self.emit_status();
                }
            }
            out.flush().map_err(write_failed)?;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }

        let size = len(&part).unwrap_or(0);
        if size != file.size {
            // A short part is kept so a retry resumes from it; one that overshot is useless.
            if size > file.size {
                let _ = fs::remove_file(&part);
            }
            return Err(Stop::Failed(format!(
                "the download ended at {size} of {} bytes",
                file.size
            )));
        }
        if hex(&hasher.finalize()) != file.sha256 {
            let _ = fs::remove_file(&part);
            return Err(Stop::Failed("the checksum doesn't match".into()));
        }
        fs::rename(&part, self.dir.join(&file.name))
            .map_err(|e| Stop::Failed(format!("couldn't keep the file: {e}")))?;
        self.emit_status();
        Ok(())
    }
}

fn part_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.part"))
}

fn len(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|m| m.len())
}

fn hash_file(path: &Path, hasher: &mut Sha256) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    let mut buf = vec![0; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        hasher.update(&buf[..n]);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[tauri::command]
pub fn dictation_status(dictation: State<'_, Dictation>) -> Status {
    dictation.status()
}

#[tauri::command]
pub fn dictation_download(dictation: State<'_, Dictation>) {
    dictation.download();
}

#[tauri::command]
pub fn dictation_cancel(dictation: State<'_, Dictation>) {
    dictation.cancel();
}

/// Removes the model; frees the recognizer and waits for a running download to stop first.
#[tauri::command]
pub async fn dictation_delete(
    app: tauri::AppHandle,
    dictation: State<'_, Dictation>,
) -> Result<(), String> {
    release(&app).await;
    let dictation = dictation.inner().clone();
    tauri::async_runtime::spawn_blocking(move || dictation.delete())
        .await
        .map_err(|e| format!("{e}"))?
}

/// Starts recording, asking for the microphone first if needed. A refusal comes back as the
/// words to show.
#[tauri::command]
pub async fn dictation_start(
    app: tauri::AppHandle,
    dictation: State<'_, Dictation>,
) -> Result<(), String> {
    let dir = dictation.dir().to_string_lossy().into_owned();
    start(&app, &dir).await
}

/// Ends the recording and returns what was said.
#[tauri::command]
pub async fn dictation_stop(app: tauri::AppHandle) -> Result<String, String> {
    stop(&app).await
}

/// Drops the recording without transcribing it.
#[tauri::command]
pub async fn dictation_cancel_recording(app: tauri::AppHandle) -> Result<(), String> {
    cancel_recording(&app).await
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("dictation")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            android::setup(app, api)?;
            #[cfg(not(target_os = "android"))]
            let _ = (app, api);
            Ok(())
        })
        .build()
}

#[cfg(not(target_os = "android"))]
const ONLY_ANDROID: &str = "dictation works only on Android";

pub async fn start<R: Runtime>(app: &tauri::AppHandle<R>, model_dir: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return android::call::<_, ()>(app, "start", serde_json::json!({ "modelDir": model_dir }))
        .await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, model_dir);
        Err(ONLY_ANDROID.into())
    }
}

pub async fn stop<R: Runtime>(app: &tauri::AppHandle<R>) -> Result<String, String> {
    #[cfg(target_os = "android")]
    return android::call::<_, android::Text>(app, "stop", serde_json::json!({}))
        .await
        .map(|t| t.text);
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(ONLY_ANDROID.into())
    }
}

pub async fn cancel_recording<R: Runtime>(app: &tauri::AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return android::call::<_, ()>(app, "cancel", serde_json::json!({})).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err(ONLY_ANDROID.into())
    }
}

/// Frees the recognizer; nothing to do where there is none.
pub async fn release<R: Runtime>(app: &tauri::AppHandle<R>) {
    #[cfg(target_os = "android")]
    if let Err(e) = android::call::<_, ()>(app, "release", serde_json::json!({})).await {
        log(&format!("dictation: release failed: {e}"));
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
}

#[cfg(target_os = "android")]
mod android {
    use serde::Deserialize;
    use serde::de::DeserializeOwned;
    use tauri::plugin::{PluginApi, PluginHandle};
    use tauri::{AppHandle, Manager, Runtime};

    struct Bridge<R: Runtime>(PluginHandle<R>);

    #[derive(Deserialize)]
    pub struct Text {
        pub text: String,
    }

    pub fn setup<R: Runtime>(
        app: &AppHandle<R>,
        api: PluginApi<R, ()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let handle = api.register_android_plugin("local.claude.app", "DictationPlugin")?;
        app.manage(Bridge(handle));
        Ok(())
    }

    /// Runs a plugin command; the error is the plugin's message as it rejected.
    pub async fn call<R: Runtime, T: DeserializeOwned + Send + 'static>(
        app: &AppHandle<R>,
        command: &str,
        args: serde_json::Value,
    ) -> Result<T, String> {
        let bridge = app
            .try_state::<Bridge<R>>()
            .ok_or("dictation isn't running")?;
        bridge
            .0
            .run_mobile_plugin_async::<T>(command, args)
            .await
            .map_err(|e| e.to_string())
    }
}

/// The app's download: its status goes to the page as `dictation` events.
pub fn for_app<R: Runtime>(app: &tauri::AppHandle<R>, data_dir: &Path) -> Dictation {
    let handle = app.clone();
    Dictation::new(
        &data_dir.join("dictation"),
        Model::parakeet(),
        cfg!(target_os = "android"),
        move |status| {
            let _ = handle.emit("dictation", status);
        },
    )
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};

    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    enum Mode {
        /// Answers a `Range` request with 206 and the rest.
        Ranges,
        /// Always sends the whole file with 200.
        Whole,
        /// Like `Ranges`, but the first request for the big file is sent slowly.
        SlowFirst,
    }

    type RequestLog = Mutex<Vec<(String, Option<String>)>>;

    struct Server {
        base_url: String,
        /// Each request's file name and `Range` header, in order.
        requests: Arc<RequestLog>,
    }

    fn content(len: usize, seed: usize) -> Vec<u8> {
        (0..len).map(|i| ((i * 7 + seed) % 251) as u8).collect()
    }

    fn serve(files: Vec<(String, Vec<u8>)>, mode: Mode) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let files = files.clone();
                let log = Arc::clone(&log);
                std::thread::spawn(move || answer(stream, &files, mode, &log));
            }
        });
        Server { base_url, requests }
    }

    fn answer(stream: TcpStream, files: &[(String, Vec<u8>)], mode: Mode, log: &RequestLog) {
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let name = line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .trim_start_matches('/');
        let mut range = None;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header.trim().is_empty() {
                break;
            }
            if let Some((k, v)) = header.split_once(':')
                && k.eq_ignore_ascii_case("range")
            {
                range = Some(v.trim().to_string());
            }
        }
        let first_big = {
            let mut log = log.lock().unwrap();
            let first = name == "big.bin" && !log.iter().any(|(n, _)| n == name);
            log.push((name.to_string(), range.clone()));
            first
        };
        let mut out = stream;
        let Some((_, data)) = files.iter().find(|(n, _)| n == name) else {
            let _ = out.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            return;
        };
        let start = match (&range, mode) {
            (Some(r), Mode::Ranges | Mode::SlowFirst) => r
                .trim_start_matches("bytes=")
                .trim_end_matches('-')
                .parse()
                .unwrap(),
            _ => 0,
        };
        let head = if start > 0 {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len() - 1,
                data.len(),
                data.len() - start
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )
        };
        if out.write_all(head.as_bytes()).is_err() {
            return;
        }
        let slow = mode == Mode::SlowFirst && first_big;
        for piece in data[start..].chunks(if slow { 1024 } else { 64 * 1024 }) {
            if out.write_all(piece).is_err() {
                return;
            }
            if slow {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn digest(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    struct Fixture {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        files: Vec<(String, Vec<u8>)>,
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("dictation");
        let files = vec![
            ("big.bin".to_string(), content(100 * 1024, 1)),
            ("small.bin".to_string(), content(5000, 2)),
            ("tokens.txt".to_string(), content(100, 3)),
        ];
        Fixture {
            _tmp: tmp,
            root,
            files,
        }
    }

    impl Fixture {
        fn model(&self, base_url: &str) -> Model {
            Model {
                dir: "m".into(),
                base_url: base_url.into(),
                files: self
                    .files
                    .iter()
                    .map(|(name, data)| ModelFile {
                        name: name.clone(),
                        size: data.len() as u64,
                        sha256: digest(data),
                    })
                    .collect(),
            }
        }

        fn dictation(&self, model: Model) -> Dictation {
            Dictation::new(&self.root, model, true, |_| {})
        }

        fn total(&self) -> u64 {
            self.files.iter().map(|(_, d)| d.len() as u64).sum()
        }
    }

    fn wait_idle(d: &Dictation) -> Status {
        let start = Instant::now();
        loop {
            let status = d.status();
            if !status.downloading {
                return status;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "download hung");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn fresh_download_installs() {
        let f = fixture();
        let server = serve(f.files.clone(), Mode::Ranges);
        let d = f.dictation(f.model(&server.base_url));
        assert!(!d.status().installed);
        d.download();
        let status = wait_idle(&d);
        assert_eq!(status.error, None);
        assert!(status.installed && status.available);
        assert_eq!(
            (status.bytes_done, status.bytes_total),
            (f.total(), f.total())
        );
        for (name, data) in &f.files {
            assert_eq!(&fs::read(d.dir().join(name)).unwrap(), data);
            assert!(!part_path(d.dir(), name).exists());
        }
    }

    #[test]
    fn cancel_then_download_resumes_from_the_part() {
        let f = fixture();
        let server = serve(f.files.clone(), Mode::SlowFirst);
        let d = f.dictation(f.model(&server.base_url));
        d.download();
        let start = Instant::now();
        while d.status().bytes_done == 0 {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        d.cancel();
        let status = wait_idle(&d);
        assert_eq!(status.error, None);
        assert!(!status.installed);
        let kept = len(&part_path(d.dir(), "big.bin")).unwrap();
        assert!(kept > 0 && kept < 100 * 1024, "kept {kept}");

        d.download();
        let status = wait_idle(&d);
        assert_eq!(status.error, None);
        assert!(status.installed);
        assert_eq!(fs::read(d.dir().join("big.bin")).unwrap(), f.files[0].1);
        let requests = server.requests.lock().unwrap();
        let big: Vec<_> = requests.iter().filter(|(n, _)| n == "big.bin").collect();
        assert_eq!(big.len(), 2);
        assert_eq!(big[0].1, None);
        assert_eq!(big[1].1, Some(format!("bytes={kept}-")));
    }

    #[test]
    fn server_ignoring_range_still_installs() {
        let f = fixture();
        let server = serve(f.files.clone(), Mode::Whole);
        let d = f.dictation(f.model(&server.base_url));
        fs::create_dir_all(d.dir()).unwrap();
        fs::write(part_path(d.dir(), "big.bin"), &f.files[0].1[..3000]).unwrap();
        d.download();
        let status = wait_idle(&d);
        assert_eq!(status.error, None);
        assert!(status.installed);
        assert_eq!(fs::read(d.dir().join("big.bin")).unwrap(), f.files[0].1);
        let requests = server.requests.lock().unwrap();
        assert_eq!(requests[0].1.as_deref(), Some("bytes=3000-"));
    }

    #[test]
    fn complete_part_skips_the_request() {
        let f = fixture();
        let server = serve(f.files.clone(), Mode::Ranges);
        let d = f.dictation(f.model(&server.base_url));
        fs::create_dir_all(d.dir()).unwrap();
        fs::write(part_path(d.dir(), "small.bin"), &f.files[1].1).unwrap();
        d.download();
        assert!(wait_idle(&d).installed);
        let requests = server.requests.lock().unwrap();
        assert!(requests.iter().all(|(n, _)| n != "small.bin"));
    }

    #[test]
    fn wrong_hash_leaves_no_part_and_names_the_file() {
        let f = fixture();
        let server = serve(f.files.clone(), Mode::Ranges);
        let mut model = f.model(&server.base_url);
        model.files[1].sha256 = digest(b"something else");
        let d = f.dictation(model);
        d.download();
        let status = wait_idle(&d);
        assert!(!status.installed);
        assert!(status.error.unwrap().contains("small.bin"));
        assert!(!part_path(d.dir(), "small.bin").exists());
        assert!(!d.dir().join("small.bin").exists());
    }

    #[test]
    fn delete_removes_everything() {
        let f = fixture();
        let server = serve(f.files.clone(), Mode::Ranges);
        let d = f.dictation(f.model(&server.base_url));
        d.download();
        assert!(wait_idle(&d).installed);
        d.delete().unwrap();
        assert!(!d.dir().exists());
        let status = d.status();
        assert!(!status.installed);
        assert_eq!(status.bytes_done, 0);
        d.delete().unwrap();
    }

    #[test]
    fn delete_does_not_wait_for_a_stalled_read() {
        let f = fixture();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                        line.clear();
                    }
                    let mut out = stream;
                    let _ = out.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 102400\r\n\r\nabc");
                    std::thread::sleep(Duration::from_secs(8));
                });
            }
        });
        let d = f.dictation(f.model(&base_url));
        d.download();
        std::thread::sleep(Duration::from_millis(300));
        assert!(d.status().downloading);
        let start = Instant::now();
        d.delete().unwrap();
        assert!(start.elapsed() < Duration::from_secs(4));
        let status = d.status();
        assert!(!status.downloading && status.error.is_none() && !d.dir().exists());
    }

    #[test]
    fn status_counts_bytes_from_parts() {
        let f = fixture();
        let d = f.dictation(f.model("http://127.0.0.1:1/"));
        fs::create_dir_all(d.dir()).unwrap();
        fs::write(part_path(d.dir(), "big.bin"), vec![0; 1000]).unwrap();
        fs::write(d.dir().join("tokens.txt"), &f.files[2].1).unwrap();
        let status = d.status();
        assert_eq!(status.bytes_done, 1100);
        assert_eq!(status.bytes_total, f.total());
        assert!(!status.installed && !status.downloading);
    }

    #[test]
    fn unavailable_off_android() {
        let f = fixture();
        let d = Dictation::new(&f.root, f.model("http://127.0.0.1:1/"), false, |_| {});
        assert!(!d.status().available);
    }
}
