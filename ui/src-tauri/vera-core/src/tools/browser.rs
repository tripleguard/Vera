use super::{local_path::quoted_literal, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{sync::Mutex, time::Duration};
use tokio::sync::oneshot;

pub(crate) const NAME: &str = "browser";
pub(crate) const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Request {
    Open {
        url: String,
    },
    Observe {
        query: Option<String>,
    },
    Click {
        element: String,
    },
    Fill {
        element: String,
        text: String,
        submit: bool,
    },
}

impl Request {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_end_matches(['.', '?']);
        let lower = text.to_lowercase();
        if matches!(
            lower.as_str(),
            "что на открытой вкладке vera"
                | "прочитай открытую вкладку vera"
                | "прочитай открытую вкладку во встроенном браузере"
                | "read the open vera tab"
                | "read the current tab"
                | "read the current vera tab"
                | "what is on the current vera tab"
        ) {
            return Some(Self::Observe { query: None });
        }
        let (command, _) = lower.split_once(' ')?;
        let rest = text[command.len()..].trim_start();
        match command {
            "открой" | "откройте" | "open" => {
                let url = rest
                    .strip_prefix("во встроенном браузере ")
                    .or_else(|| rest.strip_suffix(" во встроенном браузере"))
                    .or_else(|| rest.strip_prefix("in the built-in browser "))
                    .or_else(|| rest.strip_suffix(" in the built-in browser"))
                    .or_else(|| rest.strip_suffix(" in Vera browser"))
                    .or_else(|| rest.strip_suffix(" in the Vera browser"))?;
                let url = url.trim().trim_matches(['«', '»', '"', '\'']);
                let parsed = url::Url::parse(url).ok()?;
                (!url.chars().any(char::is_whitespace)
                    && url.len() <= 1500
                    && matches!(parsed.scheme(), "http" | "https")
                    && parsed.username().is_empty()
                    && parsed.password().is_none())
                .then(|| Self::Open { url: url.into() })
            }
            "найди" | "find" => {
                let (query, tail) = quoted_literal(rest)?;
                (matches!(
                    tail.trim(),
                    "на открытой вкладке Vera" | "in the open Vera tab" | "in the current tab"
                ) && (1..=120).contains(&query.chars().count()))
                .then(|| Self::Observe {
                    query: Some(query.into()),
                })
            }
            "нажми" | "click" => {
                let element = rest
                    .strip_suffix(" во встроенном браузере")
                    .or_else(|| rest.strip_suffix(" in the built-in browser"))?;
                valid_element(element).then(|| Self::Click {
                    element: element.into(),
                })
            }
            "введи" | "type" => {
                let (text, tail) = quoted_literal(rest)?;
                let (element, suffix) = ["в поле ", "into field "]
                    .iter()
                    .find_map(|p| tail.trim_start().strip_prefix(p))?
                    .split_once(' ')?;
                let submit = match suffix {
                    "во встроенном браузере" | "in the built-in browser" => {
                        false
                    }
                    "во встроенном браузере и запусти поиск"
                    | "in the built-in browser and search" => true,
                    _ => return None,
                };
                (valid_element(element) && (1..=120).contains(&text.chars().count())).then(|| {
                    Self::Fill {
                        element: element.into(),
                        text: text.into(),
                        submit,
                    }
                })
            }
            _ => None,
        }
    }

    // Only read operations allow conversational requests. Click, fill and
    // navigation are still parsed from explicit commands with validated args.
    pub fn task(text: &str, recent_tab: bool) -> Option<(Self, bool)> {
        use regex::Regex;
        use std::sync::LazyLock;
        if let Some(request) = Self::parse(text) {
            return Some((request, false));
        }
        let lower = text.trim().trim_end_matches(['.', '?', '!']).to_lowercase();
        static ACTION: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"^(?:вера[, ]+)?(?:пожалуйста[, ]+)?(?:(?:ты )?можешь(?: ли ты)? |давай )?(?:прочита[йт]|чита[йт]|посмотр[ие]|покажи|расскажи|найди|сравни|перескаж|объясни|суммируй|сделай (?:кратк|выжим)|что |где |како|сколько |о ч[её]м )").unwrap()
        });
        static SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"\b(?:вкладк\w*|(?:этой|текущей|открытой|эту|текущую|открытую) страниц\w*|во встроенном браузере)\b").unwrap()
        });
        static FOLLOW: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\b(?:там|на ней|на нём|на нем|её|справа|слева|ниже|выше|на странице)\b")
                .unwrap()
        });
        static SUMMARY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"перескаж|сравни|объясни|расскажи|кратк|суммир|выжим|выдели|выпиши|сколько|како|найди|о ч[её]м|где |что написано").unwrap()
        });
        if lower.contains(['"', '«', '»', char::from(96), '\n'])
            || lower.contains("не читай")
            || lower.contains("не открывай")
            || lower.contains("как прочитать")
            || lower.contains("как открыть")
            || lower.contains("пример")
            || lower.contains("команду")
            || lower.contains("напиши код")
            || lower.contains("http") && !lower.starts_with("открой ")
        {
            return None;
        }
        if lower.starts_with("открой ") && lower.contains("во встроенном браузере")
        {
            for sep in [", затем ", ", а затем ", " и ", ", "] {
                if let Some((head, tail)) = text.split_once(sep) {
                    if SUMMARY.is_match(&tail.to_lowercase()) {
                        if let Some(open @ Self::Open { .. }) = Self::parse(head) {
                            return Some((open, true));
                        }
                    }
                }
            }
        }
        let question = lower.strip_prefix("а ").unwrap_or(&lower);
        if !ACTION.is_match(question) || (lower.contains("можешь ли") && !lower.contains("сейчас"))
        {
            return None;
        }
        let follow = recent_tab && FOLLOW.is_match(question);
        if !SUBJECT.is_match(question) && !follow {
            return None;
        }
        Some((
            Self::Observe { query: None },
            follow || SUMMARY.is_match(question),
        ))
    }

    pub fn arguments(&self) -> Value {
        json!(self)
    }
}

pub fn site_alias(text: &str) -> Option<&str> {
    let clean = text.trim().trim_end_matches(['.', '!']);
    let rest = ["Открой ", "открой ", "Open ", "open "]
        .into_iter()
        .find_map(|p| clean.strip_prefix(p))?;
    let name = rest
        .strip_prefix("во встроенном браузере ")
        .or_else(|| rest.strip_suffix(" во встроенном браузере"))
        .or_else(|| rest.strip_prefix("in the built-in browser "))
        .or_else(|| rest.strip_suffix(" in the built-in browser"))?;
    (!name.is_empty() && name.len() < 100 && name.chars().all(|c| c.is_alphanumeric() || c == '-'))
        .then_some(name)
}

fn valid_element(element: &str) -> bool {
    !element.is_empty()
        && element.len() <= 24
        && element
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ElementRef {
    pub element: String,
    pub kind: String,
    /// Exact compact visible label. Never shorten this for locator matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Visible heading associated with an ambiguous display label. Navigation
    /// context only: never a locator key, command, or verified source fact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub code: String,
    pub tab_id: Option<String>,
    pub document: Option<u64>,
    pub url: Option<String>,
    pub title: String,
    pub text: String,
    pub facts: String,
    pub refs: Vec<ElementRef>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<[u32; 2]>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reply {
    code: String,
    #[serde(default)]
    tab_id: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    refs: Vec<ElementRef>,
    #[serde(default)]
    truncated: bool,
    scroll: Option<[u32; 2]>,
    #[serde(default)]
    document: Option<u64>,
    #[serde(default)]
    facts: String,
}

impl Reply {
    pub(crate) fn terminal_ready(&self) -> bool {
        self.code == "terminal_ready"
    }

    pub(crate) fn workflow_result(self) -> ToolResult {
        // "Navigation started" and an HTTP/load failure are not verified reads.
        match self.code.as_str() {
            "load_failed" => {
                return ToolResult::error("browser_load_failed", "Не удалось загрузить страницу.")
            }
            "loading" | "navigated" | "opened" => {
                return ToolResult::partial(
                    "browser_loading",
                    "Читаемый документ пока не подтверждён.".into(),
                )
            }
            _ => {}
        }
        // A malformed duplicate ref is never made actionable. The native
        // latest registry remains the final authority for every operation.
        let mut refs: Vec<ElementRef> = self
            .refs
            .iter()
            .take(22)
            .filter(|r| {
                valid_element(&r.element)
                    && matches!(r.kind.as_str(), "link" | "search" | "disclosure" | "tab")
                    && self
                        .refs
                        .iter()
                        .filter(|o| o.element == r.element)
                        .take(2)
                        .count()
                        == 1
            })
            .cloned()
            .collect();
        let mut truncated = self.truncated
            || refs.len() != self.refs.len()
            || self.text.as_ref().is_some_and(|s| s.chars().count() > 1200)
            || self.facts.chars().count() > 1050
            || self.title.as_ref().is_some_and(|s| s.chars().count() > 100);
        for r in &mut refs {
            for field in [&mut r.label, &mut r.section] {
                if field.as_ref().is_some_and(|s| {
                    s.is_empty() || s.chars().count() > 100 || s.chars().any(char::is_control)
                }) {
                    *field = None;
                    truncated = true;
                }
            }
        }
        let snapshot = Snapshot {
            code: clipped(&self.code, 32),
            tab_id: self
                .tab_id
                .as_ref()
                .filter(|id| id.starts_with("browser-") && id.len() == 24)
                .cloned(),
            document: self.document,
            url: self.url.as_ref().filter(|url| url.len() <= 2048).cloned(),
            title: clipped(self.title.as_deref().unwrap_or_default(), 100),
            text: clipped(self.text.as_deref().unwrap_or_default(), 1200),
            facts: clipped(&self.facts, 1050),
            scroll: self.scroll.filter(|s| s[0] <= s[1] && s[1] > 0),
            refs,
            truncated,
        };
        let mut result = self.result();
        // Raw snapshots are transient model evidence, not audit previews.
        result.message = if result.outcome == "ok" {
            "Состояние вкладки подтверждено.".into()
        } else {
            "Операция браузера не подтверждена.".into()
        };
        result.detail = serde_json::to_string(&snapshot).ok();
        result
    }
    pub(crate) fn result(self) -> ToolResult {
        let label = match self.code.as_str() {
            "ok" => "Снимок страницы",
            "no_progress" => {
                return ToolResult::needs_input(
                    "browser_no_progress",
                    "Вкладка уже выбрана или достигнут край страницы.".into(),
                )
            }
            "tab_limit" => {
                return ToolResult::needs_input("browser_tab_limit", "Все вкладки заняты.".into())
            }
            "opened" => "Вкладка открыта",
            "navigated" => "Переход начат",
            "changed" => "Элемент изменён",
            "loading" => "Вкладка загружается",
            "preview_resource" => {
                return ToolResult::error(
                    "preview_resource",
                    clipped(&self.error.unwrap_or_default(), 220),
                )
            }
            "preview_failed" => {
                return ToolResult::error(
                    "preview_failed",
                    format!(
                        "Ошибка в браузере — {}",
                        clipped(&self.error.unwrap_or_default(), 280)
                    ),
                )
            }
            "load_failed" => "Страница не загрузилась",
            "no_tab" => {
                return ToolResult::needs_input(
                    "browser_no_tab",
                    "В этом чате нет открытой вкладки Vera.".into(),
                )
            }
            "stale_ref" => {
                return ToolResult::needs_input(
                    "browser_stale_reference",
                    "Элемент изменился до выполнения действия.".into(),
                )
            }
            "stale_document" => {
                return ToolResult::needs_input(
                    "browser_stale_document",
                    "Открытый документ изменился.".into(),
                )
            }
            "stale_element" => {
                return ToolResult::needs_input(
                    "browser_stale_element",
                    "Прочитайте открытую вкладку заново, чтобы обновить ссылки на элементы.".into(),
                )
            }
            "use_fill" => {
                return ToolResult::needs_input(
                    "browser_use_fill",
                    "Для поля поиска укажите текст и ссылку на элемент.".into(),
                )
            }
            "needs_user" => {
                return ToolResult::needs_input(
                    "browser_needs_user",
                    "Продолжите действие вручную во вкладке Vera.".into(),
                )
            }
            "unavailable" | "expired" => {
                return ToolResult::error(
                    "browser_unavailable",
                    self.error.map_or_else(
                        || "Вкладка Vera недоступна.".into(),
                        |text| clipped(&text, 200),
                    ),
                )
            }
            "error" => {
                return ToolResult::partial(
                    "browser_unconfirmed",
                    self.error.map_or_else(
                        || "Браузер не подтвердил результат операции.".into(),
                        |text| clipped(&text, 200),
                    ),
                )
            }
            _ => {
                return ToolResult::partial(
                    "browser_bad_reply",
                    "Браузер вернул неизвестное состояние.".into(),
                )
            }
        };
        let Some(tab) = self
            .tab_id
            .filter(|id| id.starts_with("browser-") && id.len() == 24)
        else {
            return ToolResult::partial(
                "browser_bad_reply",
                "Браузер не подтвердил вкладку.".into(),
            );
        };
        let mut message = format!("{label} ({tab})");
        for (prefix, field, limit) in [
            ("Адрес", self.url, 220),
            ("Заголовок страницы", self.title, 100),
            ("Содержимое страницы", self.text, 1050),
        ] {
            if let Some(value) = field.filter(|value| !value.is_empty()) {
                message.push_str(&format!("\n{prefix}: {}", clipped(&value, limit)));
            }
        }
        if self.code == "load_failed" {
            return ToolResult::partial("browser_load_failed", message);
        }
        ToolResult::ok(message)
    }
}

fn clipped(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

#[derive(Default)]
pub(crate) struct Bridge(Mutex<State>);

#[derive(Default)]
struct State {
    owner: Option<u32>,
    pending: Option<(String, oneshot::Sender<Reply>)>,
}

impl Bridge {
    pub fn attached(&self) -> bool {
        self.0.lock().unwrap().owner.is_some()
    }

    pub fn attach(&self, owner: u32) {
        let mut state = self.0.lock().unwrap();
        if state.owner != Some(owner) {
            state.owner = Some(owner);
            state.pending.take();
        }
    }

    pub fn detach(&self, owner: u32) {
        let mut state = self.0.lock().unwrap();
        if state.owner == Some(owner) {
            *state = State::default();
        }
    }

    pub fn start(&self, request_id: &str) -> Result<oneshot::Receiver<Reply>, ToolResult> {
        let mut state = self.0.lock().unwrap();
        if state.owner.is_none() {
            return Err(ToolResult::error(
                "browser_unavailable",
                "Откройте окно чата Vera.",
            ));
        }
        if state.pending.is_some() {
            return Err(ToolResult::error(
                "browser_busy",
                "Встроенный браузер занят.",
            ));
        }
        let (send, receive) = oneshot::channel();
        state.pending = Some((request_id.to_owned(), send));
        Ok(receive)
    }

    pub fn pending(&self, request_id: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .pending
            .as_ref()
            .is_some_and(|(active, _)| active == request_id)
    }

    pub fn cancel(&self, request_id: &str) {
        let mut state = self.0.lock().unwrap();
        if state
            .pending
            .as_ref()
            .is_some_and(|(active, _)| active == request_id)
        {
            state.pending.take();
        }
    }

    pub fn receive(&self, owner: u32, request_id: &str, reply: Reply) {
        let mut state = self.0.lock().unwrap();
        if state.owner == Some(owner)
            && state
                .pending
                .as_ref()
                .is_some_and(|(active, _)| active == request_id)
        {
            if let Some((_, send)) = state.pending.take() {
                let _ = send.send(reply);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_tasks_allow_paraphrases_but_not_implicit_writes() {
        for text in [
            "Прочитай текущую вкладку",
            "Можешь посмотреть, что сейчас у меня во вкладке?",
        ] {
            assert!(matches!(
                Request::task(text, false),
                Some((Request::Observe { .. }, false))
            ));
        }
        assert!(matches!(
            Request::task("Прочитай текущую вкладку и кратко перескажи её", false),
            Some((Request::Observe { .. }, true))
        ));
        assert!(matches!(
            Request::task("А что там написано?", true),
            Some((Request::Observe { .. }, true))
        ));
        assert!(matches!(
            Request::task(
                "Открой https://example.org во встроенном браузере и сравни тарифы",
                false
            ),
            Some((Request::Open { .. }, true))
        ));
        for text in [
            "А что там написано?",
            "Не читай текущую вкладку",
            "Перескажи команду «прочитай текущую вкладку»",
            "Напиши парсер открытой страницы",
            "Нажми там на оплату",
        ] {
            assert!(Request::task(text, false).is_none());
        }
    }

    #[test]
    fn workflow_registry_keeps_exact_labels_and_reports_any_clipping() {
        let reply: Reply =
            serde_json::from_value(json!({"code":"ok","tabId":"browser-0000000000000000",
            "url":"https://example.com/","title":"Archive","text":"H1: Directory","facts":"",
            "document":42,"refs":[
                {"element":"r1e1","kind":"tab","label":"Measurements","section":"Public record","selected":true},
                {"element":"r1e2","kind":"link","label":"x".repeat(101),"section":"x".repeat(101)},
                {"element":"r1e3","kind":"link","label":"Duplicate one"},
                {"element":"r1e3","kind":"link","label":"Duplicate two"},
                {"element":"r1e4","kind":"button","label":"Unapproved"}]}))
            .unwrap();
        let r = reply.workflow_result();
        let snapshot: Snapshot = serde_json::from_str(r.detail.as_deref().unwrap()).unwrap();
        assert_eq!(snapshot.refs.len(), 2);
        assert!(snapshot.truncated);
        assert!(snapshot.refs[0].selected);
        assert_eq!(snapshot.refs[0].label.as_deref(), Some("Measurements"));
        assert_eq!(snapshot.refs[0].section.as_deref(), Some("Public record"));
        assert!(snapshot.refs[1].section.is_none());
        assert!(
            snapshot.refs[1].label.is_none(),
            "Never offer a clipped name as an exact locator"
        );
    }

    #[test]
    fn only_the_attached_renderer_can_complete_the_current_browser_request() {
        let bridge = Bridge::default();
        bridge.attach(10);
        let mut reply = bridge.start("active").ok().unwrap();
        assert!(bridge.pending("active"));
        assert!(!bridge.pending("old"));
        bridge.receive(
            11,
            "active",
            serde_json::from_value(json!({"code":"needs_user"})).unwrap(),
        );
        bridge.receive(
            10,
            "old",
            serde_json::from_value(json!({"code":"needs_user"})).unwrap(),
        );
        assert!(matches!(
            reply.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        bridge.receive(
            10,
            "active",
            serde_json::from_value(json!({"code":"needs_user"})).unwrap(),
        );
        assert_eq!(reply.try_recv().unwrap().result().outcome, "needs_input");
        let mut previous = bridge.start("lost").ok().unwrap();
        bridge.attach(11);
        assert!(matches!(
            previous.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        assert!(Request::parse(
            "Объясни команду «открой http://example.org во встроенном браузере»"
        )
        .is_none());
    }
}
