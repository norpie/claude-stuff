//! The phone app: a Tauri shell around the page in `ui/`. Android starts it through
//! `mobile_entry_point`; `src/main.rs` runs the same app on the desktop.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("the Tauri app failed to start");
}
