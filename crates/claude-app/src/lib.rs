//! The phone app: a Tauri shell around the page in `ui/`. Android starts it through
//! `mobile_entry_point`; `src/main.rs` runs the same app on the desktop.

pub mod board;
pub mod hubs;

use std::sync::Arc;
use std::time::Duration;

use tauri::{Emitter, Manager, State};

use crate::hubs::{BoardView, Hubs};

/// Board updates closer together than this go to the page as one.
const EMIT_EVERY: Duration = Duration::from_millis(100);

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
fn reconnect(hubs: State<'_, Arc<Hubs>>) {
    hubs.reconnect();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .setup(|app| {
            // CLAUDE_APP_DATA_DIR keeps a desktop test run away from the real credentials.
            let data_dir = match std::env::var_os("CLAUDE_APP_DATA_DIR") {
                Some(dir) => dir.into(),
                None => app.path().app_data_dir()?,
            };
            let hubs = Hubs::new(hubs::hubs_dir(&data_dir), hubs::device_name());
            app.manage(Arc::clone(&hubs));
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                for error in hubs.start_saved() {
                    eprintln!("claude-app: skipped saved hub: {error}");
                }
                loop {
                    hubs.changed().await;
                    tokio::time::sleep(EMIT_EVERY).await;
                    let _ = handle.emit("board", hubs.view());
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(mobile)]
            if let tauri::WindowEvent::Resumed = event {
                window.state::<Arc<Hubs>>().reconnect();
            }
            #[cfg(not(mobile))]
            let _ = (window, event);
        })
        .invoke_handler(tauri::generate_handler![board, pair, remove_hub, reconnect])
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
