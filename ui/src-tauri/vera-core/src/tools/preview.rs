//! Single expiring loopback preview. Only URLs minted here pass the WebView filter.
use super::{local_path, project, ToolResult};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn only_a_new_entry_starts_a_bounded_preview_cycle() {
        let mut site = AutoSite::default();
        for args in [
            serde_json::json!({"path":"main.js"}),
            serde_json::json!({"path":"index.html","old":"previous"}),
        ] {
            site.written(&args);
            assert!(!site.pending());
        }
        site.written(&serde_json::json!({"path":"web/index.html"}));
        for n in 0..3 {
            site.written(&serde_json::json!({"path":"web/app.js","old":"previous"}));
            assert_eq!(site.take(), Some("web/index.html"));
            assert!(!site.pending());
            assert_eq!(
                site.checked(&ToolResult::error("preview_failed", "error")),
                n == 2
            );
            assert!(site.patch() && site.problem().is_some());
        }
    }

    #[test]
    fn scoped_preview() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("index.html"), "<main>Hello</main>").unwrap();
        let Ok(url) = start(root.path(), "index.html") else {
            panic!("preview")
        };
        assert!(allowed(&url));
        assert!(!allowed(&format!(
            "{}/index.html",
            url::Url::parse(&url)
                .unwrap()
                .origin()
                .ascii_serialization()
        )));
        assert!(start(root.path(), "../index.html").is_err());
        assert!(asset(root.path(), "../index.html").is_none());
        assert!(asset(root.path(), "config.json").is_none());
        let Ok(next) = start(root.path(), "index.html") else {
            panic!("next preview")
        };
        assert!(!allowed(&url) && allowed(&next));
    }
}
/// One entry point per task. Several writes in one tool group need just one browser visit.
#[derive(Default)]
pub(crate) struct AutoSite {
    entry: Option<String>,
    dirty: bool,
    failures: usize,
    failure: Option<String>,
    patch: bool,
}
impl AutoSite {
    pub fn written(&mut self, args: &serde_json::Value) {
        let Some(path) = args["path"].as_str() else {
            return;
        };
        if args["old"].as_str().unwrap_or_default().is_empty()
            && Path::new(path)
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "html" | "htm"))
            && (self.entry.is_none()
                || Path::new(path)
                    .file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case("index.html")))
        {
            self.entry = Some(path.into());
        }
        self.dirty = self.entry.is_some();
    }
    pub fn pending(&self) -> bool {
        self.dirty
    }
    pub fn take(&mut self) -> Option<&str> {
        self.dirty = false;
        self.entry.as_deref()
    }
    pub fn problem(&self) -> Option<&str> {
        self.failure.as_deref()
    }
    pub fn patch(&self) -> bool {
        self.patch
    }
    // Only narrow the next step when the matching file was already supplied in
    // this model context. Never turn a filename from page text into a file read.
    pub fn source_in_context(&self, groups: &[crate::ToolGroup]) -> bool {
        if !self.patch
            || !groups.last().is_some_and(|g| {
                g.calls
                    .iter()
                    .any(|c| matches!(c.function.name.as_str(), "preview_site" | "shell" | "bash"))
            })
        {
            return false;
        }
        let Some(problem) = self.problem() else {
            return false;
        };
        groups
            .iter()
            .rev()
            .flat_map(|group| group.calls.iter().zip(&group.results))
            .any(|(call, result)| {
                if !result.starts_with("[ok,") {
                    return false;
                }
                let Ok(args) = serde_json::from_str::<serde_json::Value>(&call.function.arguments)
                else {
                    return false;
                };
                let path = match call.function.name.as_str() {
                    "project_write" => args["path"].as_str(),
                    "shell" | "bash" => args["command"].as_str().and_then(super::shell::file_read),
                    _ => None,
                };
                path.and_then(|p| Path::new(p).file_name()?.to_str())
                    .is_some_and(|name| problem.contains(&format!("({name}:")))
            })
    }

    pub fn checked(&mut self, result: &ToolResult) -> bool {
        self.patch = result.error_code == Some("preview_failed");
        if result.outcome == "ok" {
            self.failure = None;
            return false;
        }
        self.failure = Some(result.message.clone());
        self.failures += 1;
        self.failures >= 3
    }
}

static ACTIVE: Mutex<Option<String>> = Mutex::new(None);
pub fn allowed(raw: &str) -> bool {
    ACTIVE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|base| raw.starts_with(base))
}
fn asset(root: &Path, rel: &str) -> Option<(&'static str, Vec<u8>)> {
    let path = project::path(root, rel)?;
    let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "woff2" => "font/woff2",
        _ => return None,
    };
    let f = local_path::pin_file(path.to_str()?).ok()?;
    let mut data = vec![];
    f.take(4194305).read_to_end(&mut data).ok()?;
    (data.len() <= 4194304).then_some((mime, data))
}
fn serve(mut stream: TcpStream, root: &Path, base: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut buf = [0u8; 8192];
    let mut len = 0;
    while len < buf.len() && Instant::now() < deadline {
        let n = stream.read(&mut buf[len..])?;
        if n == 0 {
            break;
        }
        len += n;
        if buf[..len].windows(4).any(|s| s == b"\r\n\r\n") {
            break;
        }
    }
    if !buf[..len].windows(4).any(|s| s == b"\r\n\r\n") {
        return Ok(());
    }
    let raw = String::from_utf8_lossy(&buf[..len]);
    let mut lines = raw.lines();
    let uri = lines
        .next()
        .and_then(|s| s.strip_prefix("GET "))
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("");
    let host = format!("host: {}", stream.local_addr()?);
    let response = lines
        .take_while(|s| !s.is_empty())
        .any(|s| s.eq_ignore_ascii_case(&host))
        .then(|| uri.split('?').next()?.strip_prefix(base))
        .flatten()
        .and_then(|s| {
            let decoded = url::form_urlencoded::parse(
                format!("p={}", s.replace('+', "%2B").replace('&', "%26")).as_bytes(),
            )
            .next()?
            .1
            .into_owned();
            asset(root, &decoded)
        });
    let Some((mime, data)) = response else {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        );
    };
    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'none'; frame-ancestors 'none'; frame-src 'none'; worker-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'\r\nConnection: close\r\n\r\n",data.len())?;
    stream.write_all(&data)
}
pub(crate) fn start(root: &Path, rel: &str) -> Result<String, ToolResult> {
    let bad = || ToolResult::error("project_input", "Укажите существующий HTML-файл в проекте.");
    let p = project::path(root, rel).ok_or_else(bad)?;
    if !p
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "html" | "htm"))
        || local_path::pin_file(p.to_str().ok_or_else(bad)?).is_err()
    {
        return Err(bad());
    }
    if std::fs::metadata(&p).map_or(true, |m| m.len() > 4194304) {
        return Err(bad());
    }
    let dir = p.parent().ok_or_else(bad)?.to_owned();
    let socket = TcpListener::bind("127.0.0.1:0").map_err(|_| bad())?;
    socket.set_nonblocking(true).map_err(|_| bad())?;
    let prefix = format!("/{}/", uuid::Uuid::new_v4().simple());
    let base = format!("http://{}{prefix}", socket.local_addr().map_err(|_| bad())?);
    let mut url = url::Url::parse(&base).map_err(|_| bad())?;
    url.path_segments_mut()
        .map_err(|_| bad())?
        .pop_if_empty()
        .push(p.file_name().unwrap().to_str().unwrap());
    let mut guard = ACTIVE.lock().unwrap();
    let key = base.clone();
    std::thread::Builder::new()
        .name("vera-preview".into())
        .spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(600);
            let mut delay = 10;
            while Instant::now() < deadline && allowed(&key) {
                match socket.accept() {
                    Ok((stream, _)) => {
                        let _ = serve(stream, &dir, &prefix);
                        delay = 10;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(delay));
                        delay = (delay * 2).min(300)
                    }
                    _ => break,
                }
            }
            let mut current = ACTIVE.lock().unwrap();
            if current.as_ref() == Some(&key) {
                *current = None
            }
        })
        .map_err(|_| bad())?;
    *guard = Some(base);
    Ok(url.into())
}
