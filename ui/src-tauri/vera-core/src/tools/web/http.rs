use reqwest::{
    dns::{Addrs, Name, Resolve, Resolving},
    header::{self, ACCEPT_ENCODING, CONTENT_TYPE, LOCATION},
    Client, Url,
};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicU16, AtomicUsize, Ordering}},
    time::Duration,
};

#[path = "cooldown.rs"]
mod cooldown;

const MAX_REDIRECTS: usize = 3;

#[derive(Default)]
pub(crate) struct Http {
    client: OnceLock<Option<Client>>,
    research: Option<ResearchBudget>,
    engines: Arc<[cooldown::Cooldown; 2]>,
    #[cfg(feature = "web-fixtures")]
    fixture: OnceLock<Url>,
}

// Applies only within one bounded report stage, including redirects and refinements.
const RESEARCH_REQUESTS: usize = 32;
struct ResearchBudget {
    total: tokio::sync::Semaphore,
    publishers: Mutex<HashMap<String, Arc<PublisherBudget>>>,
    issued: AtomicUsize,
    paused: AtomicU16,
}
struct PublisherBudget {
    serial: Arc<tokio::sync::Semaphore>,
    next: Mutex<tokio::time::Instant>,
}

pub(crate) fn publisher_group(host: &str) -> String {
    let labels: Vec<_> = host.trim_end_matches('.').split('.').collect();
    let n=if labels.len()>=3 && labels.last().is_some_and(|s|s.len()==2) && matches!(labels[labels.len()-2],"co"|"com"|"org"|"gov"|"ac"){3}else{2};
    labels[labels.len().saturating_sub(n)..].join(".")
}

impl ResearchBudget {
    fn new() -> Self {
        Self {
            total: tokio::sync::Semaphore::new(3),
            publishers: Mutex::new(HashMap::new()),
            issued: AtomicUsize::new(0),
            paused: AtomicU16::new(0),
        }
    }

    fn pause_error(&self)->Option<Error> {
        let status=self.paused.load(Ordering::Acquire);
        (status!=0).then_some(Error::HttpStatus(status))
    }
    fn paused(&self) -> bool { self.pause_error().is_some() }
    async fn acquire(&self, url: &Url) -> Result<(tokio::sync::OwnedSemaphorePermit, tokio::sync::SemaphorePermit<'_>), Error> {
        let group = publisher_group(url.host_str().unwrap_or_default());
        let publisher = {
            let mut store = self.publishers.lock().unwrap();
            if let Some(error)=self.pause_error() { return Err(error); }
            if !store.contains_key(&group) && store.len() >= RESEARCH_REQUESTS { return Err(Error::Timeout); }
            store.entry(group).or_insert_with(|| Arc::new(PublisherBudget {
                serial: Arc::new(tokio::sync::Semaphore::new(1)),
                next: Mutex::new(tokio::time::Instant::now())
            })).clone()
        };
        // Always acquire publisher first, so requests waiting on one publisher
        // cannot occupy every global slot. Both permits live through the body read.
        // Store the semaphore inside its own Arc to own the permit independently.
        let serial = publisher.serial.clone().acquire_owned().await.map_err(|_| Error::Network)?;
        let next = *publisher.next.lock().unwrap();
        tokio::time::sleep_until(next).await;
        let global = self.total.acquire().await.map_err(|_| Error::Network)?;
        if let Some(error)=self.pause_error() { return Err(error); }
        if self.issued.try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n<RESEARCH_REQUESTS).then_some(n+1)).is_err() { return Err(Error::Timeout); }
        *publisher.next.lock().unwrap() = tokio::time::Instant::now() + Duration::from_millis(100);
        Ok((serial,global))
    }
}

pub(super) struct Response {
    pub url: Url,
    pub media_type: String,
    pub bytes: Vec<u8>,
    pub clipped: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    UnsafeUrl,
    Network,
    Timeout,
    HttpStatus(u16),
    Limited(u16, u64),
    InvalidResponse,
}

impl Error {
    pub fn detail(self) -> (&'static str, String) {
        match self {
            Self::UnsafeUrl => (
                "blocked_url",
                "Этот адрес закрыт для веб-инструментов Vera.".into(),
            ),
            Self::Network => ("network_error", "Не удалось связаться с источником.".into()),
            Self::Timeout => ("network_timeout", "Источник не ответил вовремя.".into()),
            Self::Limited(code, seconds) => {
                let reason = if code == 429 { "Слишком много запросов к поисковику." } else { "Поисковик временно ограничил доступ." };
                let wait = if seconds < 60 { format!("{seconds} сек.") } else { format!("{} мин.", seconds.div_ceil(60)) };
                let status = if code >= 400 { format!(" (HTTP {code})") } else { String::new() };
                ("search_limited", format!("{reason} Повторите поиск через {wait}{status}"))
            }
            Self::HttpStatus(code) => ("http_status", format!("Источник вернул HTTP {code}.")),
            Self::InvalidResponse => (
                "invalid_source",
                "Источник вернул неподходящий ответ.".into(),
            ),
        }
    }

    fn client(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else {
            Self::Network
        }
    }
}

#[derive(Default)]
pub(super) struct Domains {
    allowed: Option<Vec<String>>,
    blocked: Vec<String>,
}

impl Domains {
    pub fn from_config(config: &serde_json::Value) -> Self {
        let domains = |values: &[serde_json::Value]| {
            values
                .iter()
                .filter_map(serde_json::Value::as_str)
                .filter_map(|host| url_host(host.trim().trim_end_matches('.')))
                .take(128)
                .collect()
        };
        let allowed = match config.get("allowed_domains") {
            None => None,
            Some(serde_json::Value::Array(values)) if values.is_empty() => None,
            Some(serde_json::Value::Array(values)) => Some(domains(values)),
            _ => Some(Vec::new()),
        };
        Self {
            allowed,
            blocked: config
                .get("blocked_domains")
                .and_then(serde_json::Value::as_array)
                .map_or_else(Vec::new, |values| domains(values)),
        }
    }

    pub fn allows(&self, url: &Url) -> bool {
        let Some(host) = url.host_str().map(|host| host.trim_end_matches('.')) else {
            return false;
        };
        let matches = |domain: &String| {
            host == domain
                || host
                    .strip_suffix(domain.as_str())
                    .is_some_and(|prefix| prefix.ends_with('.'))
        };
        self.allowed
            .as_ref()
            .is_none_or(|allowed| allowed.iter().any(matches))
            && !self.blocked.iter().any(matches)
    }
}

fn url_host(text: &str) -> Option<String> {
    match url::Host::parse(text).ok()? {
        url::Host::Domain(domain) => Some(domain),
        _ => Some(text.to_owned()),
    }
}

impl Http {
    pub(super) fn research(&self) -> Self {
        let _ = self.client(); // Keep the existing connection pool even on the first report.
        Self {
            client: self.client.clone(),
            engines: self.engines.clone(),
            research: Some(ResearchBudget::new()),
            #[cfg(feature = "web-fixtures")]
            fixture: self.fixture.clone(),
        }
    }

    pub(super) fn research_paused(&self) -> bool {
        self.research.as_ref().is_some_and(ResearchBudget::paused)
    }
    pub(super) fn research_pause_error(&self) -> Option<Error> {
        self.research.as_ref().and_then(ResearchBudget::pause_error)
    }

    pub(super) fn client(&self) -> Result<&Client, Error> {
        self.client
            .get_or_init(|| {
                Client::builder()
                    .tls_backend_native()
                    .dns_resolver(Arc::new(PublicDns))
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .retry(reqwest::retry::never())
                    .connect_timeout(Duration::from_secs(3))
                    .pool_idle_timeout(Duration::from_secs(20))
                    .pool_max_idle_per_host(1)
                    .user_agent("Vera/1.1")
                    .build()
                    .ok()
            })
            .as_ref()
            .ok_or(Error::Network)
    }

    #[cfg(feature = "web-fixtures")]
    pub(crate) fn set_fixture(&self, origin: &str) -> Result<(), String> {
        let origin = Url::parse(origin).map_err(|_| "Некорректный адрес тестовых API")?;
        if origin.scheme() != "http"
            || origin.host_str() != Some("127.0.0.1")
            || origin.port().is_none()
            || origin.path() != "/"
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.fragment().is_some()
            || origin.query().is_some()
        {
            return Err("Для тестовых API укажите отдельный порт 127.0.0.1".into());
        }
        self.fixture
            .set(origin)
            .map_err(|_| "Тестовые API уже настроены".into())
    }

    fn destination(&self, logical: &Url) -> Url {
        #[cfg(feature = "web-fixtures")]
        if let Some(origin) = self.fixture.get() {
            let mut url = origin.clone();
            url.set_path(&format!(
                "/{}{}",
                logical.host_str().unwrap(),
                logical.path()
            ));
            url.set_query(logical.query());
            return url;
        }
        logical.clone()
    }

    pub(super) async fn get(
        &self,
        mut url: Url,
        domains: Option<&Domains>,
        max_bytes: usize,
        time: Duration,
    ) -> Result<Response, Error> {
        let client = self.client()?;
        let engine = match url.host_str() {
            Some("search.brave.com") if domains.is_none() => Some(&self.engines[0]),
            Some("lite.duckduckgo.com") if domains.is_none() => Some(&self.engines[1]),
            _ => None,
        };
        let operation = async {
            for hop in 0..=MAX_REDIRECTS {
                if !valid_url(&url) || domains.is_some_and(|domains| !domains.allows(&url)) {
                    return Err(Error::UnsafeUrl);
                }
                url.set_fragment(None);
                let _permits = match &self.research {
                    Some(budget) => Some(budget.acquire(&url).await?),
                    None => None,
                };
                if let Some(error) = engine.and_then(|e| e.remaining()) {
                    return Err(error);
                }
                let mut response = client
                    .get(self.destination(&url))
                    .header(ACCEPT_ENCODING, "identity")
                    .header(
                        header::ACCEPT,
                        if domains.is_some() && max_bytes>0 {"text/markdown,text/html;q=0.95,application/xhtml+xml;q=0.9,text/plain;q=0.8"} else {"text/html,application/xhtml+xml,text/plain,application/json,*/*;q=0.1"},
                    )
                    .send()
                    .await
                    .map_err(Error::client)?;
                let status = response.status();
                let retry = response.headers().get(header::RETRY_AFTER);
                if let Some(timer) = engine {
                    if matches!(status.as_u16(), 429 | 403) || (status.is_server_error() && retry.is_some()) {
                        return Err(timer.pause(status.as_u16(), retry.and_then(|h| h.to_str().ok())));
                    }
                } else if !status.is_success() && (status.as_u16() == 429 || retry.is_some()) {
                    if let Some(budget) = &self.research {
                        let _ = budget.paused.compare_exchange(0, status.as_u16(), Ordering::AcqRel, Ordering::Acquire);
                    }
                }
                if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                    let location = response
                        .headers()
                        .get(LOCATION)
                        .and_then(|value| value.to_str().ok())
                        .ok_or(Error::InvalidResponse)?;
                    let next = url.join(location).map_err(|_| Error::UnsafeUrl)?;
                    if hop == MAX_REDIRECTS || (url.scheme() == "https" && next.scheme() == "http")
                    {
                        return Err(Error::UnsafeUrl);
                    }
                    url = next;
                    continue;
                }
                if !status.is_success() {
                    return Err(Error::HttpStatus(status.as_u16()));
                }
                // An availability check only needs the final status after redirects.
                if max_bytes == 0 {
                    return Ok(Response {
                        url,
                        media_type: String::new(),
                        bytes: Vec::new(),
                        clipped: false,
                    });
                }
                if response
                    .headers()
                    .get(header::CONTENT_ENCODING)
                    .is_some_and(|encoding| !encoding.as_bytes().eq_ignore_ascii_case(b"identity"))
                {
                    return Err(Error::InvalidResponse);
                }
                let media_type = response
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                let mut bytes = Vec::new();
                let mut clipped = false;
                loop {
                    let Some(chunk) = response.chunk().await.map_err(Error::client)? else {
                        break;
                    };
                    let take = chunk.len().min(max_bytes.saturating_sub(bytes.len()));
                    bytes.extend_from_slice(&chunk[..take]);
                    if take < chunk.len() {
                        clipped = true;
                        break;
                    }
                }
                if let Some(timer) = engine {
                    let html = String::from_utf8_lossy(&bytes);
                    if html.contains("anomaly-modal") || html.contains("id=\"challenge-form\"")
                        || html.contains("<title>Brave Search CAPTCHA") || url.path().starts_with("/captcha") {
                        return Err(timer.pause(status.as_u16(), None));
                    }
                }
                return Ok(Response {
                    url,
                    media_type,
                    bytes,
                    clipped,
                });
            }
            Err(Error::InvalidResponse)
        };
        tokio::time::timeout(time, operation)
            .await
            .map_err(|_| Error::Timeout)?
    }
}

pub(super) fn valid_url(url: &Url) -> bool {
    url.as_str().len() <= 2048
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(url.port_or_known_default(), Some(80 | 443))
        && match url.host() {
            Some(url::Host::Domain(domain)) => {
                let domain = domain.trim_end_matches('.');
                domain.contains('.')
                    && ![
                        ".localhost",
                        ".local",
                        ".internal",
                        ".lan",
                        ".home",
                        ".onion",
                    ]
                    .iter()
                    .any(|suffix| domain.ends_with(suffix))
            }
            Some(url::Host::Ipv4(address)) => public_v4(address),
            Some(url::Host::Ipv6(address)) => public_v6(address),
            None => false,
        }
}

fn public_v4(address: Ipv4Addr) -> bool {
    !matches!(
        address.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

fn public_v6(address: Ipv6Addr) -> bool {
    match address.segments() {
        [0x2001, 0x0000..=0x01ff | 0x0db8, ..] | [0x2002 | 0x3fff, ..] => false,
        [0x2000..=0x3ffe, ..] => true,
        _ => false,
    }
}

struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        let fqdn = format!("{}.", name.as_str().trim_end_matches('.'));
        Box::pin(async move {
            let addresses: Vec<_> = tokio::net::lookup_host((fqdn.as_str(), 0))
                .await?
                .filter(|address| match address.ip() {
                    IpAddr::V4(address) => public_v4(address),
                    IpAddr::V6(address) => public_v6(address),
                })
                .take(16)
                .collect();
            if addresses.is_empty() {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_web_hosts_are_eligible() {
        for input in [
            "http://127.0.0.1",
            "http://2130706433",
            "http://169.254.169.254",
            "http://[::ffff:127.0.0.1]",
            "http://172.31.4.2",
            "http://host.local.",
            "http://router",
            "file:///C:/Windows",
            "https://x@y.example.org",
            "https://example.org:8080",
        ] {
            assert!(!valid_url(&Url::parse(input).unwrap()), "{input}");
        }
        for input in [
            "https://example.org",
            "http://8.8.8.8",
            "https://[2606:4700:4700::1111]",
        ] {
            assert!(valid_url(&Url::parse(input).unwrap()), "{input}");
        }
        let policy = Domains::from_config(
            &serde_json::json!({"allowed_domains":["example.org"], "blocked_domains":["pay.example.org"]}),
        );
        assert!(policy.allows(&Url::parse("https://a.example.org/").unwrap()));
        for denied in [
            "https://pay.example.org/",
            "https://evilexample.org/",
            "https://example.org.evil.net/",
        ] {
            assert!(!policy.allows(&Url::parse(denied).unwrap()));
        }
    }
}
