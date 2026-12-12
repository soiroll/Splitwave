// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Embed Info.plist into the binary so macOS reads NSMicrophoneUsageDescription
// even in dev mode (where the binary runs directly, without a bundled .app).
// The bundled .app uses the same Info.plist via bundle.macOS.infoPlist.
#[cfg(target_os = "macos")]
embed_plist::embed_info_plist!("../Info.plist");

fn main() {
    #[cfg(target_os = "windows")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--vb-cable-helper")) {
        std::process::exit(1);
    }
    splitwave_lib::run()
}
