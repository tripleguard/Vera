#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "rust-chat")]
mod backend;
mod browser;
mod conpty;
mod files;
mod terminal;
mod widget;
mod seated;
mod media_music;
#[cfg(feature = "rust-chat")]
mod rust_chat;
#[cfg(feature = "rust-chat")]
mod voice;
#[cfg(feature = "rust-chat")]
mod managed_llama;
#[cfg(feature = "rust-chat")]
mod runtime_install;
#[cfg(feature = "rust-chat")]
mod runtime_release;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, TrayIconBuilder, TrayIconEvent},
    webview::NewWindowResponse,
    window::Color,
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, RunEvent, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const CHAT: &str = "chat";
const WIDGET: &str = "widget";
const WIDGET_WIDTH: f64 = 112.0;
const WIDGET_HEIGHT: f64 = 176.0;
const PREFERENCES: &str = "widget-preferences.json";
const LEGACY_IMPORT: &str = "legacy-import.json";

struct Desktop {
    profile: PathBuf,
    preferences: Mutex<Preferences>,
    widget_menu: CheckMenuItem<tauri::Wry>,
    chat_menu: MenuItem<tauri::Wry>,
    quit_menu: MenuItem<tauri::Wry>,
    last_toggle: Mutex<Option<Instant>>,
    widget_hidden: Mutex<Option<(Instant, tauri::async_runtime::JoinHandle<()>)>>,
    widget_position: Mutex<Option<PhysicalPosition<i32>>>,
    mini_actions: Mutex<VecDeque<MiniAction>>,
    projects: Mutex<()>,
    terminal: Mutex<Option<terminal::Session>>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    widget_visible: bool,
    widget_autonomy: bool,
    widget_seated: bool,
    #[serde(skip_serializing_if="Option::is_none")]
    widget_floating_home: Option<[i32; 2]>,
    #[serde(skip_serializing_if="Option::is_none")]
    widget_seat_anchor: Option<seated::Anchor>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            widget_visible: true,
            widget_autonomy: true,
            widget_seated: false,
            widget_floating_home: None,
            widget_seat_anchor: None,
        }
    }
}

impl Preferences {
    fn load(path: &Path, legacy: &Path) -> Self {
        fs::read(path)
            .or_else(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    fs::read(legacy)
                } else {
                    Err(error)
                }
            })
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, directory: &Path) -> io::Result<()> {
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.flush()?;
        file.persist(directory.join(PREFERENCES))?;
        Ok(())
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Theme {
    #[default]
    Obsidian,
    Daylight,
    Terminal,
    Sakura,
    Graphite,
    Aurora,
}

impl Theme {
    fn background(self) -> Color {
        let (r, g, b) = match self {
            Self::Obsidian => (0x17, 0x1b, 0x22),
            Self::Daylight => (0xf5, 0xf5, 0xf7),
            Self::Terminal => (0x07, 0x10, 0x0b),
            Self::Sakura => (0xff, 0xf5, 0xf8),
            Self::Graphite => (0x1c, 0x20, 0x27),
            Self::Aurora => (0x08, 0x15, 0x1a),
        };
        Color(r, g, b, 255)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowState {
    is_maximized: bool,
    is_full_screen: bool,
}

impl WindowState {
    fn read(window: &WebviewWindow) -> Self {
        Self {
            is_maximized: window.is_maximized().unwrap_or(false),
            is_full_screen: window.is_fullscreen().unwrap_or(false),
        }
    }
}

fn create_window(app: &AppHandle, label: &'static str) -> tauri::Result<WebviewWindow> {
    let state = app.state::<Desktop>();
    let dev_origin = app
        .config()
        .build
        .dev_url
        .as_ref()
        .filter(|_| !cfg!(feature = "custom-protocol"))
        .map(|url| url.origin());
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(if label == CHAT { "Vera" } else { "Vera Widget" })
        .decorations(false)
        .visible(false)
        .focused(false)
        .data_directory(state.profile.join("WebView2"))
        .disable_drag_drop_handler()
        .on_navigation(move |url| {
            let trusted = dev_origin
                .as_ref()
                .is_some_and(|origin| *origin == url.origin())
                || (url.scheme() == "http"
                    && url.host_str() == Some("tauri.localhost")
                    && url.port().is_none());
            trusted && matches!(url.path(), "/" | "/index.html")
        })
        .on_new_window(|_, _| NewWindowResponse::Deny);
    #[cfg(feature = "desktop-smoke")]
    let builder = if let Some(directory) = smoke_dir() {
        builder.initialization_script(
            fs::read_to_string(directory.join("renderer.js")).unwrap_or_default(),
        )
    } else {
        builder
    };
    let window = if label == CHAT {
        builder
            .inner_size(1280.0, 760.0)
            .min_inner_size(980.0, 640.0)
            .center()
            .background_color(Theme::default().background())
            .build()?
    } else {
        builder
            .inner_size(WIDGET_WIDTH, WIDGET_HEIGHT)
            .min_inner_size(WIDGET_WIDTH, WIDGET_HEIGHT)
            .max_inner_size(WIDGET_WIDTH, WIDGET_HEIGHT)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .focusable(false)
            .resizable(false)
            .build()?
    };
    if label == WIDGET {
        if let Some(monitor) = window.primary_monitor()? {
            let area = monitor.work_area();
            let scale = monitor.scale_factor();
            window.set_position(PhysicalPosition::new(
                area.position.x + (area.size.width as i32 - ((WIDGET_WIDTH + 20.0) * scale) as i32).max(0),
                area.position.y + (100.0 * scale) as i32,
            ))?;
        }
        // Win32 can apply its default minimum width during initial creation,
        // before the window's size constraints are available.
        window.set_size(LogicalSize::new(WIDGET_WIDTH, WIDGET_HEIGHT))?;
        widget::observe_drag(&window)?;
    }
    let events = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            events.app_handle().exit(0);
        }
        WindowEvent::Focused(true) if label == CHAT => renderer_idle(&events, false),
        WindowEvent::Resized(_) if label == CHAT => {
            let _ = events.emit("window-state-changed", WindowState::read(&events));
        }
        _ => {}
    });
    Ok(window)
}

// Restrict the hint to our own renderer. Embedded browser tabs have separate
// lifetimes, and the chat must continue processing IPC and terminal events.
fn renderer_idle(window: &WebviewWindow, idle: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;
    let _ = window.with_webview(move |webview| unsafe {
        if let Ok(core) = webview.controller().CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_19>())
        {
            let _ = core.SetMemoryUsageTargetLevel(if idle {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            });
        }
    });
}

fn open_chat(app: &AppHandle) -> tauri::Result<()> {
    let window = match app.get_webview_window(CHAT) {
        Some(window) => window,
        None => create_window(app, CHAT)?,
    };
    renderer_idle(&window, false);
    window.unminimize()?;
    window.show()?;
    window.set_focus()
}

fn release_hidden_widget(app: &AppHandle) {
    let hidden = Instant::now();
    let handle = app.clone();
    let task = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            let state = app.state::<Desktop>();
            let current = state.widget_hidden.lock().unwrap().as_ref()
                .is_some_and(|(since, _)| *since == hidden);
            if !current || state.preferences.lock().unwrap().widget_visible
            {
                return;
            }
            if let Some(widget) = app.get_webview_window(WIDGET) {
                if widget.is_visible().unwrap_or(true) { return; }
                if seated::restore(&widget).is_err() { return; }
                *state.widget_position.lock().unwrap() = widget.outer_position().ok();
                let _ = widget.destroy();
            }
        });
    });
    let state = app.state::<Desktop>();
    if let Some((_, old)) = state.widget_hidden.lock().unwrap().replace((hidden, task)) {
        old.abort();
    };
}

fn set_widget(app: &AppHandle, visible: bool) -> Result<Value, String> {
    let state = app.state::<Desktop>();
    let mut current = state.preferences.lock().unwrap();
    if visible {
        if let Some((_, pending)) = state.widget_hidden.lock().unwrap().take() {
            pending.abort();
        }
        let widget = match app.get_webview_window(WIDGET) {
            Some(widget) => widget,
            None => {
                let w = create_window(app, WIDGET).map_err(err)?;
                let previous = state.widget_position.lock().unwrap().take();
                if let Some(p) = previous.or_else(|| current.widget_floating_home
                    .filter(|_| current.widget_seated).map(|[x, y]| PhysicalPosition::new(x, y))) {
                    if seated::on_screen(&w, p).map_err(err)? { w.set_position(p).map_err(err)?; }
                }
                w
            }
        };
        renderer_idle(&widget, false);
        widget.show().map_err(err)?;
    } else if let Some(widget) = app.get_webview_window(WIDGET) {
        widget::stop(&widget, true);
        seated::hide_handle(&widget);
        widget.hide().map_err(err)?;
        renderer_idle(&widget, true);
        release_hidden_widget(app);
    }
    if current.widget_visible != visible {
        let next = Preferences {
            widget_visible: visible,
            ..*current
        };
        next.save(&state.profile).map_err(err)?;
        *current = next;
    }
    state.widget_menu.set_checked(visible).map_err(err)?;
    app.emit("widget-visibility-changed", visible)
        .map_err(err)?;
    Ok(json!({"visible": visible}))
}

fn set_widget_autonomy(app: &AppHandle, enabled: bool) -> Result<Value, String> {
    let state = app.state::<Desktop>();
    {
        let mut current = state.preferences.lock().unwrap();
        if current.widget_autonomy != enabled {
            let next = Preferences { widget_autonomy: enabled, ..*current };
            next.save(&state.profile).map_err(err)?;
            *current = next;
        }
    }
    if !enabled {
        if let Some(widget) = app.get_webview_window(WIDGET) {
            widget::cancel_roam(&widget);
        }
    }
    app.emit("widget-autonomy-changed", enabled).map_err(err)?;
    Ok(json!(enabled))
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn chat_only(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == CHAT {
        Ok(())
    } else {
        Err("Команда доступна в окне чата".into())
    }
}

fn chat_webview_only(caller: &tauri::Webview) -> Result<(), String> {
    if caller.label() == CHAT && caller.window().label() == CHAT {
        Ok(())
    } else {
        Err("Команда доступна в окне чата".into())
    }
}

#[tauri::command]
fn desktop_init(app: AppHandle, window: WebviewWindow) -> Value {
    let state = app.state::<Desktop>();
    #[cfg(feature = "rust-chat")]
    if let Some(chat) = app.try_state::<rust_chat::RustChat>() {
        return json!({"label": window.label(), "hasLegacyImport": false,
            "rustChatModel": chat.kernel.model()});
    }
    json!({"label": window.label(),
        "hasLegacyImport": window.label() == CHAT && state.profile.join(LEGACY_IMPORT).is_file()})
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
enum WindowOperation {
    ToggleChat,
    WidgetState,
    WidgetRun,
    WidgetGaze,
    WidgetMusicPlaying,
    WidgetCancelRoam,
    WidgetRoam,
    WidgetStop(bool),
    WidgetQuickAction(MiniAction),
    TakeWidgetActions,
    GetWidgetVisibility,
    SetWidgetVisibility(bool),
    GetWidgetAutonomy,
    GetWidgetSeated,
    SetWidgetSeated(bool),
    WidgetPerch,
    SetWidgetAutonomy(bool),
    ThemeUpdated(Theme),
    StartDragging,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum MiniAction {
    NewChat,
    Microphone,
}

async fn on_main<T: Send + 'static>(
    app: &AppHandle,
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(operation());
    })
    .map_err(err)?;
    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(err))
        .await
        .map_err(err)?
        .map_err(err)?
}

#[tauri::command]
async fn desktop_window(
    app: AppHandle,
    window: WebviewWindow,
    action: WindowOperation,
) -> Result<Value, String> {
    if matches!(
        action,
        WindowOperation::WidgetRun | WindowOperation::WidgetRoam |
            WindowOperation::WidgetStop(_) | WindowOperation::WidgetState | WindowOperation::WidgetGaze |
            WindowOperation::WidgetMusicPlaying | WindowOperation::WidgetCancelRoam |
            WindowOperation::WidgetQuickAction(_) | WindowOperation::WidgetPerch
    ) && window.label() != WIDGET {
        return Err("Команда доступна только мини-Вере".into());
    }
    if matches!(action, WindowOperation::SetWidgetAutonomy(_) | WindowOperation::SetWidgetSeated(_) | WindowOperation::TakeWidgetActions) {
        chat_only(&window)?;
    }
    if matches!(action, WindowOperation::WidgetState) {
        #[cfg(feature = "rust-chat")]
        if let Some(chat) = app.try_state::<rust_chat::RustChat>() {
            let kernel = chat.kernel.clone();
            return tauri::async_runtime::spawn_blocking(move || kernel.widget_state())
                .await
                .map_err(err);
        }
        return Ok(Value::Null);
    }
    if matches!(action, WindowOperation::WidgetMusicPlaying) {
        if smoke_dir().is_some() || !window.is_visible().unwrap_or(false) {
            return Ok(json!(false));
        }
        let request = tauri::async_runtime::spawn_blocking(media_music::playing);
        let playing = tokio::time::timeout(Duration::from_secs(3), request).await
            .ok().and_then(Result::ok).unwrap_or(false);
        return Ok(json!(playing));
    }
    let handle = app.clone();
    on_main(&app, move || {
        let state = handle.state::<Desktop>();
        match action {
            WindowOperation::WidgetState | WindowOperation::WidgetMusicPlaying => unreachable!(),
            WindowOperation::WidgetCancelRoam => { widget::cancel_roam(&window); Ok(Value::Null) },
            WindowOperation::WidgetQuickAction(action) => {
                open_chat(&handle).map_err(err)?;
                let mut queue = state.mini_actions.lock().unwrap();
                if queue.len() == 8 {
                    return Err("Команда мини-Веры ещё обрабатывается".into());
                }
                queue.push_back(action);
                handle.emit_to(CHAT, "mini-actions-ready", ()).map_err(err)?;
                Ok(Value::Null)
            }
            WindowOperation::TakeWidgetActions => {
                Ok(json!(std::mem::take(&mut *state.mini_actions.lock().unwrap())))
            }
            WindowOperation::WidgetGaze => widget::pointer_gaze(&window).map(|direction| json!(direction)).map_err(err),
            WindowOperation::WidgetRun => { if !seated::active(&window) { widget::run(&window, false)?; } Ok(Value::Null) },
            WindowOperation::GetWidgetSeated => Ok(json!(state.preferences.lock().unwrap().widget_seated)),
            WindowOperation::SetWidgetSeated(enabled) => {
                let mut current = state.preferences.lock().unwrap();
                if current.widget_seated != enabled {
                    let home = handle.get_webview_window(WIDGET).filter(|_| enabled).and_then(|w|{
                        widget::stop(&w, true);
                        w.outer_position().ok().map(|p| [p.x,p.y])
                    });
                    let next = Preferences { widget_seated:enabled, widget_floating_home:home, ..*current };
                    next.save(&state.profile).map_err(err)?;
                    *current = next;
                }
                drop(current);
                if let Some(widget) = handle.get_webview_window(WIDGET) {
                    if !enabled { seated::restore(&widget).map_err(err)?; }
                }
                handle.emit("widget-seated-changed", enabled).map_err(err)?;
                Ok(json!(enabled))
            }
            WindowOperation::WidgetPerch => {
                let enabled = state.preferences.lock().unwrap().widget_seated;
                if enabled && window.is_visible().map_err(err)? {
                    Ok(json!(seated::update(&window).map_err(err)?))
                } else { Ok(json!(seated::Status::Floating)) }
            }
            WindowOperation::WidgetRoam => {
                if state.preferences.lock().unwrap().widget_autonomy && !seated::active(&window) {
                    widget::run(&window, true)?;
                }
                Ok(Value::Null)
            }
            WindowOperation::WidgetStop(restore) => {
                widget::stop(&window, restore);
                Ok(Value::Null)
            }
            WindowOperation::GetWidgetVisibility => {
                Ok(json!(state.preferences.lock().unwrap().widget_visible))
            }
            WindowOperation::SetWidgetVisibility(visible) => set_widget(&handle, visible),
            WindowOperation::GetWidgetAutonomy => {
                Ok(json!(state.preferences.lock().unwrap().widget_autonomy))
            }
            WindowOperation::SetWidgetAutonomy(enabled) => set_widget_autonomy(&handle, enabled),
            WindowOperation::ToggleChat => {
                let mut last = state.last_toggle.lock().unwrap();
                if last.is_some_and(|last| last.elapsed() < Duration::from_millis(250)) {
                    return Ok(Value::Null);
                }
                *last = Some(Instant::now());
                if let Some(chat) = handle.get_webview_window(CHAT).filter(|chat| {
                    chat.is_visible().unwrap_or(false) && !chat.is_minimized().unwrap_or(false)
                }) {
                    chat.hide().map_err(err)?;
                    renderer_idle(&chat, true);
                } else {
                    open_chat(&handle).map_err(err)?;
                }
                Ok(Value::Null)
            }
            WindowOperation::ThemeUpdated(theme) => {
                if let Some(chat) = handle.get_webview_window(CHAT) {
                    chat.set_background_color(Some(theme.background()))
                        .map_err(err)?;
                }
                let other = if window.label() == CHAT { WIDGET } else { CHAT };
                handle.emit_to(other, "theme-changed", theme).map_err(err)?;
                Ok(Value::Null)
            }
            WindowOperation::StartDragging => {
                if window.label() == WIDGET {
                    if seated::active(&window) { return Ok(Value::Null); }
                    widget::stop(&window, false);
                }
                window.start_dragging().map_err(err)?;
                Ok(Value::Null)
            }
        }
    })
    .await
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum ChatOperation {
    MinimizeChat,
    ToggleChatFullscreen,
    StopTimerAlarm,
    QuitApp,
    RestartApp,
    #[cfg(feature = "rust-chat")]
    RuntimeUpdateStatus,
    WindowState,
}

#[tauri::command]
async fn desktop_chat(
    app: AppHandle,
    window: WebviewWindow,
    action: ChatOperation,
) -> Result<Value, String> {
    chat_only(&window)?;
    #[cfg(feature = "rust-chat")]
    if matches!(action, ChatOperation::RuntimeUpdateStatus) {
        return Ok(app.try_state::<rust_chat::RustChat>()
            .map_or(Value::Null, |chat| chat.runtime_update_snapshot()));
    }
    let handle = app.clone();
    on_main(&app, move || {
        match action {
            #[cfg(feature = "rust-chat")]
            ChatOperation::RuntimeUpdateStatus => unreachable!(),
            ChatOperation::WindowState => return Ok(json!(WindowState::read(&window))),
            ChatOperation::MinimizeChat => {
                window.minimize().map_err(err)?;
                renderer_idle(&window, true);
            }
            ChatOperation::ToggleChatFullscreen => {
                if window.is_fullscreen().map_err(err)? {
                    window.set_fullscreen(false).map_err(err)?;
                } else if window.is_maximized().map_err(err)? {
                    window.unmaximize().map_err(err)?;
                } else {
                    window.set_fullscreen(true).map_err(err)?;
                }
                window
                    .emit("window-state-changed", WindowState::read(&window))
                    .map_err(err)?;
            }
            ChatOperation::StopTimerAlarm | ChatOperation::QuitApp => {
                #[cfg(feature = "rust-chat")]
                if let Some(chat) = handle.try_state::<rust_chat::RustChat>() {
                    chat.kernel.stop_timer_alarm();
                }
                if matches!(action, ChatOperation::QuitApp) {
                    handle.exit(0);
                }
            }
            ChatOperation::RestartApp if smoke_dir().is_some() && cfg!(debug_assertions) => {
                let state = handle.state::<Desktop>();
                state.terminal.lock().unwrap().take();
                for window in handle.webview_windows().into_values() {
                    let _ = window.reload();
                }
            }
            ChatOperation::RestartApp => handle.request_restart(),
        }
        Ok(Value::Null)
    })
    .await
}

fn smoke_dir() -> Option<PathBuf> {
    #[cfg(feature = "desktop-smoke")]
    {
        std::env::var_os("VERA_SMOKE_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
    #[cfg(not(feature = "desktop-smoke"))]
    {
        None
    }
}

fn tray_text(en: bool) -> (&'static str, &'static str, &'static str) {
    if en { ("Open chat", "Show floating widget", "Exit") }
    else { ("Открыть чат", "Показывать плавающий виджет", "Выход") }
}

#[cfg(feature = "rust-chat")]
fn update_tray_language(app: &AppHandle, en: bool) {
    if let Some(desktop) = app.try_state::<Desktop>() {
        let (chat, widget, quit) = tray_text(en);
        let _ = desktop.chat_menu.set_text(chat);
        let _ = desktop.widget_menu.set_text(widget);
        let _ = desktop.quit_menu.set_text(quit);
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle();
    handle.manage(widget::Motion::default());
    handle.manage(seated::Perch::default());
    #[cfg(feature = "rust-chat")]
    let rust_profile = if rust_chat::requested() {
        let root = rust_chat::profile().map_err(io::Error::other)?;
        app.manage(rust_chat::RustChat::open(root.clone(), handle.clone()).map_err(io::Error::other)?);
        Some(root)
    } else { None };
    #[cfg(not(feature = "rust-chat"))]
    let rust_profile: Option<PathBuf> = None;
    let local_data = match std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        Some(directory) if directory.is_absolute() => directory,
        _ => app.path().local_data_dir()?,
    };
    let smoke = smoke_dir();
    let profile = rust_profile.as_ref().map_or_else(|| smoke.as_ref().map_or_else(
        || local_data.join("Vera/desktop"),
        |dir| dir.join("profile"),
    ), |root| if cfg!(feature = "rust-distribution") {
        root.parent().unwrap().join("Vera/desktop")
    } else { root.join("desktop") });
    let legacy = match rust_profile.as_ref().or(smoke.as_ref()) {
        Some(root) => root.join("legacy"),
        None => app.path().data_dir()?.join("Vera"),
    }.join(PREFERENCES);
    let preferences = Preferences::load(&profile.join(PREFERENCES), &legacy);
    #[cfg(feature = "rust-chat")]
    let en = handle.try_state::<rust_chat::RustChat>()
        .and_then(|chat| chat.kernel.profile(vera_core::ProfileAction::Language).ok())
        .and_then(|value| value.as_str().map(|locale| locale == "en"))
        .unwrap_or(false);
    #[cfg(not(feature = "rust-chat"))]
    let en = false;
    let (chat_label, widget_label, quit_label) = tray_text(en);
    let chat_menu = MenuItem::with_id(handle, "chat", chat_label, true, None::<&str>)?;
    let quit_menu = MenuItem::with_id(handle, "quit", quit_label, true, None::<&str>)?;
    let widget_menu = CheckMenuItem::with_id(
        handle,
        "widget",
        widget_label,
        true,
        preferences.widget_visible,
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        handle,
        &[
            &chat_menu,
            &widget_menu,
            &PredefinedMenuItem::separator(handle)?,
            &quit_menu,
        ],
    )?;
    handle.manage(Desktop {
        profile,
        preferences: Mutex::new(preferences),
        widget_menu,
        chat_menu,
        quit_menu,
        last_toggle: Mutex::new(None),
        widget_hidden: Mutex::new(None),
        widget_position: Mutex::new(None),
        mini_actions: Mutex::new(VecDeque::new()),
        projects: Mutex::new(()),
        terminal: Mutex::new(None),
    });
    handle.manage(browser::Browser::default());
    TrayIconBuilder::with_id("vera")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("Vera Agent")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "chat" => {
                if let Err(error) = open_chat(app) {
                    eprintln!("{error}");
                }
            }
            "widget" => {
                let visible = !app
                    .state::<Desktop>()
                    .preferences
                    .lock()
                    .unwrap()
                    .widget_visible;
                if let Err(error) = set_widget(app, visible) {
                    eprintln!("{error}");
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                if let Err(error) = open_chat(tray.app_handle()) {
                    eprintln!("{error}");
                }
            }
        })
        .build(handle)?;
    if !std::env::args_os().any(|arg| arg == "--autostart") {
        open_chat(handle)?;
    }
    if preferences.widget_visible {
        set_widget(handle, true)?;
    }
    #[cfg(feature = "rust-chat")]
    rust_chat::schedule_runtime_updates(handle.clone());
    Ok(())
}

fn main() {
    #[cfg(feature = "rust-chat")]
    vera_core::perf::mark("app_start", 0, None);
    #[cfg(feature = "rust-chat")]
    if voice::worker_requested() {
        std::process::exit(voice::worker());
    }
    #[cfg(feature = "rust-chat")]
    if let Some(result) = rust_chat::runtime_cli() {
        match result {
            Ok(message) => {
                println!("{message}");
                std::process::exit(0);
            }
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        }
    }
    #[cfg(feature = "desktop-smoke")]
    if smoke_dir().is_none() {
        eprintln!("Тестовая сборка Vera запускается через npm run test:renderer или npm run test:rust-chat.");
        std::process::exit(2);
    }
    let mut builder = tauri::Builder::default();
    #[cfg(feature = "rust-chat")]
    let rust_requested = rust_chat::requested();
    #[cfg(not(feature = "rust-chat"))]
    let rust_requested = {
        if std::env::args_os().any(|arg| {
            matches!(
                arg.to_str(),
                Some("--rust-chat" | "--rust-chat-install-runtime" | "--rust-chat-rollback-runtime"
                    | "--rust-chat-import-profile")
            )
        }) {
            eprintln!("Эта команда требует сборки с feature rust-chat");
            std::process::exit(2);
        }
        false
    };
    if smoke_dir().is_none()
        && (!rust_requested
            || (cfg!(feature = "rust-primary")
                && !cfg!(debug_assertions)
                && std::env::var_os("VERA_RUST_CHAT_PROFILE").is_none()))
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if args.iter().any(|arg| arg == "--autostart") {
                return;
            }
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(error) = open_chat(&handle) {
                    eprintln!("{error}");
                }
            });
        }));
    }
    builder
        .plugin(tauri_plugin_opener::init())
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            desktop_init,
            desktop_window,
            desktop_chat,
            files::desktop_files,
            files::read_workspace_file,
            files::read_legacy_import,
            files::finish_legacy_import,
            terminal::terminal_start,
            terminal::terminal_control,
            browser::browser_command,
            #[cfg(feature = "rust-chat")]
            rust_chat::agent_session,
            #[cfg(feature = "rust-chat")]
            rust_chat::agent_profile,
            #[cfg(feature = "rust-chat")]
            rust_chat::agent_upload,
            #[cfg(feature = "rust-chat")]
            rust_chat::agent_task,
            #[cfg(feature = "rust-chat")]
            rust_chat::agent_watch,
            #[cfg(feature = "rust-chat")]
            rust_chat::agent_unwatch
        ])
        .build(tauri::generate_context!())
        .expect("Vera desktop initialization failed")
        .run(|app, event| match event {
            #[cfg(feature = "rust-chat")]
            RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == CHAT => {
                if let Some(chat) = app.try_state::<rust_chat::RustChat>() {
                    chat.unwatch(None);
                }
            }
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            RunEvent::ExitRequested { .. } => {
                #[cfg(feature = "rust-chat")]
                if let Some(chat) = app.try_state::<rust_chat::RustChat>() {
                    chat.stop();
                }
                let state = app.state::<Desktop>();
                state.terminal.lock().unwrap().take();
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_preferences_migrate_and_recover() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.json");
        let profile = dir.path().join("new");
        let file = profile.join(PREFERENCES);
        fs::write(&old, r#"{"widgetVisible":false}"#).unwrap();
        let legacy = Preferences::load(&file, &old);
        assert!(!legacy.widget_visible);
        assert!(legacy.widget_autonomy);
        assert!(!legacy.widget_seated);
        Preferences {
            widget_visible: true,
            widget_autonomy: false,
            widget_seated: true,
            widget_floating_home: Some([10, 20]),
            widget_seat_anchor: None,
        }
        .save(&profile)
        .unwrap();
        Preferences {
            widget_visible: false,
            widget_autonomy: false,
            widget_seated: true,
            widget_floating_home: Some([10, 20]),
            widget_seat_anchor: None,
        }
        .save(&profile)
        .unwrap();
        let saved = Preferences::load(&file, &old);
        assert!(!saved.widget_visible);
        assert!(!saved.widget_autonomy);
        assert!(saved.widget_seated);
        assert_eq!(saved.widget_floating_home, Some([10, 20]));
        fs::write(&file, "{").unwrap();
        assert!(Preferences::load(&file, &old).widget_visible);
    }
}
