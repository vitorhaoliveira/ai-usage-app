use crate::{
    group_api::{self, HttpApi},
    paths,
    sources::{self, ClaudeAuthSource, CodexSource, CopilotSource, CursorSource},
    tray,
};
use ai_usage_core::{
    Provider, Snapshot,
    alerts::Alerter,
    claude::{ClaudeProvider, limits::LimitsStore, settings},
    codex::{CodexProvider, SIGN_IN},
    collect,
    domain::left_text,
    error::Error,
    group::{GroupService, GroupView},
    prefs::Prefs,
    remote::{QuotaSource, RemoteProvider},
};
use chrono::Local;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_positioner::{Position, WindowExt};

const REFRESH: Duration = Duration::from_secs(15);
const TRAY_ID: &str = "main";
/// Linux panels report no clicks on the icon, only on its menu.
const MENU_ONLY: bool = cfg!(target_os = "linux");
/// Passed by the login entry, so starting with the computer opens nothing.
const BACKGROUND: &str = "--background";

struct AppState {
    latest: Mutex<Option<Snapshot>>,
    hidden_at: Mutex<Option<Instant>>,
    wake: mpsc::Sender<()>,
    group: Arc<GroupService>,
    codex_retry: Arc<AtomicBool>,
    claude_retry: Arc<AtomicBool>,
    sign_in: AtomicU64,
    prefs: Mutex<Prefs>,
    prefs_file: PathBuf,
    flags: Flags,
}

impl AppState {
    fn group_changed(&self) -> GroupView {
        let _ = self.wake.send(());
        self.group.view(Local::now().timestamp())
    }
}

/// Preferences read from other threads.
#[derive(Clone)]
struct Flags {
    codex: Arc<AtomicBool>,
    copilot: Arc<AtomicBool>,
    cursor: Arc<AtomicBool>,
}

impl Flags {
    fn new(p: &Prefs) -> Self {
        Self {
            codex: Arc::new(AtomicBool::new(p.codex)),
            copilot: Arc::new(AtomicBool::new(p.copilot)),
            cursor: Arc::new(AtomicBool::new(p.cursor)),
        }
    }

    fn apply(&self, p: &Prefs) {
        self.codex.store(p.codex, Ordering::Relaxed);
        self.copilot.store(p.copilot, Ordering::Relaxed);
        self.cursor.store(p.cursor, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum PrefKey {
    Notifications,
    Codex,
    Copilot,
    Cursor,
    Onboarded,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> Option<Snapshot> {
    lock(&state.latest).clone()
}

#[tauri::command]
fn get_group(state: State<'_, AppState>) -> GroupView {
    state.group.view(Local::now().timestamp())
}

// Group changes wait for the network, so they run off the main thread.
#[tauri::command(async)]
fn create_group(nickname: &str, state: State<'_, AppState>) -> Result<GroupView, String> {
    state.group.create(nickname)?;
    Ok(state.group_changed())
}

#[tauri::command(async)]
fn join_group(code: &str, nickname: &str, state: State<'_, AppState>) -> Result<GroupView, String> {
    state.group.join(code, nickname)?;
    Ok(state.group_changed())
}

#[tauri::command(async)]
fn leave_group(state: State<'_, AppState>) -> Result<GroupView, String> {
    state.group.leave()?;
    Ok(state.group_changed())
}

#[tauri::command(async)]
fn remove_member(id: &str, state: State<'_, AppState>) -> Result<GroupView, String> {
    state.group.remove(id)?;
    Ok(state.group_changed())
}

/// Opens Codex's own sign-in in the browser and returns at once. Calling it again starts over.
#[tauri::command]
fn sign_in_codex(app: AppHandle) {
    let attempt = app
        .state::<AppState>()
        .sign_in
        .fetch_add(1, Ordering::Relaxed)
        + 1;
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let current = || state.sign_in.load(Ordering::Relaxed) == attempt;
        if let Err(e) = sources::codex_sign_in(|| !current()) {
            eprintln!("ai-usage: {e}");
        }
        if current() {
            state.codex_retry.store(true, Ordering::Relaxed);
            let _ = state.wake.send(());
        }
    });
}

/// Turns Codex on and, when it is signed out, goes straight to its sign-in.
#[tauri::command(async)]
fn connect_codex(app: AppHandle) -> Result<(), String> {
    set_pref(PrefKey::Codex, true, app.state())?;
    if CodexSource.fetch().is_err_and(|e| e == SIGN_IN) {
        sign_in_codex(app);
    }
    Ok(())
}

#[tauri::command]
fn get_open_at_login(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Returns what the system reports afterwards, not what was asked.
#[tauri::command]
fn set_open_at_login(enabled: bool, app: AppHandle) -> Result<bool, String> {
    let login = app.autolaunch();
    if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        if settings::is_temporary(&exe) {
            return Err(Error::TemporaryLocation.to_string());
        }
        login.enable().map_err(|e| e.to_string())?;
    } else {
        login.disable().map_err(|e| e.to_string())?;
    }
    login.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_prefs(state: State<'_, AppState>) -> Prefs {
    lock(&state.prefs).clone()
}

#[tauri::command]
fn set_pref(key: PrefKey, value: bool, state: State<'_, AppState>) -> Result<Prefs, String> {
    let mut current = lock(&state.prefs);
    let mut next = current.clone();
    match key {
        PrefKey::Notifications => next.notifications = value,
        PrefKey::Codex => {
            next.codex = value;
            // Turning it off also abandons a sign-in still open.
            if !value {
                state.sign_in.fetch_add(1, Ordering::Relaxed);
            }
        }
        PrefKey::Copilot => next.copilot = value,
        PrefKey::Cursor => next.cursor = value,
        PrefKey::Onboarded => next.onboarded = value,
    }
    next.save(&state.prefs_file).map_err(|e| e.to_string())?;
    state.flags.apply(&next);
    *current = next.clone();
    let _ = state.wake.send(());
    Ok(next)
}

#[tauri::command]
fn set_limits_enabled(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    let path = paths::claude_dir()
        .map_err(|e| e.to_string())?
        .join("settings.json");
    let result = if enabled {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        settings::enable(&path, &exe)
    } else {
        settings::disable(&path)
    };
    result.map_err(|e| e.to_string())?;
    let _ = state.wake.send(());
    Ok(())
}

#[tauri::command]
fn resize_panel(height: f64, window: WebviewWindow) -> Result<(), String> {
    let height = height.clamp(120.0, 720.0);
    if MENU_ONLY {
        // GTK ignores a new size for a fixed window, even one set from code, and making it fixed
        // again afterwards brings the old size back.
        window.set_resizable(true).map_err(|e| e.to_string())?;
        keep_bottom_edge(&window, height);
    }
    let size = tauri::LogicalSize::new(340.0, height);
    window.set_size(size).map_err(|e| e.to_string())
}

/// A panel that opened above a bottom bar grows upwards, away from it.
fn keep_bottom_edge(window: &WebviewWindow, height: f64) -> Option<()> {
    let (at, was) = (window.outer_position().ok()?, window.inner_size().ok()?);
    let area = *window.current_monitor().ok()??.work_area();
    let was = was.height.cast_signed();
    let now = (height * window.scale_factor().ok()?).round() as i32;
    let middle = area.position.y + area.size.height.cast_signed() / 2;
    if at.y + was / 2 > middle {
        window
            .set_position(PhysicalPosition::new(at.x, at.y + was - now))
            .ok()?;
    }
    Some(())
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (wake, wait) = mpsc::channel();
    let prefs_file = paths::data_file("prefs.json")?;
    let prefs = Prefs::load(&prefs_file).unwrap_or_else(|e| {
        eprintln!("ai-usage: using default preferences: {e}");
        Prefs::default()
    });
    let flags = Flags::new(&prefs);
    let (providers, claude_retry, codex_retry) = build_providers(&flags, &wake)?;
    let server = group_api::server();
    let api = Box::new(HttpApi::new(server.clone().unwrap_or_default()));
    let group = Arc::new(GroupService::new(
        server,
        api,
        paths::data_file("group.json")?,
    ));
    let alerter = Alerter::load(paths::data_file("alerts.json")?);
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            MENU_ONLY.then(|| vec![BACKGROUND]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_positioner::init())
        .manage(AppState {
            latest: Mutex::new(None),
            hidden_at: Mutex::new(None),
            wake,
            group,
            codex_retry,
            claude_retry,
            sign_in: AtomicU64::new(0),
            prefs: Mutex::new(prefs),
            prefs_file,
            flags,
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_group,
            create_group,
            join_group,
            leave_group,
            remove_member,
            sign_in_codex,
            connect_codex,
            get_open_at_login,
            set_open_at_login,
            get_prefs,
            set_pref,
            set_limits_enabled,
            resize_panel
        ])
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => {
                let _ = window.hide();
                *lock(&window.state::<AppState>().hidden_at) = Some(Instant::now());
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
            }
            _ => {}
        })
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            build_tray(app.handle())?;
            // Some desktops show no tray icons at all, so there the panel opens with the app.
            if MENU_ONLY && !std::env::args().any(|a| a == BACKGROUND) {
                show(app.handle());
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                refresh_loop(&handle, providers, alerter, &wait);
            });
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}

type Providers = Vec<Box<dyn Provider>>;

/// Also returns the flags that make Claude and Codex retry, for after a sign-in.
fn build_providers(
    flags: &Flags,
    wake: &mpsc::Sender<()>,
) -> std::io::Result<(Providers, Arc<AtomicBool>, Arc<AtomicBool>)> {
    let wake = wake.clone();
    let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = wake.send(());
    });
    let claude_auth = RemoteProvider::new(
        "claude",
        "Claude",
        Arc::new(ClaudeAuthSource),
        Arc::default(),
        Arc::clone(&notify),
    );
    let claude_retry = claude_auth.retry_flag();
    let claude = ClaudeProvider::new(
        paths::claude_dir()?,
        LimitsStore::new(paths::limits_file()?),
        claude_auth,
    );
    let codex = RemoteProvider::new(
        "codex",
        "Codex",
        Arc::new(CodexSource),
        Arc::clone(&flags.codex),
        Arc::clone(&notify),
    );
    let codex_retry = codex.retry_flag();
    let copilot = RemoteProvider::new(
        "copilot",
        "GitHub Copilot",
        Arc::new(CopilotSource),
        Arc::clone(&flags.copilot),
        Arc::clone(&notify),
    );
    let cursor = RemoteProvider::new(
        "cursor",
        "Cursor",
        Arc::new(CursorSource::new(paths::cursor_db()?)),
        Arc::clone(&flags.cursor),
        notify,
    );
    let providers: Providers = vec![
        Box::new(claude),
        Box::new(CodexProvider::new(&paths::codex_dir()?, codex)),
        Box::new(copilot),
        Box::new(cursor),
    ];
    Ok((providers, claude_retry, codex_retry))
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let label = if MENU_ONLY { "Show or hide" } else { "Open" };
    let open = MenuItem::with_id(app, "open", label, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit AI Usage", true, None::<&str>)?;
    let builder = TrayIconBuilder::with_id(TRAY_ID);
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(tray_icon(None));
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(tray_icon(None));
    builder
        .tooltip("AI Usage")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" if MENU_ONLY => toggle_from_menu(app),
            "open" => show(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            tauri_plugin_positioner::on_tray_event(app, &event);
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle(app);
            }
        })
        .build(app)?;
    Ok(())
}

fn tray_icon(percent: Option<f64>) -> tauri::image::Image<'static> {
    // Only macOS recolors it: a mid blue works on light and dark bars elsewhere.
    let rgb = if cfg!(target_os = "macos") {
        [0; 3]
    } else {
        [79, 124, 255]
    };
    tray::ring(percent, rgb)
}

fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if !(MENU_ONLY && place(app, &w, false)) {
            // The tray position is unknown until the icon is first clicked.
            if w.move_window_constrained(Position::TrayCenter).is_err() {
                let _ = w.move_window(Position::TopRight);
            }
        }
        reveal(app, &w);
    }
}

fn toggle_from_menu(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
    } else if place(app, &w, true) {
        reveal(app, &w);
    } else {
        show(app);
    }
}

/// Puts the panel by the tray without knowing where the icon is. Right after the tray menu is
/// used the pointer is still on it. Otherwise, and on Wayland, where the pointer is only known
/// over the app's own windows, the tray is taken to be in the corner where desktops put it.
fn place(app: &AppHandle, w: &WebviewWindow, pointer_on_tray: bool) -> bool {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let pointer = (pointer_on_tray && !wayland)
        .then(|| app.cursor_position().ok())
        .flatten();
    let spot = || {
        let (monitor, tray) = if let Some(at) = pointer {
            (app.monitor_from_point(at.x, at.y).ok()??, at.cast())
        } else {
            let monitor = app.primary_monitor().ok()??;
            let area = *monitor.work_area();
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            let bottom = if desktop.to_uppercase().contains("KDE") {
                area.size.height.cast_signed()
            } else {
                0
            };
            let corner = PhysicalPosition::new(
                area.position.x + area.size.width.cast_signed(),
                area.position.y + bottom,
            );
            (monitor, corner)
        };
        // The outer size is empty until the window is first shown.
        Some(tray::beside(
            tray,
            monitor.work_area(),
            w.inner_size().ok()?,
        ))
    };
    spot().is_some_and(|spot| w.set_position(spot).is_ok())
}

fn reveal(app: &AppHandle, w: &WebviewWindow) {
    let _ = w.show();
    let _ = w.set_focus();
    // People come back right after signing in, so check without waiting for the next try.
    app.state::<AppState>()
        .claude_retry
        .store(true, Ordering::Relaxed);
    // Lets the panel replay its opening animation.
    let _ = app.emit("shown", ());
    let _ = app.state::<AppState>().wake.send(());
}

fn toggle(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    // Clicking the icon blurs and hides the panel; do not reopen it right away.
    let just_hidden = lock(&app.state::<AppState>().hidden_at)
        .is_some_and(|t| t.elapsed() < Duration::from_millis(300));
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
    } else if !just_hidden {
        show(app);
    }
}

fn send_alerts(app: &AppHandle, alerter: &mut Alerter, snapshot: &Snapshot) {
    if !lock(&app.state::<AppState>().prefs).notifications {
        return;
    }
    let alerts = alerter.check(snapshot);
    if alerts.is_empty() {
        return;
    }
    if let Err(e) = alerter.save() {
        eprintln!("ai-usage: could not save sent alerts: {e}");
    }
    for a in alerts {
        let sent = app
            .notification()
            .builder()
            .title(a.title)
            .body(a.body)
            .show();
        if let Err(e) = sent {
            eprintln!("ai-usage: could not show notification: {e}");
        }
    }
}

fn sync_group(app: &AppHandle, snapshot: &Snapshot) {
    let group = Arc::clone(&app.state::<AppState>().group);
    if group.begin_sync(snapshot.generated_at) {
        let (app, snapshot) = (app.clone(), snapshot.clone());
        std::thread::spawn(move || {
            group.sync(&snapshot);
            let _ = app.emit("group", group.view(snapshot.generated_at));
        });
    }
    let state = app.state::<AppState>();
    let _ = app.emit("group", state.group.view(snapshot.generated_at));
}

fn refresh_loop(
    app: &AppHandle,
    mut providers: Providers,
    mut alerter: Alerter,
    wait: &mpsc::Receiver<()>,
) {
    loop {
        let snapshot = collect(&mut providers, Local::now());
        send_alerts(app, &mut alerter, &snapshot);
        sync_group(app, &snapshot);
        let tightest = snapshot.tightest();
        let left = tightest.map(|(l, _)| tray::left(l));
        if let Some(t) = app.tray_by_id(TRAY_ID) {
            let icon = Some(tray_icon(left));
            #[cfg(target_os = "macos")]
            let _ = t.set_icon_templated(icon);
            #[cfg(not(target_os = "macos"))]
            let _ = t.set_icon(icon);
            let _ = t.set_title(tray::title(tightest, snapshot.generated_at));
            let label = tightest.map_or("AI Usage".into(), |(l, stale)| {
                format!("AI Usage: {} left", left_text(l.used_percent, stale))
            });
            let _ = t.set_tooltip(Some(label));
        }
        *lock(&app.state::<AppState>().latest) = Some(snapshot.clone());
        let _ = app.emit("snapshot", snapshot);
        if let Err(mpsc::RecvTimeoutError::Disconnected) = wait.recv_timeout(REFRESH) {
            return;
        }
        while wait.try_recv().is_ok() {}
    }
}
