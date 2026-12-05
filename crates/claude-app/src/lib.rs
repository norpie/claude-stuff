//! The phone app: a Tauri shell around the page in `ui/`. Android starts it through
//! `mobile_entry_point`; `src/main.rs` runs the same app on the desktop.

pub mod board;
pub mod commands;
pub mod hubs;
pub mod keepalive;
pub mod notifications;
pub mod notifier;
pub mod queue;
pub mod settings;
pub mod slash;
pub mod starts;
pub mod transcript;
pub mod usage;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use claude_hub::protocol::{
    Action, Answers, FolderCreated, FolderListing, ProjectList, ProjectSessions, SlashCommandList,
    StartOptions, ToolImageRef,
};
use tauri::{Emitter, Manager, State};

use crate::hubs::{BoardView, Hubs, TranscriptKey};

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
async fn pair(hubs: State<'_, Arc<Hubs>>, payload: String) -> Result<String, String> {
    hubs.pair(&payload).await.map_err(|e| format!("{e:#}"))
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
fn reconnect(hubs: State<'_, Arc<Hubs>>) {
    hubs.reconnect();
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
fn start_session(
    hubs: State<'_, Arc<Hubs>>,
    hub_id: String,
    root: String,
    path: String,
    model: Option<String>,
    agent: Option<String>,
    resume: Option<String>,
) -> Result<String, String> {
    hubs.start_session(&hub_id, &root, &path, model, agent, resume)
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
        .plugin(notifier::init())
        .manage(PendingLink::default())
        .setup(|app| {
            // CLAUDE_APP_DATA_DIR keeps a desktop test run away from the real credentials.
            let data_dir = match std::env::var_os("CLAUDE_APP_DATA_DIR") {
                Some(dir) => dir.into(),
                None => app.path().app_data_dir()?,
            };
            keepalive::log(&format!("setup, data in {}", data_dir.display()));
            let hubs = Hubs::new(hubs::hubs_dir(&data_dir), hubs::device_name());
            app.manage(Arc::clone(&hubs));
            listen_for_links(app)?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                for error in hubs.start_saved() {
                    keepalive::log(&format!("skipped saved hub: {error}"));
                }
                let mut paired = !hubs.view().hubs.is_empty();
                keepalive::keep_connected(&handle, paired).await;
                let mut last = String::new();
                loop {
                    hubs.changed().await;
                    tokio::time::sleep(EMIT_EVERY).await;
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
            projects,
            project_sessions,
            slash_commands,
            prompt_image,
            tool_image,
            hub_of_session,
            usage,
            take_link,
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
