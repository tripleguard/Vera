use super::{change, err, public_url, Browser, BLANK};
use serde_json::Value;
use std::{cell::RefCell, collections::HashMap, time::Duration};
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

pub(super) fn protect(
    core: &ICoreWebView2,
    env: &ICoreWebView2Environment,
    fixture: Option<u16>,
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
                    let allowed = if raw.starts_with("http://127.0.0.1:") || raw.starts_with("ws://127.0.0.1:") {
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
