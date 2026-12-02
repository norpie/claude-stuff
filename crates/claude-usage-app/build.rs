fn main() {
    // `generate_context!` embeds the page, and cargo doesn't know it reads these files.
    println!("cargo:rerun-if-changed=ui");
    tauri_build::build();
}
