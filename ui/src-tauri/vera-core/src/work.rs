//! Task-local working set for project tools. Never promote file contents to instructions.
use crate::{ModelSettings, Role, ToolGroup, ToolResult};
use std::time::{Duration, Instant};
mod loop_guard;
pub(crate) use loop_guard::{LoopGuard, Progress};

pub(crate) struct Budget {
    pub steps: usize,
    bytes: usize,
    start: Instant,
    stalls: usize,
    pub(crate) guard: LoopGuard,
}

impl Budget {
    pub fn new(settings: &ModelSettings, system: &str, context: &[(Role, String)]) -> Self {
        let ctx = settings.ctx_size;
        let reserve=if settings.max_tokens==0 {(ctx/4).clamp(128,8192)+settings.thinking_level.tokens()}else{crate::context::reply(settings)};
        let available = ctx.saturating_sub(reserve + crate::context::margin(ctx));
        // Old turns are optional, not part of the mandatory tool allowance.
        let required=crate::context::tokens(system)+context.last().map_or(0,|(_,s)|crate::context::tokens(s))+24;
        let bytes=available.saturating_sub(required).saturating_mul(2);
        let steps = match bytes {
            0..=2999 => 8,
            3000..=7999 => 12,
            8000..=15999 => 20,
            _ => 32,
        };
        Self {
            steps,
            bytes,
            start: Instant::now(),
            stalls: 0,
            guard: LoopGuard::default(),
        }
    }

    // Reserve room for the compact task record and the largest coding schema.
    pub fn reserve_project(&mut self, ctx: usize) {
        self.bytes = self.bytes.saturating_sub(900);
        if ctx < 4096 {
            self.steps = self.steps.min(8)
        }
    }
    pub fn evidence_bytes(&self) -> usize {
        self.bytes.saturating_sub(1500)
    }

    pub fn expired(&self) -> bool {
        self.start.elapsed() >= Duration::from_secs(30 * 60)
    }

    pub fn observe(&mut self, result: &ToolResult, used: usize, source_read: bool) -> String {
        self.stalls = if result.outcome == "ok" {
            0
        } else {
            self.stalls + 1
        };
        // Models can copy the entire observation into a replacement. Keep
        // successful editable text free of status, step and exit-code labels.
        if source_read && result.outcome == "ok" {
            if let Some(source) = result.message.strip_prefix("exit=0\n") {
                return source.to_owned();
            }
        }
        let left = self.steps.saturating_sub(used);
        let status = result.error_code.unwrap_or(result.outcome);
        let mut text = format!(
            "[{status}, шаг {used}/{limit}]\n{}",
            result.message,
            limit = self.steps
        );
        if left == 0 || self.expired() || self.stalls >= 3 {
            text.push_str("\nЛимит работы. Подведи итог по фактам и укажи, что осталось.");
        }
        text
    }

    pub fn stop_notice(&self) -> &'static str {
        if self.stalls >= 3 {
            "Остановилась после трёх ошибок подряд."
        } else if self.expired() {
            "Время на выполнение действий закончилось."
        } else {
            "Достигнут предел действий для этой задачи."
        }
    }

    pub fn finish(&self, used: usize) -> bool {
        used >= self.steps || self.expired() || self.stalls >= 3
    }

    // Account for template framing without serializing every past turn on each iteration.
    pub fn remind(&self, result: &mut String, note: &str) {
        let mut note = note.to_owned();
        shorten(&mut note, (self.bytes / 8).clamp(144, 720));
        result.push_str("\n");
        result.push_str(&note);
    }
    pub fn fit(&self, groups: &mut Vec<ToolGroup>) {
        // Same per-message estimate as the final payload, not UTF-8 bytes.
        // bytes remains a conservative extraction hint for individual tools.
        let cap=self.bytes/2;
        let cost=|g:&ToolGroup|g.messages().map(|message|{let (t,image)=message.cost();t+image}).sum::<usize>();
        let mut total = groups.iter().map(cost).sum::<usize>();
        if total <= cap {
            return;
        }
        // Keep the tool ID, path and receipt. Large source bodies are available via cat/sed.
        for group in groups.iter_mut() {
            for call in &mut group.calls {
                if call.function.name != "project_write" || call.function.arguments.len() < 768 {
                    continue;
                }
                let Ok(args) = serde_json::from_str::<serde_json::Value>(&call.function.arguments)
                else {
                    continue;
                };
                let compact=serde_json::json!({"path":args["path"],"content":"[Код сокращён. При необходимости прочитай файл.]" }).to_string();
                if compact.len() < call.function.arguments.len() {
                    total=total.saturating_sub(crate::context::tokens(&call.function.arguments)).saturating_add(crate::context::tokens(&compact));
                    call.function.arguments = compact;
                }
                if total <= cap {
                    return;
                }
            }
        }
        let older = groups.len().saturating_sub(1);
        for group in &mut groups[..older] {
            for result in &mut group.results {
                let before=crate::context::tokens(result);
                shorten(result, 240);
                total=total.saturating_sub(before).saturating_add(crate::context::tokens(result));
            }
            if total <= cap {
                return;
            }
        }
        // Remove only complete exchanges. Keep the latest response and the original user goal.
        let mut discard = 0;
        while total > cap && discard + 1 < groups.len() {
            total -= cost(&groups[discard]);
            discard += 1
        }
        groups.drain(..discard);
        if total > cap && !groups.is_empty() {
            let recent = groups.last_mut().unwrap();
            let payload=recent.results.iter().map(|s|crate::context::tokens(s)).sum::<usize>();
            let per=cap.saturating_sub(total.saturating_sub(payload)).saturating_mul(2)/recent.results.len().max(1);
            for result in &mut recent.results {
                shorten(result, per.max(120))
            }
        }
    }
}

fn shorten(s: &mut String, n: usize) {
    if s.len() <= n {
        return;
    }
    let mut head = n * 2 / 3 - 8;
    let mut tail = s.len() - n / 3 + 8;
    while !s.is_char_boundary(head) {
        head -= 1
    }
    while !s.is_char_boundary(tail) {
        tail += 1
    }
    s.replace_range(head..tail, "\n[…]\n");
}

/// Re-reading a successful, scoped observation is safe and can reveal a
/// changed result. A failed duplicate and every side effect retain the old gate.
pub(crate) fn repeatable_read(tool: crate::Tool, args: &serde_json::Value) -> bool {
    use crate::Tool::*;
    match tool {
        Shell => args.as_object().is_some_and(|o|o.len()==1)
            && args["command"].as_str().is_some_and(crate::tools::shell::read_only),
        Context | ReadDocument | ReadText | FindPath | BrowserRead => true,
        _ => false,
    }
}

pub fn recoverable(result: &ToolResult, coding: bool) -> bool {
    retryable(result)
        || coding
            && matches!(
                result.error_code,
                Some(
                    "shell_failed" | "bash_failed"
                        | "powershell_failed"
                        | "project_input"
                        | "project_ambiguous"
                        | "project_conflict"
                        | "preview_resource"
                        | "preview_failed"
                        | "preview_empty"
                        | "browser_load_failed"
                )
            )
}
fn retryable(result: &ToolResult) -> bool {
    matches!(
        result.error_code,
        Some("file_missing" | "invalid_command" | "file_limit" | "repeated_call" | "no_match")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FunctionCall, ToolCall};
    #[test]
    fn bounded_evidence_preserves_complete_exchanges() {
        let mut b = Budget::new(&ModelSettings::default(), "", &[]);
        b.bytes = 2200;
        let mut groups = Vec::new();
        for n in 0..30 {
            let call = ToolCall {
                id: n.to_string(),
                kind: "function",
                function: FunctionCall {
                    name: "bash".into(),
                    arguments: "{}".into(),
                },
            };
            groups.push(ToolGroup {
                calls: vec![call],
                results: vec![format!("начало{}конец{n}", "я".repeat(700))],
            });
            b.fit(&mut groups);
            assert!(groups.iter().flat_map(ToolGroup::messages).map(|m|m.cost().0).sum::<usize>() <= b.bytes/2);
            assert!(groups.iter().all(|g| g.calls.len() == g.results.len()
                && g.results[0].ends_with(&g.calls[0].id)
                && g.results[0].starts_with("начало")));
            assert_eq!(
                groups.last().unwrap().results[0].len(),
                1400 + 22 + n.to_string().len()
            );
        }
    }
    #[test]
    fn small_context_keeps_verified_paths_after_eviction() {
        let settings = ModelSettings {
            ctx_size: 2048,
            max_tokens: 700,
            ..Default::default()
        };
        let mut budget = Budget::new(&settings, "", &[]);
        budget.reserve_project(settings.ctx_size);
        // Force actual eviction, rather than assuming a given number of short exchanges.
        budget.bytes=budget.bytes.min(500);
        let mut log = crate::autonomy::Journal::default();
        let mut groups = Vec::new();
        for n in 0..budget.steps {
            let args = serde_json::json!({"path":format!("page{n}.js"),"content":"x".repeat(9000)});
            log.record(crate::Tool::Write, &args, &ToolResult::ok("saved".into()));
            let call = ToolCall {
                id: n.to_string(),
                kind: "function",
                function: FunctionCall {
                    name: "project_write".into(),
                    arguments: args.to_string(),
                },
            };
            groups.push(ToolGroup {
                calls: vec![call],
                results: vec!["saved".into()],
            });
            budget.fit(&mut groups);
        }
        assert!(groups.len() < budget.steps);
        let last = groups.last_mut().unwrap();
        assert_eq!(last.calls[0].id, "7");
        budget.remind(
            &mut last.results[0],
            &log.summary(Some(&crate::plan::Stage::Site)),
        );
        assert!(last.results[0].contains("page0.js"));
        assert!(last.results[0].contains("браузер"));
        assert!(groups
            .iter()
            .all(|g| g.calls[0].function.arguments.len() < 768));
    }

    #[test]
    fn step_budget_scales_with_room_for_observations() {
        for (ctx_size, expected) in [(2048, 8), (4096, 12), (8192, 20), (32768, 32)] {
            let settings = ModelSettings {
                ctx_size,
                max_tokens: 1024,
                ..Default::default()
            };
            let budget = Budget::new(&settings, &"s".repeat(900), &[]);
            assert_eq!(budget.steps, expected);
            assert!(budget.finish(expected));
            assert!(!budget.finish(expected - 1));
        }
    }

    #[test]
    fn consecutive_failures_and_time_are_independent_limits() {
        let mut b = Budget::new(&ModelSettings::default(), "", &[]);
        let err = ToolResult::error("file_missing", "x");
        for i in 1..=2 {
            b.observe(&err, i, false);
        }
        assert_eq!(b.observe(&ToolResult::ok("exit=0\ncode".into()), 3, true), "code");
        b.observe(&err, 4, false);
        assert!(!b.finish(4));
        b.observe(&err, 5, false);
        b.observe(&err, 6, false);
        assert!(b.finish(6));
        b.start -= Duration::from_secs(1801);
        assert!(b.expired());
        assert!(!retryable(&ToolResult::error("denied", "x")));
        assert!(!retryable(&ToolResult::partial(
            "runner_unknown",
            "x".into()
        )));
    }
}
