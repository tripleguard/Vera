//! One-shot, read-only search recovery. This view never enters the user's tab
//! list, shares no session cookies, and closes on success, error or cancellation.
use super::{
    cdp, native, protect, webview::{search_loaded, SearchDocument, SearchFailure}, Browser, NewWindowResponse, WebviewBuilder,
    BLANK, MAX_TABS,
};
use crate::{Desktop, CHAT};
use serde_json::{json, Value};
use std::{
    future::{poll_fn, Future},
    pin::pin,
    task::Poll,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Url, Webview, WebviewUrl};
use tokio::sync::oneshot;
use vera_core::BrowserSearchResult;

const GOOGLE: &str = "https://www.google.com/search";
const HREFS: &str = r#"(() => {
    if (document.querySelector('form[action*="/sorry/"], #captcha-form, iframe[src*="recaptcha"], form[action*="consent.google"]')) return {verification:true,links:[]};
    const root = document.querySelector('#search, #rso, main, #main');
    if (!root) return {links:[]};
    const nodes = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    const out = [];
    for (let i=0, e; i<1800 && out.length<6 && (e=nodes.nextNode()); i++) {
        if (e.tagName !== 'H3' || e.closest('[data-text-ad], [data-ad-slot], #tads, #bottomads')) continue;
        const a = e.closest('a[href]') || e.querySelector('a[href]');
        if (!a || a.href.length > 2048) continue;
        try {
            let url = new URL(a.href);
            if (url.origin === location.origin && url.pathname === '/url') {
                const target = url.searchParams.get('q') || url.searchParams.get('url');
                if (!target) continue;
                url = new URL(target);
            }
            if (!/^https?:$/.test(url.protocol) || url.username || url.password || url.origin === location.origin) continue;
            url.hash = '';
            if (url.href.length <= 2048 && !out.includes(url.href)) out.push(url.href);
        } catch { /* malformed or relative redirect */ }
    }
    return {links:out};
})()"#;

struct Temporary(Webview);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = self.0.close();
    }
}

fn target(query: &str) -> Option<Url> {
    #[cfg(feature = "desktop-smoke")]
    let fixture = if crate::smoke_dir().is_some() {
        let base = Url::parse(&std::env::var("VERA_SMOKE_WEB_FIXTURE").ok()?).ok()?;
        if base.scheme() != "http"
            || base.host_str() != Some("127.0.0.1")
            || base.port().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.path() != "/"
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return None;
        }
        Some(base.join("/browser-search").ok()?)
    } else {
        None
    };
    #[cfg(not(feature = "desktop-smoke"))]
    let fixture: Option<Url> = None;
    let mut url = fixture.or_else(|| Url::parse(GOOGLE).ok())?;
    url.query_pairs_mut().append_pair("q", query);
    Some(url)
}

pub(crate) async fn lookup(app: AppHandle, session: String, query: String) -> BrowserSearchResult {
    let browser = app.state::<Browser>();
    let mut selected = browser.search_session.subscribe();
    if session.is_empty()
        || *selected.borrow_and_update() != session
        || browser
            .search_pause
            .lock()
            .unwrap()
            .is_some_and(|until| until > Instant::now())
    {
        return BrowserSearchResult::Unavailable;
    }
    let Ok(operation) = browser.operation.try_lock() else {
        return BrowserSearchResult::Unavailable;
    };
    let Ok(_slot) = browser.search_slot.try_lock() else {
        return BrowserSearchResult::Unavailable;
    };
    if browser.state.lock().unwrap().tabs.len() >= MAX_TABS {
        return BrowserSearchResult::Unavailable;
    }
    drop(operation);
    let Some(parent) = app.get_window(CHAT) else {
        return BrowserSearchResult::Unavailable;
    };
    let visible = || parent.is_visible().unwrap_or(false) && !parent.is_minimized().unwrap_or(true);
    let Some(url) = target(&query).filter(|_| visible()) else {
        return BrowserSearchResult::Unavailable;
    };
    let document = SearchDocument::new(url.clone());
    let run = async {
        let label = format!("vera-search-{:016x}", rand::random::<u64>());
        let navigation = document.clone();
        let builder = WebviewBuilder::new(label, WebviewUrl::External(Url::parse(BLANK).ok()?))
            .data_directory(app.state::<Desktop>().profile.join("SearchWebView2"))
            .incognito(true)
            .focused(false)
            .devtools(false)
            .disable_drag_drop_handler()
            .on_navigation(move |next| navigation.navigation(next))
            .on_new_window(|_, _| NewWindowResponse::Deny);
        let view = Temporary(
            parent
                .add_child(
                    builder,
                    PhysicalPosition::new(0, 0),
                    PhysicalSize::new(1, 1),
                )
                .ok()?,
        );
        view.0.hide().ok()?;
        let (tx, rx) = oneshot::channel();
        let native_document = document.clone();
        let fixture = url.port().filter(|_| url.host_str() == Some("127.0.0.1"));
        native(&view.0, move |core, env| {
            protect(&core, &env, fixture, Some(native_document.clone()))?;
            search_loaded(&core, native_document, tx)
        })
        .await
        .ok()?;
        if !visible() {
            return None;
        }
        view.0.navigate(url.clone()).ok()?;
        if !rx.await.ok()? || !visible() {
            return None;
        }
        let tree = cdp(&view.0, "Page.getFrameTree", json!({})).await.ok()?;
        let frame = tree.pointer("/frameTree/frame")?;
        if !document.matches(&Url::parse(frame["url"].as_str()?).ok()?) {
            return None;
        }
        let world = cdp(
            &view.0,
            "Page.createIsolatedWorld",
            json!({"frameId":frame["id"].as_str()?,"worldName":"VeraSearch"}),
        )
        .await
        .ok()?;
        let value = cdp(
            &view.0,
            "Runtime.evaluate",
            json!({"expression":HREFS,
            "contextId":world["executionContextId"].as_i64()?, "returnByValue":true}),
        )
        .await
        .ok()?;
        let value = value.pointer("/result/value")?;
        if value["verification"] == true { return Some(BrowserSearchResult::NeedsVerification); }
        let links = value["links"].as_array()?
            .iter()
            .take(6)
            .filter_map(Value::as_str)
            .filter(|raw| raw.len() <= 2048)
            .map(str::to_owned)
            .collect();
        Some(BrowserSearchResult::Links(links))
    };
    // Session changes wake this future without periodically querying the UI.
    let mut switched = pin!(selected.changed());
    let mut work = pin!(tokio::time::timeout(Duration::from_secs(5), run));
    let finished = poll_fn(|cx| {
        if switched.as_mut().poll(cx).is_ready() {
            return Poll::Ready(None);
        }
        work.as_mut().poll(cx).map(Some)
    })
    .await;
    let Some(finished) = finished else {
        return BrowserSearchResult::Unavailable;
    };
    let result = match document.failure() {
        Some(SearchFailure::Refused(status)) => BrowserSearchResult::Refused(status),
        Some(SearchFailure::NeedsVerification) => BrowserSearchResult::NeedsVerification,
        Some(SearchFailure::PolicyBlocked) => BrowserSearchResult::PolicyBlocked,
        None => finished.ok().flatten().unwrap_or(BrowserSearchResult::Unavailable),
    };
    if !matches!(&result, BrowserSearchResult::Links(links) if !links.is_empty()) {
        *browser.search_pause.lock().unwrap() = Some(Instant::now() + Duration::from_secs(60));
    }
    result
}
