//! Model-selected, read-only assistant work. Store retrieval instructions, never
//! source passages. Each result must be obtained again after a resume.
use super::{Plan, Stage};
use crate::{calculator, memory, Kernel, StreamError, ToolCall, ToolGroup, ToolResult, TurnInput};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const MAX: usize = 6;
pub(crate) fn guide(input: &TurnInput, goal: &str) -> String {
    let mut hint = String::from("Для составной задачи вызови plan_task один раз. В steps обязательно 2–6 шагов, по одному поиску на каждое условие или нужный результат. Для простого вопроса отвечай сразу.");
    for source in sources(input, goal, 0) {
        hint.push_str(match source {
            Source::Chat => " chat — поиск по ранним сообщениям пользователя. Видна лишь часть переписки. Если нужна история, вызови plan_task с source=chat, даже когда в видимой части нет данных.",
            Source::Request => " request — выделение условий из текста задания.",
            Source::Memory => " memory — поиск сохранённых фактов.",
            Source::Calculator => unreachable!(),
        });
    }
    hint
}

pub(crate) fn invalid(text: &str) -> bool {
    text.trim().is_empty()
        || ["<tool_call", "<|tool", "<function=", "</think", "<think"]
            .iter()
            .any(|tag| text.contains(tag))
}
fn sources(input: &TurnInput, goal: &str, base: usize) -> Vec<Source> {
    let mut allowed = vec![];
    if input.view.prior || input.resume.is_some() {
        allowed.push(Source::Chat)
    }
    if input.has_memory
        || input.resume.as_ref().is_some_and(|p| {
            p.stages
                .iter()
                .any(|s| matches!(s,Stage::Inquiry(step) if step.source==Source::Memory))
        })
    {
        allowed.push(Source::Memory)
    }
    if allowed.is_empty()
        || goal.len() >= 600
        || goal.contains(['\n', ':', '«', '"'])
        || goal.chars().any(|c| c.is_ascii_digit())
    {
        allowed.push(Source::Request)
    }
    if base > 0 {
        allowed.push(Source::Calculator)
    }
    allowed
}

pub(crate) fn candidate(input: &TurnInput, text: &str) -> bool {
    // A soft offer, not an intent classifier. Do not spend schema tokens on
    // short ordinary turns. A long conversation lowers the threshold.
    let words = text.split_whitespace().take(18).count();
    input.settings.ctx_size >= 3072
        && !text.starts_with('/')
        && (words >= 18 || words >= 8 && input.view.established || text.len() >= 600)
}

pub(crate) fn schema(input: &TurnInput, goal: &str, state: &Evidence) -> Value {
    let base = state.count();
    let extension = state.can_calculate();
    json!({"type":"function","function":{"name":"plan_task",
        "description":"Собрать и проверить данные для ответа. Один шаг на вопрос. query — 1–5 ключевых слов, after — номер обязательного предыдущего шага с 1, 0 если независим.",
        "parameters":{"type":"object","additionalProperties":false,"required":["steps"],"properties":{
            "steps":{"type":"array","minItems":if extension {1} else {2},"maxItems":MAX-base,"items":{
                "type":"object","additionalProperties":false,"required":["source","query","title"],"properties":{
                    "source":{"type":"string","enum":sources(input,goal,usize::from(extension))},
                    "title":{"type":"string","description":"Краткая цель без ответа"},
                    "query":{"type":"string"},"after":{"type":"integer","minimum":0,"maximum":MAX-1}
                }
            }}
        }}
    }})
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
enum Source {
    Chat,
    Memory,
    Request,
    Calculator,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    source: Source,
    title: String,
    query: String,
    #[serde(default)]
    after: usize,
}

impl Step {
    pub fn english_label(&self) -> String {
        let kind = match self.source { Source::Chat => "Chat", Source::Memory => "Memory", Source::Request => "Request", Source::Calculator => "Calculation" };
        format!("{kind} · {}", self.title)
    }
    pub fn label(&self) -> String {
        let kind = match self.source {
            Source::Chat => "Диалог",
            Source::Memory => "Память",
            Source::Request => "Запрос",
            Source::Calculator => "Расчёт",
        };
        format!("{kind} · {}", self.title)
    }
    fn valid(&self, index: usize) -> bool {
        self.after <= index
            && !self.title.trim().is_empty()
            && self.title.chars().count() <= 96
            && self.query.chars().count() <= 160
            && !self.query.trim().is_empty()
            && !self
                .query
                .chars()
                .chain(self.title.chars())
                .any(char::is_control)
            && (self.source == Source::Calculator || !memory::tokens(&self.query).is_empty())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    steps: Vec<Step>,
}

fn parse(calls: &[ToolCall], base: usize) -> Option<Vec<Step>> {
    let [call] = calls else { return None };
    if call.function.name != "plan_task" || call.function.arguments.len() > 4096 {
        return None;
    }
    let Batch { steps } = serde_json::from_str(&call.function.arguments).ok()?;
    if base >= MAX || !(1..=MAX - base).contains(&steps.len()) {
        return None;
    }
    for (i, s) in steps.iter().enumerate() {
        if !s.valid(i + base)
            || steps[..i].iter().any(|old| {
                old.source == s.source
                    && old.query.trim().to_lowercase() == s.query.trim().to_lowercase()
            })
        {
            return None;
        }
    }
    Some(steps)
}

impl Plan {
    pub fn inquiries(&self) -> impl Iterator<Item = &Step> {
        self.stages.iter().filter_map(|stage| match stage {
            Stage::Inquiry(step) => Some(step),
            _ => None,
        })
    }

    pub fn add_steps(
        &mut self,
        input: &TurnInput,
        calls: &[ToolCall],
        remaining: usize,
        state: &Evidence,
    ) -> Option<()> {
        let base = self.inquiries().count();
        let allowed = sources(input, &self.goal, usize::from(state.can_calculate()));
        let steps = parse(calls, base)?;
        if (!state.can_calculate() && steps.len() < 2)
            || steps.len() > remaining
            || steps.iter().any(|s| {
                !allowed.contains(&s.source)
                    || self.inquiries().any(|old| {
                        old.source == s.source
                            && old.query.trim().to_lowercase() == s.query.trim().to_lowercase()
                    })
            })
        {
            return None;
        }
        // Insert evidence before downstream work, never replace required actions.
        let index = self.stages.iter().position(|s| {
            matches!(
                s,
                Stage::Edit
                    | Stage::Output(_)
                    | Stage::Run
                    | Stage::Service
                    | Stage::Site
                    | Stage::Interaction
                    | Stage::FollowUp
                    | Stage::Answer
            )
        })?;
        self.stages
            .splice(index..index, steps.into_iter().map(Stage::Inquiry));
        self.research_before.get_or_insert(input.message_id);
        self.root = input.workspace.clone();
        Some(())
    }

    pub fn inquiry(&self) -> bool {
        self.research_before.is_some()
    }
}

// Split before scoring, so a relevant line late in a message can survive
// contraction. Keep newest ties first and bound both CPU and retained text.
#[derive(Default)]
struct Passages {
    text: Vec<String>,
    terms: Vec<std::collections::HashSet<String>>,
}

// The shared tokenizer keeps four-letter words intact. Include short
// Russian noun stems here too, so different cases share a search key.
fn terms(text: &str) -> std::collections::HashSet<String> {
    let mut tokens = memory::tokens(text);
    for word in text.split(|c: char| !c.is_alphabetic()) {
        if word.chars().count() == 4 && word.ends_with(['ы', 'и', 'а', 'я', 'у', 'е', 'ю', 'о'])
        {
            tokens.insert(word.chars().take(3).collect::<String>().to_lowercase());
        }
    }
    tokens
}

impl Passages {
    fn push(&mut self, text: &str) {
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let mut rest = line;
            while !rest.is_empty() && self.text.len() < 512 {
                let (chunk, tail) = rest.split_at(rest.floor_char_boundary(640.min(rest.len())));
                self.text.push(chunk.to_string());
                self.terms.push(terms(chunk));
                rest = tail;
            }
            if self.text.len() >= 512 {
                break;
            }
        }
    }
    fn find(&self, query: &str, limit: usize) -> Option<String> {
        self.find_terms(&terms(query), limit)
    }
    fn find_terms(&self, keys: &std::collections::HashSet<String>, limit: usize) -> Option<String> {
        let scores = memory::score_docs(&self.terms, keys);
        let mut ids: Vec<_> = (0..scores.len()).filter(|&i| scores[i] > 0.0).collect();
        ids.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        let mut out = String::new();
        for i in ids.into_iter().take(3) {
            let text = &self.text[i];
            if out.contains(text) {
                continue;
            }
            let room = limit.saturating_sub(out.len() + 1);
            if room < 60 && text.len() > room {
                break;
            }
            // A match outside the returned excerpt cannot verify a step.
            let mut excerpt = text.as_str();
            while excerpt.len() > room {
                let piece = &excerpt[..excerpt.floor_char_boundary(room)];
                if !terms(piece).is_disjoint(keys) {
                    excerpt = piece;
                    break;
                }
                excerpt = &excerpt[excerpt.ceil_char_boundary(room / 2)..];
            }
            if text.len() > room && terms(excerpt).is_disjoint(keys) {
                continue;
            }
            if !out.is_empty() {
                out.push('\n')
            }
            out.push_str(excerpt);
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Share one lazy query between the blocking reader and working-set eviction.
/// Ordinary short reads never tokenize the request or build a passage index.
pub(crate) struct FileQuery {
    goal: String,
    keys: std::sync::OnceLock<std::collections::HashSet<String>>,
}

impl FileQuery {
    pub fn new(goal: String) -> Self {
        Self { goal, keys: Default::default() }
    }

    pub fn excerpt(&self, text: &str, limit: usize) -> Option<String> {
        if text.len() <= limit {
            return None;
        }
        let keys = self.keys.get_or_init(|| terms(&self.goal));
        if keys.is_empty() {
            return None;
        }
        let mut passages = Passages::default();
        passages.push(text);
        let mut selected = passages.find_terms(keys, limit.saturating_sub("\n[…]".len()))?;
        selected.push_str("\n[…]");
        Some(selected)
    }
}

fn history(
    profile: &std::path::Path,
    session: &str,
    before: u64,
    stop: &std::sync::atomic::AtomicBool,
) -> Option<Passages> {
    use rusqlite::{params, Connection, OpenFlags};
    let db = Connection::open_with_flags(profile.join("vera.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()?;
    db.busy_timeout(std::time::Duration::from_millis(300))
        .ok()?;
    let mut stmt=db.prepare("SELECT substr(content,1,8192) FROM messages
        WHERE session_id=?1 AND id<?2 AND id>=coalesce((SELECT since FROM vera_project_scopes WHERE session_id=?1),0)
        AND role='user' AND kind='text' ORDER BY id DESC LIMIT 256").ok()?;
    let mut rows = stmt
        .query(params![session, i64::try_from(before).ok()?])
        .ok()?;
    let mut data = Passages::default();
    let mut bytes = 0;
    while !stop.load(Ordering::Relaxed) && bytes < 196608 && data.text.len() < 512 {
        let Some(row) = rows.next().ok()? else { break };
        let text: String = row.get(0).ok()?;
        bytes += text.len();
        if !text.trim_start().starts_with('/') {
            data.push(&text)
        }
    }
    Some(data)
}

// Only ordinary arithmetic using inputs that actually appeared in the goal
// or earlier observations. A calculation receipt proves the operation, not
// that the model picked the right formula.
static NUMBER: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"[0-9]+(?:[.,][0-9]+)?").unwrap());
fn compute(
    query: &str,
    goal: &str,
    results: &[Option<String>],
    reads: &std::collections::HashSet<String>,
) -> Option<String> {
    let query = query
        .trim_end()
        .strip_suffix('?')
        .unwrap_or(query)
        .trim_end();
    let query = query.strip_suffix('=').unwrap_or(query).trim_end();
    if !query
        .chars()
        .all(|ch| ch.is_ascii_digit() || " +-/*().,×÷−".contains(ch))
    {
        return None;
    }
    let allowed = std::iter::once(goal)
        .chain(results.iter().flatten().map(String::as_str))
        .flat_map(|text| NUMBER.find_iter(text))
        .map(|m| m.as_str().replace(',', "."))
        .collect::<std::collections::HashSet<_>>();
    if NUMBER.find_iter(query).any(|m| {
        let n = m.as_str().replace(',', ".");
        !matches!(n.as_str(), "0" | "1" | "100") && !reads.contains(&n) && !allowed.contains(&n)
    }) {
        return None;
    }
    calculator::calculate(query).ok()
}

#[derive(Default)]
pub(crate) struct Evidence {
    chat: Option<Passages>,
    facts: Option<Passages>,
    request: Passages,
    results: Vec<Option<String>>,
    rounds: usize,
    operands: std::collections::HashSet<String>,
}
impl Evidence {
    // Collect operands from verified tool data before presentation formatting
    // or history compaction adds counters, step numbers and reminders.
    pub fn observe(&mut self, tool: crate::Tool, result: &ToolResult) {
        use crate::Tool::*;
        if result.outcome != "ok" || !matches!(tool, BrowserRead | ReadDocument | Shell | Memory) {
            return;
        }
        for m in NUMBER.find_iter(&result.message).take(256) {
            if self.operands.len() >= 512 {
                break;
            }
            if m.len() <= 24 {
                self.operands.insert(m.as_str().replace(',', "."));
            }
        }
    }

    pub fn can_calculate(&self) -> bool {
        self.count() > 0 || !self.operands.is_empty()
    }
    pub fn count(&self) -> usize {
        self.results.len()
    }
    pub fn available(&self) -> bool {
        self.rounds < 2 && self.count() < MAX && self.results.iter().all(Option::is_some)
    }
    pub fn missing(&self) -> bool {
        self.results.iter().any(Option::is_none)
    }
    pub fn empty(&self) -> bool {
        self.results.iter().all(Option::is_none)
    }
}

// Execute a batch as an ordinary tool group. Only complete_plan owns the
// model loop, budget, tool selection and final completion decision.
impl Kernel {
    pub(crate) async fn collect_evidence(
        &self,
        input: &TurnInput,
        plan: &mut Plan,
        state: &mut Evidence,
        budget: &crate::work::Budget,
    ) -> Result<ToolGroup, StreamError> {
        let before = plan.research_before.ok_or(StreamError::InvalidFrame)?;
        let steps: Vec<_> = plan.inquiries().cloned().collect();
        if plan.root != input.workspace
            || before > input.message_id
            || !(1..=MAX).contains(&steps.len())
            || steps.iter().enumerate().any(|(i, s)| !s.valid(i))
        {
            return Err(StreamError::InvalidFrame);
        }
        let start = state.count();
        if start == 0 {
            state.request.push(&plan.goal);
        }
        state.rounds += 1;
        let Evidence {
            chat,
            facts,
            request,
            results,
            operands,
            ..
        } = state;
        let limit = (budget.evidence_bytes() / MAX).clamp(180, 1400);
        self.checkpoint(plan, false)?;
        while results.len() < steps.len() {
            if input.stop.load(Ordering::Acquire) {
                return Err(StreamError::Cancelled);
            }
            if budget.expired() {
                return Err(StreamError::ToolLimit);
            }
            let step = &steps[results.len()];
            if step.after > 0 && results[step.after - 1].is_none() {
                results.push(None);
                continue;
            }
            let name = match step.source {
                Source::Memory => "memory_search",
                Source::Chat => "dialogue_search",
                Source::Request => "request_search",
                Source::Calculator => "calculator",
            };
            let args = if step.source == Source::Calculator {
                json!({"expression":step.query})
            } else {
                json!({"query":step.query})
            };
            let call = self.start_direct_tool(name, &args)?;
            let proof = match step.source {
                Source::Chat => {
                    if chat.is_none() {
                        let profile = self.profile_dir.clone();
                        let session = input.session_id.clone();
                        let stop = input.stop.clone();
                        *chat = Some(
                            tokio::task::spawn_blocking(move || {
                                history(&profile, &session, before, &stop)
                            })
                            .await
                            .map_err(|_| StreamError::ToolWorker)?
                            .unwrap_or_default(),
                        );
                    }
                    chat.as_ref().and_then(|c| c.find(&step.query, limit))
                }
                Source::Request => request.find(&step.query, limit),
                Source::Memory => {
                    if facts.is_none() {
                        let memory = self.memory.clone();
                        let stop = input.stop.clone();
                        *facts = Some(
                            tokio::task::spawn_blocking(move || {
                                let mut index = Passages::default();
                                for line in memory.planning_facts().unwrap_or_default() {
                                    if stop.load(Ordering::Relaxed) || index.text.len() >= 512 {
                                        break;
                                    }
                                    index.push(&line);
                                }
                                index
                            })
                            .await
                            .map_err(|_| StreamError::ToolWorker)?,
                        );
                    }
                    facts.as_ref().and_then(|c| c.find(&step.query, limit))
                }
                Source::Calculator => compute(&step.query, &plan.goal, results, operands),
            };
            let result = match &proof {
                Some(value) => {
                    plan.checked.push(Stage::Inquiry(step.clone()));
                    ToolResult::ok(value.clone())
                }
                None => {
                    ToolResult::needs_input("missing_evidence", "Нет подтверждённых данных.".into())
                }
            };
            self.tool_finish(&call, &result)?;
            results.push(proof);
            plan.actions = plan.actions.saturating_add(1);
            self.checkpoint(plan, false)?;
        }
        let mut observations: Vec<_> = results
            .iter()
            .enumerate()
            .skip(start)
            .map(|(i, r)| json!({"step":i+1,"data":r}))
            .collect();
        // Add related lines matching the original goal once. These cannot
        // validate a missing step or substitute for a failed dependency.
        if let Some(index) = chat.as_ref().filter(|_| start == 0) {
            if steps
                .iter()
                .zip(results.iter())
                .any(|(s, r)| s.source == Source::Chat && r.is_some())
            {
                let keywords: String = plan.goal.chars().take(512).collect();
                if let Some(related) = index.find(&keywords, limit) {
                    let unique: Vec<_> = related
                        .lines()
                        .filter(|line| !results.iter().flatten().any(|r| r.contains(line)))
                        .collect();
                    if !unique.is_empty() {
                        observations.push(json!({"related_chat":unique}));
                    }
                }
            }
        }
        let protocol =
            serde_json::to_string(&observations).map_err(|_| StreamError::InvalidFrame)?;
        let call = ToolCall {
            id: format!("research_{start}"),
            kind: "function",
            function: crate::FunctionCall {
                name: "plan_task".into(),
                arguments: json!({"steps":&steps[start..]}).to_string(),
            },
        };
        Ok(ToolGroup {
            calls: vec![call],
            results: vec![protocol],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn batch(steps: Value) -> ToolCall {
        ToolCall {
            id: "test".into(),
            kind: "function",
            function: crate::FunctionCall {
                name: "plan_task".into(),
                arguments: json!({"steps":steps}).to_string(),
            },
        }
    }
    #[test]
    fn checks_entire_batch_before_execution() {
        let a = json!({"source":"chat","query":"товар","title":"Товар"});
        let b = json!({"source":"memory","query":"цена","title":"Цена","after":1});
        assert!(parse(&[batch(json!([a, b]))], 0).is_some());
        assert!(parse(&[batch(json!([b, a]))], 0).is_none());
        assert!(parse(&[batch(json!([a, a]))], 0).is_none());
        assert!(parse(
            &[batch(
                json!([a,{"source":"powershell","query":"foo","title":"Запуск"}])
            )],
            0
        )
        .is_none());
        assert!(parse(&[batch(json!([a, b]))], MAX - 1).is_none());
        assert!(parse(&[batch(json!([a, b])), batch(json!([a]))], 0).is_none());
        assert!(invalid("Ответ <tool_call>"));
    }
    #[test]
    fn checks_numeric_provenance() {
        let proof = [Some("Цена 23,5 рубля".into())];
        assert_eq!(
            compute("23.5 * 4", "4 билета", &proof, &Default::default()).as_deref(),
            Some("94")
        );
        for bad in ["23.4 * 4", "23 * 4", "23.5/0", "4e4", "0x100"] {
            assert!(compute(bad, "4 билета", &proof, &Default::default()).is_none());
        }
    }
    #[test]
    fn calculator_uses_only_numbers_from_successful_reads() {
        let mut data = Evidence::default();
        data.observe(
            crate::Tool::BrowserRead,
            &ToolResult::error("failed", "Тариф 345"),
        );
        assert!(compute("345 * 7 = ?", "7", &[], &data.operands).is_none());
        data.observe(
            crate::Tool::BrowserRead,
            &ToolResult::ok("Тариф 345".into()),
        );
        assert_eq!(
            compute("345 * 7 = ?", "7", &[], &data.operands).as_deref(),
            Some("2415")
        );
        assert!(compute("345 * 7 = 23", "7", &[], &data.operands).is_none());
    }
    #[test]
    fn dialogue_stays_within_session_scope_role_and_anchor() {
        let dir = tempfile::tempdir().unwrap();
        let db = rusqlite::Connection::open(dir.path().join("vera.db")).unwrap();
        db.execute_batch("CREATE TABLE messages(id INTEGER PRIMARY KEY,session_id TEXT,role TEXT,kind TEXT,content TEXT);
        CREATE TABLE vera_project_scopes(session_id TEXT,since INTEGER);
        INSERT INTO vera_project_scopes VALUES ('a',2);
        INSERT INTO messages VALUES
        (1,'a','user','text','проект старый'),
        (2,'a','user','text','проект текущий'),
        (3,'a','assistant','text','проект догадка'),
        (4,'b','user','text','проект чужой'),
        (5,'a','user','text','/проект'),
        (6,'a','user','text','проект запрос');").unwrap();
        let index = history(dir.path(), "a", 6, &false.into()).unwrap();
        assert_eq!(index.find("проект", 400).as_deref(), Some("проект текущий"));
        assert!(index.find("придумано", 400).is_none());
    }
    #[test]
    fn cases_and_clipping_preserve_the_actual_match() {
        let mut p = Passages::default();
        p.push(&format!("{}Залы для встречи", "снег ".repeat(45)));
        assert!(p.find("список залов", 180).unwrap().contains("Залы"));
    }
    #[test]
    fn file_excerpts_are_lazy_bounded_and_do_not_invent_matches() {
        let query = FileQuery::new("Warehouse pressure".into());
        assert!(query.excerpt("small file", 240).is_none());
        assert!(query.keys.get().is_none());
        let other = "северный склад\n".repeat(45);
        assert!(query.excerpt(&other, 240).is_none());
        let text = format!("{other}pressure 1013.4 hPa\n{other}");
        let excerpt = query.excerpt(&text, 240).unwrap();
        assert!(excerpt.len() <= 240);
        assert!(excerpt.contains("pressure 1013.4 hPa"));
        assert!(excerpt.ends_with("[…]"));
    }

    #[test]
    fn finds_late_evidence_in_large_input() {
        let mut p = Passages::default();
        p.push(&format!(
            "{}\nПароль для входа — туман",
            "снег ".repeat(600)
        ));
        assert_eq!(
            p.find("входа", 200).as_deref(),
            Some("Пароль для входа — туман")
        );
    }
}
