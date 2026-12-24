//! Android notifications for the hubs' notifications. `NotifierPlugin` in `gen/android` draws
//! what [`show`] hands it and reports the app's foreground state and answers given from a
//! notification's buttons. On the desktop `show` only logs.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};

use crate::downloads::Notice;
use crate::keepalive::log;
use crate::notifications::Change;

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("notifier")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            android::setup(app, api)?;
            #[cfg(not(target_os = "android"))]
            let _ = (app, api);
            Ok(())
        })
        .build()
}

/// Posts and cancels the Android notifications; the desktop only logs them.
pub async fn show<R: Runtime>(app: &AppHandle<R>, changes: Vec<Change>) {
    for change in changes {
        log(&match &change {
            Change::Post(p) => format!("notification post {}: {}", p.tag, p.title),
            Change::Cancel { tag } => format!("notification cancel {tag}"),
        });
        #[cfg(target_os = "android")]
        android::show(app, &change).await;
        #[cfg(not(target_os = "android"))]
        let _ = app;
    }
}

/// The tags of the notifications Android shows for the app: `None` on the desktop, or when the
/// plugin can't say.
pub async fn active<R: Runtime>(app: &AppHandle<R>) -> Option<Vec<String>> {
    #[cfg(target_os = "android")]
    return android::active(app).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        None
    }
}

/// Opens a web link in the browser; the desktop only logs it.
pub async fn open_url<R: Runtime>(app: &AppHandle<R>, url: &str) -> Result<(), String> {
    log(&format!("open {url}"));
    #[cfg(target_os = "android")]
    return android::open(app, url).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

/// Draws a download's notification; the desktop has none.
pub async fn download<R: Runtime>(app: &AppHandle<R>, notice: &Notice) {
    #[cfg(target_os = "android")]
    android::download(app, notice).await;
    #[cfg(not(target_os = "android"))]
    let _ = (app, notice);
}

/// A file saved to Downloads, with the name Android gave it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Debug, serde::Deserialize)]
pub struct Saved {
    pub uri: String,
    pub name: String,
}

/// Saves a file into the Downloads folder through MediaStore and, with `install`, opens it (an APK
/// opens the installer). Android only.
pub async fn save<R: Runtime>(
    app: &AppHandle<R>,
    path: &std::path::Path,
    name: &str,
    mime: &str,
    install: bool,
) -> Result<Saved, String> {
    #[cfg(target_os = "android")]
    return android::save(app, path, name, mime, install).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path, name, mime, install);
        Err("saving to Downloads is for Android".to_string())
    }
}

/// What the plugin reports.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Foreground {
        on: bool,
    },
    Answer {
        tag: String,
        hub_id: String,
        session_id: String,
        question_id: String,
        label: Option<String>,
        text: Option<String>,
    },
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::Arc;

    use serde::Serialize;
    use tauri::ipc::Channel;
    use tauri::plugin::{PluginApi, PluginHandle};
    use tauri::{AppHandle, Manager, Runtime};

    use super::{Event, Saved, log};
    use crate::downloads::Notice;
    use crate::hubs::{Choice, Hubs};
    use crate::notifications::Change;

    struct Notifier<R: Runtime>(PluginHandle<R>);

    #[derive(Serialize)]
    struct EventHandler {
        handler: Channel<serde_json::Value>,
    }

    pub fn setup<R: Runtime>(
        app: &AppHandle<R>,
        api: PluginApi<R, ()>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let handle = api.register_android_plugin("local.claude.app", "NotifierPlugin")?;
        let app2 = app.clone();
        handle.run_mobile_plugin::<()>(
            "setEventHandler",
            EventHandler {
                handler: Channel::new(move |body| {
                    match body.deserialize::<Event>() {
                        Ok(event) => on_event(&app2, event),
                        Err(e) => log(&format!("notifier: unreadable event: {e}")),
                    }
                    Ok(())
                }),
            },
        )?;
        app.manage(Notifier(handle));
        Ok(())
    }

    fn on_event<R: Runtime>(app: &AppHandle<R>, event: Event) {
        let Some(hubs) = app.try_state::<Arc<Hubs>>() else {
            return;
        };
        match event {
            Event::Foreground { on } => hubs.set_foreground(on),
            Event::Answer {
                tag,
                hub_id,
                session_id,
                question_id,
                label,
                text,
            } => {
                let choice = match (label, text) {
                    (_, Some(text)) => Choice::Text(text),
                    (Some(label), None) => Choice::Label(label),
                    (None, None) => return,
                };
                if let Err(e) = hubs.answer_choice(&hub_id, &session_id, &question_id, choice) {
                    let error = format!("{e:#}");
                    log(&format!("answer from {tag} failed: {error}"));
                    hubs.repost(&tag, &error);
                }
            }
        }
    }

    #[derive(serde::Deserialize)]
    struct Active {
        tags: Vec<String>,
    }

    pub async fn active<R: Runtime>(app: &AppHandle<R>) -> Option<Vec<String>> {
        let notifier = app.try_state::<Notifier<R>>()?;
        match notifier
            .0
            .run_mobile_plugin_async::<Active>("active", serde_json::json!({}))
            .await
        {
            Ok(active) => Some(active.tags),
            Err(e) => {
                log(&format!("notification active failed: {e}"));
                None
            }
        }
    }

    pub async fn open<R: Runtime>(app: &AppHandle<R>, url: &str) -> Result<(), String> {
        let notifier = app
            .try_state::<Notifier<R>>()
            .ok_or("the notifier isn't running")?;
        notifier
            .0
            .run_mobile_plugin_async::<()>("open", serde_json::json!({ "url": url }))
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn save<R: Runtime>(
        app: &AppHandle<R>,
        path: &std::path::Path,
        name: &str,
        mime: &str,
        install: bool,
    ) -> Result<Saved, String> {
        let notifier = app
            .try_state::<Notifier<R>>()
            .ok_or("the notifier isn't running")?;
        notifier
            .0
            .run_mobile_plugin_async::<Saved>(
                "save",
                serde_json::json!({
                    "path": path.to_string_lossy(),
                    "name": name,
                    "mime": mime,
                    "install": install,
                }),
            )
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn download<R: Runtime>(app: &AppHandle<R>, notice: &Notice) {
        let Some(notifier) = app.try_state::<Notifier<R>>() else {
            return;
        };
        if let Err(e) = notifier
            .0
            .run_mobile_plugin_async::<()>("download", notice)
            .await
        {
            log(&format!("notification download failed: {e}"));
        }
    }

    pub async fn show<R: Runtime>(app: &AppHandle<R>, change: &Change) {
        let Some(notifier) = app.try_state::<Notifier<R>>() else {
            return;
        };
        let (command, args) = match change {
            Change::Post(post) => ("post", serde_json::to_value(post)),
            Change::Cancel { tag } => ("cancel", Ok(serde_json::json!({ "tag": tag }))),
        };
        let Ok(args) = args else {
            return;
        };
        if let Err(e) = notifier
            .0
            .run_mobile_plugin_async::<()>(command, args)
            .await
        {
            log(&format!("notification {command} failed: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_from_the_plugin_parse() {
        let e: Event = serde_json::from_str(r#"{"event":"foreground","on":false}"#).unwrap();
        assert_eq!(e, Event::Foreground { on: false });
        let e: Event = serde_json::from_str(
            r#"{"event":"answer","tag":"h/n","hub_id":"h","session_id":"s","question_id":"q","label":"A"}"#,
        )
        .unwrap();
        assert_eq!(
            e,
            Event::Answer {
                tag: "h/n".into(),
                hub_id: "h".into(),
                session_id: "s".into(),
                question_id: "q".into(),
                label: Some("A".into()),
                text: None,
            }
        );
    }
}
