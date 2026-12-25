use crate::{
    tools::{FunctionCall, ToolCall, MAX_ARGUMENT_BYTES, MAX_CALLS, MAX_READ_BATCH},
    ModelSettings,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU8, Ordering},
        OnceLock,
    },
    time::Duration,
};

const MAX_SSE_FRAME: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ModelMessage<'a> {
    #[serde(skip)]
    pub historical: bool,
    #[serde(skip)]
    attachment_tokens:usize,
    pub role: &'static str,
    content: Option<Content<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<&'a [ToolCall]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<&'a str>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
enum Content<'a> {
    Text(&'a str),
    Parts([ContentPart<'a>; 2]),
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ContentPart<'a> {
    Text { text: &'a str },
    ImageUrl { image_url: ImageUrl<'a> },
}

#[derive(Clone, Debug, Serialize)]
struct ImageUrl<'a> {
    url: &'a str,
}

impl<'a> ModelMessage<'a> {
    pub fn text(role: &'static str, text: &'a str) -> Self {
        Self {
            historical:false,attachment_tokens:0,
            role,
            content: Some(Content::Text(text)),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn image(text: &'a str, url: &'a str) -> Self {
        Self {
            content: Some(Content::Parts([
                ContentPart::Text { text },
                ContentPart::ImageUrl {
                    image_url: ImageUrl { url },
                },
            ])),
            ..Self::text("user", text)
        }
    }

    pub fn calls(calls: &'a [ToolCall]) -> Self {
        Self {
            historical:false,attachment_tokens:0,
            role: "assistant",
            content: None,
            tool_calls: Some(calls),
            tool_call_id: None,
        }
    }

    pub fn attachment(mut self,text:&str)->Self{self.attachment_tokens=crate::context::tokens(text);self}
    pub(crate) fn compact_source_ids(&self)->Vec<i64>{match &self.content{Some(Content::Text(s))=>s.lines().filter_map(|line|{let (n,role)=line.strip_prefix('#')?.split_once(' ')?;(role.starts_with("USER ")||role.starts_with("ASSISTANT ")).then(||n.parse::<i64>().ok()).flatten()}).collect(),_=>Vec::new()}}
    pub(crate) fn plain_text(&self)->Option<&str>{
        match &self.content{Some(Content::Text(text))=>Some(text),_=>None}
    }
    pub fn contains_plain(&self,fragment:&str)->bool {matches!(&self.content,Some(Content::Text(t)) if t.contains(fragment))}
    pub fn cost(&self)->(usize,usize) {
        use crate::context::tokens;
        let (body,image)=match &self.content {
            Some(Content::Text(text))=>(tokens(text),0),
            Some(Content::Parts(parts))=>(parts.iter().map(|p|match p { ContentPart::Text{text}=>tokens(text),_=>0 }).sum(),1536),
            None=>(0,0),
        };
        let calls=self.tool_calls.map_or(0,|calls|calls.iter().map(|c|tokens(&c.id)+tokens(&c.function.name)+tokens(&c.function.arguments)+12).sum());
        (body.saturating_sub(self.attachment_tokens)+calls+self.tool_call_id.map_or(0,tokens)+6,image+self.attachment_tokens)
    }
    pub fn with_text(mut self, text: &'a str) -> Self {
        self.content = (!text.is_empty()).then_some(Content::Text(text));
        self
    }

    pub fn result(id: &'a str, text: &'a str) -> Self {
        Self {
            tool_call_id: Some(id),
            ..Self::text("tool", text)
        }
    }
}

pub(crate) struct Provider {
    http: reqwest::Client,
    base: Result<reqwest::Url, &'static str>,
    requested_model: String,
    selected_model: OnceLock<String>,
    advertised_vision: AtomicU8,
    ollama: AtomicBool,
    llama_cpp:AtomicBool,
    managed: bool,
    slot: std::sync::atomic::AtomicUsize,
}

impl Provider {
    pub fn new(url: &str, model: String, key: Option<&str>, managed: bool) -> Result<Self, String> {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(key) = key.filter(|value| !value.is_empty()) {
            let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
                .map_err(|_| "Некорректный ключ API модели")?;
            auth.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, auth);
        }
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .read_timeout(Duration::from_secs(180))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|_| "Не удалось создать клиент модели")?;
        Ok(Self {
            http,
            base: provider_url(url, managed),
            requested_model: model.trim().to_owned(),
            selected_model: OnceLock::new(),
            advertised_vision: AtomicU8::new(0),
            ollama: AtomicBool::new(false),
            llama_cpp:AtomicBool::new(false),
            managed,
            slot:0.into(),
        })
    }

    pub fn model(&self) -> &str {
        self.selected_model.get().unwrap_or(&self.requested_model)
    }

    pub(crate) fn known_llama(&self)->bool{self.managed||self.llama_cpp.load(Ordering::Acquire)}
    pub(crate) fn external(&self)->bool{!self.managed}
    pub fn window(&self,launch:usize)->(Option<usize>,&'static str) {
        let v=self.slot.load(Ordering::Acquire);
        if v>0 {(Some(v),"slot")} else if self.managed {(Some(launch),"managed-launch")} else {(None,"configured")}
    }
    async fn read_slot(&self,base:&reqwest::Url){
        if !self.managed{return}
        // Never send llama.cpp-specific discovery calls to an arbitrary external provider.
        if let Ok(Ok(Some(n)))=tokio::time::timeout(Duration::from_millis(900),async{
            let mut r=self.http.get(base.join("/props").unwrap()).send().await?.error_for_status()?;
            let mut data=Vec::new();while let Some(chunk)=r.chunk().await? {if data.len()+chunk.len()>65536{return Ok(None)}data.extend(chunk);}
            let v:Value=serde_json::from_slice(&data).unwrap_or_default();
            Ok::<_,reqwest::Error>(v.pointer("/default_generation_settings/n_ctx").and_then(Value::as_u64).and_then(|n|usize::try_from(n).ok()).filter(|n|(256..=4_194_304).contains(n)))
        }).await {self.slot.store(n,Ordering::Release)}
    }
    pub fn advertised_vision(&self) -> Option<bool> {
        match self.advertised_vision.load(Ordering::Acquire) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    pub async fn healthy(&self) -> bool {
        let Ok(base) = &self.base else {
            return false;
        };
        self.http
            .get(base.join("/health").unwrap())
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
    }

    pub async fn check(&self) -> Result<(), String> {
        let base = self
            .base
            .as_ref()
            .map_err(|message| (*message).to_owned())?;
        if !self.requested_model.is_empty() && !valid_model_id(&self.requested_model) {
            return Err("Укажите допустимый идентификатор модели.".into());
        }
        #[derive(Deserialize)]
        struct Entry {
            id: String,
            #[serde(flatten)]
            rest: Value,
        }
        #[derive(Deserialize)]
        struct Models {
            data: Vec<Entry>,
        }
        let listing = self
            .http
            .get(base.join("models").unwrap())
            .timeout(Duration::from_secs(8))
            .send();
        let (response, ollama) =
            futures_util::future::join(listing, self.identify_ollama(base)).await;
        let mut response = response
            .map_err(|_| "Сервер модели недоступен. Проверьте запуск сервера и API Base URL.")?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!(
                "Сервер ответил HTTP {} на GET /v1/models. Проверьте адрес и настройки доступа.",
                status.as_u16()
            ));
        }
        let mut body = Vec::new();
        while let Some(bytes) = response
            .chunk()
            .await
            .map_err(|_| "Не удалось прочитать список моделей")?
        {
            if body.len() + bytes.len() > MAX_SSE_FRAME {
                return Err("Слишком большой список моделей".into());
            }
            body.extend(bytes);
        }
        let models: Models =
            serde_json::from_slice(&body).map_err(|_| "Некорректный список моделей")?;
        let selected = if self.requested_model.is_empty() {
            models.data.iter().find(|entry| valid_model_id(&entry.id))
        } else {
            models
                .data
                .iter()
                .find(|entry| entry.id == self.requested_model)
        };
        if let Some(entry) = selected {
            self.read_slot(base).await;
            let _ = self.selected_model.set(entry.id.clone());
            self.ollama.store(ollama, Ordering::Release);
            // Identify compatible options from metadata already returned by the local server.
            // This does not discover or enable a provider, nor claim a known slot/window.
            self.llama_cpp.store(entry.rest.get("owned_by").and_then(Value::as_str)==Some("llamacpp"),Ordering::Release);
            let vision = if self.requested_model.is_empty() && models.data.len() > 1 {
                None
            } else {
                vision_metadata(&entry.rest)
            };
            self.advertised_vision.store(
                vision.map_or(0, |enabled| if enabled { 2 } else { 1 }),
                Ordering::Release,
            );
            Ok(())
        } else if models.data.is_empty() || self.requested_model.is_empty() {
            Err("Сервер не сообщил доступных моделей. Загрузите модель на сервере.".into())
        } else {
            Err("Указанный ID не найден в GET /v1/models. Проверьте имя модели на сервере.".into())
        }
    }

    async fn identify_ollama(&self, base: &reqwest::Url) -> bool {
        if self.managed {
            return false;
        }
        let Ok(mut response) = self
            .http
            .get(base.join("/").unwrap())
            .timeout(Duration::from_secs(1))
            .send()
            .await
        else {
            return false;
        };
        if !response.status().is_success() {
            return false;
        }
        let mut body = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if body.len() + chunk.len() <= 64 => body.extend_from_slice(&chunk),
                Ok(None) => return body.trim_ascii() == b"Ollama is running",
                _ => return false,
            }
        }
    }

    pub async fn complete(
        &self,
        messages: &[ModelMessage<'_>],
        settings: &ModelSettings,
        tools: &[Value],
        tool_choice: &'static str,
        compact:Option<(&[i64],bool)>,
        mut thought: impl FnMut(String),
        mut emit: impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<(Vec<ToolCall>,Option<usize>), StreamError> {
        let base = self.base.as_ref().map_err(|_| StreamError::Transport)?;
        if !valid_model_id(self.model()) {
            return Err(StreamError::ModelUnavailable);
        }
        let limit = crate::context::reply(settings);
        #[derive(Serialize)]
        struct Payload<'a> {
            messages: &'a [ModelMessage<'a>],
            #[serde(flatten)]
            options: Value,
        }
        let level = settings.thinking_level;
        let budget = level.tokens();
        let mut options = serde_json::json!({"model": self.model(), "stream": true,
            "max_tokens": limit, "temperature": settings.temperature,
            "top_p": settings.top_p, "seed": settings.seed});
        if !tools.is_empty() {
            options["tools"] =
                serde_json::to_value(tools).map_err(|_| StreamError::InvalidFrame)?;
            options["tool_choice"] = tool_choice.into();
        }
        if self.managed {
            options["stream_options"] = serde_json::json!({"include_usage":true});
            options["top_k"] = settings.top_k.into();
            options["min_p"] = settings.min_p.into();
            options["repeat_penalty"] = settings.repeat_penalty.into();
            options["chat_template_kwargs"] = serde_json::json!({"enable_thinking": budget > 0});
            // A zero budget still injects llama.cpp's forced transition message.
            if budget > 0 {
                options["thinking_budget_tokens"] = budget.into();
            }
        } else if self.ollama.load(Ordering::Acquire) || budget > 0 {
            options["reasoning_effort"] = level.effort().into();
        }
        if let Some((ids,guided))=compact.filter(|_|self.known_llama()){
            // Local llama-server supports template_kwargs, not generic reasoning_effort.
            // Only the private extractive checkpoint request gets these options.
            options["chat_template_kwargs"]=serde_json::json!({"enable_thinking":false});
            options["stream_options"]=serde_json::json!({"include_usage":true});
            if guided && !ids.is_empty(){
                let item=if ids.len()<=512{serde_json::json!({"type":"integer","enum":ids})}else{serde_json::json!({"type":"integer"})};
                let schema=serde_json::json!({"type":"object","properties":{"sources":{"type":"array","items":item,"minItems":1,"maxItems":4}},"required":["sources"],"additionalProperties":false});
                options["response_format"]=serde_json::json!({"type":"json_schema","json_schema":{"name":"vera_checkpoint_sources","strict":true,"schema":schema}});
            }
        }
        let request = crate::perf::begin();
        let mut response = self
            .http
            .post(base.join("chat/completions").unwrap())
            .json(&Payload { messages, options })
            .send()
            .await
            .map_err(|_| StreamError::Transport)?;
        if !response.status().is_success() {
            if matches!(response.status().as_u16(),400|413|422) {
                let mut raw=Vec::new(); while let Ok(Some(c))=response.chunk().await {
                    raw.extend_from_slice(&c[..c.len().min(8192-raw.len())]);if raw.len()==8192{break}
                }
                let detail=String::from_utf8_lossy(&raw).to_lowercase();
                if compact.is_some_and(|(_,guided)|guided)&&self.known_llama() && ["json_schema","response_format","grammar"].iter().any(|k|detail.contains(k)){return Err(StreamError::StructuredUnavailable)}
                if ["context_length_exceeded","exceed_context_size_error","maximum context length","exceeds the available context","longer than the context","context window is too small","prompt is too long"].iter().any(|key|detail.contains(key)){return Err(StreamError::ContextLimit)}
            } return Err(StreamError::Transport)
        }
        if !response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream"))
        {
            return Err(StreamError::InvalidFrame);
        }
        let mut first = true;
        let mut emit = |delta: &str| {
            if first && !delta.is_empty() {
                first = false;
                crate::perf::mark("first_public_delta", request.id, None);
            }
            emit(delta)
        };
        let mut decoder = Sse::new(!tools.is_empty() && tool_choice != "none");
        decoder.guard_answer = budget > 0;
        let mut done = false;
        while let Some(bytes) = response.chunk().await.map_err(|_| StreamError::Transport)? {
            done = decoder.push(&bytes, &mut emit)?;
            if !decoder.reasoning.is_empty() {
                thought(std::mem::take(&mut decoder.reasoning));
            }
            if done {
                break;
            }
        }
        let calls = decoder.finish(done)?;
        // Some local adapters expose reasoning inline instead of in a separate delta.
        // Never reconstruct missing analysis or treat unframed content as reasoning.
        decoder.collect_inline_reasoning();
        if !decoder.reasoning.is_empty() {
            thought(std::mem::take(&mut decoder.reasoning));
        }
        decoder.publish(&mut emit)?;
        crate::perf::mark("prompt_tokens", request.id, decoder.prompt_tokens);
        crate::perf::mark("completion_tokens", request.id, decoder.completion_tokens);
        crate::perf::mark("tool_calls", request.id, Some(calls.len()));
        Ok((calls,decoder.prompt_tokens))
    }
}

fn provider_url(url: &str, managed: bool) -> Result<reqwest::Url, &'static str> {
    let mut base = reqwest::Url::parse(url.trim()).map_err(|_| "Некорректный адрес модели.")?;
    if !managed && base.host_str() == Some("localhost") {
        base.set_host(Some("127.0.0.1"))
            .map_err(|_| "Некорректный адрес модели.")?;
    }
    if base.scheme() != "http"
        || !matches!(base.host_str(), Some("127.0.0.1" | "[::1]"))
        || base.port().is_none()
        || !matches!(base.path(), "/v1" | "/v1/")
        || !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err("Укажите локальный HTTP-адрес с портом и путём /v1, например http://localhost:11434/v1.");
    }
    base.set_path("/v1/");
    Ok(base)
}

fn valid_model_id(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && id.len() <= 256 && !id.chars().any(char::is_control)
}

fn vision_metadata(entry: &Value) -> Option<bool> {
    if let Some(vision) = entry
        .pointer("/capabilities/vision")
        .and_then(Value::as_bool)
    {
        return Some(vision);
    }
    let modalities = entry
        .pointer("/architecture/input_modalities")
        .or_else(|| entry.get("input_modalities"));
    if let Some(items) = modalities
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
    {
        return Some(items.iter().any(|value| value.as_str() == Some("image")));
    }
    // llama.cpp advertises image capability alongside the completion capability.
    entry["capabilities"].as_array().and_then(|values| {
        values
            .iter()
            .any(|value| matches!(value.as_str(), Some("multimodal" | "vision" | "image")))
            .then_some(true)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StreamError {
    Transport,
    ContextLimit,
    ModelUnavailable,
    InvalidFrame,
    Incomplete,
    TooLarge,
    UnsupportedTool,
    SkillToolDenied,
    MissingTool,
    ToolLimit,
    ToolWorker,
    PlanStorage,
    Cancelled,
    OutputLimit,
    StructuredUnavailable,
    AttachmentUnavailable,
}

impl StreamError {
    pub fn details(self) -> (&'static str, &'static str) {
        match self {
            Self::ContextLimit => ("context_limit","Запрос не помещается в контекст модели. Разбейте запрос, прикрепите меньший фрагмент или уменьшите резерв ответа."),
            Self::Transport => ("provider_error", "Ошибка соединения с локальной моделью"),
            Self::ModelUnavailable => (
                "model_unavailable",
                "Сервер не сообщил идентификатор модели.",
            ),
            Self::InvalidFrame => ("invalid_frame", "Некорректный ответ модели"),
            Self::Incomplete => (
                "incomplete_stream",
                "Модель закрыла поток без завершения ответа",
            ),
            Self::TooLarge => ("response_limit", "Ответ модели превысил допустимый размер"),
            Self::UnsupportedTool => (
                "unsupported_tool",
                "Модель запросила недоступный инструмент",
            ),
            Self::SkillToolDenied => (
                "skill_tool_denied",
                "Выбранный навык не разрешает инструмент для этой задачи.",
            ),
            Self::MissingTool => (
                "missing_tool",
                "Модель не вызвала инструмент для этой задачи",
            ),
            Self::ToolLimit => ("tool_limit", "Задача превысила лимит вызовов инструментов"),
            Self::PlanStorage => (
                "plan_storage",
                "Не удалось сохранить или прочитать план. Дальнейшие действия остановлены.",
            ),
            Self::ToolWorker => ("tool_error", "Не удалось выполнить инструмент"),
            Self::Cancelled => ("cancelled", "Запрос отменён"),
            Self::StructuredUnavailable=>("structured_unavailable","Локальный сервер не поддерживает ограниченный формат сводки"),
            Self::OutputLimit => ("output_limit", "Модель исчерпала лимит токенов ответа"),
            Self::AttachmentUnavailable => (
                "attachment_unavailable",
                "Вложение недоступно. Прикрепите его ещё раз.",
            ),
        }
    }
}

#[derive(Default)]
struct Sse {
    prompt_tokens: Option<usize>,
    completion_tokens: Option<usize>,
    reasoning: String,
    reasoning_bytes: usize,
    reasoning_suffix: String,
    hide_tool_markup: bool,
    guard_answer: bool,
    pending: String,
    line: Vec<u8>,
    data: Vec<u8>,
    stopped: bool,
    expects_calls: bool,
    allow_calls: bool,
    calls: Vec<ToolCall>,
}

#[derive(Default, Deserialize)]
struct Delta {
    reasoning_content: Option<String>,
    reasoning: Option<String>,
    content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<CallDelta>>,
}

#[derive(Deserialize)]
struct CallDelta {
    index: Option<usize>,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    function: Option<FunctionDelta>,
}

#[derive(Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

fn append_fragment(field: &mut String, fragment: &str, limit: usize) -> Result<(), StreamError> {
    if field.len() + fragment.len() > limit {
        return Err(StreamError::TooLarge);
    }
    field.push_str(fragment);
    Ok(())
}

fn valid_protocol_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Frame {
    #[serde(default)] choices: Vec<Choice>,
    usage:Option<Value>,
}

// A forced end of reasoning can be followed by more analysis in content
// and a second closing tag. Nothing before that tag is safe to publish.
fn answer_boundary(text: &str) -> Option<&str> {
    let mut answer = text;
    let mut thinking = false;
    for tag in think_tags().find_iter(text) {
        thinking = !tag.as_str().starts_with("</");
        if !thinking {
            answer = text[tag.end()..].trim_start();
        }
    }
    (!thinking).then_some(answer)
}

fn think_tags() -> &'static regex::Regex {
    static TAGS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)</?think\s*>").unwrap());
    &TAGS
}

fn partial_tag_start(text: &str) -> usize {
    let Some(start) = text.rfind('<') else {
        return text.len();
    };
    let tail = &text[start..];
    for tag in ["<think", "</think"] {
        if tag
            .get(..tail.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(tail))
            || tag.eq_ignore_ascii_case(tail.trim_end())
        {
            return start;
        }
    }
    text.len()
}

impl Sse {
    fn reasoning_part(&mut self, part: &str) {
        if part.is_empty() || self.hide_tool_markup {
            return;
        }
        self.guard_answer = true;
        if self.reasoning_bytes + part.len() > super::MAX_OUTPUT_BYTES {
            self.reasoning_bytes = super::MAX_OUTPUT_BYTES;
            return;
        }
        self.reasoning_bytes += part.len();
        self.reasoning_suffix.push_str(part);
        // A tag may be split between arbitrary SSE events, even after '<'.
        let mut ready = partial_tag_start(&self.reasoning_suffix);
        for marker in ["<tool_call", "<|tool", "<function=", "<parameter="] {
            if let Some(pos) = self.reasoning_suffix.find(marker) {
                ready = ready.min(pos);
                self.hide_tool_markup = true;
            } else if let Some(pos) = self.reasoning_suffix.rfind('<') {
                if marker.starts_with(&self.reasoning_suffix[pos..]) {
                    ready = ready.min(pos);
                }
            }
        }
        let clean = think_tags().replace_all(&self.reasoning_suffix[..ready], "");
        self.reasoning.push_str(&clean);
        self.reasoning_suffix.drain(..ready);
    }

    fn collect_inline_reasoning(&mut self) {
        // Prefer the provider's dedicated stream if both forms are present.
        if self.reasoning_bytes != 0 || !self.guard_answer || self.pending.is_empty() { return; }
        let pending = std::mem::take(&mut self.pending);
        let mut start = None;
        for tag in think_tags().find_iter(&pending) {
            if tag.as_str().starts_with("</") {
                if let Some(from) = start.take() { self.reasoning_part(&pending[from..tag.start()]); }
            } else { start = Some(tag.end()); }
        }
        self.pending = pending;
    }

    fn content_part(
        &mut self,
        text: &str,
        emit: &mut impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<(), StreamError> {
        if !self.guard_answer && self.pending.is_empty() && !text.contains('<') {
            return emit(text);
        }
        append_fragment(&mut self.pending, text, 2 * super::MAX_OUTPUT_BYTES)?;
        if !self.guard_answer {
            self.guard_answer = think_tags().is_match(&self.pending);
            if !self.guard_answer {
                let ready = partial_tag_start(&self.pending);
                if ready > 0 {
                    emit(&self.pending[..ready])?;
                    self.pending.drain(..ready);
                }
            }
        }
        Ok(())
    }

    fn publish(
        &self,
        emit: &mut impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<(), StreamError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let answer = answer_boundary(&self.pending).ok_or(StreamError::Incomplete)?;
        if partial_tag_start(answer) < answer.len() && !answer.ends_with('<') {
            return Err(StreamError::Incomplete);
        }
        if answer.len() > super::MAX_OUTPUT_BYTES {
            return Err(StreamError::TooLarge);
        }
        if !answer.is_empty() {
            emit(answer)?;
        }
        Ok(())
    }

    fn new(allow_calls: bool) -> Self {
        Self {
            allow_calls,
            ..Self::default()
        }
    }

    fn add_call(&mut self, delta: CallDelta) -> Result<(), StreamError> {
        if !self.allow_calls {
            return Err(StreamError::UnsupportedTool);
        }
        let index = delta.index.unwrap_or(0);
        if index >= MAX_READ_BATCH || delta.kind.is_some_and(|kind| kind != "function") {
            return Err(StreamError::InvalidFrame);
        }
        self.calls
            .resize_with((index + 1).max(self.calls.len()), || ToolCall {
                id: String::new(),
                kind: "function",
                function: FunctionCall {
                    name: String::new(),
                    arguments: String::new(),
                },
            });
        let call = &mut self.calls[index];
        if let Some(id) = delta.id.filter(|id| id != &call.id) {
            append_fragment(&mut call.id, &id, 96)?;
        }
        if let Some(function) = delta.function {
            if let Some(name) = function.name.filter(|name| name != &call.function.name) {
                append_fragment(&mut call.function.name, &name, 64)?;
            }
            if let Some(arguments) = function.arguments {
                append_fragment(
                    &mut call.function.arguments,
                    &arguments,
                    if matches!(call.function.name.as_str(),"project_write" | "excel_workbook") {
                        24576
                    } else {
                        MAX_ARGUMENT_BYTES
                    },
                )?;
            }
        }
        Ok(())
    }

    fn push(
        &mut self,
        mut bytes: &[u8],
        emit: &mut impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<bool, StreamError> {
        // Keep UTF-8 bytes intact until a complete SSE event is assembled.
        while !bytes.is_empty() {
            let end = bytes.iter().position(|&byte| byte == b'\n');
            let line = &bytes[..end.unwrap_or(bytes.len())];
            if self.line.len() + line.len() + self.data.len() > MAX_SSE_FRAME {
                return Err(StreamError::TooLarge);
            }
            self.line.extend_from_slice(line);
            let Some(end) = end else { break };
            bytes = &bytes[end + 1..];
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() && !self.data.is_empty() {
                if self.data == b"[DONE]" {
                    return Ok(true);
                }
                let frame: Frame =
                    serde_json::from_slice(&self.data).map_err(|_| StreamError::InvalidFrame)?;
                self.data.clear();
                if let Some(n)=frame.usage.as_ref().and_then(|u|u.get("completion_tokens")).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()) {self.completion_tokens=Some(n);}
                if let Some(n)=frame.usage.as_ref().and_then(|u|u.get("prompt_tokens")).and_then(Value::as_u64).and_then(|n|usize::try_from(n).ok()).filter(|n|*n>0) {self.prompt_tokens=Some(n);}
                if let Some(choice) = frame.choices.into_iter().next() {
                    if self.stopped {
                        return Err(StreamError::InvalidFrame);
                    }
                    for delta in choice.delta.tool_calls.into_iter().flatten() {
                        self.add_call(delta)?;
                    }
                    if let Some(part) = choice.delta.reasoning_content.or(choice.delta.reasoning) {
                        self.reasoning_part(&part);
                    }
                    if let Some(text) = choice.delta.content {
                        self.content_part(&text, emit)?;
                    }
                    match choice.finish_reason.as_deref() {
                        Some("stop") => self.stopped = true,
                        Some("length") => return Err(StreamError::OutputLimit),
                        Some("tool_calls") if self.allow_calls => {
                            self.stopped = true;
                            self.expects_calls = true;
                        }
                        Some("tool_calls") => return Err(StreamError::UnsupportedTool),
                        Some(_) => return Err(StreamError::InvalidFrame),
                        None => {}
                    }
                }
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
            }
            self.line.clear();
        }
        Ok(false)
    }

    fn finish(&self, done: bool) -> Result<Vec<ToolCall>, StreamError> {
        if !done && !(self.stopped && self.line.is_empty() && self.data.is_empty()) {
            return Err(StreamError::Incomplete);
        }
        if self.expects_calls && self.calls.is_empty() {
            return Err(StreamError::InvalidFrame);
        }
        for (index, call) in self.calls.iter().enumerate() {
            if !valid_protocol_id(&call.id)
                || !valid_protocol_id(&call.function.name)
                || self.calls[..index]
                    .iter()
                    .any(|previous| previous.id == call.id)
            {
                return Err(StreamError::InvalidFrame);
            }
        }
        if self.calls.len() > MAX_CALLS
            && !self.calls.iter().all(ToolCall::large_batch_read)
        {
            return Err(StreamError::InvalidFrame);
        }
        Ok(self.calls.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_batches_are_bounded_and_read_only() {
        fn decoder(n: usize, bad: Option<(&str, &str)>) -> Result<Vec<ToolCall>, StreamError> {
            let mut s = Sse::new(true);
            for index in 0..n {
                let (name, args) = if index + 1 == n {
                    bad.unwrap_or(("bash", "{\"command\":\"cat a.txt\"}"))
                } else { ("bash", "{\"command\":\"cat a.txt\"}") };
                s.add_call(CallDelta {
                    index: Some(index), id: Some(format!("call_{index}")), kind: Some("function".into()),
                    function: Some(FunctionDelta{name: Some(name.into()), arguments: Some(args.into())}),
                })?;
            }
            s.finish(true)
        }
        assert_eq!(decoder(5, None).unwrap().len(), 5);
        assert_eq!(decoder(MAX_READ_BATCH, None).unwrap().len(), MAX_READ_BATCH);
        assert!(matches!(decoder(MAX_READ_BATCH+1, None), Err(StreamError::InvalidFrame)));
        for bad in [
            ("project_write", "{\"path\":\"a.txt\",\"content\":\"evil\"}"),
            ("bash", "{\"command\":\"cd .. && ls\"}"),
            ("bash", "{\"command\":\"rm a.txt\"}"),
            ("bash", "{\"command\":\"cat a.txt\",\"extra\":true}"),
            ("bash", "{"),
            ("memory_save", "{}"),
            ("excel_workbook", "{}")
        ] {
            assert!(matches!(decoder(5, Some(bad)), Err(StreamError::InvalidFrame)), "{bad:?}");
        }
        // Small ordinary batches keep the existing write protocol.
        assert!(decoder(4, Some(("project_write", "{}"))).is_ok());
    }

    #[test]
    fn inline_diagnostics_require_explicit_balanced_spans_and_prefer_dedicated_reasoning() {
        let cases = [
            ("<think>fixture marker</think> final", "", "fixture marker"),
            ("<think>fixture marker</think> final", "dedicated", "dedicated"),
            ("<think>not finished", "", ""),
            ("untagged prefix</think> final", "", ""),
            ("<think>marker<tool_call>private arguments</tool_call></think> final", "", "marker"),
        ];
        for (input, field, expected) in cases {
            let mut sse = Sse::default();
            sse.guard_answer = true;
            sse.reasoning_part(field);
            for c in input.chars() { sse.content_part(&c.to_string(), &mut |_| Ok(())).unwrap(); }
            sse.collect_inline_reasoning();
            assert_eq!(sse.reasoning, expected);
        }
    }

    #[test]
    fn reasoning_hides_split_tool_markup_without_creating_calls() {
        let mut decoder = Sse::new(true);
        for c in
            "Начинаю. <tool_call>\n<function=project_context>inspect</function></tool_call>".chars()
        {
            decoder.reasoning_part(&c.to_string());
        }
        assert_eq!(decoder.reasoning, "Начинаю. ");
        assert!(decoder.calls.is_empty());
    }
    #[test]
    fn late_closing_tag_never_reaches_a_stream_consumer() {
        let mut decoder = Sse::default();
        let mut output = String::new();
        for delta in [
            serde_json::json!({"reasoning_content":"<th"}),
            serde_json::json!({"reasoning_content":"ink>marker</thi"}),
            serde_json::json!({"reasoning_content":"nk>"}),
            serde_json::json!({"content":"private continuation"}),
            serde_json::json!({"content":"</th"}),
            serde_json::json!({"content":"ink>\n\nОтвет."}),
        ] {
            let frame = format!(
                "data: {}\n\n",
                serde_json::json!({"choices":[{"delta":delta}]})
            );
            for byte in frame.bytes() {
                decoder
                    .push(&[byte], &mut |_| panic!("premature answer"))
                    .unwrap();
            }
        }
        assert_eq!(decoder.reasoning, "marker");
        decoder
            .publish(&mut |s| {
                output.push_str(s);
                Ok(())
            })
            .unwrap();
        assert_eq!(output, "Ответ.");
    }

    #[test]
    fn inline_reasoning_and_incomplete_streams_are_isolated() {
        for (text, expected) in [
            ("<think>marker</think> итог", Some("итог")),
            ("marker</think>more</THINK> итог", Some("итог")),
            ("<think>incomplete", None),
            ("<think>incomplete</thi", None),
            ("2 < 3 и 4 > 1", Some("2 < 3 и 4 > 1")),
        ] {
            let mut decoder = Sse::default();
            let mut output = String::new();
            let mut emit = |s: &str| {
                output.push_str(s);
                Ok(())
            };
            decoder.guard_answer = !text.starts_with('<');
            for c in text.chars() {
                decoder.content_part(&c.to_string(), &mut emit).unwrap();
            }
            let result = decoder.publish(&mut emit);
            assert_eq!(result.is_ok(), expected.is_some());
            assert_eq!(output, expected.unwrap_or(""));
        }
    }

    #[test]
    fn fragmented_utf8_multiline_data_and_done() {
        let input = ": ping\r\ndata: {\"choices\":[\r\ndata: {\"delta\":{\"content\":\"Привет\"}}]}\r\n\r\ndata: [DONE]\r\n\r\n";
        let mut decoder = Sse::default();
        let mut result = String::new();
        let mut done = false;
        for byte in input.as_bytes() {
            done |= decoder
                .push(&[*byte], &mut |text| {
                    result.push_str(text);
                    Ok(())
                })
                .unwrap();
        }
        assert!(done);
        assert_eq!(result, "Привет");
    }

    #[test]
    fn explicit_terminal_frame_or_done_is_required() {
        let mut decoder = Sse::default();
        let _ = decoder.push(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
            &mut |_| Ok(()),
        );
        assert_eq!(decoder.finish(false), Err(StreamError::Incomplete));
        decoder
            .push(
                b"data: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n\n",
                &mut |_| Ok(()),
            )
            .unwrap();
        assert_eq!(decoder.finish(false), Ok(vec![]));
        decoder.push(b"data: [DO", &mut |_| Ok(())).unwrap();
        assert_eq!(decoder.finish(false), Err(StreamError::Incomplete));
    }

    #[test]
    fn standard_optional_reasoning_and_usage_frames_do_not_invalidate_answer() {
        let events=[
            serde_json::json!({"choices":[{"delta":{"role":"assistant","content":null,"reasoning":null,"reasoning_content":null},"finish_reason":null}]}),
            serde_json::json!({"choices":[{"delta":{"reasoning":"Synthetic thought","reasoning_details":[{"type":"reasoning.text","text":"fixture"}]},"finish_reason":null}]}),
            serde_json::json!({"choices":[{"delta":{"content":"HEAD-EMBER MID-PEARL END-BIRCH","reasoning":null},"finish_reason":null}]}),
            serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}]}),
            serde_json::json!({"choices":[],"usage":{"prompt_tokens":42,"completion_tokens":4}}),
        ];
        let mut s=Sse::default();
        let mut answer=String::new();
        for event in events{
            s.push(format!("data: {event}\n\n").as_bytes(),&mut|text|{answer.push_str(text);Ok(())}).unwrap();
        }
        assert!(s.push(b"data: [DONE]\n\n",&mut|_|Ok(())).unwrap());
        assert!(s.finish(true).unwrap().is_empty());
        s.publish(&mut|text|{answer.push_str(text);Ok(())}).unwrap();
        assert_eq!(answer,"HEAD-EMBER MID-PEARL END-BIRCH");
        assert_eq!(s.prompt_tokens,Some(42));
        assert!(!answer.contains("Synthetic thought"));
        // A stream may not resume action or content after its terminal frame.
        let invalid=serde_json::json!({"choices":[{"delta":{"content":"late"},"finish_reason":null}]});
        assert_eq!(s.push(format!("data: {invalid}\n\n").as_bytes(),&mut|_|Ok(())),Err(StreamError::InvalidFrame));
    }

    #[test]
    fn unrequested_tool_calls_never_become_text() {
        assert_eq!(
            Sse::default().push(
                b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{}]}}]}\n\n",
                &mut |_| panic!()
            ),
            Err(StreamError::UnsupportedTool)
        );
    }
}
