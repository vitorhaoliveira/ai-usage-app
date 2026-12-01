#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod group_api;
mod paths;
mod sources;
mod statusline;
mod tray;

fn main() {
    // The same executable serves Claude Code without opening any UI.
    if std::env::args().nth(1).as_deref() == Some("statusline") {
        statusline::run();
        return;
    }
    if let Err(e) = app::run() {
        eprintln!("ai-usage: {e}");
        std::process::exit(1);
    }
}
