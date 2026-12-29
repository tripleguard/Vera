//! Learn from ordinary server timings. No warm-up inference or model switch in a session.
use super::{Engine, ManagedLlama};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Write},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone)]
pub(super) struct Profile {
    file: PathBuf,
    key: u64,
}

#[derive(Default, Serialize, Deserialize, Clone, Copy)]
struct Sample {
    // Milliseconds per token. Zero means no comparable measurements yet.
    decode: f64,
    prefill: f64,
    failed_until: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Record {
    key: u64,
    vulkan: Sample,
    cuda: Sample,
    prefer_cuda: Option<bool>,
    #[serde(default)]
    input_per_output: f64,
}

impl Record {
    fn choose(&self, now: u64) -> Engine {
        let (v, c) = (self.vulkan, self.cuda);
        if c.failed_until > now {
            return Engine::Vulkan;
        }
        if v.failed_until > now {
            return Engine::Cuda;
        }
        if v.decode <= 0.0 {
            return Engine::Vulkan;
        }
        if c.decode <= 0.0 {
            return Engine::Cuda;
        }
        // Normalize to the same workload. Ignore prefill if either sample was cached.
        let ratio = if v.prefill > 0.0 && c.prefill > 0.0 {
            self.input_per_output.clamp(0.0, 128.0)
        } else {
            0.0
        };
        let cost = |s: Sample| s.decode + ratio * s.prefill;
        let threshold = match self.prefer_cuda {
            None => 0.95,
            Some(true) => 1.10,
            Some(false) => 0.90,
        };
        if cost(c) < cost(v) * threshold {
            Engine::Cuda
        } else {
            Engine::Vulkan
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Profile {
    pub(super) fn new(runtime: &ManagedLlama, adapters: &str) -> Option<Self> {
        let mut h = DefaultHasher::new();
        for path in [
            &runtime.weights,
            &runtime.executable,
            runtime.cuda.as_ref()?,
        ]
        .into_iter()
        .chain(runtime.projector.iter())
        {
            let meta = path.metadata().ok()?;
            (path, meta.len(), meta.modified().ok()?).hash(&mut h);
        }
        for args in runtime.args.windows(2) {
            if args[0] != "--port" {
                args[1].hash(&mut h);
            }
        }
        (
            runtime.auto_context,
            runtime.cache_limits(),
            runtime.projector_on_gpu,
        )
            .hash(&mut h);
        for line in adapters.lines() {
            line.rsplit_once(" MiB, ")
                .map_or(line, |(name, _)| name)
                .hash(&mut h);
        }
        Some(Self {
            key: h.finish(),
            file: runtime.profile.join("llama-engines.json"),
        })
    }

    fn load(&self) -> Vec<Record> {
        File::open(&self.file)
            .ok()
            .and_then(|f| serde_json::from_reader::<_, Vec<Record>>(f.take(16384)).ok())
            .filter(|r| r.len() <= 8)
            .unwrap_or_default()
    }

    pub(super) fn choose(&self) -> Engine {
        self.load()
            .iter()
            .find(|r| r.key == self.key)
            .map_or(Engine::Vulkan, |r| r.choose(now()))
    }

    pub(super) fn record(&self, engine: Engine, timing: Option<(f64, f64, f64)>) -> Option<()> {
        let mut all = self.load();
        let mut r = all
            .iter()
            .position(|r| r.key == self.key)
            .map(|i| all.remove(i))
            .unwrap_or(Record {
                key: self.key,
                ..Default::default()
            });
        let s = match engine {
            Engine::Cuda => &mut r.cuda,
            Engine::Vulkan => &mut r.vulkan,
            _ => return None,
        };
        if let Some((decode, prefill, ratio)) = timing {
            let update = |old: f64, new: f64| {
                if old > 0.0 {
                    old * 0.7 + new * 0.3
                } else {
                    new
                }
            };
            s.decode = update(s.decode, decode);
            if prefill > 0.0 {
                s.prefill = update(s.prefill, prefill);
            }
            s.failed_until = 0;
            r.input_per_output = update(r.input_per_output, ratio.clamp(0.0, 128.0));
            if r.cuda.decode > 0.0 && r.vulkan.decode > 0.0 {
                r.prefer_cuda = Some(r.choose(now()) == Engine::Cuda);
            }
        } else {
            s.failed_until = now() + 86400;
        }
        all.insert(0, r);
        all.truncate(8);
        let mut tmp = tempfile::NamedTempFile::new_in(self.file.parent()?).ok()?;
        serde_json::to_writer(&mut tmp, &all).ok()?;
        tmp.flush().ok()?;
        tmp.persist(&self.file).ok()?;
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Timings {
    line: Vec<u8>,
    prompt: (f64, u64),
    decode: (f64, u64),
}

impl Timings {
    // Bound even unterminated log lines. Never store prompt or response text on disk.
    pub(super) fn feed(&mut self, chunk: &[u8]) -> Option<(f64, f64, f64)> {
        for part in chunk.split_inclusive(|&b| b == b'\n') {
            if self.line.len() + part.len() <= 1024 {
                self.line.extend_from_slice(part);
            } else {
                self.line.resize(1025, 0);
            }
            if !part.ends_with(b"\n") {
                continue;
            }
            if let Ok(line) = std::str::from_utf8(&self.line) {
                if let Some((prefix, values)) = line.split_once("eval time =") {
                    let mut fields = values.split_whitespace();
                    let ms = fields.next().and_then(|n| n.parse::<f64>().ok());
                    let tokens = fields.nth(2).and_then(|n| n.parse::<u64>().ok());
                    if let (Some(ms), Some(n @ 1..=1048576)) = (ms, tokens) {
                        let prompt = prefix.ends_with("prompt ");
                        if prefix.contains("print_timing")
                            && (0.0..=3600000.0).contains(&ms)
                            && ms > 0.0
                            && n >= if prompt { 64 } else { 8 }
                        {
                            let counter = if prompt {
                                &mut self.prompt
                            } else {
                                &mut self.decode
                            };
                            counter.0 += ms;
                            counter.1 += n;
                        }
                    }
                }
            }
            self.line.clear();
            if self.decode.1 >= 128 {
                return Some((
                    self.decode.0 / self.decode.1 as f64,
                    self.prompt.0 / self.prompt.1.max(1) as f64,
                    self.prompt.1 as f64 / self.decode.1 as f64,
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_launches_only_and_stable_selection() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile {
            file: dir.path().join("engines.json"),
            key: 1,
        };
        assert_eq!(p.choose(), Engine::Vulkan);
        p.record(Engine::Vulkan, Some((20., 2., 4.))).unwrap();
        assert_eq!(p.choose(), Engine::Cuda);
        p.record(Engine::Cuda, Some((19., 2., 4.))).unwrap();
        assert_eq!(p.choose(), Engine::Vulkan);
        p.record(Engine::Cuda, Some((5., 1., 4.))).unwrap();
        assert_eq!(p.choose(), Engine::Cuda);
        p.record(Engine::Cuda, None).unwrap();
        assert_eq!(p.choose(), Engine::Vulkan);
        assert_eq!(p.load()[0].choose(now() + 86401), Engine::Cuda);
        let other = Profile { key: 2, ..p };
        assert_eq!(other.choose(), Engine::Vulkan);
    }

    #[test]
    fn changing_workload_can_change_preference_without_flapping() {
        let mut r = Record {
            vulkan: Sample {
                decode: 20.,
                prefill: 3.,
                failed_until: 0,
            },
            cuda: Sample {
                decode: 26.,
                prefill: 1.,
                failed_until: 0,
            },
            input_per_output: 1.,
            ..Default::default()
        };
        assert_eq!(r.choose(0), Engine::Vulkan);
        r.input_per_output = 10.;
        assert_eq!(r.choose(0), Engine::Cuda);
        r.prefer_cuda = Some(true);
        r.input_per_output = 3.;
        assert_eq!(r.choose(0), Engine::Cuda);
        r.input_per_output = 0.1;
        assert_eq!(r.choose(0), Engine::Vulkan);
    }

    #[test]
    fn split_timings_skip_cached_and_tiny_samples() {
        let mut t = Timings::default();
        assert!(t.feed(b"slot print_timing: prompt eval time = 100 ms / 1 tokens\nslot print_timing: prompt eval time = 200 ms / 100 tokens\nslot print_timing: eval ti").is_none());
        assert_eq!(
            t.feed(b"me = 2560.00 ms / 128 tokens\n"),
            Some((20., 2., 100. / 128.))
        );
    }
}
