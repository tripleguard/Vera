use crate::{err, Desktop, CHAT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    net::IpAddr,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{
    webview::{NewWindowResponse, WebviewBuilder},
    AppHandle, Emitter, EventTarget, Manager, PhysicalPosition, PhysicalSize, Url, Webview,
    WebviewUrl,
};
mod webview;
#[cfg(feature = "rust-chat")]
pub(crate) mod search;
use webview::{cdp, native, observe_navigation, protect, set_suspended};

const MAX_TABS: usize = 3;
const BLANK: &str = "about:blank";
const PAGE_SCRIPT: &str = include_str!("browser_page.js");

#[derive(Default)]
pub struct Browser {
    state: Mutex<BrowserState>,
    operation: tauri::async_runtime::Mutex<()>,
    cancelled: Mutex<VecDeque<String>>,
    search_session: tokio::sync::watch::Sender<String>,
    search_slot: tokio::sync::Mutex<()>,
    #[cfg(feature = "rust-chat")]
    search_pause: Mutex<Option<std::time::Instant>>,
}

#[derive(Default)]
struct BrowserState {
    version: u64,
    session: String,
    active: Option<String>,
    bounds: Option<Bounds>,
    tabs: Vec<Tab>,
}

struct Tab {
    #[cfg(feature = "rust-chat")]
    preview: bool,
    session: String,
    view: Webview,
    info: TabInfo,
    navigation: Option<u64>,
    visible: bool,
    world: Option<i64>,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct TabInfo {
    id: String,
    url: String,
    title: String,
    loading: bool,
    ready: bool,
    failed: bool,
    document: u64,
    can_go_back: bool,
    can_go_forward: bool,
}

#[derive(Clone, Copy, Deserialize)]
pub struct Bounds {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Permit {
    request_id: String,
    deadline: u64,
    #[serde(default)]
    workflow: bool,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Command {
    SearchSession,
    Layout {
        bounds: Option<Bounds>,
    },
    Open {
        url: Option<String>,
        workflow: Option<bool>,
    },
    Select {
        tab_id: String,
    },
    Close {
        tab_id: String,
    },
    DiscardSession,
    Navigate {
        tab_id: String,
        url: String,
    },
    Back {
        tab_id: String,
    },
    Forward {
        tab_id: String,
    },
    Reload {
        tab_id: String,
    },
    Observe {
        tab_id: String,
        query: Option<String>,
        workflow: Option<bool>,
        document: Option<u64>,
    },
    AgentBack { tab_id: String, url: String, document: u64 },
    Scroll { tab_id: String, direction: String, document: u64 },
    Click {
        tab_id: String,
        element: String,
        preview: Option<String>,
        workflow: Option<bool>,
        document: Option<u64>,
    },
    Fill {
        tab_id: String,
        element: String,
        text: String,
        submit: Option<bool>,
        workflow: Option<bool>,
        document: Option<u64>,
    },
    Cancel {
        request_id: String,
    },
}

impl Browser {
    fn permits(&self, app: &AppHandle, permit: &Permit) -> bool {
        if permit.workflow {
            #[cfg(feature = "rust-chat")]
            if !app.try_state::<crate::rust_chat::RustChat>().is_some_and(|chat| chat.kernel.browser_request_active(&permit.request_id)) { return false; }
            #[cfg(not(feature = "rust-chat"))]
            { return false; }
        }
        !permit.request_id.is_empty()
            && permit.request_id.len() <= 64
            && deadline_ok(permit.deadline)
            && !self.cancelled.lock().unwrap().contains(&permit.request_id)
    }

    fn cancel(&self, request_id: String) {
        if request_id.is_empty() || request_id.len() > 64 {
            return;
        }
        let mut cancelled = self.cancelled.lock().unwrap();
        if cancelled.len() >= 32 {
            cancelled.pop_front();
        }
        cancelled.push_back(request_id);
    }
}

impl BrowserState {
    fn tab(&self, id: &str, session: &str) -> Result<&Tab, String> {
        self.tabs
            .iter()
            .find(|t| t.info.id == id && t.session == session)
            .ok_or_else(|| "Вкладка закрыта или принадлежит другому чату".into())
    }

    fn snapshot(&self) -> Value {
        json!({"session": self.session, "active": self.active, "version": self.version, "visible": self.bounds.is_some(),
            "tabs": self.tabs.iter().filter(|t| t.session == self.session).map(|t| &t.info).collect::<Vec<_>>(),
            "atLimit": self.tabs.len() >= MAX_TABS})
    }

    fn select_session(&mut self, session: String) {
        if self.session != session {
            self.session = session;
            self.active = self
                .tabs
                .iter()
                .rev()
                .find(|t| t.session == self.session)
                .map(|t| t.info.id.clone());
        }
    }
}

fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or_else(
            || ip.segments()[0] & 0xe000 != 0x2000,
            |mapped| is_local_ip(mapped.into()),
        ),
    }
}

fn fixture_port() -> Option<u16> {
    crate::smoke_dir().and_then(|_| {
        std::env::var("VERA_BROWSER_FIXTURE_PORT")
            .ok()?
            .parse()
            .ok()
    })
}

fn tab_port(session: &str, permit: Option<&Permit>, url: Option<&Url>) -> Option<u16> {
    #[cfg(feature = "rust-chat")]
    if permit.is_some() && url.is_some_and(|u| u.host_str() == Some("127.0.0.1")) {
        if let Some(port) =
            vera_core::server_port(Some(session)).filter(|&p| url.and_then(Url::port) == Some(p))
        {
            return Some(port);
        }
    }
    fixture_port()
}

fn public_url(url: &Url, fixture: Option<u16>) -> bool {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    #[cfg(feature = "rust-chat")]
    if host == "127.0.0.1" && vera_core::preview_allowed(url.as_str()) {
        return true;
    }
    if host == "127.0.0.1"
        && url.scheme() == "http"
        && fixture.is_some_and(|port| Some(port) == url.port())
    {
        #[cfg(feature = "rust-chat")]
        if !cfg!(test) && fixture != fixture_port() {
            return vera_core::server_port(None) == fixture;
        }
        return true;
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
        return !is_local_ip(ip);
    }
    let host = host.trim_end_matches('.');
    host.contains('.')
        && ![
            ".localhost",
            ".local",
            ".internal",
            ".lan",
            ".home",
            ".test",
            ".onion",
            ".arpa",
        ]
        .iter()
        .any(|suffix| host.ends_with(suffix))
}

fn workflow_url(url: &Url) -> bool {
    #[cfg(feature="rust-chat")]
    if !vera_core::browser_work_url_allowed(url.as_str()) { return false; }
    if url.host_str() == Some("127.0.0.1") {
        return fixture_port().is_some_and(|port| url.port() == Some(port))
            && url.scheme() == "http" && url.username().is_empty() && url.password().is_none();
    }
    public_url(url, None) && matches!(url.port_or_known_default(), Some(80 | 443))
}

fn address(text: &str, fixture: Option<u16>) -> Result<Url, String> {
    let text = text.trim();
    if text.is_empty()
        || text.len() > 2048
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Введите адрес сайта".into());
    }
    let url = if text.contains("://") {
        Url::parse(text)
    } else {
        Url::parse(&format!("https://{text}"))
    }
    .map_err(|_| "Некорректный адрес сайта".to_string())?;
    public_url(&url, fixture)
        .then_some(url)
        .ok_or_else(|| "Разрешены только общедоступные адреса HTTP и HTTPS".into())
}

fn deadline_ok(deadline: u64) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    deadline > now && deadline - now <= 20_000
}

fn emit(app: &AppHandle) {
    let browser = app.state::<Browser>();
    let mut state = browser.state.lock().unwrap();
    state.version += 1;
    let snapshot = state.snapshot();
    drop(state);
    let _ = app.emit_to(EventTarget::webview(CHAT), "browser-state", snapshot);
}

fn change(app: &AppHandle, id: &str, update: impl FnOnce(&mut Tab)) {
    let browser = app.state::<Browser>();
    let mut state = browser.state.lock().unwrap();
    let active_session = state.session.clone();
    let Some(tab) = state.tabs.iter_mut().find(|t| t.info.id == id) else {
        return;
    };
    let previous = (tab.session == active_session).then(|| tab.info.clone());
    update(tab);
    let changed = previous.is_some_and(|info| info != tab.info);
    drop(state);
    if changed {
        emit(app);
    }
}

fn layout(app: &AppHandle) -> Result<(), String> {
    let browser = app.state::<Browser>();
    let mut state = browser.state.lock().unwrap();
    let bounds = state.bounds;
    let active = state.active.clone();
    let changes = state
        .tabs
        .iter_mut()
        .filter_map(|tab| {
            let position = bounds.filter(|_| Some(&tab.info.id) == active.as_ref());
            let changed = tab.visible != position.is_some();
            tab.visible = position.is_some();
            (changed || position.is_some()).then(|| (tab.view.clone(), position, changed))
        })
        .collect::<Vec<_>>();
    drop(state);
    for (view, position, changed) in changes {
        if let Some(b) = position {
            view.set_bounds(tauri::Rect {
                position: PhysicalPosition::new(b.x, b.y).into(),
                size: PhysicalSize::new(b.width, b.height).into(),
            })
            .map_err(err)?;
            if changed {
                view.show().map_err(err)?;
            }
        } else {
            view.hide().map_err(err)?;
        }
        if changed {
            set_suspended(&view, position.is_none())?;
        }
    }
    Ok(())
}

async fn open(
    app: &AppHandle,
    session: &str,
    url: Option<Url>,
    permit: Option<&Permit>,
) -> Result<String, String> {
    let browser = app.state::<Browser>();
    // Re-checking the same project must not exhaust the tab budget. Only
    // recycle the active agent preview while it is still on its local page.
    #[cfg(feature = "rust-chat")]
    let preview = permit.is_some()
        && url
            .as_ref()
            .is_some_and(|u| vera_core::preview_allowed(u.as_str()));
    #[cfg(feature = "rust-chat")]
    if preview && permit.is_some_and(|p| browser.permits(app, p)) {
        let reuse = {
            let mut state = browser.state.lock().unwrap();
            let active = state.active.clone();
            state
                .tabs
                .iter_mut()
                .find(|t| {
                    t.session == session
                        && Some(&t.info.id) == active.as_ref()
                        && t.preview
                        && t.info.url.starts_with("http://127.0.0.1:")
                        && !t.info.loading
                })
                .map(|t| {
                    t.info.ready = false;
                    t.info.loading = true;
                    t.info.failed = false;
                    t.world = None;
                    (t.info.id.clone(), t.view.clone())
                })
        };
        if let (Some((id, view)), Some(target)) = (reuse, url.as_ref()) {
            // Publish the loading transition before the renderer consults its cached snapshot.
            emit(app);
            if let Err(e) = view.navigate(target.clone()) {
                change(app, &id, |t| {
                    t.info.loading = false;
                    t.info.failed = true;
                });
                return Err(err(e));
            }
            return Ok(id);
        }
    }
    let open_tabs = browser.state.lock().unwrap().tabs.len();
    if open_tabs + 1 == MAX_TABS && browser.search_slot.try_lock().is_err() {
        // A user opening the last available tab takes priority. Wake the
        // ephemeral view and let its Drop run without closing any user tab.
        browser.search_session.send_modify(|_| {});
        drop(browser.search_slot.lock().await);
    }
    if open_tabs >= MAX_TABS {
        return Err("Открыто три вкладки. Закройте одну из них, чтобы открыть новую".into());
    }
    let id = format!("browser-{:016x}", rand::random::<u64>());
    let fixture = tab_port(session, permit, url.as_ref());
    let parent = app
        .get_window(CHAT)
        .ok_or_else(|| "Окно чата недоступно".to_string())?;
    let builder = WebviewBuilder::new(&id, WebviewUrl::External(Url::parse(BLANK).unwrap()));
    #[cfg(feature = "rust-chat")]
    let builder = if preview {
        builder.initialization_script(include_str!("preview_errors.js"))
    } else {
        builder
    };
    let view = parent
        .add_child(
            builder
                .data_directory(app.state::<Desktop>().profile.join("BrowserWebView2"))
                .devtools(false)
                .disable_drag_drop_handler()
                .on_new_window(|_, _| NewWindowResponse::Deny),
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(1, 1),
        )
        .map_err(err)?;
    let result = async {
        view.hide().map_err(err)?;
        let (handle, tab) = (app.clone(), id.clone());
        native(&view, move |core, env| {
            protect(&core, &env, fixture, None)?;
            observe_navigation(&core, handle, tab, fixture)
        })
        .await?;
        if permit.is_some_and(|permit| !browser.permits(app, permit)) {
            return Err("Запрос браузера отменён или просрочен".into());
        }
        {
            let mut state = browser.state.lock().unwrap();
            if state.session != session {
                return Err("Пользователь переключил чат".into());
            }
            state.tabs.push(Tab {
                #[cfg(feature = "rust-chat")]
                preview,
                session: session.into(),
                view: view.clone(),
                navigation: None,
                world: None,
                visible: false,
                info: TabInfo {
                    id: id.clone(),
                    title: String::new(),
                    url: String::new(),
                    loading: url.is_some(),
                    ready: false,
                    failed: false,
                    document: 0,
                    can_go_back: false,
                    can_go_forward: false,
                },
            });
            state.active = Some(id.clone());
        }
        layout(app)?;
        if permit.is_some_and(|permit| !browser.permits(app, permit)) {
            return Err("Запрос браузера отменён или просрочен".into());
        }
        if let Some(url) = url {
            view.navigate(url).map_err(err)?;
        }
        Ok(id.clone())
    }
    .await;
    if result.is_err() {
        let mut state = browser.state.lock().unwrap();
        state.tabs.retain(|t| t.info.id != id);
        if state.active.as_ref() == Some(&id) {
            state.active = state
                .tabs
                .iter()
                .rev()
                .find(|t| t.session == state.session)
                .map(|t| t.info.id.clone());
        }
        drop(state);
        let _ = view.close();
        let _ = layout(app);
    }
    emit(app);
    result
}

async fn page(
    app: &AppHandle,
    session: &str,
    tab_id: &str,
    permit: &Permit,
    input: Value,
) -> Result<Value, String> {
    let browser = app.state::<Browser>();
    if !browser.permits(app, permit) {
        return Ok(json!({"code": "expired"}));
    }
    // Window queries run on the Windows UI thread, which also delivers navigation callbacks.
    let workflow = input["workflow"] == true;
    let window_visible = app.get_window(CHAT).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
    });
    let (view, cached, document, location, probe) = {
        let state = browser.state.lock().unwrap();
        let Ok(tab) = state.tab(tab_id, session) else {
            return Ok(json!({"code": "unavailable"}));
        };
        if !tab.visible || !window_visible {
            return Ok(
                json!({"code": "unavailable", "error": "Откройте нужную вкладку в окне Vera"}),
            );
        }
        if tab.info.failed {
            return Ok(json!({"code": "load_failed"}));
        }
        if workflow && input["document"].as_u64().is_some_and(|current| current != tab.info.document) {
            return Ok(json!({"code":"stale_document"}));
        }
        if workflow && !Url::parse(&tab.info.url).ok().is_some_and(|url| workflow_url(&url)) {
            return Ok(json!({"code":"needs_user"}));
        }
        if !tab.info.ready || tab.info.url.is_empty() {
            return Ok(json!({"code": if tab.info.loading { "loading" } else { "unavailable" }}));
        }
        #[cfg(feature = "rust-chat")]
        let probe = tab.preview && tab.world.is_none() && vera_core::preview_allowed(&tab.info.url);
        #[cfg(not(feature = "rust-chat"))]
        let probe = false;
        (tab.view.clone(), tab.world, tab.info.document, workflow.then(||tab.info.url.clone()), probe)
    };
    let observe = input["op"] == "observe";
    let context = if let Some(context) = cached {
        context
    } else {
        if !observe {
            return Ok(json!({"code": "stale_element"}));
        }
        let frame = cdp(&view, "Page.getFrameTree", json!({})).await?;
        let frame_id = frame
            .pointer("/frameTree/frame/id")
            .and_then(Value::as_str)
            .ok_or("Страница недоступна")?;
        let world = cdp(
            &view,
            "Page.createIsolatedWorld",
            json!({"frameId": frame_id, "worldName": "VeraBrowser"}),
        )
        .await?;
        let context = world["executionContextId"]
            .as_i64()
            .ok_or("Страница недоступна")?;
        let mut state = browser.state.lock().unwrap();
        if let Some(tab) = state
            .tabs
            .iter_mut()
            .find(|t| t.info.id == tab_id && t.info.ready && t.info.document == document)
        {
            tab.world = Some(context);
        }
        context
    };
    {
        let state = browser.state.lock().unwrap();
        let tab = state.tab(tab_id, session)?;
        if !tab.visible
            || !browser.permits(app, permit)
            || tab.world != Some(context)
            || tab.info.document != document
        {
            return Ok(json!({"code":"stale_element"}));
        }
    }
    let mut input = input;
    if probe && observe {
        input["probe"] = json!(true);
    }
    if workflow {
        // Pin both the actual native document epoch and URL before the isolated
        // script runs, including the first observation without an input epoch.
        input["document"] = json!(document);
        input["location"] = json!(location);
    }
    let expression = format!(
        "({PAGE_SCRIPT})({input}, {}, {})",
        permit.deadline,
        rand::random::<u64>() & ((1u64 << 48) - 1)
    );
    let reply = cdp(
        &view,
        "Runtime.evaluate",
        json!({"contextId": context, "expression": expression, "returnByValue": true, "awaitPromise":probe}),
    )
    .await?;
    let mut result = reply
        .pointer("/result/value")
        .cloned()
        .ok_or("Снимок страницы недоступен")?;
    if probe || workflow {
        let state = browser.state.lock().unwrap();
        let tab = state.tab(tab_id, session)?;
        if !browser.permits(app, permit)
            || !tab.visible
            || tab.info.document != document
            || tab.world != Some(context)
        {
            return Ok(json!({"code":"stale_element"}));
        }
        if workflow && location.as_deref() != Some(tab.info.url.as_str()) { return Ok(json!({"code":"stale_document"})); }
        if workflow && result["code"] == "ok" {
            // The isolated world captured location.href with the actual DOM
            // evidence. A native same-document event may still be in flight.
            if result["url"].as_str() != Some(tab.info.url.as_str()) { return Ok(json!({"code":"stale_document"})); }
            result["document"] = json!(document);
        }
    }
    if let Some(url) = result["navigate"].as_str() {
        let url = address(url, fixture_port())?;
        if workflow && !workflow_url(&url) { return Ok(json!({"code":"needs_user"})); }
        let state = browser.state.lock().unwrap();
        let tab = state.tab(tab_id, session)?;
        if !tab.visible || !browser.permits(app, permit) || tab.info.document != document
            || workflow && location.as_deref() != Some(tab.info.url.as_str()) {
            return Ok(json!({"code":"stale_element"}));
        }
        drop(state);
        view.navigate(url).map_err(err)?;
        return Ok(json!({"code":"navigated"}));
    }
    Ok(result)
}

#[tauri::command]
pub async fn browser_command(
    app: AppHandle,
    caller: Webview,
    session: String,
    command: Command,
    permit: Option<Permit>,
) -> Result<Value, String> {
    if caller.label() != CHAT || session.len() > 96 {
        return Err("Браузер доступен из окна чата".into());
    }
    let browser = app.state::<Browser>();
    if matches!(command, Command::SearchSession) {
        // This only scopes an in-flight recovery; it never creates a WebView.
        browser.search_session.send_if_modified(|old| {
            if *old == session { false } else { *old = session; true }
        });
        return Ok(Value::Null);
    }
    if let Command::Cancel { request_id } = command {
        browser.cancel(request_id);
        return Ok(Value::Null);
    }
    if let Command::Layout { bounds } = command {
        let window = caller.window();
        let size = window.inner_size().map_err(err)?;
        let bounds = bounds.filter(|b| {
            b.x >= 0
                && b.y >= 0
                && b.width > 0
                && b.height > 0
                && (b.x as u32).saturating_add(b.width) <= size.width + 2
                && (b.y as u32).saturating_add(b.height) <= size.height + 2
        });
        {
            let mut state = browser.state.lock().unwrap();
            state.select_session(session);
            state.bounds = bounds;
            state.version += 1;
        }
        layout(&app)?;
        return Ok(browser.state.lock().unwrap().snapshot());
    }
    let _guard = if matches!(command, Command::DiscardSession) {
        browser.operation.lock().await
    } else {
        browser
            .operation
            .try_lock()
            .map_err(|_| "Браузер занят. Дождитесь окончания операции".to_string())?
    };
    if !matches!(command, Command::DiscardSession)
        && browser.state.lock().unwrap().session != session
    {
        return Err("Пользователь переключил чат".into());
    }
    if permit
        .as_ref()
        .is_some_and(|permit| !browser.permits(&app, permit))
    {
        return Ok(json!({"code":"expired"}));
    }
    if matches!(&command, Command::AgentBack{..}|Command::Scroll{..}|Command::Observe{workflow:Some(true),..}|Command::Click{workflow:Some(true),..}|Command::Fill{workflow:Some(true),..}|Command::Open{workflow:Some(true),..})
        && !permit.as_ref().is_some_and(|p| p.workflow) { return Ok(json!({"code":"expired"})); }
    let agent = || {
        permit
            .as_ref()
            .ok_or_else(|| "Операция требует активного запроса браузера".to_string())
    };
    match command {
        Command::Open { url, workflow } => {
            let url = url
                .as_deref()
                .map(|value| {
                    address(
                        value,
                        tab_port(&session, permit.as_ref(), Url::parse(value).ok().as_ref()),
                    )
                })
                .transpose()?;
            if workflow == Some(true) && !url.as_ref().is_some_and(workflow_url) { return Ok(json!({"code":"needs_user"})); }
            if workflow == Some(true) && browser.state.lock().unwrap().tabs.len() >= MAX_TABS {
                return Ok(json!({"code":"tab_limit"}));
            }
            let id = open(&app, &session, url, permit.as_ref()).await?;
            let mut snapshot = browser.state.lock().unwrap().snapshot();
            snapshot["tabId"] = json!(id);
            Ok(snapshot)
        }
        Command::Select { tab_id } => {
            let mut state = browser.state.lock().unwrap();
            state.tab(&tab_id, &session)?;
            state.active = Some(tab_id);
            drop(state);
            layout(&app)?;
            emit(&app);
            Ok(Value::Null)
        }
        Command::Close { tab_id } => {
            let view = browser
                .state
                .lock()
                .unwrap()
                .tab(&tab_id, &session)?
                .view
                .clone();
            view.close().map_err(err)?;
            let mut state = browser.state.lock().unwrap();
            state.tabs.retain(|t| t.info.id != tab_id);
            if state.active.as_ref() == Some(&tab_id) {
                state.active = state
                    .tabs
                    .iter()
                    .rev()
                    .find(|t| t.session == session)
                    .map(|t| t.info.id.clone());
            }
            drop(state);
            layout(&app)?;
            emit(&app);
            Ok(Value::Null)
        }
        Command::DiscardSession => {
            let mut state = browser.state.lock().unwrap();
            let views = state
                .tabs
                .iter()
                .filter(|tab| tab.session == session)
                .map(|tab| tab.view.clone())
                .collect::<Vec<_>>();
            state.tabs.retain(|tab| tab.session != session);
            if state.session == session {
                state.active = None;
            }
            drop(state);
            for view in views {
                view.close().map_err(err)?;
            }
            emit(&app);
            Ok(Value::Null)
        }
        Command::Navigate { tab_id, url } => {
            let view = browser
                .state
                .lock()
                .unwrap()
                .tab(&tab_id, &session)?
                .view
                .clone();
            view.navigate(address(&url, fixture_port())?).map_err(err)?;
            Ok(Value::Null)
        }
        Command::Back { ref tab_id }
        | Command::Forward { ref tab_id }
        | Command::Reload { ref tab_id } => {
            let view = browser
                .state
                .lock()
                .unwrap()
                .tab(tab_id, &session)?
                .view
                .clone();
            let back = matches!(command, Command::Back { .. });
            let forward = matches!(command, Command::Forward { .. });
            native(&view, move |core, _| unsafe {
                if back {
                    core.GoBack()
                } else if forward {
                    core.GoForward()
                } else {
                    core.Reload()
                }
            })
            .await?;
            Ok(Value::Null)
        }
        Command::AgentBack { tab_id, url, document } => {
            let permit = agent()?;
            let target = address(&url, fixture_port())?;
            if !workflow_url(&target) { return Ok(json!({"code":"needs_user"})); }
            let view = {
                let state = browser.state.lock().unwrap();
                let tab = state.tab(&tab_id, &session)?;
                if !tab.visible || !browser.permits(&app, permit) || tab.info.document != document {
                    return Ok(json!({"code":"stale_element"}));
                }
                tab.view.clone()
            };
            // Never follow arbitrary browser history: the core supplies the
            // positively observed previous URL from this task's own stack.
            view.navigate(target).map_err(err)?;
            Ok(json!({"code":"navigated"}))
        }
        Command::Scroll { tab_id, direction, document } => {
            if !matches!(direction.as_str(), "up" | "down") { return Ok(json!({"code":"needs_user"})); }
            page(&app, &session, &tab_id, agent()?,
                json!({"op":"scroll","direction":direction,"document":document,"workflow":true})).await
        }
        Command::Observe { tab_id, query, workflow, document } => {
            if query.as_ref().is_some_and(|q| q.chars().count() > 120) {
                return Err("Слишком длинная строка поиска".into());
            }
            page(
                &app,
                &session,
                &tab_id,
                agent()?,
                json!({"op":"observe", "query":query, "workflow":workflow, "document":document}),
            )
            .await
        }
        Command::Click {
            tab_id,
            element,
            preview,
            workflow,
            document,
        } => {
            if workflow == Some(true) && preview.is_some() { return Ok(json!({"code":"needs_user"})); }
            if let Some(expected) = preview.as_deref() {
                #[cfg(feature = "rust-chat")]
                let local = vera_core::preview_allowed(expected)
                    || vera_core::server_port(Some(&session))
                        .is_some_and(|port| expected == format!("http://127.0.0.1:{port}/"));
                #[cfg(not(feature = "rust-chat"))]
                let local = false;
                if !local
                    || browser
                        .state
                        .lock()
                        .unwrap()
                        .tab(&tab_id, &session)?
                        .info
                        .url
                        != expected
                {
                    return Ok(json!({"code":"stale_element"}));
                }
            }
            if element.len() > 24 {
                return Err("Некорректная ссылка на элемент".into());
            }
            page(
                &app,
                &session,
                &tab_id,
                agent()?,
                json!({"op":"click", "element":element,"preview":preview,"workflow":workflow,"document":document}),
            )
            .await
        }
        Command::Fill {
            tab_id,
            element,
            text,
            submit,
            workflow,
            document,
        } => {
            if workflow == Some(true) && submit != Some(true) { return Ok(json!({"code":"needs_user"})); }
            if element.len() > 24 || text.chars().count() > 160 {
                return Err("Некорректный элемент или слишком длинный текст".into());
            }
            page(
                &app,
                &session,
                &tab_id,
                agent()?,
                json!({"op":"fill", "element":element, "text":text, "submit":submit, "workflow":workflow,"document":document}),
            )
            .await
        }
        Command::SearchSession | Command::Layout { .. } | Command::Cancel { .. } => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_accepts_websites_and_rejects_local_or_privileged_urls() {
        for value in [
            "example.com",
            "https://пример.рф/a",
            "https://[2606:4700::1111]/",
        ] {
            assert!(address(value, None).is_ok(), "{value}");
        }
        for value in [
            "http://127.0.0.1:8000",
            "http://2130706433/",
            "http://[::ffff:7f00:1]/",
            "http://[fc00::1]/",
            "http://192.168.1.1/",
            "http://tauri.localhost/",
            "http://app.local./",
            "http://user@example.com",
            "file:///C:/test",
            "javascript:alert(1)",
            "data:text/html,test",
        ] {
            assert!(address(value, None).is_err(), "{value}");
        }
        assert!(address("http://127.0.0.1:3900/", Some(3900)).is_ok());
        assert!(address("http://127.0.0.1:3901/", Some(3900)).is_err());
    }
}
