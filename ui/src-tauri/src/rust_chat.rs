use crate::{backend::Launch, managed_llama::ManagedLlama, voice::Voice};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, Webview};
use vera_core::{
    BrowserReply, Event, Kernel, ModelSettings, Profile, ProfileAction, Request, Role,
    SessionAction, TaskState, VoicePhase,
};

pub struct RustChat {
    pub kernel: Arc<Kernel>,
    managed: Option<Arc<ManagedLlama>>,
    voice: Arc<Voice>,
    watch: Mutex<Option<(u32, tauri::async_runtime::JoinHandle<()>)>>,
    runtime_profile: PathBuf,
    runtime_external: bool,
    runtime_cuda: bool,
    runtime_updater: crate::runtime_release::Updater,
    release_fixture: Option<reqwest::Url>,
}

pub fn requested() -> bool {
    cfg!(feature = "rust-distribution") || std::env::args_os().any(|arg| arg == "--rust-chat")
}

pub fn runtime_cli() -> Option<Result<String, String>> {
    let mut args = std::env::args_os().skip(1);
    let command = args.next()?;
    if !matches!(
        command.to_str(),
        Some(
            "--rust-chat-install-runtime"
                | "--rust-chat-rollback-runtime"
                | "--rust-chat-import-profile"
        )
    ) {
        return None;
    }
    Some((|| {
        let root = profile()?;
        if command == "--rust-chat-import-profile" {
            let source = args
                .next()
                .map(PathBuf::from)
                .ok_or("Укажите корень профиля с папкой Vera.")?;
            if args.next().is_some() {
                return Err("Ожидается один путь к исходному профилю.".into());
            }
            vera_core::copy_profile(&source, root.parent().unwrap())?;
            return Ok("Копия профиля готова.".into());
        }
        let data = root.parent().unwrap().join("Vera/data");
        if command == "--rust-chat-rollback-runtime" {
            if args.next().is_some() {
                return Err("Для отката аргументы не нужны".into());
            }
            let profile = Profile::open(&data)?;
            crate::runtime_install::rollback(profile.path())?;
            return Ok("Версия llama-server выбрана.".into());
        }
        let archive = args
            .next()
            .map(PathBuf::from)
            .ok_or("Укажите путь к архиву llama.cpp")?;
        let digest = args
            .next()
            .and_then(|value| value.into_string().ok())
            .ok_or("Укажите SHA-256 архива llama.cpp")?;
        if args.next().is_some() {
            return Err("Ожидаются путь к архиву и SHA-256".into());
        }
        // Existing profiles need no configuration or history writes for a runtime
        // update. install_pair serializes selection with the live updater and
        // startup cleanup using its own lock. The running server keeps its version.
        let _new_profile = if data.join("config.json").try_exists().map_err(crate::err)? {
            None
        } else {
            Some(Profile::open(&data)?)
        };
        crate::runtime_install::install(&data, &archive, &digest)?;
        Ok("Версия llama-server выбрана.".into())
    })())
}

pub fn profile() -> Result<PathBuf, String> {
    // The private offline package never inherits an existing public/pilot profile.
    let profile_override = (!cfg!(feature = "tinyasr-package")).then(|| std::env::var_os("VERA_RUST_CHAT_PROFILE")).flatten();
    let base = match profile_override {
        Some(path) => PathBuf::from(path),
        None if cfg!(feature = "rust-primary") => std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|root| root.is_absolute())
            .map(|root| {
                if cfg!(feature = "tinyasr-package") {
                    root.join("VeraTinyASRPrivate")
                } else if cfg!(debug_assertions) {
                    root.join("VeraDev")
                } else {
                    root
                }
            })
            .ok_or("Не найден каталог LocalAppData для Vera.")?,
        None if cfg!(feature = "rust-distribution") => std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|root| root.is_absolute())
            .map(|root| root.join("VeraRustPilot"))
            .ok_or("Не найден каталог LocalAppData для пилота Vera.")?,
        None => return Err("Укажите абсолютный путь VERA_RUST_CHAT_PROFILE.".into()),
    };
    if !base.is_absolute() {
        return Err("Укажите абсолютный путь VERA_RUST_CHAT_PROFILE.".into());
    }
    Ok(base.join("rust-chat"))
}

impl RustChat {
    pub fn open(root: PathBuf, app: AppHandle) -> Result<Self, String> {
        let profile = Profile::open(&root.parent().unwrap().join("Vera/data"))?;
        let runtime_profile = profile.path().to_owned();
        let config = profile.config()?;
        let settings = ModelSettings::from_config(&config)?;
        let runtime_cuda = settings.device == "cuda";
        let override_url = std::env::var("VERA_RUST_CHAT_URL").ok();
        let external = settings.use_external_server || override_url.is_some();
        let mut startup_error = None;
        let managed = if external {
            None
        } else {
            let install = Launch::detect().map_err(super::err)?.root;
            let economy = config
                .pointer("/ui/performance_mode")
                .and_then(Value::as_str)
                == Some("economy");
            match ManagedLlama::prepare(&install, profile.path(), &settings, economy) {
                Ok(process) => Some(Arc::new(process)),
                Err(error) => {
                    startup_error = Some(error);
                    None
                }
            }
        };
        let endpoint = match &managed {
            Some(process) => process.endpoint.clone(),
            None if external => override_url.unwrap_or_else(|| settings.external_api_url.clone()),
            None => "http://127.0.0.1:29741/v1".into(),
        };
        let model = managed.as_ref().map_or_else(
            || {
                std::env::var("VERA_RUST_CHAT_MODEL")
                    .unwrap_or_else(|_| settings.external_model.clone())
            },
            |process| process.model.clone(),
        );
        let key = if external {
            std::env::var("VERA_EXTERNAL_API_KEY")
                .ok()
                .or_else(|| settings.external_api_key.clone())
        } else {
            managed.as_ref().map(|process| process.key.clone())
        };
        let pilot = root.join("history/history.json");
        let kernel = Kernel::open_profile(
            profile,
            Some(&pilot),
            &endpoint,
            model,
            key.as_deref(),
            settings,
            !external,
        )?;
        // Never resolve real user folders in a test process, even if another build
        // replaced the smoke executable between test runs.
        let roots = if std::env::var_os("VERA_SMOKE_DIR").is_some() {
            if crate::smoke_dir().as_deref() == root.parent() {
                ["Desktop", "Documents", "Downloads"].map(|name| Some(root.join(name)))
            } else {
                [None, None, None]
            }
        } else {
            [
                app.path().desktop_dir().ok(),
                app.path().document_dir().ok(),
                app.path().download_dir().ok(),
            ]
        };
        kernel.set_project_roots(roots);
        if crate::smoke_dir().is_none() || crate::smoke_dir().as_deref() == root.parent() {
            let search_app = app.clone();
            kernel.set_search_view(move |session, query| crate::browser::search::lookup(search_app.clone(), session, query));
        }
        if let Some(process) = &managed {
            kernel.set_projector(process.vision(), process.projector_warning.clone());
        }
        if let Some(runtime) = Launch::code_runtime() {
            kernel.set_code_runtime(runtime);
        }
        if crate::smoke_dir().is_none() {
            let sound = Launch::detect()
                .ok()
                .map(|install| install.root.join("timer.mp3"));
            let app_id = crate::notification_identity::app_id(
                cfg!(feature = "tinyasr-package"),
                cfg!(feature = "rust-distribution") && !cfg!(feature = "rust-primary"),
                cfg!(debug_assertions),
            );
            if let Err(error) = crate::notification_identity::register(&runtime_profile, app_id) {
                eprintln!("Vera notification identity: {error}");
            }
            kernel.enable_desktop_notifications(sound, app_id);
        }
        #[cfg(feature = "desktop-smoke")]
        if crate::smoke_dir().as_deref() == root.parent() {
            if let Ok(origin) = std::env::var("VERA_SMOKE_WEB_FIXTURE") {
                kernel.set_web_fixture(&origin)?;
            }
            if std::env::var("VERA_SMOKE_SYSTEM_FIXTURE").as_deref() == Ok("1") {
                kernel.use_system_fixture();
            }
            if std::env::var("VERA_SMOKE_OCR_NO_LANGUAGE").as_deref() == Ok("1") {
                kernel.use_missing_ocr_language_fixture();
            }
        }
        #[allow(unused_mut)]
        let mut release_fixture = None;
        #[cfg(feature = "desktop-smoke")]
        if crate::smoke_dir().as_deref() == root.parent() {
            if let Ok(value) = std::env::var("VERA_SMOKE_LLAMA_RELEASE") {
                let url = reqwest::Url::parse(&value).map_err(crate::err)?;
                if url.scheme() != "http"
                    || url.host_str() != Some("127.0.0.1")
                    || url.port().is_none()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.path() != "/"
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(
                        "Для проверки релизов нужен тестовый адрес 127.0.0.1 с портом.".into(),
                    );
                }
                release_fixture = Some(url);
            }
        }
        tauri::async_runtime::spawn(kernel.clone().run_reminders());
        tauri::async_runtime::spawn(kernel.clone().run_heartbeat());
        tauri::async_runtime::spawn(start_kernel(kernel.clone(), managed.clone(), startup_error));
        let voice = Arc::new(Voice::new(root, config));
        let service = voice.clone();
        let core = kernel.clone();
        let (_, events) = kernel.subscribe();
        tauri::async_runtime::spawn(background_events(
            app,
            core.clone(),
            service.clone(),
            events,
        ));
        // Audio initialization is independent of llama-server and does not wait for a chat window.
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(message) = service.configure_background(core.clone()) {
                core.set_background_voice_status(VoicePhase::OpeningAudio, Some(message));
            }
        });
        Ok(Self {
            kernel,
            managed,
            voice,
            watch: Mutex::new(None),
            runtime_profile,
            runtime_external: external,
            runtime_cuda,
            runtime_updater: Default::default(),
            release_fixture,
        })
    }

    pub(crate) fn runtime_profile(&self) -> &Path {
        &self.runtime_profile
    }

    pub(crate) fn runtime_device(&self) -> Result<String, String> {
        Ok(ModelSettings::from_config(&self.kernel.profile(ProfileAction::Config)?)?.device)
    }

    pub(crate) fn runtime_executable(&self) -> Option<PathBuf> {
        let launch = Launch::detect().ok()?;
        crate::managed_llama::resolve_executable(&launch.root, &self.runtime_profile).ok()
    }

    pub(crate) fn ensure_local_runtime(&self) -> Result<(), String> {
        let config = self.kernel.profile(ProfileAction::Config)?;
        if self.runtime_external || ModelSettings::from_config(&config)?.use_external_server {
            return Err(
                "Обновление доступно для локального llama-server, которым управляет Vera.".into(),
            );
        }
        Ok(())
    }

    pub(crate) fn release_fixture(&self) -> Option<reqwest::Url> {
        self.release_fixture.clone()
    }

    pub(crate) fn runtime_update_snapshot(&self) -> Value {
        if self.runtime_external {
            return Value::Null;
        }
        self.runtime_updater
            .snapshot(self.runtime_cuda)
            .unwrap_or(Value::Null)
    }

    pub fn stop(&self) {
        self.voice.shutdown_background();
        self.voice.stop(None);
        self.voice.unload_speech();
        if let Some(process) = &self.managed {
            process.stop();
        }
    }

    pub fn unwatch(&self, id: Option<u32>) {
        let mut current = self.watch.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|(active, _)| id.is_none_or(|id| id == *active))
        {
            let (id, work) = current.take().unwrap();
            self.voice.stop(Some(id));
            self.kernel.browser_detach(id);
            work.abort();
        }
    }
}

pub(crate) fn schedule_runtime_updates(app: AppHandle) {
    let Some(chat) = app.try_state::<RustChat>() else {
        return;
    };
    if cfg!(feature = "tinyasr-package") || chat.runtime_external {
        return;
    }
    let mut initial = Duration::from_secs(60);
    let mut interval = Duration::from_secs(4 * 60 * 60);
    let mut defer = Duration::from_secs(15);
    let mut retry = Duration::from_secs(30 * 60);
    // Test builds never make an unsolicited request to the public Internet.
    // The local fixture can explicitly opt into a shortened schedule.
    if crate::smoke_dir().is_some() {
        if chat.release_fixture.is_none()
            || std::env::var("VERA_SMOKE_BACKGROUND_UPDATE").as_deref() != Ok("1")
        {
            return;
        }
        initial = Duration::from_secs(1);
        interval = Duration::from_secs(2);
        defer = Duration::from_millis(250);
        retry = Duration::from_secs(2);
    }
    drop(chat);
    tauri::async_runtime::spawn(async move {
        use crate::runtime_release::BackgroundCheck;
        let mut delay = initial;
        let mut announced: [Option<String>; 2] = [None, None];
        loop {
            tokio::time::sleep(delay).await;
            let Some(chat) = app.try_state::<RustChat>() else {
                break;
            };
            if chat.ensure_local_runtime().is_err() {
                delay = interval;
                continue;
            }
            if !chat.kernel.idle_for_maintenance() {
                delay = defer;
                continue;
            }
            let Ok(device) = chat.runtime_device() else {
                delay = retry;
                continue;
            };
            let cuda = device == "cuda";
            let info = match chat
                .runtime_updater
                .background_check(&chat, cuda, interval)
                .await
            {
                Ok(BackgroundCheck::Checked(info)) => info,
                Ok(BackgroundCheck::Recent) => {
                    delay = interval;
                    continue;
                }
                Ok(BackgroundCheck::Busy) => {
                    delay = defer;
                    continue;
                }
                Err(_) => {
                    delay = retry;
                    continue;
                }
            };
            delay = interval;
            // The user may have changed the engine while the HTTP request was in flight.
            if chat.runtime_device().ok().as_deref() != Some(&device)
                || chat.ensure_local_runtime().is_err()
            {
                delay = defer;
                continue;
            }
            let _ = app.emit_to("chat", "runtime-update", &info);
            if info["update_available"] != true {
                continue;
            }
            let (Some(tag), Some(flavor)) = (
                info["latest"]["tag"].as_str(),
                info["latest"]["flavor"].as_str(),
            ) else {
                continue;
            };
            let stamp = format!("{tag}:{flavor}");
            if announced[cuda as usize].as_ref() == Some(&stamp) {
                continue;
            }
            announced[cuda as usize] = Some(stamp.clone());
            let profile = if cuda {
                crate::runtime_install::cuda_profile(chat.runtime_profile())
            } else {
                chat.runtime_profile().to_owned()
            };
            let notify = tauri::async_runtime::spawn_blocking(move || {
                crate::runtime_release::record_update_notice(&profile, &stamp).unwrap_or(true)
            })
            .await
            .unwrap_or(true);
            if notify {
                chat.kernel.notify_runtime_update(format!(
                    "Версия {tag} ({flavor}) доступна. Откройте Vera и нажмите на кнопку обновления."
                ));
            }
        }
    });
}

async fn background_events(
    app: AppHandle,
    kernel: Arc<Kernel>,
    voice: Arc<Voice>,
    mut events: tokio::sync::broadcast::Receiver<Event>,
) {
    let mut speaking: Option<PendingSpeech> = None;
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                if let Some(speech) = speaking.take() {
                    speech.interrupt();
                }
                publish_widget(&app, &kernel);
                continue;
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        if event.updates_widget() {
            publish_widget(&app, &kernel);
        }
        if matches!(event, Event::TaskStatus { state: TaskState::Queued | TaskState::Running, .. }) {
            // New turns interrupt or discard old transient reactions.
            publish_widget_reaction(&app, serde_json::Value::Null);
        }
        match event {
            Event::WidgetReaction { task_id, kind } => {
                publish_widget_reaction(&app, serde_json::json!({"id": task_id, "kind": kind}));
            }
            Event::TaskStatus {
                task_id,
                session_id,
                state: TaskState::Running,
                voice_input: true,
                background_voice,
                ..
            } => {
                let owner = if background_voice {
                    None
                } else {
                    app.try_state::<RustChat>()
                        .and_then(|chat| chat.watch.lock().unwrap().as_ref().map(|entry| entry.0))
                };
                if !background_voice && owner.is_none() {
                    kernel.release_speech_text(task_id);
                    continue;
                }
                match voice.prepare_reply(kernel.clone(), owner, session_id, task_id.clone()) {
                    Ok(Some(stream)) => {
                        speaking = Some(PendingSpeech {
                            task_id,
                            stream,
                            opening: String::new(),
                            sent: 0,
                            final_text: None,
                        })
                    }
                    Ok(None) => kernel.release_speech_text(task_id),
                    Err(error) => {
                        kernel.set_speech_status(vera_core::SpeechPhase::Error(error));
                        kernel.release_speech_text(task_id);
                    }
                }
            }
            Event::ChatChunk { task_id, text, .. } => {
                if let Some(speech) = speaking.as_mut().filter(|speech| speech.task_id == task_id) {
                    speech.push_opening(&text);
                }
            }
            Event::Chat {
                role: Role::Assistant,
                task_id,
                text,
                ..
            } => {
                if let Some(speech) = speaking.as_mut().filter(|speech| speech.task_id == task_id) {
                    speech.final_text = Some(text);
                }
            }
            Event::TaskStatus {
                task_id,
                state: TaskState::Completed,
                ..
            } if speaking
                .as_ref()
                .is_some_and(|speech| speech.task_id == task_id) =>
            {
                let speech = speaking.take().unwrap();
                if let Some(tail) = speech
                    .final_text
                    .as_deref()
                    .and_then(|text| text.get(speech.sent..))
                    .filter(|tail| !tail.trim().is_empty())
                {
                    let _ = speech.stream.sender.try_send(tail.to_owned());
                }
            }
            Event::TaskStatus {
                task_id,
                state: TaskState::Cancelled | TaskState::Failed,
                ..
            } if speaking
                .as_ref()
                .is_some_and(|speech| speech.task_id == task_id) =>
            {
                speaking.take().unwrap().interrupt();
            }
            _ => {}
        }
    }
}

fn publish_widget_reaction(app: &AppHandle, payload: serde_json::Value) {
    if let Some(widget) = app.get_webview_window(super::WIDGET).filter(|window| window.is_visible().unwrap_or(false)) {
        let _ = widget.emit_to(super::WIDGET, "widget-reaction", payload);
    }
}

fn publish_widget(app: &AppHandle, kernel: &Kernel) {
    if let Some(widget) = app.get_webview_window(super::WIDGET) {
        let _ = widget.emit_to(super::WIDGET, "widget-state", kernel.widget_state());
    }
}

struct PendingSpeech {
    task_id: String,
    stream: crate::voice::ReplyStream,
    opening: String,
    sent: usize,
    final_text: Option<String>,
}

impl PendingSpeech {
    fn push_opening(&mut self, delta: &str) {
        if self.sent != 0 || self.opening.len() >= 1024 {
            return;
        }
        // A stable initial sentence can play while the model is still writing. Links
        // and code wait for the completed reply so the normal sanitizer can see them whole.
        let room = 1024 - self.opening.len();
        self.opening
            .push_str(&delta[..delta.floor_char_boundary(room.min(delta.len()))]);
        if let Some(end) = opening_sentence(&self.opening) {
            if self
                .stream
                .sender
                .try_send(self.opening[..end].to_owned())
                .is_ok()
            {
                self.sent = end;
                self.opening.clear();
            }
        }
    }

    fn interrupt(self) {
        self.stream
            .stop
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

fn opening_sentence(text: &str) -> Option<usize> {
    text.char_indices().find_map(|(offset, ch)| {
        let end = offset + ch.len_utf8();
        let (prefix, tail) = text.split_at(end);
        (matches!(ch, '.' | '?' | '!')
            && tail.starts_with(char::is_whitespace)
            && (24..=140).contains(&prefix.chars().count())
            && !prefix.contains(['`', '[', ']', ':'])
            && !text[..offset].ends_with(|c: char| c.is_ascii_digit()))
        .then_some(end)
    })
}

async fn start_kernel(
    kernel: Arc<Kernel>,
    process: Option<Arc<ManagedLlama>>,
    error: Option<String>,
) {
    let result = if let Some(error) = error {
        Err(error)
    } else if let Some(process) = &process {
        let runtime = process.clone();
        match tauri::async_runtime::spawn_blocking(move || runtime.start())
            .await
            .map_err(super::err)
            .and_then(|result| result)
        {
            Ok(()) => wait_for_model(&kernel, process).await,
            Err(error) => Err(error),
        }
    } else {
        kernel.check_model().await
    };
    if let Some(process) = process {
        if result.is_err() {
            process.stop();
        } else {
            tauri::async_runtime::spawn(watch_model(kernel.clone(), process));
        }
    }
    kernel.run(result).await;
}

async fn wait_for_model(kernel: &Kernel, process: &ManagedLlama) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        kernel.set_managed_context_plan(process.context_window());
        if !process.alive() {
            // Retry placement with extra GPU headroom before shrinking the context.
            if process.retry_auto_fit()? {
                continue;
            }
            if process.retry_smaller_context()? {
                continue;
            }
            if process.retry_backend()? {
                continue;
            }
            if process.retry_text_after_startup_failure()? {
                kernel.set_projector(
                    false,
                    Some(
                        "llama-server не смог запуститься с mmproj. Доступны текст и Windows OCR."
                            .into(),
                    ),
                );
            } else {
                return Err(
                    "llama-server завершился при загрузке модели. См. logs/llama-server.rust.log"
                        .into(),
                );
            }
        }
        if kernel.healthy().await {
            kernel.check_model().await?;
            process.model_ready();
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("Модель не загрузилась за 300 секунд".into());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn watch_model(kernel: Arc<Kernel>, process: Arc<ManagedLlama>) {
    for restarting in [true, false] {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if !process.alive() {
                break;
            }
        }
        kernel.managed_model_offline(
            if restarting {
                "Процесс локальной модели завершился. Vera перезапускает модель"
            } else {
                "Процесс локальной модели снова завершился. Проверьте журнал и перезапустите Vera"
            }
            .into(),
            restarting,
        );
        if !restarting {
            process.stop();
            return;
        }
        let runtime = process.clone();
        let result =
            match tauri::async_runtime::spawn_blocking(move || runtime.restart_after_exit())
                .await
                .map_err(super::err)
                .and_then(|result| result)
            {
                Ok(()) => wait_for_model(&kernel, &process).await,
                Err(error) => Err(error),
            };
        let failed = result.is_err();
        kernel.publish_model_result(result);
        if failed {
            process.stop();
            return;
        }
    }
}

fn chat<'a>(app: &'a AppHandle, caller: &Webview) -> Result<tauri::State<'a, RustChat>, String> {
    // The chat window can host external browser WebViews alongside the trusted chat.
    // WebviewWindow extraction only works while a window hosts a single WebView.
    super::chat_webview_only(caller)?;
    app.try_state()
        .ok_or_else(|| "Режим Rust-чата не включён".into())
}

#[tauri::command]
pub async fn agent_session(
    app: AppHandle,
    caller: Webview,
    action: SessionAction,
) -> Result<Value, String> {
    let kernel = chat(&app, &caller)?.kernel.clone();
    tauri::async_runtime::spawn_blocking(move || kernel.session(action))
        .await
        .map_err(super::err)?
}

#[tauri::command]
pub async fn agent_skill(app:AppHandle,caller:Webview,action:vera_core::SkillAction)->Result<Value,String>{
    let kernel=chat(&app,&caller)?.kernel.clone();
    kernel.skill_action(action).await
}

#[tauri::command]
pub async fn agent_profile(
    app: AppHandle,
    caller: Webview,
    action: ProfileAction,
) -> Result<Value, String> {
    let desktop = chat(&app, &caller)?;
    let kernel = desktop.kernel.clone();
    let voice = desktop.voice.clone();
    if let ProfileAction::UpdateAudioDevice {
        device,
        output: false,
    } = action
    {
        return tauri::async_runtime::spawn_blocking(move || voice.select_input(kernel, device))
            .await
            .map_err(super::err)?;
    }
    let disabling_voice =
        matches!(&action, ProfileAction::UpdateModel { voice, .. } if voice.enabled == Some(false));
    let disabling_speech = matches!(&action, ProfileAction::UpdateModel { voice, .. }
        if voice.tts.as_ref().is_some_and(|tts| tts.turns_off()));
    let update_capture = matches!(&action, ProfileAction::UpdateModel { .. });
    let changing_language = matches!(&action, ProfileAction::SetLanguage { .. });
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result = kernel.profile(action)?;
        if disabling_voice {
            voice.stop(None);
        }
        if disabling_voice || disabling_speech {
            voice.unload_speech();
            kernel.set_speech_status(vera_core::SpeechPhase::Idle);
        }
        if update_capture || changing_language {
            let config = if changing_language { kernel.profile(ProfileAction::Config)? } else { result["config"].clone() };
            voice.update_speech_cache(&config);
            if let Err(message) = voice.configure_background(kernel.clone()) {
                kernel.set_background_voice_status(VoicePhase::OpeningAudio, Some(message));
            }
        }
        Ok::<Value, String>(result)
    })
    .await
    .map_err(super::err)??;
    if changing_language {
        super::update_tray_language(&app, result.as_str() == Some("en"));
    }
    Ok(result)
}

#[tauri::command]
pub async fn agent_upload(
    app: AppHandle,
    caller: Webview,
    request: tauri::ipc::Request<'_>,
) -> Result<Value, String> {
    let kernel = chat(&app, &caller)?.kernel.clone();
    let header = request
        .headers()
        .get("x-vera-name")
        .filter(|value| value.as_bytes().len() <= 1024)
        .ok_or("Укажите допустимое имя файла.")?;
    let name = String::from_utf8(STANDARD.decode(header.as_bytes()).map_err(super::err)?)
        .map_err(super::err)?;
    let mode = request
        .headers()
        .get("x-vera-image-mode")
        .map(|value| {
            let value = value.to_str().map_err(super::err)?;
            serde_json::from_value(Value::String(value.into()))
                .map_err(|_| "Неизвестный способ обработки изображения.".to_owned())
        })
        .transpose()?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Ожидается бинарное вложение.".into());
    };
    if bytes.is_empty() || bytes.len() > vera_core::MAX_UPLOAD {
        return Err("Поддерживаются непустые вложения до 20 МиБ.".into());
    }
    let permit = kernel.reserve_attachment_upload()?;
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || {
        kernel.upload_attachment(name, bytes, mode, permit)
    })
    .await
    .map_err(super::err)?
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskAction {
    Submit(Request),
    RuntimeStatus,
    RuntimeRelease {
        #[serde(default)]
        cuda: bool,
    },
    InstallRuntimeRelease {
        #[serde(default)]
        cuda: bool,
        tag: String,
    },
    Cancel {
        task_id: String,
    },
    BrowserReply {
        owner: u32,
        request_id: String,
        reply: BrowserReply,
    },
    VoiceStart {
        owner: u32,
        session_id: String,
        workspace: Option<PathBuf>,
    },
    VoiceTarget {
        owner: u32,
        session_id: Option<String>,
        workspace: Option<PathBuf>,
    },
    VoiceStop {
        owner: u32,
    },
    VoiceInspect {
        probe: bool,
        #[serde(default)]
        output: bool,
    },
    VoicePlay {
        owner: u32,
        session_id: String,
        message_id: u64,
    },
    VoiceStopSpeech {
        owner: u32,
    },
}

#[tauri::command]
pub async fn agent_task(
    app: AppHandle,
    caller: Webview,
    action: TaskAction,
) -> Result<Value, String> {
    let desktop = chat(&app, &caller)?;
    let kernel = desktop.kernel.clone();
    let validate_owner = |owner: u32| {
        let watch = desktop.watch.lock().unwrap();
        if watch
            .as_ref()
            .is_some_and(|(id, work)| *id == owner && !work.inner().is_finished())
        {
            Ok(())
        } else {
            Err("Подключение чата завершилось.".to_owned())
        }
    };
    match action {
        TaskAction::RuntimeStatus => {
            let profile = desktop.runtime_profile().to_owned();
            let runtime = desktop.managed.clone();
            return tauri::async_runtime::spawn_blocking(move || {
                let driver = crate::runtime_install::cuda_version().map(|(major, minor)| format!("{major}.{minor}"));
                let cuda = crate::runtime_install::executable(&crate::runtime_install::cuda_profile(&profile)).ok().flatten();
                let build = runtime.as_ref().and_then(|r| crate::runtime_install::build_number(r.exe()));
                serde_json::json!({"active": runtime.as_ref().map(|r|r.engine_label()),"build":build,
                    "driver": driver, "installed": cuda.is_some_and(|p| p.with_file_name("ggml-cuda.dll").is_file())})
            }).await.map_err(super::err);
        }
        TaskAction::RuntimeRelease { cuda } => {
            let cuda = cuda || desktop.runtime_device()? == "cuda";
            return desktop.runtime_updater.check(&desktop, cuda).await;
        }
        TaskAction::InstallRuntimeRelease { tag, cuda } => {
            let cuda = cuda || desktop.runtime_device()? == "cuda";
            return desktop.runtime_updater.install(&desktop, &tag, cuda).await;
        }
        TaskAction::VoiceStart {
            owner,
            session_id,
            workspace,
        } => {
            validate_owner(owner)?;
            desktop.voice.start(kernel, owner, session_id, workspace)?;
            return Ok(Value::Null);
        }
        TaskAction::VoiceTarget {
            owner,
            session_id,
            workspace,
        } => {
            validate_owner(owner)?;
            if session_id
                .as_ref()
                .is_some_and(|id| id.is_empty() || id.len() > 96)
            {
                return Err("Некорректный идентификатор сессии.".into());
            }
            desktop.voice.set_target(session_id, workspace);
            return Ok(Value::Null);
        }
        TaskAction::VoiceStop { owner } => {
            desktop.voice.stop(Some(owner));
            return Ok(Value::Null);
        }
        TaskAction::VoiceStopSpeech { owner } => {
            validate_owner(owner)?;
            desktop.voice.stop_speech(None);
            return Ok(Value::Null);
        }
        TaskAction::VoicePlay {
            owner,
            session_id,
            message_id,
        } => {
            validate_owner(owner)?;
            if let Some(reply) = kernel.take_speech_reply(&session_id, message_id) {
                if let Err(error) = desktop.voice.play(kernel.clone(), Some(owner), reply) {
                    kernel.set_speech_status(vera_core::SpeechPhase::Error(error));
                }
            }
            return Ok(Value::Null);
        }
        TaskAction::VoiceInspect { probe, output } => {
            let voice = desktop.voice.clone();
            return tauri::async_runtime::spawn_blocking(move || {
                voice.inspect(&kernel, probe, output)
            })
            .await
            .map_err(super::err)?;
        }
        _ => {}
    }
    let voice = desktop.voice.clone();
    tauri::async_runtime::spawn_blocking(move || match action {
        TaskAction::Submit(request) => {
            voice.stop_speech(None);
            kernel.submit(request)
        }
        TaskAction::Cancel { task_id } if task_id.len() <= 96 => {
            kernel.cancel(&task_id);
            Ok(())
        }
        TaskAction::Cancel { .. } => Err("Некорректный идентификатор задачи".into()),
        TaskAction::BrowserReply {
            owner,
            request_id,
            reply,
        } => {
            kernel.browser_reply(owner, &request_id, reply);
            Ok(())
        }
        TaskAction::VoiceStart { .. }
        | TaskAction::RuntimeStatus
        | TaskAction::RuntimeRelease { .. }
        | TaskAction::InstallRuntimeRelease { .. }
        | TaskAction::VoiceTarget { .. }
        | TaskAction::VoiceStop { .. }
        | TaskAction::VoiceStopSpeech { .. }
        | TaskAction::VoicePlay { .. }
        | TaskAction::VoiceInspect { .. } => unreachable!(),
    })
    .await
    .map_err(super::err)?
    .map(|()| Value::Null)
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Delivery {
    Snapshot(Vec<Event>),
    Event(Event),
    Reconnect,
}

struct HeldVoiceText {
    task_id: String,
    event: Option<Event>,
    completed: Option<Event>,
}

impl HeldVoiceText {
    fn flush(self, output: &Channel<Delivery>) -> tauri::Result<()> {
        for event in self.event.into_iter().chain(self.completed) {
            output.send(Delivery::Event(event))?;
        }
        Ok(())
    }
}

fn deliver_chat_event(
    held: &mut Option<HeldVoiceText>,
    output: &Channel<Delivery>,
    event: Event,
) -> tauri::Result<()> {
    let matches = |id: &str| held.as_ref().is_some_and(|text| text.task_id == id);
    match event {
        Event::WidgetReaction { .. } => return Ok(()),
        Event::TaskStatus {
            ref task_id,
            state: TaskState::Running,
            voice_input: true,
            ..
        } => {
            if let Some(previous) = held.take() {
                previous.flush(output)?;
            }
            *held = Some(HeldVoiceText {
                task_id: task_id.clone(),
                event: None,
                completed: None,
            });
        }
        Event::ChatChunk { ref task_id, .. } if matches(task_id) => {
            let state = held.as_mut().unwrap();
            match (&mut state.event, event) {
                (Some(Event::ChatChunk { text, .. }), Event::ChatChunk { text: delta, .. }) => {
                    text.push_str(&delta)
                }
                (slot, event) => *slot = Some(event),
            }
            return Ok(());
        }
        Event::Chat {
            ref task_id,
            role: Role::Assistant,
            ..
        } if matches(task_id) => {
            held.as_mut().unwrap().event = Some(event);
            return Ok(());
        }
        Event::TaskStatus {
            ref task_id,
            state: TaskState::Completed,
            ..
        } if matches(task_id) => {
            held.as_mut().unwrap().completed = Some(event);
            return Ok(());
        }
        Event::TaskStatus {
            ref task_id,
            state: TaskState::Failed | TaskState::Cancelled,
            ..
        } if matches(task_id) => {
            if let Some(held) = held.take() {
                if matches!(held.event, Some(Event::Chat { .. })) {
                    held.flush(output)?;
                }
            }
        }
        Event::SpeechRelease { ref task_id } => {
            if matches(task_id) {
                held.take().unwrap().flush(output)?;
            }
            return Ok(());
        }
        _ => {}
    }
    output.send(Delivery::Event(event))
}

#[tauri::command]
pub fn agent_watch(
    app: AppHandle,
    caller: Webview,
    id: u32,
    output: Channel<Delivery>,
) -> Result<(), String> {
    let chat = chat(&app, &caller)?;
    let mut current = chat.watch.lock().unwrap();
    let (snapshot, mut events) = chat.kernel.subscribe();
    output
        .send(Delivery::Snapshot(snapshot))
        .map_err(super::err)?;
    chat.kernel.browser_attach(id);
    let kernel = chat.kernel.clone();
    let voice = chat.voice.clone();
    let work = tauri::async_runtime::spawn(async move {
        let mut held = None;
        loop {
            match events.recv().await {
                Ok(Event::VoicePartial { owner, .. }) if owner != id => continue,
                Ok(event) => {
                    if deliver_chat_event(&mut held, &output, event).is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let _ = output.send(Delivery::Reconnect);
                    break;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
        voice.stop(Some(id));
        kernel.browser_detach(id);
    });
    if let Some((previous_id, previous)) = current.replace((id, work)) {
        chat.voice.stop(Some(previous_id));
        previous.abort();
    }
    Ok(())
}

#[tauri::command]
pub fn agent_unwatch(app: AppHandle, caller: Webview, id: u32) -> Result<(), String> {
    chat(&app, &caller)?.unwatch(Some(id));
    Ok(())
}
