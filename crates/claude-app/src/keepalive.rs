//! Keeping the hub connections while the app is in the background. On Android a foreground
//! service (`HubService` in `gen/android`) keeps the process from being frozen while any hub is
//! paired, and a change of the default network reconnects the hubs at once. Elsewhere these do
//! nothing.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};

use crate::hubs::BoardView;

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("keepalive")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            android::setup(app, api)?;
            #[cfg(not(target_os = "android"))]
            let _ = (app, api);
            Ok(())
        })
        .build()
}

/// Starts the service when `on`, stops it otherwise. Starting it again is harmless.
pub async fn keep_connected<R: Runtime>(app: &AppHandle<R>, on: bool) {
    #[cfg(target_os = "android")]
    android::keep_connected(app, on).await;
    #[cfg(not(target_os = "android"))]
    let _ = (app, on);
}

/// One line saying what the board holds, for the log: each hub's state and the sessions' count
/// and how many are busy. An event from a hub that changes the board changes it.
pub fn summary(view: &BoardView) -> String {
    use crate::hubs::Status;
    let hubs: Vec<String> = view
        .hubs
        .iter()
        .map(|h| {
            let state = match &h.status {
                Status::Connecting => "connecting".to_string(),
                Status::Connected { address } => format!("connected {address}"),
                Status::Disconnected { retry_in_s, .. } => format!("retry in {retry_in_s}s"),
                Status::Refused { .. } => "refused".to_string(),
            };
            format!("{} {state}", h.machine)
        })
        .collect();
    let live: Vec<_> = view
        .sessions
        .iter()
        .filter(|s| s.live && !s.ended)
        .collect();
    let busy = live.iter().filter(|s| s.busy).count();
    format!(
        "hubs [{}], sessions {} busy {busy}, questions {}",
        hubs.join(", "),
        live.len(),
        view.inbox.len()
    )
}

/// Writes to logcat on Android (stderr goes nowhere there), stderr elsewhere.
pub fn log(line: &str) {
    #[cfg(target_os = "android")]
    android::log(line);
    #[cfg(not(target_os = "android"))]
    eprintln!("claude-app: {line}");
}

#[cfg(target_os = "android")]
mod android {
    use std::ffi::{CString, c_char, c_int};
    use std::sync::Arc;

    use serde::Serialize;
    use tauri::ipc::Channel;
    use tauri::plugin::{PluginApi, PluginHandle};
    use tauri::{AppHandle, Manager, Runtime};

    use crate::hubs::Hubs;

    struct KeepAlive<R: Runtime>(PluginHandle<R>);

    #[derive(Serialize)]
    struct NetworkHandler {
        handler: Channel<serde_json::Value>,
    }

    pub fn setup<R: Runtime>(
        app: &AppHandle<R>,
        api: PluginApi<R, ()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let handle = api.register_android_plugin("local.claude.app", "KeepAlivePlugin")?;
        let app2 = app.clone();
        handle.run_mobile_plugin::<()>(
            "setNetworkHandler",
            NetworkHandler {
                handler: Channel::new(move |_| {
                    if let Some(hubs) = app2.try_state::<Arc<Hubs>>() {
                        log("default network changed: reconnecting");
                        hubs.reconnect();
                    }
                    Ok(())
                }),
            },
        )?;
        app.manage(KeepAlive(handle));
        Ok(())
    }

    pub async fn keep_connected<R: Runtime>(app: &AppHandle<R>, on: bool) {
        let Some(keepalive) = app.try_state::<KeepAlive<R>>() else {
            return;
        };
        let command = if on { "start" } else { "stop" };
        match keepalive
            .0
            .run_mobile_plugin_async::<()>(command, serde_json::json!({}))
            .await
        {
            Ok(()) => log(&format!("service: {command}")),
            Err(e) => log(&format!("service: {command} failed: {e}")),
        }
    }

    #[expect(
        unsafe_code,
        reason = "liblog has no safe binding without a new dependency"
    )]
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    const INFO: c_int = 4;

    #[expect(unsafe_code, reason = "the call into liblog")]
    pub fn log(line: &str) {
        let Ok(text) = CString::new(line) else {
            return;
        };
        // SAFETY: both are valid NUL-terminated strings that outlive the call.
        unsafe {
            __android_log_write(INFO, c"claude-app".as_ptr(), text.as_ptr());
        }
    }
}
