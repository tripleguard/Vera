mod adaptive;
mod fit;
use crate::backend::Job;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    net::TcpListener,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}},
};
use vera_core::{context_capacity::{self, ModelCapacity}, ModelSettings, GGUF_INVALID_PATH, GGUF_NOT_FOUND};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

// Leave the larger llama.cpp default reserve for economy and vision workloads.
const MIN_TEXT_FREE_MIB: u64 = 1536;
const RETRY_RESERVE_MIB: u32 = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FitBudget {
    Standard,
    Text { target: u32, profile: u64 },
    Retry,
}

impl FitBudget {
    fn adaptive(self) -> bool {
        matches!(self, Self::Text { .. })
    }

    fn reserve(self) -> u32 {
        match self {
            Self::Text { target, .. } => target,
            Self::Standard | Self::Retry => RETRY_RESERVE_MIB,
        }
    }

    fn apply(self, args: &mut Vec<String>) {
        if self != Self::Standard {
            args.extend(["--fit-target".into(), self.reserve().to_string()]);
        }
    }
}
const CPU_PREFILL: [&str; 4] = ["--batch-size", "32", "--ubatch-size", "32"];
const MAX_LOG_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine {
    Vulkan,
    Cuda,
    Cpu,
    Custom,
}

impl Engine {
    fn label(self) -> &'static str {
        match self {
            Self::Vulkan => "Vulkan",
            Self::Cuda => "CUDA",
            Self::Cpu => "CPU",
            Self::Custom => "Вручную",
        }
    }

    fn fallback(self) -> Option<Self> {
        match self {
            Self::Cuda => Some(Self::Vulkan),
            Self::Vulkan => Some(Self::Cpu),
            _ => None,
        }
    }
}

pub struct ManagedLlama {
    pub endpoint: String,
    pub model: String,
    pub key: String,
    executable: PathBuf,
    cuda: Option<PathBuf>,
    engine: Mutex<Engine>,
    automatic: bool,
    alternative: AtomicBool,
    adaptive: Mutex<Option<adaptive::Profile>>,
    weights: PathBuf,
    projector: Option<PathBuf>,
    vision_active: std::sync::atomic::AtomicBool,
    projector_on_gpu: bool,
    image_tokens: usize,
    pub projector_warning: Option<String>,
    profile: PathBuf,
    args: Vec<String>,
    auto_text: bool,
    capacity: ModelCapacity,
    auto_context: bool,
    economy_context: bool,
    q8_cache: bool,
    planned_context: AtomicUsize,
    context_retry_used: AtomicBool,
    context_fallback_key: Mutex<Option<u64>>,
    startup_verified: AtomicBool,
    reservation: Mutex<Option<TcpListener>>,
    owned: Mutex<Option<Process>>,
}

struct Process {
    cached: bool,
    budget: FitBudget,
    job: Option<Job>,
    child: Child,
    _key_file: tempfile::NamedTempFile,
}

impl Drop for Process {
    fn drop(&mut self) {
        drop(self.job.take());
        let _ = self.child.wait();
    }
}

#[test]
fn automatic_fallback_ends_at_cpu() {
    assert!(matches!(Engine::Cuda.fallback(), Some(Engine::Vulkan)));
    assert!(matches!(Engine::Vulkan.fallback(), Some(Engine::Cpu)));
    assert!(Engine::Cpu.fallback().is_none());
    assert!(Engine::Custom.fallback().is_none());
}

impl ManagedLlama {
    pub fn prepare(
        install: &Path,
        profile: &Path,
        settings: &ModelSettings,
        economy: bool,
    ) -> Result<Self, String> {
        let mut executable = resolve_executable(install, profile)?;
        let engine = match settings.device.as_str() {
            "none" | "cpu" => Engine::Cpu,
            "cuda" => Engine::Cuda,
            "auto" | "" | "vulkan" => Engine::Vulkan,
            _ => Engine::Custom,
        };
        let automatic = matches!(settings.device.as_str(), "auto" | "");
        let cuda = if automatic || engine == Engine::Cuda {
            crate::runtime_install::executable(&crate::runtime_install::cuda_profile(profile))
                .ok()
                .flatten()
        } else {
            None
        };
        // Older profiles can point at a CPU-only update. Prefer bundled Vulkan when requested.
        if matches!(engine, Engine::Vulkan | Engine::Cuda)
            && !executable.with_file_name("ggml-vulkan.dll").is_file()
        {
            if let Ok(bundled) = bundled_executable(install) {
                if bundled.with_file_name("ggml-vulkan.dll").is_file() {
                    executable = bundled;
                }
            }
        }
        let weights = resolve_weights(install, settings.path.as_deref())?;
        let (projector, projector_warning) = match resolve_projector(install, &weights, settings) {
            Ok(projector) => (projector, None),
            Err(warning) => (None, Some(warning)),
        };
        let model = weights
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or("Некорректное имя модели GGUF")?
            .to_owned();
        let listener = TcpListener::bind(("127.0.0.1", settings.server_port)).map_err(|error| {
            format!(
                "Не удалось занять порт локальной модели {}: {error}",
                settings.server_port
            )
        })?;
        let port = listener.local_addr().map_err(crate::err)?.port();
        let key = (0..32)
            .map(|_| format!("{:02x}", rand::random::<u8>()))
            .collect::<String>();
        let auto_text =
            !economy && projector.is_none() && matches!(engine, Engine::Vulkan | Engine::Cuda);
        let auto_context = settings.context_mode == "auto";
        let mut capacity = ModelCapacity::read(&weights,auto_context).unwrap_or_default();
        // A projector also owns resources even when the next prompt is text.
        // Include its file size in both independent estimates conservatively.
        if let Some(projector) = &projector {
            if let Ok(meta)=projector.metadata() {
                capacity.weight_bytes=capacity.weight_bytes.saturating_add(meta.len());
            } else {
                capacity.kv_bytes_per_token_f16=None;
            }
        }
        let economy_context = economy;
        let q8_cache = settings.kv_cache == "q8_0";
        let initial = context_capacity::plan(
            &capacity, auto_context, settings.ctx_size, context_capacity::host_available(),
            None, q8_cache, economy_context);
        let runtime = Self {
            endpoint: format!("http://127.0.0.1:{port}/v1"),
            model,
            key,
            executable,
            cuda,
            engine: Mutex::new(engine),
            automatic,
            alternative: AtomicBool::new(false),
            adaptive: Mutex::new(None),
            weights,
            vision_active: std::sync::atomic::AtomicBool::new(projector.is_some()),
            projector,
            projector_on_gpu: settings.vision_projector_offload == "gpu"
                && settings.device != "none",
            image_tokens: (settings.ctx_size / 4).clamp(128, 1024),
            projector_warning,
            profile: profile.to_path_buf(),
            args: model_args(settings, port, economy),
            auto_text,
            capacity,
            auto_context,
            economy_context,
            q8_cache,
            planned_context: initial.planned.into(),
            context_retry_used: false.into(),
            context_fallback_key: Mutex::new(None),
            startup_verified: false.into(),
            reservation: Mutex::new(Some(listener)),
            owned: Mutex::new(None),
        };
        Ok(runtime)
    }

    pub fn start(&self) -> Result<(), String> {
        let mut owned = self.owned.lock().unwrap();
        let mut devices = None;
        vera_core::perf::mark("probe_start", 0, None);
        let probe = |exe:&Path| crate::runtime_install::devices(exe, std::time::Duration::from_secs(5));
        let mut vulkan = None;
        if self.automatic && self.cuda.is_some() {
            vulkan = probe(&self.executable);
            if let Some(list) = vulkan.as_deref().filter(|s| crate::runtime_install::has_device(s, "Vulkan")) {
                let profile = adaptive::Profile::new(self,list);
                *self.engine.lock().unwrap() = profile.as_ref().map_or(Engine::Vulkan, adaptive::Profile::choose);
                *self.adaptive.lock().unwrap() = profile;
                self.alternative.store(true,Ordering::Release);
            } else {
                *self.engine.lock().unwrap() = Engine::Cuda;
            }
        }
        loop {
            let engine = *self.engine.lock().unwrap();
            let kind = match engine {
                Engine::Cuda if self.cuda.is_none() => {
                    *self.engine.lock().unwrap() = Engine::Vulkan;
                    continue;
                }
                Engine::Cuda => "CUDA",
                Engine::Vulkan => "Vulkan",
                _ => break,
            };
            devices = if engine == Engine::Vulkan {
                vulkan.take().or_else(|| probe(self.exe()))
            } else { probe(self.exe()) };
            if devices
                .as_deref()
                .is_some_and(|s| crate::runtime_install::has_device(s, kind))
            {
                break;
            }
            self.fallback();
            devices = None;
        }
        vera_core::perf::mark("probe_end", 0, None);
        let memory = devices.as_deref().and_then(fit::DeviceMemory::parse);
        let fits = fit::Fits::load(&self.fit_file());
        let budget = self.fit_budget(memory.as_ref(), &fits);
        if budget.adaptive() {
            vera_core::perf::mark("fit_reserve_mib", 0, Some(budget.reserve() as usize));
        }
        if self.auto_context {
            let host = context_capacity::host_available();
            let gpu = devices.as_deref().and_then(discrete_free);
            let mut capacity = self.capacity.clone();
            if self.needs_full_window(&fits) {
                if let Some((_, cells)) = &mut capacity.sliding_kv { *cells = u64::MAX; }
            }
            let mut plan = context_capacity::plan(&capacity, true, self.context_window(),
                host, gpu, self.q8_cache, self.economy_context);
            // A mixed adapter list can constrain offload but never increases
            // the admission budget or counts shared memory as dedicated VRAM.
            if let Some(memory) = memory.filter(|_| self.auto_text) {
                let available = u64::from(memory.free.saturating_sub(budget.reserve())) * 1024 * 1024;
                plan = capacity.balance_offload(plan, available, self.q8_cache);
            }
            // Until larger real vision fixtures are verified, keep auto vision
            // runs at most 32K; do not penalize every multimodal user to 8K.
            let planned=if self.projector.is_some() {plan.planned.min(32_768)}else{plan.planned};
            self.planned_context.store(planned, Ordering::Release);
            // Retry caps are only reused with matching model/runtime/launch
            // settings and comparable current free memory on this device.
            let cached = self.context_retry_cap(devices.as_deref(), host, gpu);
            if let Some(cap) = cached {
                self.planned_context.store(cap.min(planned), Ordering::Release);
                vera_core::perf::mark("context_fallback_cache",0,Some(self.context_window()));
            }
            vera_core::perf::mark(plan.reason, 0, Some(planned));
        }
        vera_core::perf::mark("planned_context", 0, Some(self.context_window()));
        let layers = self.placement(devices.as_deref(), budget, &fits);
        vera_core::perf::mark(if layers.is_some() {"fit_hit"} else {"fit_auto"}, 0, layers.map(|v| v as usize));
        // Keep the ephemeral port reserved through the device probe.
        let reservation = self
            .reservation
            .lock()
            .unwrap()
            .take()
            .ok_or("Запуск модели отменён")?;
        drop(reservation);
        *owned = Some(self.launch_with_fallback(layers, budget)?);
        Ok(())
    }

    pub(super) fn context_window(&self) -> usize {
        self.planned_context.load(Ordering::Acquire)
    }

    pub fn engine_label(&self) -> &'static str {
        self.engine.lock().unwrap().label()
    }

    pub fn exe(&self) -> &Path {
        if *self.engine.lock().unwrap() == Engine::Cuda {
            if let Some(exe) = &self.cuda {
                return exe;
            }
        }
        &self.executable
    }

    fn fallback(&self) -> bool {
        let mut engine = self.engine.lock().unwrap();
        let next = if self.automatic && matches!(*engine, Engine::Cuda | Engine::Vulkan) {
            if let Some(profile)=self.adaptive.lock().unwrap().as_ref() {
                profile.record(*engine,None);
            }
            if self.alternative.swap(false,Ordering::AcqRel) {
                Some(if *engine==Engine::Vulkan {Engine::Cuda} else {Engine::Vulkan})
            } else {Some(Engine::Cpu)}
        } else {engine.fallback()};
        if let Some(next) = next {
            *engine = next;
            *self.context_fallback_key.lock().unwrap()=None;
            true
        } else {
            false
        }
    }

    fn launch_with_fallback(&self, layers: Option<u32>, budget: FitBudget) -> Result<Process, String> {
        let mut result = self.launch_process(layers, budget);
        if result.is_err() && (layers.is_some() || budget.adaptive()) {
            self.forget_fit(budget, false);
            result = self.launch_process(None, FitBudget::Retry);
        }
        while result.is_err() && self.fallback() {
            result = self.launch_process(None, FitBudget::Retry);
        }
        result
    }

    fn cache_limits(&self) -> (usize, usize) {
        cache_budget(self.context_window(), self.economy_context)
    }

    fn command(&self) -> std::process::Command {
        let mut command = crate::runtime_install::llama_command(self.exe());
        command.current_dir(self.exe().parent().unwrap());
        for (name, _) in std::env::vars_os() {
            if name
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("LLAMA_ARG_")
            {
                command.env_remove(name);
            }
        }
        // Recurrent checkpoints can each occupy >100 MiB, independent of --cache-ram.
        // Older llama.cpp builds ignore unknown environment options.
        let (checkpoints, _) = self.cache_limits();
        command.env("LLAMA_ARG_CTX_CHECKPOINTS", checkpoints.to_string());
        command
    }

    fn launch_process(
        &self,
        layers: Option<u32>,
        budget: FitBudget,
    ) -> Result<Process, String> {
        let mut key_file = tempfile::Builder::new()
            .prefix(".runtime-key-")
            .tempfile_in(&self.profile)
            .map_err(crate::err)?;
        writeln!(key_file, "{}", self.key).map_err(crate::err)?;
        key_file.flush().map_err(crate::err)?;
        let logs = self.profile.join("logs");
        fs::create_dir_all(&logs).map_err(crate::err)?;
        let log = File::create(logs.join("llama-server.rust.log")).map_err(crate::err)?;

        let mut args = self.args.clone();
        let engine = *self.engine.lock().unwrap();
        let measurement = self.adaptive.lock().unwrap().clone()
            .filter(|_| matches!(engine,Engine::Cuda|Engine::Vulkan))
            .map(|p| (p,engine));

        let mut set = |flag: &str, value: String| {
            if let Some(i) = args.iter().position(|a| a == flag) {
                args[i + 1] = value;
            }
        };
        let cpu = engine == Engine::Cpu;
        let auto_fit = !cpu && layers.is_none()
            && self.args.windows(2).any(|p| p == ["--n-gpu-layers", "auto"]);
        if measurement.is_some() || (auto_fit && self.projector.is_none()) {
            set("--log-verbosity", "4".into());
        }
        // A backend fallback may remove GPU capacity before the first successful
        // launch. Never *increase* the slot on restart-after-crash or during a turn.
        if cpu && self.auto_context && !self.startup_verified.load(Ordering::Acquire) {
            let planned = context_capacity::plan(&self.capacity, true, self.context_window(),
                context_capacity::host_available(), None, self.q8_cache,
                self.economy_context).planned.min(self.context_window());
            self.planned_context.store(planned, Ordering::Release);
        }
        let context = self.context_window();
        set("--ctx-size", context.to_string());
        set("--cache-ram", cache_budget(context, self.economy_context).1.to_string());
        if cpu {
            set("--n-gpu-layers", "0".into());
            set("--fit", "off".into());
            if !args.iter().any(|a| a == "--device") {
                args.extend(["--device".into(), "none".into()]);
            }
        } else if let Some(count) = layers {
            set("--n-gpu-layers", count.to_string());
            set("--fit", "off".into());
        } else if auto_fit {
            budget.apply(&mut args);
        }
        // Keep CPU prefill interruptible, including automatic fallback from a GPU.
        // Vision projectors can require larger batches for a single image.
        if cpu && !self.vision() {
            args.extend(CPU_PREFILL.map(str::to_owned));
        }
        let mut command = self.command();
        command
            .args(["--model"])
            .arg(&self.weights)
            .args(["--alias", &self.model, "--api-key-file"])
            .arg(key_file.path())
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW);
        if let Some(projector) = self.projector.as_ref().filter(|_| self.vision()) {
            command
                .arg("--mmproj")
                .arg(projector)
                .args(["--image-max-tokens", &self.image_tokens.min((self.context_window()/4).clamp(128,1024)).to_string()]);
            if cpu || !self.projector_on_gpu {
                command.arg("--no-mmproj-offload");
            }
        } else {
            command.arg("--no-mmproj");
        }
        let job = Job::new().map_err(crate::err)?;
        let mut child = command
            .spawn()
            .map_err(|error| format!("Не удалось запустить llama-server: {error}"))?;
        if let Err(error) = job.assign(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("Не удалось привязать llama-server к Vera: {error}"));
        }
        vera_core::perf::mark("server_spawned", 0, None);
        let stderr = child.stderr.take().unwrap();
        let process = Process {
            cached: layers.is_some(),
            budget,
            job: Some(job),
            child,
            _key_file: key_file,
        };
        std::thread::Builder::new()
            .name("vera-llama-log".into())
            .spawn(move || bounded_log(stderr, log, measurement))
            .map_err(crate::err)?;
        Ok(process)
    }

    pub fn restart_after_exit(&self) -> Result<(), String> {
        let mut owned = self.owned.lock().unwrap();
        let process = owned.as_mut().ok_or("llama-server уже остановлен")?;
        if process.child.try_wait().map_err(crate::err)?.is_none() {
            return Err("llama-server ещё работает".into());
        }
        drop(owned.take());
        *owned = Some(self.launch_process(None, FitBudget::Retry)?);
        Ok(())
    }

    pub fn vision(&self) -> bool {
        self.vision_active
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn retry_smaller_context(&self) -> Result<bool, String> {
        if !self.auto_context || self.startup_verified.load(Ordering::Acquire)
            || self.context_retry_used.load(Ordering::Acquire) || self.context_window() <= 2048
        {
            return Ok(false);
        }
        let mut owned = self.owned.lock().unwrap();
        let Some(process) = owned.as_mut() else { return Ok(false); };
        if process.child.try_wait().map_err(crate::err)?.is_none() { return Ok(false); }
        let mut log = String::new();
        let path = self.profile.join("logs/llama-server.rust.log");
        if File::open(path).and_then(|f|f.take(MAX_LOG_BYTES as u64).read_to_string(&mut log)).is_err()
            || !startup_memory_error(&log) { return Ok(false); }
        self.context_retry_used.store(true, Ordering::Release);
        let smaller = (self.context_window()/2).min(8192).max(2048);
        // This is a retry before readiness, not during execution.
        drop(owned.take());
        self.planned_context.store(smaller, Ordering::Release);
        vera_core::perf::mark("context_memory_fallback",0,Some(smaller));
        *owned = Some(self.launch_with_fallback(None, FitBudget::Retry)?);
        Ok(true)
    }

    pub fn retry_auto_fit(&self) -> Result<bool, String> {
        let mut owned = self.owned.lock().unwrap();
        let Some(process) = owned.as_ref().filter(|p| p.cached || p.budget.adaptive()) else {
            return Ok(false);
        };
        let budget = process.budget;
        drop(owned.take());
        self.forget_fit(budget, true);
        *owned = Some(self.launch_process(None, FitBudget::Retry)?);
        Ok(true)
    }

    pub fn retry_backend(&self) -> Result<bool, String> {
        let mut owned = self.owned.lock().unwrap();
        if owned.is_none() || !self.fallback() {
            return Ok(false);
        }
        drop(owned.take());
        *owned = Some(self.launch_with_fallback(None, FitBudget::Retry)?);
        Ok(true)
    }

    pub fn model_ready(&self) {
        self.startup_verified.store(true, Ordering::Release);
        self.remember_context_retry_cap();
        vera_core::perf::mark("model_ready", 0, None);
        let exe = self.exe().to_owned();
        let profile = if self.cuda.as_ref() == Some(&exe) {
            crate::runtime_install::cuda_profile(&self.profile)
        } else {
            self.profile.clone()
        };
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(error) = crate::runtime_install::prune(&profile, &exe) {
                eprintln!("Очистка старых сборок llama.cpp отложена: {error}");
            }
        });
        let owned = self.owned.lock().unwrap();
        if let Some(process) = owned.as_ref().filter(|p| p.budget != FitBudget::Retry) {
            self.remember_fit(process.budget, process.cached);
        }
    }

    pub fn retry_text_after_startup_failure(&self) -> Result<bool, String> {
        let mut owned = self.owned.lock().unwrap();
        let Some(process) = owned.as_mut() else {
            return Ok(false);
        };
        if !self.vision() || process.child.try_wait().map_err(crate::err)?.is_none() {
            return Ok(false);
        }
        self.vision_active
            .store(false, std::sync::atomic::Ordering::Release);
        drop(owned.take());
        *owned = Some(self.launch_process(None, FitBudget::Retry)?);
        Ok(true)
    }

    pub fn alive(&self) -> bool {
        self.owned
            .lock()
            .unwrap()
            .as_mut()
            .is_some_and(|process| matches!(process.child.try_wait(), Ok(None)))
    }

    pub fn stop(&self) {
        self.reservation.lock().unwrap().take();
        let process = self.owned.lock().unwrap().take();
        drop(process);
    }
}

// Only a recognized discrete adapter can justify a larger auto context. Do
// not sum devices or count shared iGPU memory twice, and don't assume a multi-
// GPU placement from a diagnostic list.
fn discrete_free(devices: &str) -> Option<u64> {
    let mut rows = devices.lines().map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Available devices:");
    let line = rows.next()?;
    if rows.next().is_some() || !line.to_ascii_lowercase().contains("nvidia") { return None; }
    line.rsplit_once(" MiB, ")?.1.strip_suffix(" MiB free)")?
        .parse::<u64>().ok()?.checked_mul(1024*1024)
}
fn startup_memory_error(log: &str) -> bool {
    let lower = log.to_ascii_lowercase();
    ["out of memory", "error_out_of_device_memory", "error_out_of_host_memory",
     "failed to allocate memory", "failed to allocate buffer", "not enough memory",
     "failed to allocate kv cache"].iter().any(|part| lower.contains(part))
}

#[test]
fn auto_context_probe_and_failure_classification() {
    assert_eq!(discrete_free("Available devices:\n  Vulkan0: NVIDIA GPU (8192 MiB, 6900 MiB free)"),Some(6900*1024*1024));
    assert!(discrete_free("Available devices:\n  Vulkan0: AMD iGPU (8192 MiB, 6900 MiB free)").is_none());
    assert!(discrete_free("Vulkan0: NVIDIA GPU (8192 MiB, 6900 MiB free)\nVulkan1: NVIDIA GPU (8192 MiB, 6900 MiB free)").is_none());
    assert!(startup_memory_error("ggml_backend_alloc_ctx_tensors: failed to allocate buffer"));
    assert!(!startup_memory_error("unsupported model architecture"));
}

fn bounded_log(mut input: impl Read, log: File, mut measurement: Option<(adaptive::Profile,Engine)>) {
    let mut timings=adaptive::Timings::default();
    let mut buffer = [0; 8192];
    let mut log = io::BufWriter::new(log);
    let mut remaining = MAX_LOG_BYTES;
    while let Ok(count) = input.read(&mut buffer) {
        if count == 0 {
            break;
        }
        if let Some((profile,engine))=&measurement {
            if let Some(sample)=timings.feed(&buffer[..count]) {
                profile.record(*engine,Some(sample));
                measurement=None;
            }
        }
        let count = count.min(remaining);
        if count > 0 {
            if log
                .write_all(&buffer[..count])
                .and_then(|_| log.flush())
                .is_err()
            {
                remaining = 0;
            } else {
                remaining -= count;
            }
        }
    }
}

pub(crate) fn resolve_executable(install: &Path, profile: &Path) -> Result<PathBuf, String> {
    if let Some(path) = crate::runtime_install::executable(profile)? {
        return Ok(path);
    }
    bundled_executable(install)
}

fn bundled_executable(install: &Path) -> Result<PathBuf, String> {
    let dirs = [
        install.to_path_buf(),
        install.join("bin"),
        install.join("backend"),
        install.join("runtime"),
        install.join("llama.cpp/build/bin/Release"),
        install.join("llama.cpp/build/bin"),
    ];
    dirs.into_iter()
        .chain(install.ancestors().skip(1).take(2).map(Path::to_path_buf))
        .map(|dir| dir.join("llama-server.exe"))
        .find(|path| path.is_file())
        .ok_or_else(|| "Не найден llama-server.exe. Установите локальный рантайм Vera".into())
}

fn resolve_weights(install: &Path, configured: Option<&Path>) -> Result<PathBuf, String> {
    let usable = |path: &Path| {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        path.extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("gguf"))
            && !name.contains("mmproj")
            && !name.contains("projector")
            && path.is_file()
    };
    if let Some(path) = configured.filter(|path| {
        !path.as_os_str().is_empty() && !path.to_string_lossy().eq_ignore_ascii_case("auto")
    }) {
        let path = install.join(path);
        if matches!(path.try_exists(), Ok(false)) {
            return Err(GGUF_NOT_FOUND.into());
        }
        return usable(&path)
            .then_some(path)
            .ok_or_else(|| GGUF_INVALID_PATH.into());
    }
    for root in install.ancestors().take(3) {
        if let Ok(entries) = fs::read_dir(root) {
            if let Some(path) = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| usable(path))
                .min()
            {
                return Ok(path);
            }
        }
    }
    Err(GGUF_NOT_FOUND.into())
}

fn resolve_projector(
    install: &Path,
    weights: &Path,
    settings: &ModelSettings,
) -> Result<Option<PathBuf>, String> {
    if settings.vision_support == "disabled" {
        return Ok(None);
    }
    let configured = settings
        .vision_projector_path
        .as_deref()
        .filter(|path| !path.as_os_str().is_empty());
    if let Some(path) =
        configured.filter(|path| !path.to_string_lossy().eq_ignore_ascii_case("auto"))
    {
        let path = install.join(path);
        let mut signature = [0; 4];
        if !File::open(&path)
            .and_then(|mut file| file.read_exact(&mut signature))
            .is_ok()
            || &signature != b"GGUF"
        {
            return Err(
                "Не удалось открыть выбранный mmproj. Доступны текст и Windows OCR.".into(),
            );
        }
        return Ok(Some(path));
    }
    if configured.is_none() && settings.vision_support != "enabled" {
        return Ok(None);
    }
    let stem = weights
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let family: Vec<_> = stem
        .split('-')
        .take_while(|part| {
            !part.starts_with("q") || !part.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
        })
        .collect();
    let family = family.join("-");
    let folder = weights.parent().unwrap_or(install);
    let mut candidates: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            name.ends_with(".gguf")
                && name.strip_prefix("mmproj").is_some_and(|suffix| {
                    let suffix = suffix.trim_start_matches('-');
                    !family.is_empty()
                        && (suffix.starts_with(&family)
                            && suffix[family.len()..].starts_with(['-', '.'])
                            || matches!(suffix, "f16.gguf" | "bf16.gguf" | "f32.gguf" | ".gguf"))
                })
        })
        .collect();
    if candidates.len() == 1 {
        return Ok(candidates.pop());
    }
    Err("Для этой модели не найден единственный подходящий mmproj. Укажите файл в настройках модели. Доступны текст и Windows OCR.".into())
}

// Keep the early prefix and both trailing checkpoints: Qwen restores the
// first one when a follow-up changes the system prompt. Do not trim long contexts.
fn cache_budget(context: usize, economy: bool) -> (usize, usize) {
    let compact = context <= 8192;
    let checkpoints = if economy { 2 } else if compact { 3 } else { 4 };
    (checkpoints, if compact { 384 } else { 512 })
}

fn model_args(settings: &ModelSettings, port: u16, economy: bool) -> Vec<String> {
    let cpu = std::thread::available_parallelism().map_or(1, |count| count.get());
    let limit = |configured: usize, fallback: usize| {
        if configured == 0 {
            fallback
        } else {
            configured
        }
        .min(cpu)
    };
    let threads = limit(
        settings.threads,
        if economy { (cpu / 2).clamp(1, 4) } else { 6 },
    );
    let batch = limit(settings.threads_batch, if economy { 6 } else { 8 });
    let device = match settings.device.as_str() {
        "cuda" | "vulkan" => "auto",
        "cpu" => "none",
        name => name,
    };
    let mut result: Vec<String> = [
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "--ctx-size",
        &settings.ctx_size.to_string(),
        "--n-gpu-layers",
        if device == "none" { "0" } else { "auto" },
        "--parallel",
        "1",
        "--threads",
        &threads.to_string(),
        "--threads-batch",
        &batch.to_string(),
        "--cache-ram",
        &cache_budget(settings.ctx_size, economy).1.to_string(),
        "--jinja",
        "--fit",
        "on",
        "--reasoning",
        "auto",
        "--reasoning-format",
        "deepseek",
        // At the limit, cue a final answer before llama.cpp closes the reasoning span.
        "--reasoning-budget-message",
        "\nI have finished checking. I will now give the final answer in the requested format without any more analysis.\n",
        "--log-verbosity",
        "3",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    if !matches!(device, "" | "auto") {
        result.extend(["--device".into(), device.into()]);
    }
    if settings.kv_cache == "q8_0" {
        result.extend(["--cache-type-k", "q8_0", "--cache-type-v", "q8_0"].map(str::to_owned));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_fit_reserves_1024_mib_without_changing_normal_launches() {
        let text = FitBudget::Text { target: 448, profile: 1 };
        for (budget, expected) in [(FitBudget::Standard, None), (text, Some("448")),
                                   (FitBudget::Retry, Some("1024"))] {
            let mut args = model_args(&ModelSettings::default(), 1234, false);
            budget.apply(&mut args);
            let targets = args.windows(2).filter(|p| p[0] == "--fit-target").map(|p| p[1].as_str());
            assert!(targets.eq(expected));
        }
    }

    #[test]
    fn cache_bounds_preserve_prefix_and_long_context_capacity() {
        assert_eq!(cache_budget(8192, false), (3, 384));
        assert_eq!(cache_budget(8192, true), (2, 384));
        assert_eq!(cache_budget(32768, false), (4, 512));
        assert_eq!(cache_budget(32768, true), (2, 512));
    }

    #[test]
    fn cpu_text_profile_has_one_slot_and_respects_context_and_kv() {
        let config = ModelSettings {
            ctx_size: 4096,
            device: "none".into(),
            kv_cache: "q8_0".into(),
            ..ModelSettings::default()
        };
        let args = model_args(&config, 1234, true);
        for pair in [
            ["--ctx-size", "4096"],
            ["--port", "1234"],
            ["--n-gpu-layers", "0"],
            ["--parallel", "1"],
            ["--reasoning", "auto"],
            ["--reasoning-format", "deepseek"],
            ["--cache-type-v", "q8_0"],
        ] {
            assert!(args.windows(2).any(|window| window == pair));
        }
        assert!(!args.iter().any(|arg| arg == "--cache-reuse"));
        assert!(!args.iter().any(|arg| arg == "--mmproj"));
    }

    #[test]
    fn weighs_only_models_in_discovery_and_respects_explicit_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a-mmproj.gguf"), b"").unwrap();
        fs::write(dir.path().join("a-projector.gguf"), b"").unwrap();
        fs::write(dir.path().join("b.gguf"), b"").unwrap();
        assert_eq!(
            resolve_weights(dir.path(), Some(Path::new("auto"))).unwrap(),
            dir.path().join("b.gguf")
        );
        assert_eq!(
            resolve_weights(dir.path(), None).unwrap(),
            dir.path().join("b.gguf")
        );
        assert_eq!(resolve_weights(dir.path(), Some(Path::new("missing.gguf"))).unwrap_err(), GGUF_NOT_FOUND);
        assert_eq!(resolve_weights(dir.path(), Some(Path::new("a-mmproj.gguf"))).unwrap_err(), GGUF_INVALID_PATH);

        // resolve_weights scans three levels; isolate all three from the host.
        let empty = dir.path().join("isolated/a/b");
        fs::create_dir_all(&empty).unwrap();
        assert_eq!(resolve_weights(&empty, None).unwrap_err(), GGUF_NOT_FOUND);
    }
}
