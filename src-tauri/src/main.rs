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
    #[cfg(target_os = "linux")]
    use_x11();
    if let Err(e) = app::run() {
        eprintln!("ai-usage: {e}");
        std::process::exit(1);
    }
}

/// Wayland lets no app choose where its window goes, so the panel would open in the middle of
/// the screen. Its X11 compatibility layer does, so the app starts over on it when it is there.
#[cfg(target_os = "linux")]
fn use_x11() {
    use std::os::unix::process::CommandExt;
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if !set("WAYLAND_DISPLAY") || !set("DISPLAY") || set("GDK_BACKEND") {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        // Only returns when it fails, and then the app carries on as it is.
        let e = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env("GDK_BACKEND", "x11")
            .exec();
        eprintln!("ai-usage: could not restart on X11: {e}");
    }
}
