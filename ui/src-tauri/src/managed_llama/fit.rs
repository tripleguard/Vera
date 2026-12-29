//! Reuse only a successful, partial, single-GPU fit. Unknown log formats
//! and unavailable memory readings always fall back to llama.cpp's auto mode.
use super::{FitBudget, ManagedLlama};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Write},
    path::PathBuf,
};

const MAX_FITS: usize = 8;
const MAX_CACHE_BYTES: u64 = 16 * 1024;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Fits {
    #[serde(default)]
    feedback: Vec<(u64, i32)>,
    entries: Vec<Fit>,
    #[serde(default)]
    full_window: Vec<u64>,
}

impl Fits {
    pub(super) fn load(path: &std::path::Path) -> Self {
        let read = || -> Option<Self> {
            let file = File::open(path).ok()?;
            if file.metadata().ok()?.len() > MAX_CACHE_BYTES {
                return None;
            }
            #[derive(Deserialize)]
            #[serde(untagged)]
            enum Disk {
                Current(Fits),
                Legacy(Fit),
            }
            match serde_json::from_reader(file.take(MAX_CACHE_BYTES)).ok()? {
                Disk::Current(v) if v.entries.len() <= MAX_FITS && v.full_window.len() <= MAX_FITS && v.feedback.len() <= MAX_FITS => Some(v),
                Disk::Legacy(fit) => Some(Self { entries: vec![fit], ..Self::default() }),
                _ => None,
            }
        };
        read().unwrap_or_default()
    }

    fn adjustment(&self, key: u64) -> i32 {
        self.feedback.iter().find(|e| e.0 == key).map_or(0, |e| e.1.clamp(-64, 384))
    }

    fn observe(&mut self, key: u64, ready: bool) -> bool {
        let old = self.adjustment(key);
        let next = (old + if ready { -64 } else { 192 }).clamp(-64, 384);
        if next == old { return false; }
        self.feedback.retain(|e| e.0 != key);
        self.feedback.insert(0, (key, next));
        self.feedback.truncate(MAX_FITS);
        true
    }

    fn remove(&mut self, key: u64) {
        self.entries.retain(|v| v.key != key);
    }
    fn put(&mut self, fit: Fit) {
        self.remove(fit.key);
        self.entries.insert(0, fit);
        self.entries.truncate(MAX_FITS);
    }
    fn save(&self, path: &std::path::Path) -> Option<()> {
        let mut temp = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
        serde_json::to_writer(&mut temp, self).ok()?;
        temp.flush().ok()?;
        temp.persist(path).ok()?;
        Some(())
    }
}

#[derive(Serialize, Deserialize)]
struct Fit {
    key: u64,
    device: String,
    layers: u32,
    used: u32,
    #[serde(default)]
    headroom: Option<u32>,
}

impl Fit {
    fn parse(key: u64, log: &str) -> Option<Self> {
        let (startup, _) = log.split_once("common_fit_params: successfully fit params")?;
        let mut rows = startup.lines().filter_map(|line| {
            line.split_once("common_params_fit_impl:")?
                .1
                .trim()
                .strip_prefix("- ")
        });
        let (device, size) = rows.next()?.rsplit_once("): ")?;
        if rows.next().is_some()
            || startup
                .lines()
                .filter_map(|s| s.split_once("n_part="))
                .any(|(_, v)| !v.trim().starts_with("0,"))
        {
            return None;
        }
        let (layers, size) = size.split_once(" layers,")?;
        let (used, spare) = size.split_once(" MiB used,")?;
        let headroom = spare
            .trim()
            .strip_suffix(" MiB free")
            .and_then(|v| v.parse().ok());
        let layers = layers.parse().ok()?;
        let (_, actual) = log.split_once("load_tensors: offloaded ")?;
        let (count, total) = actual.split_once(" layers to GPU")?.0.split_once('/')?;
        if layers == 0
            || count.parse::<u32>().ok()? != layers
            || layers >= total.parse::<u32>().ok()?
        {
            return None;
        }
        Some(Self {
            key,
            device: format!("{device})"),
            layers,
            used: used.trim().parse().ok()?,
            headroom,
        })
    }

    fn valid_layers(&self, devices: &str, reserve: u32) -> Option<u32> {
        let (id, name) = self.device.split_once(" (")?;
        let prefix = format!("{id}: {} (", name.strip_suffix(')')?);
        let line = devices
            .lines()
            .find_map(|s| s.trim().strip_prefix(&prefix))?;
        let free = line
            .split_once(" MiB, ")?
            .1
            .strip_suffix(" MiB free)")?
            .parse::<u32>()
            .ok()?;
        // Account for probe overhead and refit if there is room for more layers.
        let margin = free.checked_sub(self.used)?;
        // A successful fit on a small GPU can leave less than an extra
        // 52 MiB. Never accept less than the configured reserve, and keep
        // at least 16 MiB probe slack. Old entries use the original margin.
        let min = self
            .headroom
            .unwrap_or(reserve + 52)
            .clamp(reserve + 16, reserve + 52);
        let range = min..=reserve + 512;
        (self.used > 0 && (1..=1024).contains(&self.layers) && range.contains(&margin))
            .then_some(self.layers)
    }
}

// Sum the actual KV buffers across CPU and devices. Ignore recurrent state,
// output and compute buffers, which have different scaling rules.
fn kv_allocation(log: &str) -> Option<u64> {
    let mut total = 0u64;
    for line in log.lines().filter(|l| l.contains("llama_kv_cache:")) {
        let Some((_, size)) = line.split_once("KV buffer size =") else { continue };
        let mib = size.trim().strip_suffix(" MiB")?.trim().parse::<f64>().ok()?;
        if !(0.0..=1_048_576.0).contains(&mib) { return None; }
        total = total.checked_add((mib * 1048576.0).round() as u64)?;
    }
    (total > 0).then_some(total)
}

impl ManagedLlama {
    fn context_retry_file(&self) -> PathBuf {
        self.profile.join("llama-context-fallback.json")
    }

    pub(super) fn context_retry_cap(&self, devices: Option<&str>, host: Option<vera_core::context_capacity::HostMemory>, gpu: Option<u64>) -> Option<usize> {
        // A small feedback record avoids repeating an allocation failure on
        // every launch. A changed memory bucket, runtime, model or user profile
        // invalidates it; it never raises the plan.
        let mut hash = DefaultHasher::new();
        self.context_window().hash(&mut hash);
        self.engine_label().hash(&mut hash);
        self.economy_context.hash(&mut hash);
        self.cache_limits().hash(&mut hash);
        for pair in self.args.windows(2) {
            if pair[0] != "--port" { pair[1].hash(&mut hash); }
        }
        for path in [self.weights.as_path(), self.exe()] {
            path.hash(&mut hash);
            let meta=path.metadata().ok()?;
            meta.len().hash(&mut hash);
            meta.modified().ok()?.hash(&mut hash);
        }
        self.projector_on_gpu.hash(&mut hash);
        if let Some(path)=&self.projector {
            path.hash(&mut hash);
            let meta=path.metadata().ok()?;
            meta.len().hash(&mut hash);
            meta.modified().ok()?.hash(&mut hash);
        }
        // Bucket dynamic memory in 1 GiB bands, while keeping the adapter name.
        const GIB: u64=1024*1024*1024;
        let host=host?;
        (host.physical/GIB).hash(&mut hash);
        (host.commit/GIB).hash(&mut hash);
        gpu.map(|n|n/GIB).hash(&mut hash);
        for line in devices.unwrap_or("").lines() {
            line.rsplit_once(" MiB, ").map_or(line,|(id,_)|id).hash(&mut hash);
        }
        let key=hash.finish();
        *self.context_fallback_key.lock().unwrap()=Some(key);
        let file=File::open(self.context_retry_file()).ok()?;
        if file.metadata().ok()?.len()>1024 {return None;}
        let record: (u64,usize)=serde_json::from_reader(file.take(1024)).ok()?;
        (record.0==key && [1024,2048,4096,8192,16384,32768,65536].contains(&record.1)
            && record.1<self.context_window()).then_some(record.1)
    }

    pub(super) fn remember_context_retry_cap(&self) {
        if !self.context_retry_used.load(std::sync::atomic::Ordering::Acquire) { return; }
        let Some(key)=*self.context_fallback_key.lock().unwrap() else {return;};
        let file=self.context_retry_file();
        let save=|| -> Option<()> {
            let mut temp=tempfile::NamedTempFile::new_in(file.parent()?).ok()?;
            serde_json::to_writer(&mut temp,&(key,self.context_window())).ok()?;
            temp.flush().ok()?;
            temp.persist(file).ok()?;
            Some(())
        };
        let _=save();
    }

    pub(super) fn fit_file(&self) -> PathBuf {
        self.profile.join("llama-fit.json")
    }

    fn fit_key(&self, compact_reserve: bool) -> Option<u64> {
        self.profile_key(Some((self.context_window(), compact_reserve)))
    }

    fn profile_key(&self, placement: Option<(usize, bool)>) -> Option<u64> {
        if self.projector.is_some()
            || self.weights.file_name()?.to_string_lossy().contains("-of-")
            || !self
                .args
                .windows(2)
                .any(|p| p == ["--n-gpu-layers", "auto"])
        {
            return None;
        }
        let mut hash = DefaultHasher::new();
        self.cache_limits().hash(&mut hash);
        // Context is chosen before fit lookup. Do not reuse the placement
        // fitted for a different KV size or a startup memory fallback.
        if let Some((window, compact)) = placement {
            window.hash(&mut hash);
            if compact { "adaptive-v1".hash(&mut hash); }
        } else {
            self.engine_label().hash(&mut hash);
        }
        for path in [self.weights.as_path(), self.exe()] {
            path.hash(&mut hash);
            let meta = path.metadata().ok()?;
            meta.len().hash(&mut hash);
            meta.modified().ok()?.hash(&mut hash);
        }
        for pair in self.args.windows(2) {
            if pair[0] != "--port" && (placement.is_some() || pair[0] != "--ctx-size") {
                pair[1].hash(&mut hash);
            }
        }
        Some(hash.finish())
    }

    pub(super) fn needs_full_window(&self, fits: &Fits) -> bool {
        self.capacity.sliding_kv.is_some() && self.profile_key(None).is_some_and(|key|
            fits.full_window.contains(&key))
    }

    pub(super) fn fit_budget(&self, memory: Option<&DeviceMemory>, fits: &Fits) -> FitBudget {
        let Some(memory) = memory.filter(|m| self.auto_text && m.eligible(self.capacity.weight_bytes)) else {
            return FitBudget::Standard;
        };
        // Use the requested context before auto planning: the selected window can
        // change with pressure and must not feed back into its own input.
        let Some(key) = self.fit_key(true) else { return FitBudget::Standard };
        let mut hash = DefaultHasher::new();
        (key, self.engine_label(), self.auto_context, memory.adapters).hash(&mut hash);
        let profile = hash.finish();
        FitBudget::Text { profile, target: memory.target(fits.adjustment(profile)) }
    }

    pub(super) fn placement(&self, devices: Option<&str>, budget: FitBudget, fits: &Fits) -> Option<u32> {
        let devices = devices?;
        let key = self.fit_key(budget.adaptive())?;
        let cached = fits.entries.iter().find(|f| f.key == key);
        let layers = cached.and_then(|fit| fit.valid_layers(devices, budget.reserve()));
        if layers.is_none() {
            vera_core::perf::mark(
                if cached.is_some() { "fit_gpu_or_headroom_changed" } else { "fit_no_matching_profile" },
                0, None,
            );
        }
        layers
    }

    fn startup_log(&self) -> Option<String> {
        let mut log = String::new();
        File::open(self.profile.join("logs/llama-server.rust.log")).ok()?
            .take(super::MAX_LOG_BYTES as u64).read_to_string(&mut log).ok()?;
        Some(log)
    }

    pub(super) fn forget_fit(&self, budget: FitBudget, exited: bool) -> Option<()> {
        let key = self.fit_key(budget.adaptive())?;
        let path = self.fit_file();
        let mut fits = Fits::load(&path);
        fits.remove(key);
        if let FitBudget::Text { profile, .. } = budget {
            if exited && self.startup_log().is_some_and(|log| gpu_memory_error(&log)) {
                fits.observe(profile, false);
            }
        }
        fits.save(&path)
    }

    pub(super) fn remember_fit(&self, budget: FitBudget, cached: bool) -> Option<()> {
        let key = self.fit_key(budget.adaptive())?;
        let path = self.fit_file();
        let mut fits = Fits::load(&path);
        let changed = match budget {
            FitBudget::Text { profile, .. } => fits.observe(profile, true),
            _ => false,
        };
        if cached {
            return changed.then(|| fits.save(&path)).flatten();
        }
        let log = self.startup_log()?;
        let fit = Fit::parse(key, &log);
        let oversized = self.capacity.sliding_kv.is_some()
            && self.capacity.kv_bytes(self.context_window(), self.q8_cache)
                .zip(kv_allocation(&log))
                .is_some_and(|(expected, actual)| actual > expected.saturating_add(1024 * 1024));
        if fit.is_none() && !oversized && !changed { return None; }
        if oversized {
            let id = self.profile_key(None)?;
            fits.full_window.retain(|v| *v != id);
            fits.full_window.insert(0, id);
            fits.full_window.truncate(MAX_FITS);
        }
        if let Some(fit) = fit { fits.put(fit); }
        fits.save(&path)
    }
}

// A single fit target must also be safe on the tightest adapter.
// Hash device identities and capacities, never their changing free memory.
pub(super) struct DeviceMemory {
    pub(super) free: u32,
    total: u32,
    adapters: u64,
}

impl DeviceMemory {
    pub(super) fn parse(devices: &str) -> Option<Self> {
        let mut hash = DefaultHasher::new();
        let mut limiting = None;
        for line in devices.lines().map(str::trim).filter(|s| !s.is_empty() && *s != "Available devices:") {
            let (name, sizes) = line.rsplit_once(" (")?;
            let (total, free) = sizes.strip_suffix(" MiB free)")?.split_once(" MiB, ")?;
            let total = total.parse::<u32>().ok()?;
            let free = free.parse::<u32>().ok()?;
            if total == 0 || free > total || !name.contains(": ") { return None; }
            (name, total).hash(&mut hash);
            let candidate = (free, std::cmp::Reverse(total));
            limiting = Some(limiting.map_or(candidate, |old| candidate.min(old)));
        }
        let (free, std::cmp::Reverse(total)) = limiting?;
        Some(Self { free, total, adapters: hash.finish() })
    }

    fn eligible(&self, bytes: u64) -> bool {
        bytes > 0 && u64::from(self.free) >= super::MIN_TEXT_FREE_MIB
    }

    fn target(&self, adjustment: i32) -> u32 {
        // Keep the desktop margin bounded on large cards. Round up in 64 MiB
        // steps so a few MiB of noise rarely change a placement.
        let base = (self.total / 16).clamp(256, 512);
        let pressure = ((self.total - self.free) / 8).min(256);
        (base + pressure + 64).next_multiple_of(64).saturating_add_signed(adjustment)
            .clamp(256, super::RETRY_RESERVE_MIB)
    }
}

fn gpu_memory_error(log: &str) -> bool {
    log.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        line.contains("error_out_of_device_memory") || line.contains("cuda_error_out_of_memory")
            || (["cuda", "vulkan", "device memory", "vram"].iter().any(|k| line.contains(k))
                && !line.contains("host") && super::startup_memory_error(&line))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const LOG: &str = "common_params_fit_impl:   - Vulkan1 (GPU (R)): 23 layers,   2246 MiB used,   1069 MiB free\ncommon_fit_params: successfully fit params to free device memory\nload_tensors: offloaded 23/33 layers to GPU";

    #[test]
    fn sums_only_observed_kv_buffers() {
        let log = "llama_kv_cache: CPU KV buffer size = 96.00 MiB\nllama_kv_cache: GPU KV buffer size =  32.50 MiB\nllama_memory_recurrent: CPU RS buffer size = 32 MiB";
        assert_eq!(kv_allocation(log), Some(128 * 1048576 + 524288));
        assert_eq!(kv_allocation(""), None);
        assert_eq!(kv_allocation(&log.replace("32.50", "NaN")), None);
    }

    #[test]
    fn bounded_cache_migrates_replaces_and_discards_one_key() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("fits.json");
        std::fs::write(&file, r#"{"key":1,"device":"GPU","layers":5,"used":100}"#).unwrap();
        let mut fits = Fits::load(&file);
        assert_eq!(fits.entries.len(), 1);
        for id in 2..12 {
            fits.put(Fit::parse(id, LOG).unwrap());
        }
        fits.put(Fit::parse(9, LOG).unwrap());
        fits.remove(8);
        fits.save(&file).unwrap();
        let keys: Vec<_> = Fits::load(&file).entries.iter().map(|f| f.key).collect();
        assert_eq!(keys, vec![9, 11, 10, 7, 6, 5, 4]);
        std::fs::write(&file, vec![b' '; MAX_CACHE_BYTES as usize + 1]).unwrap();
        assert!(Fits::load(&file).entries.is_empty());
    }

    #[test]
    fn small_measured_headroom_must_still_cover_the_reserve() {
        let fit = Fit::parse(9, &LOG.replace("1069 MiB free", "1049 MiB free")).unwrap();
        let gpu = |n| format!("Vulkan1: GPU (R) (3962 MiB, {n} MiB free)");
        assert_eq!(fit.valid_layers(&gpu(2246 + 1049), 1024), Some(23));
        assert_eq!(fit.valid_layers(&gpu(2246 + 1030), 1024), None);
    }

    #[test]
    fn text_budget_checks_all_devices_and_reserves_headroom() {
        let gpu = "Available devices:\n  Vulkan1: GPU (3962 MiB, 3367 MiB free)";
        let mem = DeviceMemory::parse(gpu).unwrap();
        assert!(mem.eligible(2707513696));
        assert!(mem.eligible(6975878560));
        assert!(!mem.eligible(0));
        assert!(!DeviceMemory::parse(&format!("{gpu}\nVulkan2: Other (2048 MiB, 1200 MiB free)")).unwrap().eligible(1));
        for bad in ["", "unknown", "GPU: Card (1024 MiB, 2048 MiB free)"] {
            assert!(DeviceMemory::parse(bad).is_none());
        }
    }

    #[test]
    fn adaptive_target_tracks_pressure_and_bounded_startup_history() {
        let card = |n, free| DeviceMemory::parse(&format!("CUDA0: GPU (R) ({n} MiB, {free} MiB free)")).unwrap();
        let idle = card(4096, 3584);
        let busy = card(4096, 2048);
        assert_eq!(idle.adapters, busy.adapters);
        assert_ne!(idle.adapters, card(8192, 3584).adapters);
        assert_eq!(idle.target(0), 384);
        assert!(busy.target(0) > idle.target(0));
        assert!(card(16384, 15000).target(0) > idle.target(0));
        let mut fits = Fits::default();
        assert!(fits.observe(1, true));
        assert_eq!(idle.target(fits.adjustment(1)), 320);
        assert!(!fits.observe(1, true));
        assert!(fits.observe(1, false));
        assert_eq!(idle.target(fits.adjustment(1)), 512);
        assert_eq!(fits.adjustment(2), 0);
        for _ in 0..10 { fits.observe(1, false); }
        assert_eq!(card(32768, 4096).target(fits.adjustment(1)), 1024);
        for _ in 0..10 { fits.observe(1, true); }
        assert_eq!(fits.adjustment(1), -64);
        assert!(gpu_memory_error("cudaMalloc failed: out of memory"));
        assert!(gpu_memory_error("VK_ERROR_OUT_OF_DEVICE_MEMORY"));
        assert!(!gpu_memory_error("CUDA0: GPU\nfailed to allocate buffer on CPU"));
        assert!(!gpu_memory_error("VK_ERROR_OUT_OF_HOST_MEMORY"));
    }

    #[test]
    fn only_reuse_with_matching_gpu_and_enough_free_memory() {
        let fit = Fit::parse(1, LOG).unwrap();
        let devices = "  Vulkan1: GPU (R) (3962 MiB, 3367 MiB free)";
        assert_eq!(fit.valid_layers(devices, 1024), Some(23));
        assert_eq!(
            fit.valid_layers(&devices.replace("3367", "3326"), 1024),
            Some(23)
        );
        let text = 384;
        assert_eq!(
            fit.valid_layers(&devices.replace("3367", &(2246 + text + 54).to_string()), text),
            Some(23)
        );
        assert_eq!(
            fit.valid_layers(&devices.replace("3367", &(2246 + text + 14).to_string()), text),
            None
        );
        for other in ["3200", "3300", "3900", "unknown"] {
            assert_eq!(
                fit.valid_layers(&devices.replace("3367", other), 1024),
                None
            );
        }
        assert_eq!(
            fit.valid_layers(&devices.replace("GPU", "Other"), 1024),
            None
        );
        assert!(Fit::parse(1, &LOG.replace("23/33", "23/23")).is_none());
        assert!(Fit::parse(1, &LOG.replace("successfully", "failed")).is_none());
        assert!(Fit::parse(1, &format!("common_params_fit_impl: - Vulkan0 (GPU): 2 layers, 100 MiB used, 1000 MiB free\n{LOG}")).is_none());
    }
}
