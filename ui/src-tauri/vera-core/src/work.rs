//! Task-local working set for project tools. Never promote file contents to instructions.
use crate::{plan::research, tools::shell, ModelSettings, Role, ToolGroup, ToolResult};
use std::time::{Duration, Instant};
mod loop_guard;
pub(crate) use loop_guard::{LoopGuard, Progress};

// Task-local provenance only. Source bodies stay in their original tool groups.
struct Read {
    id: String,
    path: String,
    shortened: bool,
    refreshed: bool,
}

const QUERY_LIMIT: usize = 160;

pub fn constrain_reads(defs: &mut [serde_json::Value], commands: &[String]) {
    use serde_json::json;
    if let Some(def) = defs.iter_mut().find(|d| d["function"]["name"] == shell::TOOL_NAME) {
        let f = &mut def["function"];
        f["description"] = json!("Only if a needed detail is missing from an excerpt: reread one listed source once, optionally focusing on query terms. Otherwise write the requested files.");
        let props = &mut f["parameters"]["properties"];
        props["command"]["enum"] = json!(commands);
        props["query"] = json!({"type":"string","maxLength":QUERY_LIMIT});
    }
}

// Validate locally even for providers that ignore the schema. The optional
// search text is consumed here, never interpolated into the shell command.
pub fn read_query(args: &mut serde_json::Value, commands: &[String]) -> Result<Option<String>, crate::StreamError> {
    use crate::StreamError::UnsupportedTool;
    let obj = args.as_object_mut().ok_or(UnsupportedTool)?;
    let query = match obj.remove("query") {
        None => None,
        Some(serde_json::Value::String(q)) if q.chars().count() <= QUERY_LIMIT => Some(q),
        _ => return Err(UnsupportedTool),
    };
    let command = obj.get("command").and_then(|v| v.as_str()).ok_or(UnsupportedTool)?;
    if obj.len() != 1 || !commands.iter().any(|cmd| cmd == command) {
        return Err(UnsupportedTool);
    }
    Ok(query.filter(|q| !q.trim().is_empty()))
}

pub(crate) struct Budget {
    pub steps: usize,
    bytes: usize,
    start: Instant,
    stalls: usize,
    pub(crate) guard: LoopGuard,
    reads: Vec<Read>,
    query: Option<std::sync::Arc<research::FileQuery>>,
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
            reads: Vec::new(),
            query: None,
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

    pub fn observe(&mut self, result: ToolResult, used: usize, source_read: bool) -> String {
        self.stalls = if result.outcome == "ok" {
            0
        } else {
            self.stalls + 1
        };
        // Models can copy the entire observation into a replacement. Keep
        // successful editable text free of status, step and exit-code labels.
        if source_read && result.outcome == "ok" {
            const PREFIX: &str = "exit=0\n";
            if result.message.starts_with(PREFIX) {
                let mut text = result.message;
                text.drain(..PREFIX.len());
                return text;
            }
        }
        let left = self.steps.saturating_sub(used);
        let status = result.error_code.unwrap_or(result.outcome);
        let mut text = result.message;
        text.insert_str(0, &format!("[{status}, шаг {used}/{}]\n", self.steps));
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
    pub fn query(&mut self, goal: &str) -> std::sync::Arc<research::FileQuery> {
        self.query.get_or_insert_with(|| research::FileQuery::new(goal.into()).into()).clone()
    }

    pub fn record_read(&mut self, id: &str, path: &str, shortened: bool) {
        let refreshed = self.reads.iter().any(|r| r.path.eq_ignore_ascii_case(path));
        if refreshed {
            self.reads.retain(|r| !r.path.eq_ignore_ascii_case(path));
        }
        self.reads.push(Read { id: id.into(), path: path.into(), shortened, refreshed });
    }

    // Reopen only previously successful reads. A fresh observation replaces
    // the old grant even if it too is clipped. Never spend a required write.
    pub fn recoverable_paths(&self, used: usize, pending: usize) -> impl Iterator<Item = &str> {
        let spare = used + pending < self.steps;
        self.reads.iter().filter(move |r| spare && r.shortened && !r.refreshed)
            .map(|r| r.path.as_str())
    }

    pub fn rereads(&self, nested: bool, used: usize, pending: usize) -> Vec<String> {
        self.recoverable_paths(used, pending)
            .map(|path| if nested { shell::read_command(&format!("@/{path}")) } else { shell::read_command(path) })
            .collect()
    }

    fn clip(&mut self, id: &str, result: &mut String, limit: usize) {
        if result.len() <= limit {
            return;
        }
        if let Some(read) = self.reads.iter_mut().find(|r| r.id == id) {
            read.shortened = true;
            if let Some(excerpt) = self.query.as_ref().and_then(|q| q.excerpt(result, limit)) {
                *result = excerpt;
                return;
            }
        }
        shorten(result, limit);
    }

    // Only collapse byte-identical repeat reads, never different revisions or
    // partial excerpts. Keep every call/result ID and the newest body intact.
    pub fn push(&mut self, groups: &mut Vec<ToolGroup>, group: ToolGroup) {
        for (call, body) in group.calls.iter().zip(&group.results) {
            if body.len() < 256 || !self.reads.iter().any(|r| r.id == call.id && r.refreshed && !r.shortened) {
                continue;
            }
            for old in groups.iter_mut().rev() {
                for (prior, result) in old.calls.iter().zip(&mut old.results) {
                    if prior.function == call.function && result == body {
                        *result = "[Повторное чтение ниже. Содержимое совпадает.]".into();
                    }
                }
            }
        }
        groups.push(group);
        self.fit(groups);
    }

    pub fn fit(&mut self, groups: &mut Vec<ToolGroup>) {
        self.fit_in(groups, self.bytes / 2);
    }

    pub fn fit_in(&mut self, groups: &mut Vec<ToolGroup>, cap: usize) {
        // Same per-message estimate as the final payload, not UTF-8 bytes.
        // bytes remains a conservative extraction hint for individual tools.
        let cost=|g:&ToolGroup|g.messages().map(|message|{let (t,image)=message.cost();t+image}).sum::<usize>();
        let mut total = groups.iter().map(cost).sum::<usize>();
        // Avoid retaining large write payloads across every subsequent step.
        // Leave the newest exchange intact while it still fits.
        let older = groups.len().saturating_sub(1);
        for (index, group) in groups.iter_mut().enumerate() {
            for call in &mut group.calls {
                if call.function.name != "project_write" || call.function.arguments.len() < 768 {
                    continue;
                }
                if total <= cap && (index == older || call.function.arguments.len() < 4096) {
                    continue;
                }
                #[derive(serde::Deserialize)]
                struct Destination { path: String }
                let Ok(args) = serde_json::from_str::<Destination>(&call.function.arguments) else { continue };
                let compact=serde_json::json!({"path":args.path,"content":"[Код сокращён. При необходимости прочитай файл.]" }).to_string();
                if compact.len() < call.function.arguments.len() {
                    total=total.saturating_sub(crate::context::tokens(&call.function.arguments)).saturating_add(crate::context::tokens(&compact));
                    call.function.arguments = compact;
                }
            }
        }
        if total <= cap { return; }
        for group in &mut groups[..older] {
            for (call, result) in group.calls.iter().zip(&mut group.results) {
                let before=crate::context::tokens(result);
                self.clip(&call.id, result, 240);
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
        for group in groups.drain(..discard) {
            for call in group.calls {
                if let Some(read) = self.reads.iter_mut().find(|r| r.id == call.id) {
                    read.shortened = true;
                }
            }
        }
        if total > cap && !groups.is_empty() {
            let recent = groups.last_mut().unwrap();
            let payload=recent.results.iter().map(|s|crate::context::tokens(s)).sum::<usize>();
            let per=cap.saturating_sub(total.saturating_sub(payload)).saturating_mul(2)/recent.results.len().max(1);
            for (call, result) in recent.calls.iter().zip(&mut recent.results) {
                self.clip(&call.id, result, per.max(120))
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
    if s.capacity() > 2 * n { s.shrink_to_fit(); }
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
    fn repeated_reads_release_storage_and_preserve_different_versions() {
        let mut b = Budget::new(&ModelSettings::default(), "", &[]);
        b.bytes = 200_000;
        let mut groups = vec![];
        for (id, value) in [("first","a"),("changed","b"),("repeat","b")] {
            b.record_read(id,"source.rs",false);
            b.push(&mut groups,ToolGroup {
                calls:vec![ToolCall {id:id.into(),kind:"function",function:FunctionCall {
                    name:"shell".into(),arguments:r#"{"command":"cat source.rs"}"#.into()
                }}],
                results:vec![value.repeat(16384)]
            });
        }
        assert_eq!(groups[0].results[0],"a".repeat(16384));
        assert!(groups[1].results[0].capacity()<256);
        assert_eq!(groups[2].results[0],"b".repeat(16384));
        assert_eq!(groups[1].calls[0].id,"changed");
        let mut large="я".repeat(32768);
        shorten(&mut large,240);
        assert!(large.capacity()<=240);
        assert!(large.starts_with('я') && large.ends_with('я'));
    }

    #[test]
    fn large_writes_release_payload_after_next_exchange() {
        let mut b = Budget::new(&ModelSettings::default(), "", &[]);
        b.bytes = 200_000;
        let mut groups = vec![];
        for id in ["one","two"] {
            let args = serde_json::json!({"path":format!("{id}.txt"),"content":"x".repeat(16384)}).to_string();
            b.push(&mut groups, ToolGroup {
                calls:vec![ToolCall {id:id.into(),kind:"function",function:FunctionCall {
                    name:"project_write".into(),arguments:args
                }}],
                results:vec!["ok".into()],
            });
        }
        let old=&groups[0].calls[0].function.arguments;
        let new=&groups[1].calls[0].function.arguments;
        assert!(old.capacity()<512 && old.contains("one.txt"));
        assert!(new.len()>16384);
        assert!(crate::context::tokens(old)<128);
        assert_eq!(groups[0].results,["ok"]);
    }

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
    fn clipped_sources_keep_relevant_lines_and_only_allow_scoped_recovery() {
        use serde_json::json;
        let mut b = Budget::new(&ModelSettings::default(), "", &[]);
        b.bytes = 800;
        let mut groups = Vec::new();
        let path = "data/input.txt";
        let command = shell::read_command(path);
        let filler = "неважная строка\n".repeat(20);
        let text = format!("{filler}Станция: Кедр-17\n{filler}");
        for (id, result) in [("read", text), ("end", "ok".into())] {
            groups.push(ToolGroup {
                calls: vec![ToolCall {
                    id: id.into(), kind: "function",
                    function: FunctionCall {
                        name: "shell".into(),
                        arguments: json!({"command":command}).to_string(),
                    }
                }],
                results: vec![result],
            });
        }
        b.record_read("read", path, false);
        assert!(b.rereads(false, 2, 2).is_empty());
        b.query("Станция отправления");
        b.fit(&mut groups);
        assert_eq!(groups.len(), 2);
        assert!(groups[0].results[0].contains("Кедр-17"));
        assert!(groups[0].results[0].len() <= 240);
        assert_eq!(groups[1].results[0], "ok");
        let allowed = b.rereads(false, 2, 2);
        assert_eq!(allowed, [command.clone()]);
        assert_eq!(b.rereads(true, 2, 2), [shell::read_command("@/data/input.txt")]);
        assert!(b.rereads(false, b.steps - 2, 2).is_empty());
        let mut args = json!({"command":command,"query":"arrival"});
        assert_eq!(read_query(&mut args,&allowed).unwrap().as_deref(), Some("arrival"));
        assert_eq!(args, json!({"command":command}));
        for mut args in [
            json!({"command":shell::read_command("other.txt")}),
            json!({"command":command,"mode":"run"}),
            json!({"command":command,"query":"x".repeat(QUERY_LIMIT+1)}),
            json!({"other":true}),
        ] {
            assert!(read_query(&mut args, &allowed).is_err());
        }
        b.record_read("again",path,true);
        assert!(b.rereads(false,3,2).is_empty());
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
        let err = || ToolResult::error("file_missing", "x");
        for i in 1..=2 {
            b.observe(err(), i, false);
        }
        assert_eq!(b.observe(ToolResult::ok("exit=0\ncode".into()), 3, true), "code");
        b.observe(err(), 4, false);
        assert!(!b.finish(4));
        b.observe(err(), 5, false);
        b.observe(err(), 6, false);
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
