//! Reuse only a successful, partial, single-GPU fit. Unknown log formats
//! and unavailable memory readings always fall back to llama.cpp's auto mode.
use super::ManagedLlama;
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
struct Fits {
    entries: Vec<Fit>,
    #[serde(default)]
    full_window: Vec<u64>,
}

impl Fits {
    fn load(path: &std::path::Path) -> Self {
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
                Disk::Current(v) if v.entries.len() <= MAX_FITS && v.full_window.len() <= MAX_FITS => Some(v),
                Disk::Legacy(fit) => Some(Self { entries: vec![fit], ..Self::default() }),
                _ => None,
            }
        };
        read().unwrap_or_default()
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
        self.checkpoints.hash(&mut hash);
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
        self.checkpoints.hash(&mut hash);
        // Context is chosen before fit lookup. Do not reuse the placement
        // fitted for a different KV size or a startup memory fallback.
        if let Some((window, compact)) = placement {
            window.hash(&mut hash);
            if compact { super::TEXT_RESERVE_MIB.hash(&mut hash); }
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

    pub(super) fn needs_full_window(&self) -> bool {
        self.capacity.sliding_kv.is_some() && self.profile_key(None).is_some_and(|key|
            Fits::load(&self.fit_file()).full_window.contains(&key))
    }

    pub(super) fn placement(&self, devices: Option<&str>, reserve: u32) -> (Option<u32>, bool) {
        if self.projector.is_some() {
            return (None, false);
        }
        let Some(devices) = devices else {
            return (None, false);
        };
        let compact = reserve == super::TEXT_RESERVE_MIB;
        let cached = self.cached_fit(compact);
        let layers = cached
            .as_ref()
            .and_then(|fit| fit.valid_layers(devices, reserve));
        if layers.is_none() {
            vera_core::perf::mark(
                if cached.is_some() {
                    "fit_gpu_or_headroom_changed"
                } else {
                    "fit_no_matching_profile"
                },
                0,
                None,
            );
        }
        (layers, compact)
    }

    fn cached_fit(&self, compact: bool) -> Option<Fit> {
        let key = self.fit_key(compact)?;
        Fits::load(&self.fit_file())
            .entries
            .into_iter()
            .find(|f| f.key == key)
    }

    pub(super) fn forget_fit(&self, compact: bool) -> Option<()> {
        let key = self.fit_key(compact)?;
        let path = self.fit_file();
        let mut fits = Fits::load(&path);
        fits.remove(key);
        fits.save(&path)
    }

    pub(super) fn remember_fit(&self, compact: bool) -> Option<()> {
        let key = self.fit_key(compact)?;
        let mut log = String::new();
        File::open(self.profile.join("logs/llama-server.rust.log"))
            .ok()?
            .take(super::MAX_LOG_BYTES as u64)
            .read_to_string(&mut log)
            .ok()?;
        let fit = Fit::parse(key, &log);
        let oversized = self.capacity.sliding_kv.is_some()
            && self.capacity.kv_bytes(self.context_window(), self.q8_cache)
                .zip(kv_allocation(&log))
                .is_some_and(|(expected, actual)| actual > expected.saturating_add(1024 * 1024));
        if fit.is_none() && !oversized { return None; }
        let path = self.fit_file();
        let mut fits = Fits::load(&path);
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

// Auto placement may select a different adapter than the first listed one.
// Check each candidate separately. Never add shared and dedicated budgets.
pub(super) fn minimum_free_mib(devices: &str) -> Option<u64> {
    let mut minimum = None;
    for line in devices
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Available devices:")
    {
        let free = line
            .rsplit_once(" MiB, ")
            .and_then(|(_, s)| s.strip_suffix(" MiB free)"))
            .and_then(|s| s.parse::<u64>().ok())?;
        minimum = Some(free.min(minimum.unwrap_or(free)));
    }
    minimum
}

pub(super) fn fits_text_budget(free_mib: u64, bytes: u64) -> bool {
    // llama.cpp selects whole layers after pricing KV and compute buffers.
    // Partial fits benefit from the same headroom as fully resident models.
    bytes > 0 && free_mib >= 4 * u64::from(super::TEXT_RESERVE_MIB)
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
        let free = minimum_free_mib(gpu).unwrap();
        assert!(fits_text_budget(free, 2707513696));
        assert!(fits_text_budget(free, 6975878560));
        assert!(!fits_text_budget(free, 0));
        assert!(!fits_text_budget(
            minimum_free_mib(&format!("{gpu}\nVulkan2: Other (2048 MiB, 1200 MiB free)")).unwrap(),
            2707513696
        ));
        assert_eq!(minimum_free_mib(""), None);
        assert_eq!(minimum_free_mib("unknown"), None);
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
        let text = super::super::TEXT_RESERVE_MIB;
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
