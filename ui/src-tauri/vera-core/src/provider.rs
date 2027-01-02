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

// A valid ordinary batch can carry four 24 KiB arguments in one event;
// JSON escaping and framing must fit without changing any per-call limit.
const MAX_SSE_FRAME: usize = 256 * 1024;
const MAX_MODEL_LIST_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ModelMessage<'a> {
    #[serde(skip)]
    pub(crate) layers: Option<&'a crate::context::Layers>,
    #[serde(skip)]
    pub(crate) progress: Option<&'a str>,
    #[serde(skip)]
    pub historical: bool,
    #[serde(skip)]
    pub(crate) origin: Option<&'static str>,
    #[serde(skip)]
    pub(crate) project_prefix: Option<usize>,
    #[serde(skip)]
    pub(crate) rules_bytes: usize,
    #[serde(skip)]
    pub(crate) excerpt: Option<&'a str>,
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
            historical:false,origin:None,rules_bytes:0,project_prefix:None,excerpt:None,attachment_tokens:0,progress:None,layers:None,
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
            historical:false,origin:None,rules_bytes:0,project_prefix:None,excerpt:None,attachment_tokens:0,progress:None,layers:None,
            role: "assistant",
            content: None,
            tool_calls: Some(calls),
            tool_call_id: None,
        }
    }

    pub fn attachment(mut self,text:&'a str)->Self{self.attachment_tokens=crate::context::tokens(text);self.excerpt=Some(text);self}
    pub fn tagged(mut self,source:&'static str)->Self{self.origin=Some(source);self}
    pub(crate) fn visible_text(&self)->Option<&str>{
        match &self.content {Some(Content::Text(s))=>Some(s),Some(Content::Parts([ContentPart::Text{text},_]))=>Some(text),_=>None}
    }
    pub(crate) fn with_rules_text(mut self,text:&'a str,bytes:usize)->Self{
        match &mut self.content {
            Some(Content::Text(s))=>*s=text,
            Some(Content::Parts([ContentPart::Text{text:s},_]))=>*s=text,
            _=>return self,
        }
        self.rules_bytes=bytes;
        self
    }
    pub(crate) fn has_image(&self)->bool{matches!(self.content,Some(Content::Parts(_)))}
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

// Negative capabilities only. Missing metadata is not evidence of incompatibility.
const NO_TOOLS: u8 = 1;
const AUTO_CHOICE: u8 = 2;
const SERIAL: u8 = 4;
const OMIT_CHOICE: u8 = 8;

fn tool_limits(meta: &Value) -> u8 {
    let disabled = |paths: &[&str]| paths.iter().any(|path| meta.pointer(path).and_then(Value::as_bool)==Some(false));
    let mut flags = 0;
    if disabled(&["/capabilities/tools","/capabilities/tool_calls","/supports_tools","/supports_tool_calls"]) {
        flags |= NO_TOOLS;
    }
    if disabled(&["/capabilities/tool_choice","/supports_tool_choice"]) {flags |= OMIT_CHOICE;}
    if disabled(&["/capabilities/required_tool_choice","/chat_template_caps/supports_tools",
        "/chat_template_caps/supports_tool_calls"]) {
        // A server can still supply its generic adapter for a text template.
        flags |= AUTO_CHOICE;
    }
    if disabled(&["/chat_template_caps/supports_parallel_tool_calls","/capabilities/parallel_tool_calls"]) {
        flags |= SERIAL;
    }
    flags
}

pub(crate) struct Provider {
    http: reqwest::Client,
    // The visible browser's turn is cancellable independently of the HTTP
    // stream. Build its no-deadline pool only if that feature is actually used.
    browser_http: OnceLock<Result<reqwest::Client, ()>>,
    headers: reqwest::header::HeaderMap,
    base: Result<reqwest::Url, &'static str>,
    requested_model: String,
    selected_model: OnceLock<String>,
    advertised_vision: AtomicU8,
    tool_limits: AtomicU8,
    ollama: AtomicBool,
    llama_cpp:AtomicBool,
    managed: bool,
    slot: std::sync::atomic::AtomicUsize,
    planned_slot: std::sync::atomic::AtomicUsize,
}

impl Provider {
    fn transport(headers: reqwest::header::HeaderMap) -> reqwest::ClientBuilder {
        reqwest::Client::builder().default_headers(headers).no_proxy()
            .redirect(reqwest::redirect::Policy::none())
    }

    fn generation_client(&self, interactive: bool) -> Result<&reqwest::Client, StreamError> {
        if !interactive { return Ok(&self.http); }
        self.browser_http.get_or_init(|| Self::transport(self.headers.clone()).build().map_err(|_| ()))
            .as_ref().map_err(|_| StreamError::Transport)
    }

    pub fn new(url: &str, model: String, key: Option<&str>, managed: bool) -> Result<Self, String> {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(key) = key.filter(|value| !value.is_empty()) {
            let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
                .map_err(|_| "Некорректный ключ API модели")?;
            auth.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, auth);
        }
        let http = Self::transport(headers.clone())
            .connect_timeout(Duration::from_secs(3))
            .read_timeout(Duration::from_secs(180))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|_| "Не удалось создать клиент модели")?;
        Ok(Self {
            http, headers, browser_http: OnceLock::new(),
            base: provider_url(url, managed),
            requested_model: model.trim().to_owned(),
            selected_model: OnceLock::new(),
            advertised_vision: AtomicU8::new(0),
            tool_limits: AtomicU8::new(0),
            ollama: AtomicBool::new(false),
            llama_cpp:AtomicBool::new(false),
            managed,
            slot:0.into(),
            planned_slot: 0.into(),
        })
    }

    pub fn tools_available(&self) -> bool {
        self.tool_limits.load(Ordering::Acquire) & NO_TOOLS == 0
    }

    pub fn model(&self) -> &str {
        self.selected_model.get().unwrap_or(&self.requested_model)
    }

    pub(crate) fn known_llama(&self)->bool{self.managed||self.llama_cpp.load(Ordering::Acquire)}
    pub(crate) fn external(&self)->bool{!self.managed}
    pub(crate) fn set_planned_window(&self, planned: usize) {
        if self.managed {
            self.planned_slot.store(planned, Ordering::Release);
            self.clear_observed_window();
        }
    }
    pub(crate) fn clear_observed_window(&self) {
        self.slot.store(0, Ordering::Release);
    }
    pub fn window(&self, launch: usize) -> (Option<usize>, &'static str) {
        let planned = self.planned_slot.load(Ordering::Acquire);
        let observed = self.slot.load(Ordering::Acquire);
        if observed > 0 {
            // Never expand the effective window beyond a known planner cap;
            // n_ctx may have been rounded upward by the server.
            if planned > 0 && observed > planned {
                (Some(planned), "planned-cap")
            } else {
                (Some(observed), "slot")
            }
        } else if self.managed {
            (Some(if planned > 0 { planned } else { launch }), "managed-launch")
        } else {
            (None, "configured")
        }
    }
    async fn read_slot(&self,base:&reqwest::Url){
        if !self.managed{return}
        self.clear_observed_window();
        // Never send llama.cpp-specific discovery calls to an arbitrary external provider.
        if let Ok(Ok(Some(n)))=tokio::time::timeout(Duration::from_millis(900),async{
            let mut r=self.http.get(base.join("/props").unwrap()).send().await?.error_for_status()?;
            let mut data=Vec::new();while let Some(chunk)=r.chunk().await? {if data.len()+chunk.len()>65536{return Ok(None)}data.extend(chunk);}
            let v:Value=serde_json::from_slice(&data).unwrap_or_default();
            self.tool_limits.fetch_or(tool_limits(&v), Ordering::Release);
            Ok::<_,reqwest::Error>(v.pointer("/default_generation_settings/n_ctx").and_then(Value::as_u64).and_then(|n|usize::try_from(n).ok()).filter(|n|(256..=4_194_304).contains(n)))
        }).await {self.slot.store(n,Ordering::Release); crate::perf::mark("observed_context",0,Some(n));}
    }

    /// Near a boundary only: ask this owned llama-server to render/tokenize the
    /// *text-only* conversation without inference. Different templates, image
    /// costs and tool options can differ, so the result is a conservative input
    /// hint; actual usage remains authoritative and unsupported builds fall back.
    pub(crate) async fn measured_text_tokens(&self, messages: &[ModelMessage<'_>], thinking: bool) -> Option<usize> {
        if !self.managed || messages.iter().any(|m| matches!(&m.content, Some(Content::Parts(_))) || m.tool_calls.is_some() || m.tool_call_id.is_some()) { return None; }
        let base = self.base.as_ref().ok()?;
        async fn bounded(response: reqwest::Response) -> Option<Value> {
            let mut response = response.error_for_status().ok()?;
            let mut data = Vec::new();
            while let Some(chunk) = response.chunk().await.ok()? {
                if data.len().saturating_add(chunk.len()) > 2 * 1024 * 1024 { return None; }
                data.extend_from_slice(&chunk);
            }
            serde_json::from_slice(&data).ok()
        }
        tokio::time::timeout(Duration::from_millis(900), async {
            let payload = serde_json::json!({"messages": messages, "chat_template_kwargs":{"enable_thinking":thinking}, "add_generation_prompt":true});
            let templated = bounded(self.http.post(base.join("/apply-template").ok()?).json(&payload).send().await.ok()?).await?;
            let prompt = templated.get("prompt")?.as_str()?;
            let payload = serde_json::json!({"content":prompt, "add_special":true, "parse_special":true, "with_pieces":false});
            let result = bounded(self.http.post(base.join("/tokenize").ok()?).json(&payload).send().await.ok()?).await?;
            let tokens = result.get("tokens")?.as_array()?;
            (!tokens.is_empty() && tokens.iter().all(|v| v.as_u64().is_some())).then_some(tokens.len())
        }).await.ok().flatten()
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
            if body.len() + bytes.len() > MAX_MODEL_LIST_BYTES {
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
            self.tool_limits.store(tool_limits(&entry.rest),Ordering::Release);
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
        interactive: bool,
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
        let limits = self.tool_limits.load(Ordering::Acquire);
        let tools = if limits & NO_TOOLS != 0 && !tools.is_empty() {
            if tool_choice=="required" { return Err(StreamError::ToolsUnavailable); }
            &[][..]
        } else {tools};
        if !tools.is_empty() {
            options["tools"] = serde_json::to_value(tools).map_err(|_| StreamError::InvalidFrame)?;
            if limits & OMIT_CHOICE == 0 {
                options["tool_choice"] = if limits & AUTO_CHOICE != 0 && tool_choice=="required" {"auto"} else {tool_choice}.into();
            }
            if self.managed && limits & SERIAL != 0 {
                options["parallel_tool_calls"] = false.into();
            }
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
                let schema=serde_json::json!({"type":"object","properties":{"sources":{"type":"array","items":item,"minItems":1,"maxItems":4},"summary":{"type":"string"}},"required":["sources","summary"],"additionalProperties":false});
                options["response_format"]=serde_json::json!({"type":"json_schema","json_schema":{"name":"vera_checkpoint_sources","strict":true,"schema":schema}});
            }
        }
        let request = crate::perf::begin();
        let mut response = self.generation_client(interactive)?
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
                if !tools.is_empty() && response.status().as_u16()!=413
                    && ["unsupported","not support","not allowed","unknown parameter","unrecognized"].iter().any(|s|detail.contains(s)) {
                    let flag = if detail.contains("tool_choice") {OMIT_CHOICE}
                        else if ["tools are not supported", "tools not supported", "does not support tools",
                            "does not support function calling","unknown parameter: tools","unsupported parameter tools"]
                            .iter().any(|s|detail.contains(s)) {NO_TOOLS}
                        else {0};
                    if flag!=0 && self.tool_limits.fetch_or(flag, Ordering::AcqRel)&flag==0 {
                        return Err(StreamError::ToolOptions);
                    }
                }
            } return Err(StreamError::Transport)
        }
        if !response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(is_event_stream)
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

fn is_event_stream(value: &str) -> bool {
    value.split(';').next().is_some_and(|kind|kind.trim().eq_ignore_ascii_case("text/event-stream"))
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
    /// A completed call envelope whose arguments cannot be dispatched. No tool ran.
    ToolArguments,
    Incomplete,
    TooLarge,
    UnsupportedTool,
    ToolOptions,
    ToolsUnavailable,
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
            Self::ToolArguments => ("invalid_tool_arguments", "Некорректный ответ модели: аргументы вызова не являются JSON-объектом. Пакет не выполнен."),
            Self::Incomplete => (
                "incomplete_stream",
                "Модель закрыла поток без завершения ответа",
            ),
            Self::TooLarge => ("response_limit", "Ответ модели превысил допустимый размер"),
            Self::ToolOptions | Self::ToolsUnavailable => ("tools_unavailable","Провайдер или шаблон модели не поддерживает запрошенный режим инструментов."),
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
    saw_line: bool,
    skip_lf: bool,
    data_seen: bool,
    error_event: bool,
    failure: Option<StreamError>,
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
    // A deprecated unadvertised function_call cannot authorize a tool.
    function_call: Option<Value>,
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
    index: Option<usize>,
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Frame {
    #[serde(default)] choices: Vec<Choice>,
    usage:Option<Value>,
    error:Option<Value>,
}

// A provider may report a failure inside an otherwise HTTP-200 SSE stream.
// Do not expose its body or accept the preceding partial batch.
fn stream_failure(error: &Value) -> StreamError {
    let context=|value:&Value| matches!(value.as_str(),
        Some("context_length_exceeded" | "exceed_context_size_error"));
    if context(&error["code"]) || context(&error["type"]) {StreamError::ContextLimit}
    else {StreamError::Transport}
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
        if delta.index.is_none() && self.calls.len()>1 {
            return Err(StreamError::InvalidFrame);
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
        bytes: &[u8],
        emit: &mut impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<bool, StreamError> {
        if let Some(error)=self.failure {return Err(error)}
        let result=self.push_bytes(bytes,emit);
        // A poisoned stream must never produce a usable partial batch, even
        // if a caller accidentally asks finish after a decoder error.
        if let Err(error)=result {self.failure=Some(error);}
        result
    }

    fn push_bytes(
        &mut self,
        mut bytes: &[u8],
        emit: &mut impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<bool, StreamError> {
        // SSE: UTF-8 with optional initial BOM, LF/CRLF/CR line endings.
        // CRLF may straddle HTTP chunks. Preserve bytes until the full event.
        while !bytes.is_empty() {
            if self.skip_lf {
                self.skip_lf=false;
                if bytes[0]==b'\n' {bytes=&bytes[1..];if bytes.is_empty(){break}}
            }
            let end=bytes.iter().position(|&b| b==b'\r'||b==b'\n');
            let line=&bytes[..end.unwrap_or(bytes.len())];
            if self.line.len()+line.len()+self.data.len()>MAX_SSE_FRAME {
                return Err(StreamError::TooLarge);
            }
            self.line.extend_from_slice(line);
            let Some(end)=end else{break};
            self.skip_lf=bytes[end]==b'\r';
            bytes=&bytes[end+1..];
            if !self.saw_line {
                self.saw_line=true;
                if self.line.starts_with(&[0xef,0xbb,0xbf]) {self.line.drain(..3);}
            }
            if self.line.is_empty() {
                if self.error_event {return Err(StreamError::Transport)}
                self.error_event=false;
                if self.data_seen {
                    self.data_seen=false;
                    if self.data.trim_ascii()==b"[DONE]" {self.data.clear();return Ok(true)}
                    // Keep compatibility with empty heartbeat data events.
                    if !self.data.trim_ascii().is_empty() {
                        let frame:Frame=serde_json::from_slice(&self.data).map_err(|_|StreamError::InvalidFrame)?;
                        self.data.clear();
                        self.frame(frame,emit)?;
                    } else {self.data.clear();}
                }
            } else if let Some(data)=self.line.strip_prefix(b"data:").or_else(||(self.line==b"data").then_some(&[][..])) {
                let fragment=data.strip_prefix(b" ").unwrap_or(data);
                if self.data.len()+fragment.len()+usize::from(self.data_seen)>MAX_SSE_FRAME {
                    return Err(StreamError::TooLarge);
                }
                if self.data_seen {self.data.push(b'\n')}
                self.data_seen=true;
                self.data.extend_from_slice(fragment);
            } else if let Some(kind)=self.line.strip_prefix(b"event:") {
                self.error_event=kind.strip_prefix(b" ").unwrap_or(kind)==b"error";
            }
            self.line.clear();
        }
        Ok(false)
    }

    fn frame(
        &mut self,
        frame: Frame,
        emit: &mut impl FnMut(&str) -> Result<(), StreamError>,
    ) -> Result<(), StreamError> {
        if let Some(error)=frame.error.as_ref(){return Err(stream_failure(error))}
        if let Some(n)=frame.usage.as_ref().and_then(|u|u.get("completion_tokens")).and_then(Value::as_u64).and_then(|v|usize::try_from(v).ok()){self.completion_tokens=Some(n);}
        if let Some(n)=frame.usage.as_ref().and_then(|u|u.get("prompt_tokens")).and_then(Value::as_u64).and_then(|n|usize::try_from(n).ok()).filter(|n|*n>0){self.prompt_tokens=Some(n);}
        // Vera requests one choice. Never merge tool fragments across choices.
        if frame.choices.len()>1{return Err(StreamError::InvalidFrame)}
        if let Some(choice)=frame.choices.into_iter().next(){
            if self.stopped || choice.index.is_some_and(|i|i!=0){return Err(StreamError::InvalidFrame)}
            if choice.delta.function_call.is_some(){return Err(StreamError::UnsupportedTool)}
            let calls=choice.delta.tool_calls.unwrap_or_default();
            if calls.len()>1 && calls.iter().any(|c|c.index.is_none()){return Err(StreamError::InvalidFrame)}
            for delta in calls{self.add_call(delta)?;}
            if let Some(part)=choice.delta.reasoning_content.or(choice.delta.reasoning){self.reasoning_part(&part);}
            if let Some(text)=choice.delta.content{self.content_part(&text,emit)?;}
            match choice.finish_reason.as_deref(){
                Some("stop")=>self.stopped=true,
                Some("length")=>return Err(StreamError::OutputLimit),
                Some("tool_calls") if self.allow_calls=>{self.stopped=true;self.expects_calls=true;}
                Some("tool_calls"|"function_call")=>return Err(StreamError::UnsupportedTool),
                Some("content_filter")=>return Err(StreamError::Incomplete),
                Some(_)=>return Err(StreamError::InvalidFrame),
                None=>{}
            }
        }
        Ok(())
    }

    fn finish(&self, done: bool) -> Result<Vec<ToolCall>, StreamError> {
        if let Some(error)=self.failure{return Err(error)}
        if !done && !(self.stopped && self.line.is_empty() && self.data.is_empty() && !self.data_seen && !self.error_event) {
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
        // Never repair truncated transport, duplicate IDs, or invalid envelopes as
        // model input. A complete function proposal with bad JSON is distinguishable.
        if self.calls.iter().any(|c| !serde_json::from_str::<Value>(&c.function.arguments).is_ok_and(|v| v.is_object())) {
            return Err(if self.expects_calls { StreamError::ToolArguments } else { StreamError::InvalidFrame });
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
    fn only_interactive_generation_opts_out_of_the_regular_client_deadline() {
        use std::{io::{Read,Write},net::TcpListener};
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let base=format!("http://{}",listener.local_addr().unwrap());
        let server=std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut socket,_)=listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut buf=[0;512]; let _=socket.read(&mut buf);
                std::thread::sleep(Duration::from_millis(120));
                let _=socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok");
            }
        });
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let mut p=Provider::new(&base,"test".into(),None,false).unwrap();
            p.http=Provider::transport(Default::default()).timeout(Duration::from_millis(30)).build().unwrap();
            assert!(p.browser_http.get().is_none());
            assert!(p.generation_client(false).unwrap().get(&base).send().await.unwrap_err().is_timeout());
            assert!(p.browser_http.get().is_none());
            let response=p.generation_client(true).unwrap().get(&base).send().await.unwrap();
            assert_eq!(response.text().await.unwrap(),"ok");
        });
        server.join().unwrap();
    }

    #[test]
    fn capability_metadata_is_conservative() {
        use serde_json::json;
        assert_eq!(tool_limits(&json!({"id":"unknown"})),0);
        assert_eq!(tool_limits(&json!({"capabilities":{"tools":false}})),NO_TOOLS);
        assert_eq!(tool_limits(&json!({"chat_template_caps":{"supports_tools":false,"supports_parallel_tool_calls":false}})),AUTO_CHOICE|SERIAL);
        assert_eq!(tool_limits(&json!({"supports_tool_choice":false})),OMIT_CHOICE);
    }

    #[test]
    fn observed_window_is_not_stale_or_above_plan() {
        let managed = Provider::new("http://127.0.0.1:29741/v1","test".into(),None,true).unwrap();
        for w in [2048,4096,8192,16384,32768,65536,131072] {
            managed.set_planned_window(w);
            assert_eq!(managed.window(8192),(Some(w),"managed-launch"));
            managed.slot.store(w/2,Ordering::Release);
            assert_eq!(managed.window(8192),(Some(w/2),"slot"));
            managed.slot.store(w*2,Ordering::Release);
            assert_eq!(managed.window(8192),(Some(w),"planned-cap"));
            managed.clear_observed_window();
            assert_eq!(managed.window(8192),(Some(w),"managed-launch"));
        }
        let external=Provider::new("http://127.0.0.1:29741/v1","test".into(),None,false).unwrap();
        external.set_planned_window(65536);
        assert_eq!(external.window(8192),(None,"configured"));
    }

    #[test]
    fn tokenizer_measures_rendered_text_only_on_owned_loopback() {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            for (path, reply) in [("/apply-template",r#"{"prompt":"rendered"}"#),("/tokenize",r#"{"tokens":[1,2,3]}"#)] {
                let start = std::time::Instant::now();
                let (mut stream,_) = loop {
                    match listener.accept() {
                        Ok(s) => break s,
                        Err(e) if e.kind()==std::io::ErrorKind::WouldBlock && start.elapsed()<Duration::from_secs(4) => std::thread::sleep(Duration::from_millis(4)),
                        Err(e) => panic!("expected {path}: {e}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with(&format!("POST {path} ")), "{line}");
                let mut len=0;
                loop {
                    line.clear(); reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() { break; }
                    if let Some(s)=line.to_ascii_lowercase().strip_prefix("content-length:") { len=s.trim().parse().unwrap(); }
                }
                let mut bytes=vec![0;len];reader.read_exact(&mut bytes).unwrap();
                let body: Value=serde_json::from_slice(&bytes).unwrap();
                if path=="/apply-template" { assert_eq!(body["messages"][0]["content"],"hello"); }
                else { assert_eq!(body["content"],"rendered"); }
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            }
        });
        let endpoint=format!("http://{address}/v1");
        let rt=tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let external=Provider::new(&endpoint,"test".into(),None,false).unwrap();
            let message=[ModelMessage::text("user","hello")];
            assert_eq!(external.measured_text_tokens(&message,false).await,None);
            let managed=Provider::new(&endpoint,"test".into(),None,true).unwrap();
            assert_eq!(managed.measured_text_tokens(&[ModelMessage::image("img","data:...")],false).await,None);
            assert_eq!(managed.measured_text_tokens(&message,false).await,Some(3));
        });
        server.join().unwrap();
    }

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


    fn event(decoder:&mut Sse, value:Value)->Result<bool,StreamError>{
        decoder.push(format!("data: {value}\n\n").as_bytes(),&mut |_|Ok(()))
    }

    #[test]
    fn standard_sse_bom_cr_crlf_and_empty_heartbeat_chunks(){
        for separator in ["\n","\r","\r\n"] {
            let mut s=Sse::default();
            let mut output=String::new();
            let wire=format!("\u{feff}: keepalive{separator}data:{separator}{separator}data: {{\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"Привет 🧪\"}}}}]}}{separator}{separator}data: {{\"choices\":[{{\"index\":0,\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}{separator}{separator}data: [DONE]{separator}{separator}");
            let mut done=false;
            for byte in wire.bytes(){done|=s.push(&[byte],&mut|text|{output.push_str(text);Ok(())}).unwrap();}
            assert!(done);assert_eq!(s.finish(done).unwrap().len(),0);assert_eq!(output,"Привет 🧪");
        }
        assert!(is_event_stream("Text/Event-Stream; charset=utf-8"));
        assert!(!is_event_stream("text/event-streaming"));
        assert!(!is_event_stream("application/json"));
    }

    #[test]
    fn interleaved_structured_calls_keep_ids_arguments_and_usage(){
        let mut s=Sse::new(true);
        let frames=[
            serde_json::json!({"choices":[{"index":0,"delta":{"role":"assistant","reasoning_content":null,"content":null},"finish_reason":null}]}),
            serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_A","type":"function","function":{"name":"project_","arguments":""}},{"index":1,"id":"call_B","type":"function","function":{"name":"shell","arguments":"{\"command\":"}}]}}]}),
            serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_B","function":{"name":"shell","arguments":"\"Get-ChildItem\""}},{"index":0,"function":{"name":"write","arguments":"{\"path\":\"file.txt\","}}]}}]}),
            serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"content\":\"Привет\"}"}},{"index":1,"function":{"arguments":"}"}}]}}]}),
            serde_json::json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}),
            serde_json::json!({"choices":[],"usage":{"prompt_tokens":119,"completion_tokens":83}})
        ];
        for frame in frames{
            let wire=format!("data: {frame}\n\n");
            for fragment in wire.as_bytes().chunks(3){s.push(fragment,&mut |_|Ok(())).unwrap();}
        }
        assert!(s.push(b"data: [DONE]\n\n",&mut |_|Ok(())).unwrap());
        let calls=s.finish(true).unwrap();
        assert_eq!(calls.len(),2);
        assert_eq!(calls[0].id,"call_A");assert_eq!(calls[0].function.name,"project_write");
        assert_eq!(serde_json::from_str::<Value>(&calls[0].function.arguments).unwrap(),serde_json::json!({"path":"file.txt","content":"Привет"}));
        assert_eq!(calls[1].id,"call_B");assert_eq!(calls[1].function.name,"shell");
        assert_eq!(serde_json::from_str::<Value>(&calls[1].function.arguments).unwrap(),serde_json::json!({"command":"Get-ChildItem"}));
        assert_eq!(s.prompt_tokens,Some(119));assert_eq!(s.completion_tokens,Some(83));
    }

    #[test]
    fn error_inside_sse_poisoned_even_after_complete_argument_envelopes(){
        for (error,expected) in [
            (serde_json::json!({"error":{"code":"upstream_error","message":"Synthetic failure"}}),StreamError::Transport),
            (serde_json::json!({"error":{"code":"context_length_exceeded"}}),StreamError::ContextLimit)
        ]{
            let mut s=Sse::new(true);
            event(&mut s,serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"write_1","type":"function","function":{"name":"project_write","arguments":"{\"path\":\"safe.txt\",\"content\":\"x\"}"}}]}}]})).unwrap();
            assert_eq!(event(&mut s,error),Err(expected));
            assert_eq!(s.push(b"data: [DONE]\n\n",&mut |_|Ok(())),Err(expected));
            assert_eq!(s.finish(true),Err(expected));
        }
        let mut s=Sse::new(true);
        assert_eq!(s.push(b"event: error\ndata: failed\n\n",&mut |_|Ok(())),Err(StreamError::Transport));
        assert_eq!(s.finish(true),Err(StreamError::Transport));
    }

    #[test]
    fn every_small_batch_argument_must_be_a_complete_json_object(){
        for malformed in ["", "{", "null", "[]", "\"string\"", "{}{}", "{\"path\":"] {
            let mut s=Sse::new(true);
            event(&mut s,serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":[
                {"index":0,"id":"good","function":{"name":"project_write","arguments":"{\"path\":\"no-partial.txt\",\"content\":\"x\"}"}},
                {"index":1,"id":"bad","function":{"name":"shell","arguments":malformed}}
            ]},"finish_reason":"tool_calls"}]})).unwrap();
            assert!(s.push(b"data: [DONE]\n\n",&mut |_|Ok(())).unwrap());
            assert_eq!(s.finish(true),Err(StreamError::ToolArguments),"{malformed}");
        }
    }

    #[test]
    fn reject_multiple_or_wrong_choices_ambiguous_indices_and_retired_call_shape(){
        for frame in [
            serde_json::json!({"choices":[{"index":1,"delta":{"content":"wrong"}}]}),
            serde_json::json!({"choices":[{"index":0,"delta":{}},{"index":1,"delta":{}}]}),
            serde_json::json!({"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"shell","arguments":"{}"}},{"id":"b","function":{"name":"shell","arguments":"{}"}}]}}]})
        ]{
            let mut s=Sse::new(true);
            assert_eq!(event(&mut s,frame),Err(StreamError::InvalidFrame));
            assert_eq!(s.finish(true),Err(StreamError::InvalidFrame));
        }
        for frame in [
            serde_json::json!({"choices":[{"delta":{"function_call":{"name":"shell","arguments":"{}"}}}]}),
            serde_json::json!({"choices":[{"delta":{},"finish_reason":"function_call"}]})
        ]{
            let mut s=Sse::new(true);
            assert_eq!(event(&mut s,frame),Err(StreamError::UnsupportedTool));
        }
        let mut s=Sse::new(true);
        assert_eq!(event(&mut s,serde_json::json!({"choices":[{"finish_reason":"content_filter"}]})),Err(StreamError::Incomplete));
        let mut s=Sse::new(true);
        assert_eq!(event(&mut s,serde_json::json!({"choices":[{"finish_reason":"length"}]})),Err(StreamError::OutputLimit));
    }

    #[test]
    fn ordinary_four_write_batch_fits_one_bounded_event_but_limits_remain(){
        let arguments=serde_json::json!({"path":"sample.js","content":"x\"\\\n".repeat(2900)}).to_string();
        assert!(arguments.len()<24576);
        let calls=(0..4).map(|i|serde_json::json!({"index":i,"id":format!("call_{i}"),"type":"function","function":{"name":"project_write","arguments":arguments}})).collect::<Vec<_>>();
        let frame=serde_json::json!({"choices":[{"index":0,"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}]});
        let wire=format!("data: {frame}\n\n");
        assert!(wire.len()>64*1024 && wire.len()<MAX_SSE_FRAME,"{}",wire.len());
        let mut s=Sse::new(true);
        for fragment in wire.as_bytes().chunks(721){s.push(fragment,&mut |_|Ok(())).unwrap();}
        assert_eq!(s.finish(false).unwrap().len(),4);
        let mut s=Sse::new(true);
        let too_big=format!("data: {}","x".repeat(MAX_SSE_FRAME));
        assert_eq!(s.push(too_big.as_bytes(),&mut |_|Ok(())),Err(StreamError::TooLarge));
        assert_eq!(s.finish(true),Err(StreamError::TooLarge));
        let too_big_arg=serde_json::json!({"path":"a.js","content":"x".repeat(24576)}).to_string();
        let mut s=Sse::new(true);
        assert_eq!(event(&mut s,serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"huge","function":{"name":"project_write","arguments":too_big_arg}}]}}]})),Err(StreamError::TooLarge));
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
