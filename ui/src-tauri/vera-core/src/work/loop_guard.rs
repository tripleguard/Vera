//! Model-independent detection of repeated, unchanged task strategies.
//! Keep only bounded, task-local fingerprints. Do not persist or expose them.
use crate::{Language, Tool, ToolResult};
use serde_json::Value;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
};

const HISTORY: usize = 12;
const MAX_PERIOD: usize = 4;
const HASH_BYTES: usize = 128 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hint {
    None,
    Mkdir,
    Write,
    Inspect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    tool: Tool,
    args: u64,
    result: u64,
    state: u64,
    failed: bool,
    poll: bool,
    hint: Hint,
}

struct Cycle {
    pattern: Vec<Stamp>,
    next: usize,
    delivered: bool,
    matched_after_warning: usize,
}

#[derive(Default)]
pub(crate) struct LoopGuard {
    history: VecDeque<Stamp>,
    cycle: Option<Cycle>,
}

pub(crate) struct Progress<'a> {
    pub plan: u64,
    pub files: u64,
    pub directories: u32,
    pub cwd: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CycleStop {
    pub period: usize,
    failed: bool,
}

impl CycleStop {
    pub fn notice(self, lang: Language) -> String {
        if lang.is_en() {
            format!(
                "Stopped: a {}-action cycle repeated after a warning without new verified {}. Work is incomplete.",
                self.period,
                if self.failed {
                    "results or error recovery"
                } else {
                    "results"
                }
            )
        } else {
            format!(
                "Остановилась: цикл из {} повторился после предупреждения без новых подтверждённых {}. Работа не завершена.",
                if self.period == 1 {
                    "одного действия".to_owned()
                } else {
                    format!("{} действий", self.period)
                },
                if self.failed {
                    "результатов или устранения ошибок"
                } else {
                    "результатов"
                }
            )
        }
    }
}

impl LoopGuard {
    pub(crate) fn reset(&mut self) {
        self.history.clear();
        self.cycle = None;
    }

    /// Called once per actually completed model-originated tool call. Engine
    /// batches are finite and have their existing independent verification.
    pub(crate) fn observe(
        &mut self,
        tool: Tool,
        args: &Value,
        result: &ToolResult,
        progress: Progress<'_>,
        engine_generated: bool,
    ) -> Option<CycleStop> {
        if engine_generated {
            self.reset();
            return None;
        }
        let Some(stamp) = Stamp::new(tool, args, result, progress) else {
            // Too large/deep to fingerprint safely: never infer equality from a prefix.
            self.reset();
            return None;
        };
        if let Some(mut cycle) = self.cycle.take() {
            if cycle.pattern[cycle.next] == stamp {
                cycle.next = (cycle.next + 1) % cycle.pattern.len();
                if cycle.delivered {
                    cycle.matched_after_warning += 1;
                    if cycle.matched_after_warning == cycle.pattern.len() {
                        return Some(CycleStop {
                            period: cycle.pattern.len(),
                            failed: cycle.pattern.iter().any(|s| s.failed),
                        });
                    }
                }
                self.cycle = Some(cycle);
            } else {
                // Different inputs, results, or verified state disarm this warning.
                // Keep bounded observations: AA inside AAB-AAB must not hide
                // the longer repeated strategy. Equality still requires both
                // complete trailing laps, including the changed observation.
            }
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(stamp);
        if self.cycle.is_none() {
            let n = self.history.len();
            for period in 1..=MAX_PERIOD.min(n / 2) {
                let first = n - 2 * period;
                let second = n - period;
                let same = (0..period).all(|i| self.history[first + i] == self.history[second + i]);
                if same && !self.history.iter().skip(second).all(|s| s.poll) {
                    self.cycle = Some(Cycle {
                        pattern: self.history.iter().skip(second).copied().collect(),
                        next: 0,
                        delivered: false,
                        matched_after_warning: 0,
                    });
                    break;
                }
            }
        }
        None
    }

    /// Arm only immediately before a real model request containing this
    /// warning. Prefetched calls in the same batch cannot ignore a warning.
    /// Suggest only tools actually offered in that next request.
    pub(crate) fn warning(&mut self, offered: &[Value], lang: Language) -> Option<&'static str> {
        let cycle = self.cycle.as_mut()?;
        if cycle.delivered || offered.is_empty() {
            return None;
        }
        let available = |name| offered.iter().any(|v| v["function"]["name"] == name);
        let has = |hint| cycle.pattern.iter().any(|s| s.hint == hint);
        cycle.delivered = true;
        Some(if has(Hint::Mkdir) && available("project_mkdir") {
            lang.pick("Цикл без прогресса. Используй project_mkdir для папки.",
                "Cycle without progress. Use project_mkdir to create the folder; do not repeat those calls.")
        } else if has(Hint::Write) && available("project_write") {
            lang.pick("Цикл без прогресса. Используй project_write для записи.",
                "Cycle without progress. Use project_write to edit files; do not repeat those calls.")
        } else if has(Hint::Inspect) && available("project_context") {
            lang.pick("Цикл без прогресса. Используй project_context или смени путь.",
                "Cycle without progress. Inspect the workspace with project_context or choose a different path.")
        } else {
            lang.pick("Цикл без прогресса. Смени способ или объясни, что мешает. Не повторяй прежние вызовы.",
                "Cycle without progress. Change strategy or explain the blocker. Do not repeat those calls.")
        })
    }
}

impl Stamp {
    fn new(tool: Tool, args: &Value, result: &ToolResult, progress: Progress<'_>) -> Option<Self> {
        let mut a = BoundedHash::new();
        // Exact normalized JSON objects; only canonicalize the validated
        // literal shell read grammar, not arbitrary executable commands.
        if tool == Tool::Shell && args.as_object().is_some_and(|o| o.len() == 1) {
            if let Some(command) = args["command"].as_str() {
                if let Some(key) = crate::tools::shell::read_stamp(command) {
                    0u8.hash(&mut a.hash);
                    key.hash(&mut a.hash);
                } else {
                    1u8.hash(&mut a.hash);
                    a.text(command.trim())?;
                }
            } else {
                a.value(args, 0)?;
            }
        } else {
            a.value(args, 0)?;
        }
        let mut r = BoundedHash::new();
        r.text(result.outcome)?;
        r.opt_text(result.error_code)?;
        result.started.hash(&mut r.hash);
        r.text(&result.message)?;
        r.opt_text(result.detail.as_deref())?;
        r.opt_text(result.reference.as_deref())?;
        let mut state = DefaultHasher::new();
        progress.plan.hash(&mut state);
        progress.files.hash(&mut state);
        progress.directories.hash(&mut state);
        progress.cwd.hash(&mut state);
        let poll = tool == Tool::Terminal && args["action"] == "status"
            || matches!(tool, Tool::Cpu | Tool::Schedule);
        let failed = result.outcome != "ok";
        let hint = if failed {
            hint(tool, args, result.error_code)
        } else {
            Hint::None
        };
        Some(Self {
            tool,
            args: a.hash.finish(),
            result: r.hash.finish(),
            state: state.finish(),
            failed,
            poll,
            hint,
        })
    }
}

fn hint(tool: Tool, args: &Value, code: Option<&str>) -> Hint {
    if tool == Tool::Shell
        && matches!(
            code,
            Some("invalid_command" | "repeated_call" | "project_input")
        )
    {
        let mut parts = args["command"].as_str().unwrap_or("").split_whitespace();
        let head = parts.next().unwrap_or("").to_ascii_lowercase();
        if matches!(head.as_str(), "mkdir" | "md")
            || head == "new-item" && parts.any(|p| p.eq_ignore_ascii_case("directory"))
        {
            return Hint::Mkdir;
        }
        if matches!(
            head.as_str(),
            "set-content" | "add-content" | "out-file" | "touch" | "new-item"
        ) {
            return Hint::Write;
        }
    }
    if matches!(
        code,
        Some(
            "file_missing"
                | "invalid_command"
                | "project_input"
                | "project_conflict"
                | "project_ambiguous"
                | "repeated_call"
        )
    ) {
        Hint::Inspect
    } else {
        Hint::None
    }
}

/// Full hash up to a strict ceiling. A too-large observation is a barrier,
/// not a truncated fingerprint that could hide meaningful middle changes.
struct BoundedHash {
    hash: DefaultHasher,
    left: usize,
}
impl BoundedHash {
    fn new() -> Self {
        Self {
            hash: DefaultHasher::new(),
            left: HASH_BYTES,
        }
    }
    fn charge(&mut self, n: usize) -> Option<()> {
        self.left = self.left.checked_sub(n)?;
        Some(())
    }
    fn text(&mut self, s: &str) -> Option<()> {
        self.charge(s.len() + 8)?;
        s.hash(&mut self.hash);
        Some(())
    }
    fn opt_text(&mut self, s: Option<&str>) -> Option<()> {
        s.is_some().hash(&mut self.hash);
        if let Some(value) = s {
            self.text(value)?;
        }
        Some(())
    }
    fn value(&mut self, v: &Value, depth: u8) -> Option<()> {
        if depth > 24 {
            return None;
        }
        self.charge(8)?;
        match v {
            Value::Null => 0u8.hash(&mut self.hash),
            Value::Bool(b) => {
                1u8.hash(&mut self.hash);
                b.hash(&mut self.hash);
            }
            Value::Number(n) => {
                2u8.hash(&mut self.hash);
                self.text(&n.to_string())?;
            }
            Value::String(s) => {
                3u8.hash(&mut self.hash);
                self.text(s)?;
            }
            Value::Array(arr) => {
                4u8.hash(&mut self.hash);
                arr.len().hash(&mut self.hash);
                for item in arr {
                    self.value(item, depth + 1)?;
                }
            }
            Value::Object(map) => {
                5u8.hash(&mut self.hash);
                map.len().hash(&mut self.hash);
                if map.len() > 1024 {
                    return None;
                }
                // serde_json's default map is sorted; explicitly sort so
                // preserve_order builds also produce identical signatures.
                let mut pairs = map.iter().collect::<Vec<_>>();
                pairs.sort_unstable_by(|a, b| a.0.cmp(b.0));
                for (key, item) in pairs {
                    self.text(key)?;
                    self.value(item, depth + 1)?;
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn progress<'a>(version: u64) -> Progress<'a> {
        Progress {
            plan: 0,
            files: version,
            directories: 0,
            cwd: ".",
        }
    }
    fn offered(names: &[&str]) -> Vec<Value> {
        names
            .iter()
            .map(|name| json!({"function":{"name":name}}))
            .collect()
    }
    fn call(g: &mut LoopGuard, i: usize, state: u64, failed: bool) -> Option<CycleStop> {
        let args = json!({"command":format!("Get-Content file{i}.txt")});
        let result = if failed {
            ToolResult::error("file_missing", "missing")
        } else {
            ToolResult::ok(format!("value {i}"))
        };
        g.observe(Tool::Shell, &args, &result, progress(state), false)
    }

    #[test]
    fn all_periods_warn_then_stop_only_on_another_identical_lap() {
        for period in 1..=4 {
            let mut g = LoopGuard::default();
            // Two complete laps: a failure alternating successful observations.
            for i in 0..2 * period {
                assert!(call(&mut g, i % period, 0, i % period == 0).is_none());
                if i + 1 < 2 * period {
                    assert!(g.cycle.is_none(), "period {period}, action {}", i + 1);
                }
            }
            // Further calls delivered in the same model batch are not ignoring a warning.
            for i in 0..period {
                assert!(call(&mut g, i, 0, i == 0).is_none())
            }
            assert!(
                g.warning(&offered(&["shell"]), Language::Ru)
                    .unwrap()
                    .contains("Цикл без прогресса")
            );
            assert!(g.warning(&offered(&["shell"]), Language::Ru).is_none());
            for i in 0..period {
                let stop = call(&mut g, i, 0, i == 0);
                if i + 1 == period {
                    assert_eq!(stop.unwrap().period, period);
                } else {
                    assert!(stop.is_none());
                }
            }
        }
    }

    #[test]
    fn a_short_repetition_cannot_mask_a_longer_period() {
        let mut g = LoopGuard::default();
        let mut longest = 0;
        let mut stopped = None;
        for (i, step) in [0, 0, 1, 0, 0, 1, 0, 0, 1].into_iter().enumerate() {
            stopped = call(&mut g, step, 0, step == 0);
            if let Some(end) = stopped {
                assert_eq!(i, 8);
                assert_eq!(end.period, 3);
                break;
            }
            if g.warning(&offered(&["shell"]), Language::En).is_some() {
                longest = longest.max(g.cycle.as_ref().unwrap().pattern.len());
            }
        }
        assert_eq!(longest, 3);
        assert_eq!(stopped.unwrap().period, 3);
    }

    #[test]
    fn successful_reads_and_cycles_involving_reversible_state_have_a_limit() {
        let mut g = LoopGuard::default();
        for _ in 0..2 {
            assert!(call(&mut g, 0, 0, false).is_none())
        }
        assert!(
            g.warning(&offered(&["shell"]), Language::En)
                .unwrap()
                .contains("Cycle without progress")
        );
        assert_eq!(call(&mut g, 0, 0, false).unwrap().period, 1);

        // State transitions A->B->A are not endless novelty; don't count
        // action counters or a monotone "something changed" bit as progress.
        let mut g = LoopGuard::default();
        for i in 0..4 {
            assert!(call(&mut g, i % 2, (i % 2) as u64, i % 2 == 0).is_none())
        }
        assert!(g.warning(&offered(&["shell"]), Language::Ru).is_some());
        assert!(call(&mut g, 0, 0, true).is_none());
        assert_eq!(call(&mut g, 1, 1, false).unwrap().period, 2);
    }

    #[test]
    fn changing_results_verified_revisions_and_distinct_arguments_are_not_cycles() {
        let mut g = LoopGuard::default();
        for version in 0..32 {
            assert!(call(&mut g, 0, version, false).is_none());
            assert!(g.warning(&offered(&["shell"]), Language::En).is_none());
        }
        let mut g = LoopGuard::default();
        for i in 0..32 {
            assert!(call(&mut g, i, 0, false).is_none())
        }
        assert!(g.warning(&offered(&["shell"]), Language::Ru).is_none());

        let mut g = LoopGuard::default();
        let a = json!({"command":"Get-Content a.txt"});
        for i in 0..32 {
            let mut r = ToolResult::ok("same label".into());
            r.detail = Some(format!("changing actual body {i}"));
            assert!(g.observe(Tool::Shell, &a, &r, progress(0), false).is_none());
        }
        assert!(g.warning(&offered(&["shell"]), Language::Ru).is_none());
        // A/B followed by A/C is not a repeated period.
        let mut g = LoopGuard::default();
        for i in [0, 1, 0, 2] {
            assert!(call(&mut g, i, 0, false).is_none());
        }
        assert!(g.warning(&offered(&["shell"]), Language::Ru).is_none());
    }

    #[test]
    fn canonical_args_and_safe_aliases_do_not_confuse_distinct_values() {
        let r = ToolResult::ok("same result".into());
        let x: Value = serde_json::from_str(r#"{"a":"one","b":[1,2]}"#).unwrap();
        let y: Value = serde_json::from_str(r#"{"b":[1,2],"a":"one"}"#).unwrap();
        assert_eq!(
            Stamp::new(Tool::Context, &x, &r, progress(0)),
            Stamp::new(Tool::Context, &y, &r, progress(0))
        );
        assert_ne!(
            Stamp::new(Tool::Context, &x, &r, progress(0)),
            Stamp::new(
                Tool::Context,
                &json!({"a":"one","b":[2,1]}),
                &r,
                progress(0)
            )
        );
        let old = json!({"command":"cat a.txt"});
        let new = json!({"command":"Get-Content -LiteralPath a.txt"});
        #[cfg(windows)]
        assert_eq!(
            Stamp::new(Tool::Shell, &old, &r, progress(0)),
            Stamp::new(Tool::Shell, &new, &r, progress(0))
        );
        let different = json!({"command":"cat A.txt"});
        assert_ne!(
            Stamp::new(Tool::Shell, &old, &r, progress(0)),
            Stamp::new(Tool::Shell, &different, &r, progress(0))
        );
        assert_ne!(
            Stamp::new(Tool::ExecShell, &old, &r, progress(0)),
            Stamp::new(Tool::ExecShell, &new, &r, progress(0))
        );
    }

    #[test]
    fn warnings_only_use_the_next_grant_and_reset_on_a_different_strategy() {
        let mut g = LoopGuard::default();
        let args = json!({"command":"mkdir subdir"});
        let failure = ToolResult::error("invalid_command", "not a read");
        for _ in 0..2 {
            assert!(
                g.observe(Tool::Shell, &args, &failure, progress(0), false)
                    .is_none()
            )
        }
        let message = g.warning(&offered(&["shell"]), Language::En).unwrap();
        assert!(!message.contains("project_mkdir"));
        assert!(
            g.observe(Tool::Shell, &args, &failure, progress(1), false)
                .is_none()
        );
        assert!(
            g.warning(&offered(&["project_mkdir"]), Language::En)
                .is_none()
        );
        assert!(
            g.observe(Tool::Shell, &args, &failure, progress(1), false)
                .is_none()
        );
        let message = g
            .warning(&offered(&["project_mkdir"]), Language::En)
            .unwrap();
        assert!(message.contains("project_mkdir"));
        assert!(!message.contains("subdir"));
        assert!(
            g.observe(Tool::Shell, &args, &failure, progress(2), true)
                .is_none()
        );
        assert!(g.warning(&offered(&["shell"]), Language::En).is_none());
        assert!(
            LoopGuard::default()
                .warning(&offered(&["shell"]), Language::Ru)
                .is_none()
        );
    }

    #[test]
    fn poll_only_and_oversized_observations_do_not_trigger_a_false_stop() {
        let mut g = LoopGuard::default();
        let a = json!({"action":"status"});
        let r = ToolResult::ok("still running".into());
        for _ in 0..32 {
            assert!(
                g.observe(Tool::Terminal, &a, &r, progress(0), false)
                    .is_none()
            );
        }
        assert!(
            g.warning(&offered(&["project_terminal"]), Language::Ru)
                .is_none()
        );
        assert!(g.history.len() <= HISTORY);
        assert!(g.history.capacity() <= 16);
        assert!(std::mem::size_of::<Stamp>() <= 40);
        let mut g = LoopGuard::default();
        for _ in 0..2 {
            assert!(call(&mut g, 0, 0, true).is_none())
        }
        assert!(g.warning(&offered(&["shell"]), Language::Ru).is_some());
        let mut huge = ToolResult::ok("same".into());
        huge.detail = Some("x".repeat(HASH_BYTES + 1));
        assert!(
            g.observe(
                Tool::Shell,
                &json!({"command":"cat large.txt"}),
                &huge,
                progress(0),
                false
            )
            .is_none()
        );
        assert!(g.history.is_empty());
        assert!(g.warning(&offered(&["shell"]), Language::Ru).is_none());
    }

    #[test]
    #[ignore = "CPU microbenchmark; run explicitly"]
    fn benchmark_guardrail() {
        let mut g = LoopGuard::default();
        let args = json!({"command":"Get-Content file.txt"});
        let result = ToolResult::ok("x".repeat(1600));
        let t = std::time::Instant::now();
        for i in 0..100000u64 {
            std::hint::black_box(g.observe(Tool::Shell, &args, &result, progress(i), false));
        }
        println!(
            "guard: 100000 distinct observations: {:.2} ms, {:.2} us/call; stamp={} bytes, ring capacity={}, guard={} bytes",
            t.elapsed().as_secs_f64() * 1000.0,
            t.elapsed().as_secs_f64() * 10.0,
            std::mem::size_of::<Stamp>(),
            g.history.capacity(),
            std::mem::size_of::<LoopGuard>()
        );
    }
}
