use super::{change, err, public_url, Browser, BLANK};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, Url, Webview};
use tokio::{sync::oneshot, time::timeout};
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DOMContentLoadedEventHandler,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, HistoryChangedEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, PermissionRequestedEventHandler, SourceChangedEventHandler,
    TrySuspendCompletedHandler, WebResourceRequestedEventHandler,
};
use windows_core::{Interface, PCWSTR};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn native_string(get: impl FnOnce(*mut windows_core::PWSTR) -> windows_core::Result<()>) -> String {
    let mut ptr = windows_core::PWSTR::null();
    if get(&mut ptr).is_err() {
        return String::new();
    }
    webview2_com::take_pwstr(ptr)
}

fn resource_origin(raw: &str) -> Option<&str> {
    let (scheme, address) = raw.split_once("://")?;
    if !matches!(scheme, "http" | "https" | "ws" | "wss") {
        return None;
    }
    let authority = address.split(['/', '?', '#']).next()?;
    if authority.is_empty()
        || authority.len() > 1024
        || authority.contains(['\\', '\t', '\r', '\n'])
    {
        return None;
    }
    Some(&raw[..scheme.len() + 3 + authority.len()])
}

fn resource_allowed(raw: &str, fixture: Option<u16>) -> bool {
    Url::parse(raw).ok().is_some_and(|mut url| {
        if matches!(url.scheme(), "ws" | "wss") {
            let scheme = if url.scheme() == "ws" {
                "http"
            } else {
                "https"
            };
            return url.set_scheme(scheme).is_ok() && public_url(&url, fixture);
        }
        public_url(&url, fixture) || matches!(url.scheme(), "data" | "blob" | "about")
    })
}

pub(super) async fn native<T: Send + 'static>(
    view: &Webview,
    run: impl FnOnce(ICoreWebView2, ICoreWebView2Environment) -> windows_core::Result<T>
        + Send
        + 'static,
) -> Result<T, String> {
    let (tx, rx) = oneshot::channel();
    view.with_webview(move |platform| {
        let result = unsafe { platform.controller().CoreWebView2() }
            .and_then(|core| run(core, platform.environment()));
        let _ = tx.send(result.map_err(err));
    })
    .map_err(err)?;
    timeout(Duration::from_secs(3), rx)
        .await
        .map_err(|_| "Браузер не ответил вовремя".to_string())?
        .map_err(err)?
}

/// Restrict the search view to the same approved public GET. URL encoding
/// alone must not trigger our own synthetic 403: Chromium and servers may
/// serialize a form's space as '+' or '%20'. No other redirect is authorized.
#[derive(Clone)]
pub(super) struct SearchDocument {
    original: Url,
    state: Arc<Mutex<SearchRequests>>,
}

#[derive(Clone, Copy)]
pub(super) enum SearchFailure { Refused(u16), NeedsVerification, PolicyBlocked }

#[derive(Default)]
struct SearchRequests {
    permitted: Vec<Url>,
    denied: Vec<Url>,
    navigation_denied: bool,
    navigation_id: Option<u64>,
    canonical_redirect: bool,
    failure: Option<SearchFailure>,
}

impl SearchDocument {
    pub(super) fn new(original: Url) -> Self {
        Self {
            original,
            state: Default::default(),
        }
    }

    pub(super) fn matches(&self, url: &Url) -> bool {
        url.as_str().len() <= 4096
            && url.scheme() == self.original.scheme()
            && url.host() == self.original.host()
            && url.port_or_known_default() == self.original.port_or_known_default()
            && url.path() == self.original.path()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && (url == &self.original
                || (!url
                    .query_pairs()
                    .any(|(key, value)| key.contains('\u{fffd}') || value.contains('\u{fffd}'))
                    && url.query_pairs().eq(self.original.query_pairs())))
    }

    pub(super) fn navigation(&self, url: &Url) -> bool {
        if url.as_str() == BLANK || self.matches(url) {
            return true;
        }
        self.deny_navigation(&mut self.state.lock().unwrap(), url);
        false
    }

    fn deny_navigation(&self, state: &mut SearchRequests, url: &Url) {
        let challenge = (url.host() == self.original.host() && url.path().starts_with("/sorry/"))
            || matches!(url.host_str(), Some("consent.google.com" | "accounts.google.com"));
        if state.failure.is_none() {
            state.failure = Some(if challenge { SearchFailure::NeedsVerification } else { SearchFailure::PolicyBlocked });
        }
        if !state.navigation_denied {
            eprintln!("Vera browser search: local fixed-query navigation policy denied");
            state.navigation_denied = true;
        }
    }

    fn navigation_started(&self, url: &Url, id: u64, redirected: bool) -> bool {
        if url.as_str() == BLANK {
            return true;
        }
        let mut state = self.state.lock().unwrap();
        if state.failure.is_none() && self.matches(url) {
            if !redirected && state.navigation_id.is_none() {
                state.navigation_id = Some(id);
                return true;
            }
            if redirected
                && state.navigation_id == Some(id)
                && state.permitted.len() == 1
                && !state.canonical_redirect
            {
                state.canonical_redirect = true;
                return true;
            }
        }
        self.deny_navigation(&mut state, url);
        false
    }

    fn document_get(&self, raw: &str, method: &str) -> bool {
        let mut state = self.state.lock().unwrap();
        if raw.len() > 4096 {
            return false;
        }
        let Ok(url) = Url::parse(raw) else {
            return false;
        };
        // One initial GET and at most one equivalent canonical URL. Never
        // approve duplicate URLs, other requests, or redirects to another route.
        if method == "GET"
            && state.failure.is_none()
            && self.matches(&url)
            && (state.permitted.is_empty()
                || (state.permitted.len() == 1 && state.canonical_redirect))
            && !state.permitted.contains(&url)
        {
            state.permitted.push(url);
            return true;
        }
        // Keep only enough local state to distinguish a synthesized 403 from
        // a real HTTP refusal. No URL or user query is printed or persisted.
        if method == "GET" && state.denied.len() < 8 {
            state.denied.push(url);
        }
        false
    }

    pub(super) fn failure(&self) -> Option<SearchFailure> { self.state.lock().unwrap().failure }

    fn diagnostic(&self, final_url: &str, status: i32) {
        let mut state = self.state.lock().unwrap();
        let final_url = Url::parse(final_url).ok();
        let denied = final_url
            .as_ref()
            .is_some_and(|url| state.denied.contains(url));
        let permitted = final_url
            .as_ref()
            .is_some_and(|url| state.permitted.contains(url));
        let origin = match (denied, permitted) {
            (true, false) => "local_policy",
            (false, true) => "network",
            (true, true) => "ambiguous",
            _ => "unknown",
        };
        if matches!(status, 403 | 429) && state.failure.is_none() {
            state.failure = Some(if origin == "network" { SearchFailure::Refused(status as u16) } else { SearchFailure::PolicyBlocked });
        }
        eprintln!("Vera browser search: HTTP {status}, origin={origin}, navigation_denied={}, allowed_documents={}, denied_documents={}", state.navigation_denied, state.permitted.len(), state.denied.len());
    }
}

pub(super) fn protect(
    core: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    fixture: Option<u16>,
    search_document: Option<SearchDocument>,
) -> windows_core::Result<()> {
    unsafe {
        let settings = core.Settings()?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        let settings = settings.cast::<ICoreWebView2Settings4>()?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        core.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                }
                Ok(())
            })),
            &mut 0,
        )?;
        core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetCancel(true)?;
                }
                Ok(())
            })),
            &mut 0,
        )?;
        core.add_FrameNavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let raw = native_string(|value| args.Uri(value));
                    if raw != BLANK
                        && !Url::parse(&raw).ok().is_some_and(|url| {
                            public_url(&url, fixture) || matches!(url.scheme(), "blob" | "data")
                        })
                    {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut 0,
        )?;
        // Filter network resources as well as top-level navigations, including worker requests.
        let filter = wide("*");
        core.cast::<ICoreWebView2_22>()?
            .AddWebResourceRequestedFilterWithRequestSourceKinds(
                PCWSTR(filter.as_ptr()),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        let env = env.clone();
        let origins = RefCell::new(HashMap::with_capacity(32));
        core.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let request = args.Request()?;
                    let raw = native_string(|value| request.Uri(value));
                    // CDNs can deliver hundreds of resources from one authority. The URL policy only
                    // depends on scheme and authority, so reuse this decision without parsing paths.
                    let allowed = if let Some(target) = &search_document {
                        // Only the approved query document (or its canonical
                        // URI), never images, fonts, JS bundles, media or workers.
                        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                        args.ResourceContext(&mut context)?;
                        context == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
                            && target.document_get(&raw, &native_string(|value| request.Method(value)))
                    } else if raw.starts_with("http://127.0.0.1:") || raw.starts_with("ws://127.0.0.1:") {
                        // Preview authorization includes an expiring path. Never cache by origin.
                        resource_allowed(&raw, fixture)
                    } else if let Some(origin) = resource_origin(&raw) {
                        let mut cache = origins.borrow_mut();
                        if let Some(&allowed) = cache.get(origin) {
                            allowed
                        } else {
                            let allowed = resource_allowed(origin, fixture);
                            if cache.len() == 32 {
                                cache.clear();
                            }
                            cache.insert(origin.to_string(), allowed);
                            allowed
                        }
                    } else {
                        resource_allowed(&raw, fixture)
                    };
                    if !allowed {
                        let reason = wide("Forbidden");
                        let empty = [0];
                        args.SetResponse(&env.CreateWebResourceResponse(
                            None,
                            403,
                            PCWSTR(reason.as_ptr()),
                            PCWSTR(empty.as_ptr()),
                        )?)?;
                    }
                }
                Ok(())
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

#[cfg(feature = "rust-chat")]
pub(super) fn search_loaded(
    core: &ICoreWebView2,
    expected: SearchDocument,
    done: oneshot::Sender<bool>,
) -> windows_core::Result<()> {
    let tx = RefCell::new(Some(done));
    unsafe {
        // Only a server redirect within the initial navigation can spend the
        // second canonical-document slot. An inline script or refresh cannot.
        let scope = expected.clone();
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let raw = native_string(|value| args.Uri(value));
                    let mut id = 0;
                    let mut redirected = windows_core::BOOL::default();
                    args.NavigationId(&mut id)?;
                    args.IsRedirected(&mut redirected)?;
                    if !Url::parse(&raw)
                        .ok()
                        .is_some_and(|url| scope.navigation_started(&url, id, redirected.as_bool()))
                    {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut 0,
        )?;
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |core, args| {
                if let (Some(core), Some(args)) = (core, args) {
                    let source = native_string(|out| core.Source(out));
                    if source != BLANK && !source.is_empty() {
                        let mut ok = windows_core::BOOL::default();
                        args.IsSuccess(&mut ok)?;
                        let mut status = 0;
                        args.cast::<ICoreWebView2NavigationCompletedEventArgs2>()?
                            .HttpStatusCode(&mut status)?;
                        if let Some(tx) = tx.borrow_mut().take() {
                            let accepted = ok.as_bool()
                                && (200..300).contains(&status)
                                && Url::parse(&source)
                                    .ok()
                                    .is_some_and(|url| expected.matches(&url));
                            if !accepted {
                                expected.diagnostic(&source, status);
                            }
                            let _ = tx.send(accepted);
                        }
                    }
                }
                Ok(())
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

pub(super) fn observe_navigation(
    core: &ICoreWebView2,
    app: AppHandle,
    id: String,
    fixture: Option<u16>,
) -> windows_core::Result<()> {
    unsafe {
        let (handle, tab) = (app.clone(), id.clone());
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let raw = native_string(|value| args.Uri(value));
                    if raw == BLANK {
                        return Ok(());
                    }
                    if !Url::parse(&raw)
                        .ok()
                        .is_some_and(|url| public_url(&url, fixture))
                    {
                        args.SetCancel(true)?;
                        if !handle
                            .state::<Browser>()
                            .state
                            .lock()
                            .unwrap()
                            .tabs
                            .iter()
                            .any(|t| t.info.id == tab && t.navigation.is_some())
                        {
                            change(&handle, &tab, |t| t.info.failed = true);
                        }
                        return Ok(());
                    }
                    let mut nav = 0;
                    args.NavigationId(&mut nav)?;
                    change(&handle, &tab, |t| {
                        t.navigation = Some(nav);
                        t.info.document += 1;
                        t.world = None;
                        t.info.loading = true;
                        t.info.ready = false;
                        t.info.failed = false;
                    });
                }
                Ok(())
            })),
            &mut 0,
        )?;
        let (handle, tab) = (app.clone(), id.clone());
        core.cast::<ICoreWebView2_2>()?.add_DOMContentLoaded(
            &DOMContentLoadedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut nav = 0;
                    args.NavigationId(&mut nav)?;
                    change(&handle, &tab, |t| {
                        if t.navigation == Some(nav) {
                            t.info.ready = true;
                        }
                    });
                }
                Ok(())
            })),
            &mut 0,
        )?;
        let (handle, tab) = (app.clone(), id.clone());
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut nav = 0;
                    let mut success = windows_core::BOOL::default();
                    args.NavigationId(&mut nav)?;
                    args.IsSuccess(&mut success)?;
                    // Test-owned visible WebView only. Never log the destination, headers or page text.
                    #[cfg(feature = "desktop-smoke")]
                    if std::env::var("VERA_BROWSER_NAV_TRACE").as_deref() == Ok("1")
                        && std::env::var_os("VERA_SMOKE_DIR").is_some()
                    {
                        let mut status = 0;
                        if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                            let _ = args2.HttpStatusCode(&mut status);
                        }
                        let mut error = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
                        let _ = args.WebErrorStatus(&mut error);
                        eprintln!("[browser-nav-status] ready={} http={} web_error={}",success.as_bool(),status,error.0);
                    }
                    change(&handle, &tab, |t| {
                        if t.navigation == Some(nav) {
                            t.info.loading = false;
                            t.info.ready = success.as_bool();
                            t.info.failed = !success.as_bool();
                            t.navigation = None;
                        }
                    });
                }
                Ok(())
            })),
            &mut 0,
        )?;
        let (handle, tab) = (app.clone(), id.clone());
        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |core, _| {
                if let Some(core) = core {
                    let url = native_string(|value| core.Source(value));
                    if !url.is_empty() && url != BLANK {
                        change(&handle, &tab, |t| {
                            t.info.url = url.chars().take(2048).collect()
                        });
                    }
                }
                Ok(())
            })),
            &mut 0,
        )?;
        let (handle, tab) = (app.clone(), id.clone());
        core.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |core, _| {
                if let Some(core) = core {
                    let title = native_string(|value| core.DocumentTitle(value));
                    change(&handle, &tab, |t| {
                        t.info.title = title.chars().take(120).collect()
                    });
                }
                Ok(())
            })),
            &mut 0,
        )?;
        core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |core, _| {
                if let Some(core) = core {
                    let (mut back, mut forward) =
                        (windows_core::BOOL::default(), windows_core::BOOL::default());
                    core.CanGoBack(&mut back)?;
                    core.CanGoForward(&mut forward)?;
                    change(&app, &id, |t| {
                        t.info.can_go_back = back.as_bool();
                        t.info.can_go_forward = forward.as_bool();
                    });
                }
                Ok(())
            })),
            &mut 0,
        )?;
    }
    Ok(())
}

pub(super) fn set_suspended(view: &Webview, suspended: bool) -> Result<(), String> {
    view.with_webview(move |platform| unsafe {
        let Ok(core) = platform
            .controller()
            .CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_3>())
        else {
            return;
        };
        if suspended {
            let _ = core.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(()))));
        } else {
            let _ = core.Resume();
        }
    })
    .map_err(err)
}

pub(super) async fn cdp(
    view: &Webview,
    method: &'static str,
    params: Value,
) -> Result<Value, String> {
    let (tx, rx) = oneshot::channel();
    native(view, move |core, _| unsafe {
        let method = wide(method);
        let params = wide(&params.to_string());
        core.CallDevToolsProtocolMethod(
            PCWSTR(method.as_ptr()),
            PCWSTR(params.as_ptr()),
            &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |result, response| {
                    let response = result
                        .map_err(err)
                        .and_then(|_| serde_json::from_str::<Value>(&response).map_err(err));
                    let _ = tx.send(response);
                    Ok(())
                },
            )),
        )
    })
    .await?;
    timeout(Duration::from_secs(3), rx)
        .await
        .map_err(|_| "Страница не ответила вовремя".to_string())?
        .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_url_equivalence_preserves_query_and_origin() {
        let scope = SearchDocument::new(
            Url::parse("https://www.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0")
                .unwrap(),
        );
        for raw in [
            "https://www.google.com/search?q=Rust%20language%2b%20%D0%92%D0%B5%D1%80%D0%B0",
            "https://www.google.com:443/search?q=Rust+language%2B+%d0%92%d0%b5%d1%80%d0%b0",
        ] {
            assert!(scope.matches(&Url::parse(raw).unwrap()));
        }
        for raw in [
            "https://www.google.com/search?q=Rust+language++%D0%92%D0%B5%D1%80%D0%B0",
            "https://www.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0&extra=1",
            "https://www.google.com/search?q=other",
            "https://www.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0&q=secret",
            "https://www.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0#x",
            "https://user@www.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0",
            "https://www.google.com:444/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0",
            "https://www.google.com/sorry?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0",
            "https://accounts.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0",
            "http://www.google.com/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0",
            "http://127.0.0.1/search?q=Rust+language%2B+%D0%92%D0%B5%D1%80%D0%B0",
        ] {
            assert!(!scope.matches(&Url::parse(raw).unwrap()), "{raw}");
        }
    }

    #[test]
    fn search_document_budget_is_canonical_not_retry() {
        let scope = SearchDocument::new(
            Url::parse("https://www.google.com/search?q=Rust+language").unwrap(),
        );
        let initial = "https://www.google.com/search?q=Rust+language";
        let canonical = "https://www.google.com/search?q=Rust%20language";
        assert!(scope.navigation_started(&Url::parse(initial).unwrap(), 1, false));
        assert!(scope.document_get(initial, "GET"));
        assert!(!scope.document_get(initial, "GET"));
        assert!(!scope.document_get(canonical, "POST"));
        assert!(!scope.document_get(canonical, "GET"));
        assert!(scope.navigation_started(&Url::parse(canonical).unwrap(), 1, true));
        assert!(scope.document_get(canonical, "GET"));
        assert!(!scope.navigation_started(&Url::parse(initial).unwrap(), 1, true));
        assert!(!scope.document_get(canonical, "GET"));
        assert!(!scope.document_get("https://www.google.com/search?q=%52ust+language", "GET"));
        assert_eq!(scope.state.lock().unwrap().permitted.len(), 2);

        for redirected in [false, true] {
            let blocked = SearchDocument::new(Url::parse(initial).unwrap());
            assert!(blocked.navigation_started(&Url::parse(initial).unwrap(), 1, false));
            assert!(blocked.document_get(initial, "GET"));
            assert!(!blocked.navigation_started(&Url::parse(canonical).unwrap(), 2, redirected));
            assert!(!blocked.document_get(canonical, "GET"));
        }
    }

    #[test]
    fn resource_cache_preserves_navigation_policy() {
        for (request, allowed) in [
            ("https://example.com/image.jpg?a=123", true),
            ("https://example.com:8443/assets/app.js", true),
            ("wss://example.com/ws", true),
            ("http://127.0.0.1:8000/api/config", false),
            ("http://2130706433:8000/api/config", false),
            ("http://router/data", false),
            ("http://tauri.localhost/", false),
            ("https://user@example.com/", false),
            ("https://[::ffff:7f00:1]/", false),
        ] {
            assert_eq!(resource_allowed(request, None), allowed, "{request}");
            assert_eq!(
                resource_allowed(resource_origin(request).unwrap(), None),
                allowed,
                "{request}"
            );
        }
    }
}
