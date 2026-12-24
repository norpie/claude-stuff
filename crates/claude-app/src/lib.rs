//! The phone app: a Tauri shell around the page in `ui/`. Android starts it through
//! `mobile_entry_point`; `src/main.rs` runs the same app on the desktop.

pub mod board;
pub use claude_transcript::{commands, git, queue, usage};
pub mod dictation;
pub mod downloads;
pub mod files;
pub mod hubs;
pub mod keepalive;
pub mod locks;
pub mod notifications;
pub mod notifier;
pub mod settings;
pub mod starts;

pub use claude_transcript::{slash, transcript};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use claude_hub::protocol::{
    Action, Answers, FolderCreated, FolderListing, GitCommitInfo, GitDiffRef, GitDiffSource,
    GitStatusInfo, ProjectList, ProjectSessions, QueueMark, SlashCommandList, StartOptions,
    ToolImageRef,
};
use tauri::{Emitter, Manager, State};

use crate::downloads::{DownloadView, Downloads};
use crate::hubs::{BoardView, Hubs, TranscriptKey};
use crate::settings::Settings;

/// Updates closer together than this go to the page as one.
const EMIT_EVERY: Duration = Duration::from_millis(100);

/// The last link the app was opened with (`claude-app://session/...`), until the page takes it.
#[derive(Default)]
struct PendingLink(Mutex<Option<String>>);

impl PendingLink {
    fn set(&self, link: String) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
    }
}

#[tauri::command]
fn board(hubs: State<'_, Arc<Hubs>>) -> BoardView {
    hubs.view()
}

#[tauri::command]
async fn pair(
    hubs: State<'_, Arc<Hubs>>,
    payload: String,
    name: Option<String>,
) -> Result<String, String> {
    hubs.pair(&payload, name.as_deref())
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn device_name() -> String {
    hubs::device_name()
}

#[tauri::command]
fn remove_hub(hubs: State<'_, Arc<Hubs>>, hub_id: String) -> Result<(), String> {
    hubs.remove(&hub_id)
        .map(|_| ())
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn watch(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    on: bool,
) -> Result<(), String> {
    hubs.watch(&hub_id, &session_id, on)
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn reconnect(hubs: State<'_, Arc<Hubs>>, hub_id: Option<String>) {
    match hub_id {
        Some(id) => hubs.reconnect_one(&id),
        None => hubs.reconnect(),
    }
}

/// The page shows this transcript: it comes as `transcript` events, the whole of it first.
#[tauri::command]
fn open_transcript(hubs: State<'_, Arc<Hubs>>, key: TranscriptKey) {
    hubs.open_transcript(key);
}

#[tauri::command]
fn close_transcript(hubs: State<'_, Arc<Hubs>>) {
    hubs.close_transcript();
}

/// Asks the hub for the open transcript's next older page; it arrives as a `transcript` event.
#[tauri::command]
async fn load_older(hubs: State<'_, Arc<Hubs>>, key: TranscriptKey) -> Result<(), String> {
    hubs.load_older(&key).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn answer(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    question_id: String,
    answers: Answers,
) -> Result<(), String> {
    hubs.answer(&hub_id, &session_id, &question_id, answers)
        .map_err(|e| format!("{e:#}"))
}

/// Sends a prompt, an abort or a note to a subagent; returns the command's id.
#[tauri::command]
fn command(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    action: Action,
) -> Result<String, String> {
    hubs.command(&hub_id, &session_id, action)
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn start_options(hubs: State<'_, Arc<Hubs>>, hub_id: String) -> Result<StartOptions, String> {
    hubs.start_options(&hub_id)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn list_folder(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    root: String,
    path: String,
) -> Result<FolderListing, String> {
    hubs.list_folder(&hub_id, &root, &path)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn create_folder(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    root: String,
    path: String,
    name: String,
) -> Result<FolderCreated, String> {
    hubs.create_folder(&hub_id, &root, &path, &name)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Asks the hub to start a session; returns the start's id. Its progress is in the board's
/// `starts`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn start_session(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    root: String,
    path: String,
    model: Option<String>,
    agent: Option<String>,
    resume: Option<String>,
    backend: Option<String>,
) -> Result<String, String> {
    hubs.start_session_on(&hub_id, &root, &path, model, agent, resume, backend)
        .map_err(|e| format!("{e:#}"))
}

/// Asks the hub to start its orchestrator; returns the start's id, like `start_session`.
#[tauri::command]
fn start_orchestrator(hubs: State<'_, Arc<Hubs>>, hub_id: String) -> Result<String, String> {
    hubs.start_orchestrator(&hub_id)
        .map_err(|e| format!("{e:#}"))
}

/// The folders with past sessions under the hub's roots.
#[tauri::command]
async fn projects(hubs: State<'_, Arc<Hubs>>, hub_id: String) -> Result<ProjectList, String> {
    hubs.projects(&hub_id).await.map_err(|e| format!("{e:#}"))
}

/// A project's past sessions.
#[tauri::command]
async fn project_sessions(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    root: String,
    path: String,
) -> Result<ProjectSessions, String> {
    hubs.project_sessions(&hub_id, &root, &path)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// The slash commands a session can run.
#[tauri::command]
async fn slash_commands(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
) -> Result<SlashCommandList, String> {
    hubs.slash_commands(&hub_id, &session_id)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// A prompt's stored image as a `data:` URL.
#[tauri::command]
async fn prompt_image(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    path: String,
) -> Result<String, String> {
    hubs.prompt_image(&hub_id, &path)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// An image of a tool call as a `data:` URL.
#[tauri::command]
async fn tool_image(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
    tool_use_id: String,
    index: u32,
) -> Result<String, String> {
    let tool = ToolImageRef {
        session_id,
        agent_id,
        tool_use_id,
        index,
    };
    hubs.tool_image(&hub_id, tool)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Images of queue items bigger than this aren't shown inline.
const MAX_QUEUE_IMAGE: u64 = 20 * 1000 * 1000;

fn queue_files_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_cache_dir()
        .map(|d| d.join("queue-files"))
        .map_err(|e| e.to_string())
}

/// An image attached to a queue item, as a `data:` URL.
#[tauri::command]
async fn queue_image(
    app: tauri::AppHandle,
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    item_id: String,
    index: u32,
) -> Result<String, String> {
    use base64::Engine;
    let info = hubs
        .queue_file_info(&hub_id, &item_id, index)
        .map_err(|e| format!("{e:#}"))?;
    if !info.media_type.starts_with("image/") {
        return Err("that file isn't an image".into());
    }
    if info.size > MAX_QUEUE_IMAGE {
        return Err("that image is too big to show".into());
    }
    let saved = hubs
        .queue_file(&hub_id, &item_id, index, &queue_files_dir(&app)?, &|_| ())
        .await
        .map_err(|e| format!("{e:#}"))?;
    let bytes = std::fs::read(&saved.path).map_err(|e| e.to_string())?;
    Ok(format!(
        "data:{};base64,{}",
        saved.media_type,
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

const APK: &str = "application/vnd.android.package-archive";

/// How often a running download is asked whether its notification is due.
const NOTICE_TICK: Duration = Duration::from_millis(250);

fn emit_download(app: &tauri::AppHandle, view: Option<DownloadView>) {
    if let Some(view) = view.filter(|v| v.key.is_listed()) {
        let _ = app.emit("download", view);
    }
}

/// Saves a file attached to a queue item to Downloads; an APK also opens the installer if the app
/// is in front. Returns what the page should say. Its cached copy goes, unless the item shows it as
/// an image. The page hears how far it is as `download` events, and Android shows a notification.
#[tauri::command]
async fn queue_download(
    app: tauri::AppHandle,
    hubs: State<'_, Arc<Hubs>>,
    downloads: State<'_, Arc<Downloads>>,
    hub_id: String,
    item_id: String,
    index: u32,
) -> Result<String, String> {
    let file = hubs
        .queue_file_info(&hub_id, &item_id, index)
        .map_err(|e| format!("{e:#}"))?;
    let key = downloads::Key {
        hub_id,
        item_id,
        file_id: file.id,
    };
    if !downloads.start(key.clone(), file.name, file.size, Instant::now()) {
        return Err("that file is already downloading".into());
    }
    emit_download(&app, downloads.view(&key));

    // Nothing here may return early: whatever `work` ends with has to reach `finish`.
    let work = async {
        let progress = |bytes| emit_download(&app, downloads.got(&key, bytes, Instant::now()));
        let dir = queue_files_dir(&app)?;
        let saved = hubs
            .queue_file(&key.hub_id, &key.item_id, index, &dir, &progress)
            .await
            .map_err(|e| format!("{e:#}"))?;
        emit_download(&app, downloads.saving(&key));
        save_download(&app, &hubs, &saved).await
    };
    run_download(&app, &downloads, &key, &file.media_type, work).await
}

/// Runs a started download's `work` to its end, drawing its notification meanwhile. `work`
/// returns what the page should say and, on Android, the file as it was saved.
async fn run_download(
    app: &tauri::AppHandle,
    downloads: &Downloads,
    key: &downloads::Key,
    media_type: &str,
    work: impl Future<Output = Result<(String, Option<notifier::Saved>), String>>,
) -> Result<String, String> {
    tokio::pin!(work);
    let mut tick = tokio::time::interval(NOTICE_TICK);
    let result = loop {
        tokio::select! {
            result = &mut work => break result,
            _ = tick.tick() => {
                if let Some(notice) = downloads.notice(key, Instant::now()) {
                    notifier::download(app, &notice).await;
                }
            }
        }
    };

    let (result, saved) = match result {
        Ok((said, saved)) => (Ok(said), saved),
        Err(e) => (Err(e), None),
    };
    emit_download(app, downloads.finish(key, result.clone()));
    if let Some(notice) = downloads.end_notice(key, saved, media_type) {
        notifier::download(app, &notice).await;
    }
    result
}

/// Saves the image the viewer shows, a `data:` URL, to Downloads with the progress and
/// notification of a download. Returns what the page should say. Android only.
#[tauri::command]
async fn save_image(
    app: tauri::AppHandle,
    downloads: State<'_, Arc<Downloads>>,
    name: String,
    url: String,
) -> Result<String, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (media_type, bytes) = files::image_data(&url)?;
    let name = files::image_name(&name, media_type);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("viewer-images")
        .join(n.to_string());
    let key = downloads::Key::image(n);
    let size = bytes.len() as u64;
    if !downloads.start(key.clone(), name.clone(), size, Instant::now()) {
        return Err("that image is already saving".into());
    }

    // Nothing here may return early: whatever `work` ends with has to reach `finish`.
    let work = async {
        downloads.saving(&key);
        let path = folder.join(&name);
        let written = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, bytes));
        let saved = match written {
            Ok(()) => notifier::save(&app, &path, &name, media_type, false).await,
            Err(e) => Err(e.to_string()),
        };
        let _ = std::fs::remove_dir_all(&folder);
        saved.map(|stored| (format!("Saved to Downloads/{}", stored.name), Some(stored)))
    };
    run_download(&app, &downloads, &key, media_type, work).await
}

/// Puts a fetched file into Downloads; returns what the page should say and, on Android, the
/// file as it was saved.
async fn save_download(
    app: &tauri::AppHandle,
    hubs: &Hubs,
    saved: &hubs::SavedFile,
) -> Result<(String, Option<notifier::Saved>), String> {
    let done = if cfg!(target_os = "android") {
        let apk = saved.media_type == APK;
        // Android doesn't let an app in the background open another screen.
        let install = apk && hubs.foreground();
        let stored =
            notifier::save(app, &saved.path, &saved.name, &saved.media_type, install).await?;
        let said = if install {
            "Opening the installer".to_string()
        } else if apk {
            format!(
                "Saved to Downloads/{}. Tap its notification to install.",
                stored.name
            )
        } else {
            format!("Saved to Downloads/{}", stored.name)
        };
        (said, Some(stored))
    } else {
        let dir = files::downloads_dir().ok_or("no Downloads folder")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let target = files::unique_path(&dir, &saved.name);
        std::fs::copy(&saved.path, &target).map_err(|e| e.to_string())?;
        (format!("Saved to {}", target.display()), None)
    };
    let shown_inline = saved.media_type.starts_with("image/") && saved.size <= MAX_QUEUE_IMAGE;
    if !shown_inline && let Some(folder) = saved.path.parent() {
        let _ = std::fs::remove_dir_all(folder);
    }
    Ok(done)
}

/// Every download since the app started, for a page that has just loaded.
#[tauri::command]
fn downloads(downloads: State<'_, Arc<Downloads>>) -> Vec<DownloadView> {
    downloads.views()
}

/// A page of the session's (or an agent's) repo log; `more` asks the next one of the open log.
#[tauri::command]
async fn git_log(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
    more: bool,
) -> Result<git::GitLogView, String> {
    hubs.git_log(&hub_id, &session_id, agent_id, more)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// Whether the open log's repo has moved since its first page.
#[tauri::command]
async fn git_log_moved(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
) -> Result<bool, String> {
    hubs.git_log_moved(&hub_id, &session_id, agent_id)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// A commit's message and files.
#[tauri::command]
async fn git_commit(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
    oid: String,
) -> Result<GitCommitInfo, String> {
    hubs.git_commit(&hub_id, &session_id, agent_id, &oid)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// The uncommitted changes of the session's (or an agent's) folder.
#[tauri::command]
async fn git_status(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
) -> Result<GitStatusInfo, String> {
    hubs.git_status(&hub_id, &session_id, agent_id)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// One file's diff as typed lines.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn git_diff(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    session_id: String,
    agent_id: Option<String>,
    source: GitDiffSource,
    oid: Option<String>,
    path: String,
    old_path: Option<String>,
) -> Result<git::GitDiffView, String> {
    let diff = GitDiffRef {
        session_id,
        agent_id,
        source,
        oid,
        path,
        old_path,
    };
    hubs.git_diff(&hub_id, diff)
        .await
        .map_err(|e| format!("{e:#}"))
}

/// The hub a session is on, for a link that names only the session.
#[tauri::command]
fn hub_of_session(hubs: State<'_, Arc<Hubs>>, session_id: String) -> Option<String> {
    hubs.hub_of_session(&session_id)
}

/// The usage readings to show and what each hub sent; later ones come as `usage` events.
#[tauri::command]
fn usage(hubs: State<'_, Arc<Hubs>>) -> usage::UsageView {
    hubs.usage()
}

/// The locks and landings of each machine; later ones come as `locks` events.
#[tauri::command]
fn locks(hubs: State<'_, Arc<Hubs>>) -> locks::LocksView {
    hubs.locks()
}

/// Marks a review item `seen`, `back` or `done`.
#[tauri::command]
fn queue_mark(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    item_id: String,
    mark: QueueMark,
) -> Result<(), String> {
    hubs.queue_mark(&hub_id, &item_id, mark)
        .map_err(|e| format!("{e:#}"))
}

/// Answers a decision in the review queue.
#[tauri::command]
fn queue_answer(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    item_id: String,
    text: String,
) -> Result<(), String> {
    hubs.queue_answer(&hub_id, &item_id, &text)
        .map_err(|e| format!("{e:#}"))
}

/// The page shows the review queue.
#[tauri::command]
fn queue_opened(hubs: State<'_, Arc<Hubs>>) {
    hubs.queue_opened(now_ms());
}

#[tauri::command]
fn settings(hubs: State<'_, Arc<Hubs>>) -> Settings {
    hubs.settings()
}

#[tauri::command]
fn set_settings(hubs: State<'_, Arc<Hubs>>, settings: Settings) -> Result<(), String> {
    hubs.set_settings(settings).map_err(|e| format!("{e:#}"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Opens a web link in the browser.
#[tauri::command]
async fn open_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("only http and https links open".into());
    }
    notifier::open_url(&app, &url).await
}

#[tauri::command]
fn take_link(link: State<'_, PendingLink>) -> Option<String> {
    link.0.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder
        .plugin(tauri_plugin_barcode_scanner::init())
        .plugin(tauri_plugin_deep_link::init());
    builder
        .plugin(keepalive::init())
        .plugin(dictation::init())
        .plugin(notifier::init())
        .manage(PendingLink::default())
        .manage(Arc::new(Downloads::default()))
        .setup(|app| {
            // CLAUDE_APP_DATA_DIR keeps a desktop test run away from the real credentials.
            let data_dir = match std::env::var_os("CLAUDE_APP_DATA_DIR") {
                Some(dir) => dir.into(),
                None => app.path().app_data_dir()?,
            };
            keepalive::log(&format!("setup, data in {}", data_dir.display()));
            keepalive::log(&format!(
                "quiet hours use the zone {}",
                hubs::local_zone_name()
            ));
            app.manage(dictation::for_app(app.handle(), &data_dir));
            // Before any hub starts, so that no fetch is writing a part.
            if let Ok(dir) = queue_files_dir(app.handle()) {
                files::clear_parts(&dir);
                files::prune(&dir, files::QUEUE_CACHE_MAX, None);
            }
            let hubs = Hubs::new(hubs::hubs_dir(&data_dir), hubs::device_name());
            app.manage(Arc::clone(&hubs));
            listen_for_links(app)?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                // A force-stop or a cleared shade leaves posts recorded that Android no longer shows.
                if let Some(active) = notifier::active(&handle).await {
                    hubs.keep_only_active(&active);
                }
                for error in hubs.start_saved() {
                    keepalive::log(&format!("skipped saved hub: {error}"));
                }
                let mut paired = !hubs.view().hubs.is_empty();
                keepalive::keep_connected(&handle, paired).await;
                let mut last = String::new();
                let mut minute = tokio::time::interval(Duration::from_secs(60));
                loop {
                    tokio::select! {
                        () = hubs.changed() => {
                            tokio::time::sleep(EMIT_EVERY).await;
                        }
                        _ = minute.tick() => {}
                    }
                    hubs.quiet_tick_now();
                    notifier::show(&handle, hubs.take_notification_changes()).await;
                    if hubs.take_board_change() {
                        let view = hubs.view();
                        let summary = keepalive::summary(&view);
                        if summary != last {
                            keepalive::log(&summary);
                            last = summary;
                        }
                        if paired != !view.hubs.is_empty() {
                            paired = !paired;
                            keepalive::keep_connected(&handle, paired).await;
                        }
                        let _ = handle.emit("board", view);
                    }
                    if hubs.take_usage_change() {
                        let _ = handle.emit("usage", hubs.usage());
                    }
                    if hubs.take_locks_change() {
                        let _ = handle.emit("locks", hubs.locks());
                    }
                    if let Some(delta) = hubs.transcript_delta() {
                        let _ = handle.emit("transcript", delta);
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(mobile)]
            if let tauri::WindowEvent::Resumed = event {
                let hubs = window.state::<Arc<Hubs>>();
                hubs.reconnect();
                // A start refused while in the background is made good here.
                if !hubs.view().hubs.is_empty() {
                    let handle = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        keepalive::keep_connected(&handle, true).await;
                    });
                }
            }
            #[cfg(not(mobile))]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![
            board,
            pair,
            remove_hub,
            reconnect,
            device_name,
            watch,
            open_transcript,
            close_transcript,
            load_older,
            answer,
            command,
            start_options,
            list_folder,
            create_folder,
            start_session,
            start_orchestrator,
            projects,
            project_sessions,
            slash_commands,
            prompt_image,
            tool_image,
            queue_image,
            queue_download,
            save_image,
            downloads,
            git_log,
            git_log_moved,
            git_commit,
            git_status,
            git_diff,
            hub_of_session,
            usage,
            locks,
            queue_mark,
            queue_answer,
            queue_opened,
            settings,
            set_settings,
            open_url,
            take_link,
            dictation::dictation_status,
            dictation::dictation_download,
            dictation::dictation_cancel,
            dictation::dictation_delete,
            dictation::dictation_start,
            dictation::dictation_stop,
            dictation::dictation_cancel_recording,
        ])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}

/// Links open the app on Android (a notification's click); on the desktop the first argument
/// stands in for one. The page takes the link when told, or when it loads.
fn listen_for_links(app: &tauri::App) -> tauri::Result<()> {
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_deep_link::DeepLinkExt;
        if let Ok(Some(urls)) = app.deep_link().get_current()
            && let Some(url) = urls.last()
        {
            app.state::<PendingLink>().set(url.to_string());
        }
        let handle = app.handle().clone();
        app.deep_link().on_open_url(move |event| {
            if let Some(url) = event.urls().last() {
                handle.state::<PendingLink>().set(url.to_string());
                let _ = handle.emit("link", ());
            }
        });
    }
    #[cfg(not(target_os = "android"))]
    if let Some(link) = std::env::args()
        .nth(1)
        .filter(|a| a.starts_with("claude-app://"))
    {
        app.state::<PendingLink>().set(link);
    }
    Ok(())
}
