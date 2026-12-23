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

#[derive(Serialize, Deserialize)]
struct Fit {
    key: u64,
    device: String,
    layers: u32,
    used: u32,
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
        let (used, _) = size.split_once(" MiB used,")?;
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
        let range = reserve + 52..=reserve + 512;
        (self.used > 0 && (1..=1024).contains(&self.layers) && range.contains(&margin))
            .then_some(self.layers)
    }
}

impl ManagedLlama {
    pub(super) fn fit_file(&self) -> PathBuf {
        self.profile.join("llama-fit.json")
    }

    fn fit_key(&self, compact_reserve: bool) -> Option<u64> {
        if self.projector.is_some()
            || !self
                .args
                .windows(2)
                .any(|p| p == ["--n-gpu-layers", "auto"])
        {
            return None;
        }
        let mut hash = DefaultHasher::new();
        if compact_reserve {
            super::TEXT_RESERVE_MIB.hash(&mut hash);
        }
        for path in [self.weights.as_path(), self.exe()] {
            path.hash(&mut hash);
            let meta = path.metadata().ok()?;
            meta.len().hash(&mut hash);
            meta.modified().ok()?.hash(&mut hash);
        }
        for pair in self.args.windows(2) {
            if pair[0] != "--port" {
                pair[1].hash(&mut hash);
            }
        }
        Some(hash.finish())
    }

    pub(super) fn placement(&self, devices: Option<&str>) -> (Option<u32>, bool) {
        if self.projector.is_some() {
            return (None, false);
        }
        let Some(devices) = devices else {
            return (None, false);
        };
        let compact = self.auto_text
            && !self
                .weights
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .contains("-of-")
            && self
                .weights
                .metadata()
                .is_ok_and(|m| fits_text_budget(devices, m.len()));
        let reserve = if compact {
            super::TEXT_RESERVE_MIB
        } else {
            1024
        };
        let layers = self
            .cached_fit(compact)
            .and_then(|fit| fit.valid_layers(devices, reserve));
        (layers, compact)
    }

    fn cached_fit(&self, compact: bool) -> Option<Fit> {
        let key = self.fit_key(compact)?;
        let fit: Fit =
            serde_json::from_reader(File::open(self.fit_file()).ok()?.take(2048)).ok()?;
        (fit.key == key).then_some(fit)
    }

    pub(super) fn remember_fit(&self, compact: bool) -> Option<()> {
        let key = self.fit_key(compact)?;
        let mut log = String::new();
        File::open(self.profile.join("logs/llama-server.rust.log"))
            .ok()?
            .take(super::MAX_LOG_BYTES as u64)
            .read_to_string(&mut log)
            .ok()?;
        let fit = Fit::parse(key, &log)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.profile).ok()?;
        serde_json::to_writer(&mut temp, &fit).ok()?;
        temp.flush().ok()?;
        temp.persist(self.fit_file()).ok()?;
        Some(())
    }
}

// Auto placement may select a different adapter than the first listed one.
// Require enough room on each candidate, and keep the standard reserve for
// CPU-heavy models and unknown device formats.
fn fits_text_budget(devices: &str, bytes: u64) -> bool {
    let required = bytes.div_ceil(1024 * 1024) + u64::from(super::TEXT_RESERVE_MIB);
    let mut found = false;
    for line in devices
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "Available devices:")
    {
        let Some(free) = line
            .rsplit_once(" MiB, ")
            .and_then(|(_, s)| s.strip_suffix(" MiB free)"))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return false;
        };
        if free < required {
            return false;
        }
        found = true;
    }
    found && bytes > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    const LOG: &str = "common_params_fit_impl:   - Vulkan1 (GPU (R)): 23 layers,   2246 MiB used,   1069 MiB free\ncommon_fit_params: successfully fit params to free device memory\nload_tensors: offloaded 23/33 layers to GPU";

    #[test]
    fn text_budget_checks_all_devices_and_reserves_headroom() {
        let gpu = "Available devices:\n  Vulkan1: GPU (3962 MiB, 3367 MiB free)";
        assert!(fits_text_budget(gpu, 2707513696));
        assert!(!fits_text_budget(gpu, 6975878560));
        assert!(!fits_text_budget(
            &format!("{gpu}\nVulkan2: Other (2048 MiB, 1200 MiB free)"),
            2707513696
        ));
        assert!(!fits_text_budget("", 1));
        assert!(!fits_text_budget("unknown", 1));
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
            fit.valid_layers(&devices.replace("3367", "2940"), text),
            Some(23)
        );
        assert_eq!(
            fit.valid_layers(&devices.replace("3367", "2900"), text),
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
