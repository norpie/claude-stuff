//! The usage window: `claude-usage-app [--toggle]`. A Tauri shell around the page in `ui/`, fed
//! from the daemon's `state.json` and store, read-only.

mod data;
mod instance;
#[cfg(target_os = "linux")]
mod theme;
mod watch;

use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;

use claude_usage::store::default_state_dir;
use data::Payload;
use instance::{Claim, Msg};
use jiff::Timestamp;
use tauri::{Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "main";
/// The Wayland app id (X11 class), for window rules.
#[cfg(target_os = "linux")]
const APP_ID: &str = "claude-usage";
const USAGE: &str = "usage: claude-usage-app [--toggle]

Opens the usage window. With --toggle, closes it instead when it is already open.";

const SHOW_ANYWAY: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(target_os = "linux")]
fn surface(scheme: theme::Scheme) -> tauri::window::Color {
    let (r, g, b) = scheme.surface();
    tauri::window::Color(r, g, b, 255)
}

#[derive(Default)]
struct Latest(Mutex<Option<Payload>>);

struct StateDir(Option<PathBuf>);

/// The page calls this once it has drawn; the window stays hidden until then, so it never shows
/// a blank webview.
#[tauri::command]
fn ready(window: tauri::WebviewWindow) {
    let _ = window.show();
}

/// The page calls this once on load; later updates come as `view` events.
#[tauri::command]
fn view(latest: tauri::State<Latest>, dir: tauri::State<StateDir>) -> Payload {
    let mut l = latest.0.lock().unwrap();
    l.get_or_insert_with(|| data::load(dir.0.as_deref(), Timestamp::now()))
        .clone()
}

/// WebKitGTK scales the page by GTK's font DPI, and where nothing sets one (Hyprland without
/// xsettings or a GNOME settings daemon) GTK reports -1, which WebKit takes literally: a device
/// pixel ratio of -1/96 and a page of 9000000px fonts and negative widths. Assume 96 there.
#[cfg(target_os = "linux")]
fn fix_dpi() {
    use gtk::prelude::*;
    if let Some(s) = gtk::Settings::default()
        && s.gtk_xft_dpi() <= 0
    {
        s.set_gtk_xft_dpi(96 * 1024);
    }
}

fn main() {
    let toggle = match std::env::args().nth(1).as_deref() {
        None => false,
        Some("--toggle") => true,
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return;
        }
        Some(other) => {
            eprintln!("unknown argument {other:?}\n\n{USAGE}");
            std::process::exit(2);
        }
    };
    let socket = instance::socket_path();
    let msg = if toggle { Msg::Toggle } else { Msg::Show };
    let listener = match instance::claim(&socket, msg) {
        Ok(Claim::Sent) => return,
        Ok(Claim::Primary(l)) => l,
        Err(e) => {
            eprintln!("claude-usage-app: {}: {e}", socket.display());
            std::process::exit(1);
        }
    };

    #[cfg(target_os = "linux")]
    gtk::glib::set_prgname(Some(APP_ID));

    let dir = default_state_dir();
    let app = tauri::Builder::default()
        .manage(Latest::default())
        .manage(StateDir(dir.clone()))
        .invoke_handler(tauri::generate_handler![view, ready])
        .setup(move |app| {
            #[cfg(target_os = "linux")]
            fix_dpi();
            #[cfg(target_os = "linux")]
            let bus = theme::session();
            let builder =
                WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
                    .title("Claude usage")
                    .inner_size(560.0, 750.0)
                    .min_inner_size(400.0, 480.0)
                    .decorations(false)
                    .visible(false);
            #[cfg(target_os = "linux")]
            let builder = {
                let scheme = bus.as_ref().map_or(theme::Scheme::Default, theme::read);
                builder
                    .initialization_script(scheme.script())
                    .background_color(surface(scheme))
            };
            builder.build()?;
            #[cfg(target_os = "linux")]
            if let Some(bus) = &bus {
                let handle = app.handle().clone();
                theme::watch(bus, move |scheme| {
                    if let Some(w) = handle.get_webview_window(LABEL) {
                        let _ = w.set_background_color(Some(surface(scheme)));
                        let _ = w.eval(scheme.script());
                    }
                });
            }
            // Shown by `ready` once the page has drawn; this is for a page that never says so.
            let handle = app.handle().clone();
            thread::spawn(move || {
                thread::sleep(SHOW_ANYWAY);
                if let Some(w) = handle.get_webview_window(LABEL) {
                    let _ = w.show();
                }
            });

            let handle = app.handle().clone();
            thread::spawn(move || {
                instance::serve(listener, |msg| match msg {
                    Msg::Toggle => handle.exit(0),
                    Msg::Show => {
                        if let Some(w) = handle.get_webview_window(LABEL) {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                })
            });

            let handle = app.handle().clone();
            thread::spawn(move || {
                let Some(dir) = dir else {
                    return;
                };
                let timing = watch::Timing::default();
                watch::run(&dir, &timing, || {
                    let p = data::load(Some(&dir), Timestamp::now());
                    *handle.state::<Latest>().0.lock().unwrap() = Some(p.clone());
                    let _ = handle.emit("view", p);
                    true
                });
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("building the window");

    app.run(move |_, ev| {
        if let RunEvent::Exit = ev {
            let _ = std::fs::remove_file(&socket);
        }
    });
}
