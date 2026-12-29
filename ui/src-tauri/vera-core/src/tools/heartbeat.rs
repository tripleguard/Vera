mod dialog;
mod due;
mod runner;
#[cfg(test)] mod qa;
pub(crate) mod steam;
pub(crate) use dialog::{request as conversational_request,Routine};
pub(crate) use due::Tick;
use super::web::digest::Key as NewsKey;
use crate::{profile::atomic_write, tools::ToolResult};
use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex,
    },
};
use tokio::sync::Notify;

pub(crate) const NAME: &str = "heartbeat";
const FORMAT: &str = "%Y-%m-%d-%H-%M-%S";
const LIMIT: u64 = 512 * 1024;
const MAX_ITEMS: usize = 200;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Task {
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
    // Legacy action entries must not gain model/tool access after an upgrade.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    agent_task: bool,
    pub task_text: String,
    time: String,
    recurring: String,
    created_at: String,
    last_run: Option<String>,
    enabled: bool,
    target_date: Option<String>,
    interval_minutes: u32,
    pub id: String,
    last_status: Option<String>,
    last_error: Option<String>,
    run_count: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub notify_only: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub monitor: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_result: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pub(crate) routine: Option<Routine>,
    #[serde(skip_serializing_if="Option::is_none")]
    last_slot: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    pending_slot: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    approved_at: Option<String>,
    #[serde(skip_serializing_if="Option::is_none")]
    result_at: Option<String>,
    #[serde(skip_serializing_if="Vec::is_empty")]
    pub(crate) seen: Vec<NewsKey>,
}

impl Default for Task {
    fn default() -> Self {
        Self {
            name: String::new(),
            agent_task: false,
            task_text: String::new(),
            time: "12:00".into(),
            recurring: "daily".into(),
            created_at: Local::now().format(FORMAT).to_string(),
            last_run: None,
            enabled: true,
            target_date: None,
            interval_minutes: 0,
            id: uuid::Uuid::new_v4().simple().to_string(),
            last_status: None,
            last_error: None,
            run_count: 0,
            notify_only: false,
            monitor: false,
            last_state: None,
            last_result: None,
            routine:None,last_slot:None,pending_slot:None,approved_at:None,result_at:None,seen:vec![],
        }
    }
}

type Stamp = NaiveDateTime;

fn timestamp(value: &str) -> Option<Stamp> {
    [FORMAT, "%Y-%m-%d-%H-%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(value, format).ok())
}

fn clock(value: &str) -> Option<NaiveTime> {
    let (hour, minute) = value.split_once(':')?;
    NaiveTime::from_hms_opt(hour.parse().ok()?, minute.parse().ok()?, 0)
}

impl Task {
    fn due(&self, now: Stamp) -> Option<Stamp> {
        if !self.enabled || !self.monitor && self.last_status.as_deref() == Some("running") {
            return None;
        }
        let last = self.last_run.as_deref().and_then(timestamp);
        let created = timestamp(&self.created_at)?;
        let time = clock(&self.time)?;
        match self.recurring.as_str() {
            "interval" => {
                (self.interval_minutes > 0).then_some(())?;
                last.unwrap_or(created)
                    .checked_add_signed(TimeDelta::minutes(i64::from(self.interval_minutes)))
            }
            "once" if last.is_none() => {
                let date = self
                    .target_date
                    .as_deref()
                    .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
                    .unwrap_or(created.date());
                let due = date.and_time(time);
                if self.target_date.is_none() && due < created {
                    due.checked_add_days(Days::new(1))
                } else {
                    Some(due)
                }
            }
            "daily" | "weekdays" | "weekends" => {
                let day = now.weekday().number_from_monday();
                if last.is_some_and(|last| last.date() == now.date())
                    || self.recurring == "weekdays" && day > 5
                    || self.recurring == "weekends" && day <= 5
                {
                    None
                } else {
                    Some(now.date().and_time(time))
                }
            }
            _ => None,
        }
    }

    fn valid(&self) -> bool {
        clock(&self.time).is_some()
            && self.name.chars().count() <= 100
            && (1..=600).contains(&self.task_text.chars().count())
            && (1..=96).contains(&self.id.len())
            && self.interval_minutes <= 43_200
            && matches!(
                self.recurring.as_str(),
                "once" | "daily" | "interval" | "weekdays" | "weekends"
            )
            && timestamp(&self.created_at).is_some()
    }
}

pub(crate) enum Request {
    Add(Task),
    Remove(String),
    List,
    Invalid,
    Clarify(&'static str),
}

static REPEAT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)^(?:(?:запланируй|напомни|schedule|remind me(?: to)?)\s+)?(.+?)\s+(каждый день|ежедневно|по будням|по выходным|сегодня|завтра|daily|every day|on weekdays|on weekends|today|tomorrow)\s+(?:в|at)\s+(\d{1,2}:\d{1,2})$"
).unwrap()
});
static INTERVAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:(?:запланируй|напомни|schedule|remind me(?: to)?)\s+)?(.+?)\s+(?:каждые|every)\s+(\d{1,5})\s+(минут[уы]?|час[аов]?|minutes?|hours?)$",
    )
    .unwrap()
});

impl Request {
    pub fn parse(raw: &str) -> Option<Self> {
        if let Some(probe) = super::monitor::schedule(raw) {
            return Some(match probe {
                Err(hint) => Self::Clarify(hint),
                Ok((task_text, interval_minutes)) => Self::Add(Task {
                    task_text,
                    interval_minutes,
                    recurring: "interval".into(),
                    monitor: true,
                    ..Task::default()
                }),
            });
        }
        let text = raw.trim().trim_end_matches(['.', '!', '?']);
        let lower = text.to_lowercase();
        if matches!(
            lower.as_str(),
            "покажи периодические задачи"
                | "покажи фоновые задачи"
                | "список периодических задач"
                | "покажи расписание" | "list scheduled tasks" | "show my schedule" | "list background tasks"
        ) {
            return Some(Self::List);
        }
        if let Some(prefix) = [
            "отмени фоновую задачу ", "cancel scheduled task ", "delete scheduled task ",
            "удали периодическую задачу ",
            "отмени периодическую задачу ",
        ]
        .into_iter()
        .find(|prefix| lower.starts_with(prefix))
        {
            let (name, tail) =
                super::local_path::quoted_literal(text[prefix.len()..].trim_start())?;
            return (tail.trim().is_empty() && !name.is_empty()).then(|| Self::Remove(name.into()));
        }
        let explicit = [
            "запланируй ",
            "напомни ",
            "открой приложение ",
            "выключи компьютер ", "schedule ", "remind me ",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
        if !explicit {
            return None;
        }
        if let Some(m) = REPEAT.captures(text) {
            let (recurring, target_date) = match m[2].to_lowercase().as_str() {
                "по будням" | "on weekdays" => ("weekdays", None),
                "по выходным" | "on weekends" => ("weekends", None),
                day @ ("сегодня" | "завтра" | "today" | "tomorrow") => {
                    let date = Local::now()
                        .date_naive()
                        .checked_add_days(Days::new(u64::from(matches!(day, "завтра" | "tomorrow"))))?;
                    ("once", Some(date.to_string()))
                }
                _ => ("daily", None),
            };
            let task = Task {
                task_text: m[1].trim().into(),
                agent_task: !lower.starts_with("напомни ") && !lower.starts_with("remind me ") && (crate::plan::report::Report::parse(m[1].trim()).is_some() || super::artifact::Request::parse(m[1].trim()).is_some()),
                time: m[3].into(),
                recurring: recurring.into(),
                target_date,
                notify_only: lower.starts_with("напомни ") || lower.starts_with("remind me "),
                ..Task::default()
            };
            return Some(if task.valid() {
                Self::Add(task)
            } else {
                Self::Invalid
            });
        }
        let m = INTERVAL.captures(text)?;
        let (seconds, _) = super::reminders::interval(Some(&m[2]), &m[3])?;
        let task = Task {
            task_text: m[1].trim().into(),
            agent_task: !lower.starts_with("напомни ") && !lower.starts_with("remind me ") && (crate::plan::report::Report::parse(m[1].trim()).is_some() || super::artifact::Request::parse(m[1].trim()).is_some()),
            recurring: "interval".into(),
            interval_minutes: (seconds / 60) as u32,
            notify_only: lower.starts_with("напомни ") || lower.starts_with("remind me "),
            ..Task::default()
        };
        Some(if task.valid() {
            Self::Add(task)
        } else {
            Self::Invalid
        })
    }

    pub fn arguments(&self) -> Value {
        json!({"operation":match self {
            Self::List => "list", Self::Remove(_) => "remove", Self::Add(_) => "schedule", Self::Invalid | Self::Clarify(_) => "invalid",
        }})
    }
}

#[derive(Clone)]
pub(crate) struct Schedule {
    file: PathBuf,
    guard: Arc<Mutex<()>>,
    pub wake: Arc<Notify>,
}

impl Schedule {
    pub fn open(profile: &Path) -> Self {
        Self {
            file: profile.join("heartbeat_tasks.json"),
            guard: Default::default(),
            wake: Default::default(),
        }
    }

    /// Called once, after the profile's exclusive process lock has been acquired.
    /// A killed agent may already have applied a side effect. Never retry its slot:
    /// keep last_slot and last_run. Future explicitly scheduled slots still run.
    pub(crate) fn recover_interrupted_turns(&self, english: bool) -> io::Result<()> {
        let _guard = self.guard.lock().unwrap();
        let mut tasks = self.load()?;
        let mut changed = false;
        let note = if english {
            "Vera closed before it could confirm this run. Check the task chat. This occurrence will not be repeated automatically."
        } else {
            "Вера закрылась, не успев подтвердить результат. Проверьте чат задачи. Этот запуск не будет повторён автоматически."
        };
        for task in &mut tasks {
            if task.agent_task && !task.notify_only && !task.monitor && task.routine.is_none()
                && task.last_status.as_deref() == Some("running")
            {
                task.last_status = Some("interrupted".into());
                task.last_error = Some(note.into());
                task.last_result = Some(note.into());
                task.run_count = task.run_count.saturating_add(1);
                changed = true;
            }
        }
        if changed { self.store(&tasks)?; }
        Ok(())
    }

    fn load(&self) -> io::Result<Vec<Task>> {
        let mut bytes = Vec::new();
        let file = match File::open(&self.file) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::Error::other("heartbeat limit"));
        }
        let tasks: Vec<Task> = serde_json::from_slice(&bytes)?;
        if tasks.len() > MAX_ITEMS || tasks.iter().any(|task| !task.valid()) {
            return Err(io::Error::other("invalid heartbeat"));
        }
        Ok(tasks)
    }

    fn store(&self, updated: &[Task]) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(updated)?;
        if bytes.len() as u64 > LIMIT {
            return Err(io::Error::other("heartbeat limit"));
        }
        atomic_write(&self.file, &bytes)?;
        self.wake.notify_one();
        Ok(())
    }

    pub fn list(&self) -> Result<Value, String> {
        let _guard = self.guard.lock().unwrap();
        self.load()
            .map(|tasks| json!(tasks))
            .map_err(|_| "Не удалось прочитать периодические задачи.".into())
    }

    pub fn replace(&self, payload: Value) -> Result<Value, String> {
        let _guard = self.guard.lock().unwrap();
        let mut tasks: Vec<Task> = serde_json::from_value(payload)
            .map_err(|_| "Ожидается список периодических задач.".to_owned())?;
        let current = self
            .load()
            .map_err(|_| "Не удалось прочитать периодические задачи.".to_owned())?;
        let mut ids = std::collections::HashSet::new();
        if tasks.len() > MAX_ITEMS
            || tasks
                .iter()
                .any(|task| !task.valid() || !ids.insert(&task.id))
        {
            return Err("Проверьте время, повтор и описание задач.".into());
        }
        for task in &mut tasks {
            // The editor describes tasks, it cannot forge deliveries, claims or consent.
            task.routine=None;task.last_slot=None;task.pending_slot=None;task.approved_at=None;task.result_at=None;task.seen.clear();
            task.last_state = None;
            task.last_result = None;
            task.monitor = false;
            if let Some(previous) = current.iter().find(|entry| entry.id == task.id) {
                task.last_run.clone_from(&previous.last_run);
                task.last_status.clone_from(&previous.last_status);
                task.last_error.clone_from(&previous.last_error);
                task.run_count = previous.run_count;
                task.notify_only = previous.notify_only;
                if task.task_text == previous.task_text {
                    task.agent_task = previous.agent_task;
                }
                if previous.task_text == task.task_text {
                    task.last_state.clone_from(&previous.last_state);
                    task.last_result.clone_from(&previous.last_result);
                    task.monitor = previous.monitor;
                    task.routine.clone_from(&previous.routine);
                    task.result_at.clone_from(&previous.result_at);
                    task.seen.clone_from(&previous.seen);
                    if previous.recurring==task.recurring && previous.time==task.time && previous.enabled==task.enabled {
                        task.last_slot.clone_from(&previous.last_slot);
                        task.pending_slot.clone_from(&previous.pending_slot);
                        task.approved_at.clone_from(&previous.approved_at);
                    }else{task.created_at=Local::now().format(FORMAT).to_string();}
                } else if previous.last_status.as_deref() == Some("running") {
                    return Err("Дождитесь окончания текущей проверки.".into());
                }
            } else {
                task.last_run = None;
                task.last_status = None;
                task.last_error = None;
                task.run_count = 0;
            }
        }
        let english=self.file.parent().and_then(|p|crate::Profile::read_config(p).ok()).is_some_and(|c|crate::Language::from_config(&c).is_en());
        for task in &mut tasks {
            if !task.notify_only && !task.monitor && !current.iter().any(|old|old.id==task.id && old.task_text==task.task_text){
                // Only an explicit creation/edit in Action mode may create a typed action.
                // Imported untouched reminders and monitored tasks retain their previous semantics.
                task.routine=dialog::settings_action(&task.task_text,english);
            }
            if !task.notify_only
                && task.recurring == "interval"
                && super::monitor::Watch::parse(&task.task_text).is_some()
            {
                task.monitor = true
            }
        }
        self.store(&tasks)
            .map_err(|_| "Не удалось сохранить периодические задачи.".to_owned())?;
        Ok(json!({"status":"success", "tasks": tasks}))
    }

    pub fn execute(&self, request: Request, stop: &AtomicBool) -> ToolResult {
        self.apply(request, stop).unwrap_or_else(|_| {
            ToolResult::error(
                "heartbeat_io",
                "Не удалось прочитать или сохранить периодические задачи.",
            )
        })
    }

    fn apply(&self, request: Request, stop: &AtomicBool) -> io::Result<ToolResult> {
        let _guard = self.guard.lock().unwrap();
        let mut tasks = self.load()?;
        let result = match request {
            Request::List => {
                let mut result = format!("Периодических задач: {}", tasks.len());
                for task in tasks.iter().take(12) {
                    let state = match task.last_status.as_deref() {
                        Some("running") => " · исход прошлого запуска требует проверки",
                        _ if !task.enabled => " · отключена",
                        _ => "",
                    };
                    let rule = if task.recurring == "interval" {
                        format!("каждые {} мин", task.interval_minutes)
                    } else {
                        format!(
                            "{} · {}",
                            task.time,
                            match task.recurring.as_str() {
                                "weekdays" => "по будням",
                                "weekends" => "по выходным",
                                "once" => "один раз",
                                _ => "ежедневно",
                            }
                        )
                    };
                    let text: String = task.task_text.chars().take(160).collect();
                    result.push_str(&format!("\n{rule} · {text}{state}"));
                    if let Some(last) = &task.last_result {
                        result.push_str(&format!(" — {last}"))
                    }
                }
                return Ok(ToolResult::ok(result));
            }
            Request::Add(task) if tasks.len() < MAX_ITEMS => {
                if let Some(routine)=&task.routine {
                    if tasks.iter().any(|t|t.enabled && t.routine.as_ref()==Some(routine) && t.time==task.time && t.recurring==task.recurring){
                        return Ok(ToolResult::ok(if routine.english(){format!("Already scheduled daily at {}: {}.",task.time,task.task_text)}else{format!("Уже запланировано ежедневно в {}: {}.",task.time,task.task_text)}));
                    }
                }
                if task.monitor
                    && tasks.iter().any(|t| {
                        t.monitor
                            && t.enabled
                            && t.task_text == task.task_text
                            && t.interval_minutes == task.interval_minutes
                    })
                {
                    return Ok(ToolResult::ok("Такая проверка уже включена.".into()));
                }
                let description = if let Some(routine)=&task.routine {
                    let next=timestamp(&task.created_at).and_then(|now|task.next_wall(now)).map_or_else(String::new,|t|t.format("%Y-%m-%d %H:%M").to_string());
                    if routine.english(){format!("Scheduled “{}” daily at {}. Next: {next} (local time).",task.task_text,task.time)}else{format!("Запланировала «{}» ежедневно в {}. Следующий запуск: {next} по местному времени.",task.task_text,task.time)}
                }else if task.monitor {
                    let policy = match super::monitor::Watch::parse(&task.task_text) {
                        Some(super::monitor::Watch::Site(_)) => {
                            "Сообщу первый результат и изменения доступности сайта."
                        }
                        Some(super::monitor::Watch::Cpu(Some(_))) => {
                            "Сообщу о превышении порога и возвращении к норме."
                        }
                        _ => "Сообщу результат каждой проверки.",
                    };
                    format!("Проверка включена каждые {} мин. {policy} Для отмены — отмени фоновую задачу «{}».",task.interval_minutes,task.task_text)
                } else {
                    format!("Периодическая задача добавлена: «{}».", task.task_text)
                };
                let result = ToolResult::resource(description, task.id.clone());
                tasks.push(task);
                result
            }
            Request::Add(_) => {
                return Ok(ToolResult::error(
                    "heartbeat_limit",
                    "Достигнут лимит периодических задач.",
                ))
            }
            Request::Remove(name) => {
                let count = tasks.len();
                tasks.retain(|task| {
                    task.task_text.to_lowercase() != name.to_lowercase() && task.id != name
                });
                ToolResult::ok(format!(
                    "Удалено периодических задач: {}.",
                    count - tasks.len()
                ))
            }
            Request::Clarify(hint) => {
                return Ok(ToolResult::needs_input("invalid_schedule", hint.into()))
            }
            Request::Invalid => {
                return Ok(ToolResult::needs_input(
                    "invalid_schedule",
                    "Укажите действительное время или интервал.".into(),
                ))
            }
        };
        if stop.load(Ordering::Acquire) {
            return Ok(ToolResult::error(
                "cancelled",
                "Изменение расписания отменено.",
            ));
        }
        self.store(&tasks)?;
        Ok(result)
    }

    #[cfg(test)]
    pub fn claim(&self, now: Stamp) -> io::Result<Option<Task>> {
        Ok(match self.poll(now,Some(now-TimeDelta::seconds(30)))?{
            Some(Tick::Ready(task))=>Some(task),_=>None,
        })
    }


    pub fn finish(
        &self,
        attempt: &Task,
        success: bool,
        unknown: bool,
        message: &str,
    ) -> io::Result<bool> {
        let _guard = self.guard.lock().unwrap();
        let mut tasks = self.load()?;
        let Some(task) = tasks.iter_mut().find(|task| {
            task.id == attempt.id
                && task.last_run == attempt.last_run
                && task.last_status.as_deref() == Some("running")
        }) else {
            return Ok(false);
        };
        let notify = task.enabled || task.recurring == "once";
        if task.monitor {
            task.last_state.clone_from(&attempt.last_state);
            task.last_result = Some(message.chars().take(240).collect());
        }
        if task.agent_task && !task.notify_only && task.routine.is_none() {
            task.last_result = Some(message.chars().take(240).collect());
        }
        if task.routine.is_some(){
            task.result_at.clone_from(&attempt.last_run); task.last_result=Some(message.chars().take(9000).collect());
            // Commit the displayed result and dedup keys together. A failed store never claims delivery.
            task.seen=attempt.seen.clone();
        }
        if !unknown {
            task.last_status = Some(if success { "success" } else { "failed" }.into());
        }
        task.last_error = (!success).then(|| message.chars().take(500).collect());
        task.run_count = task.run_count.saturating_add(1);
        self.store(&tasks)?;
        Ok(notify)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_survives_restart_and_removal_suppresses_inflight_result() {
        let dir = tempfile::tempdir().unwrap();
        let store = Schedule::open(dir.path());
        let stop = AtomicBool::new(false);
        let Some(Request::Add(mut task)) = Request::parse("Проверяй CPU каждые 5 минут")
        else {
            panic!()
        };
        task.created_at = "2026-03-01-11-00-00".into();
        let now = timestamp(&task.created_at).unwrap();
        assert_eq!(store.execute(Request::Add(task), &stop).outcome, "ok");
        let store = Schedule::open(dir.path());
        assert!(store.claim(now + TimeDelta::minutes(4)).unwrap().is_none());
        let first = store.claim(now + TimeDelta::minutes(5)).unwrap().unwrap();
        assert!(first.monitor);
        assert!(store.finish(&first, true, false, "42%").unwrap());
        let store = Schedule::open(dir.path());
        let next = store.claim(now + TimeDelta::minutes(10)).unwrap().unwrap();
        assert_eq!(next.last_result.as_deref(), Some("42%"));
        store.execute(Request::Remove(next.id.clone()), &stop);
        assert!(!store.finish(&next, true, false, "50%").unwrap());
    }
    #[test]
    fn interrupted_agent_turns_recover_once_without_replaying_the_claim() {
        let dir = tempfile::tempdir().unwrap();
        let schedule = Schedule::open(dir.path());
        let now = timestamp("2026-03-01-12-00-00").unwrap();
        let task = Task {
            id: "agent-crash".into(), task_text: "Write a short report.".into(), agent_task: true,
            created_at: "2026-03-01-11-00-00".into(), ..Task::default()
        };
        schedule.store(&[task]).unwrap();
        let claimed = schedule.claim(now).unwrap().unwrap();
        let restarted = Schedule::open(dir.path());
        restarted.recover_interrupted_turns(true).unwrap();
        restarted.recover_interrupted_turns(true).unwrap();
        let [saved]: [Task; 1] = restarted.load().unwrap().try_into().ok().unwrap();
        assert_eq!(saved.last_status.as_deref(), Some("interrupted"));
        assert_eq!(saved.last_slot, claimed.last_slot);
        assert!(saved.last_error.unwrap().contains("not be repeated"));
        assert_eq!(saved.run_count, 1);
        assert!(restarted.claim(now).unwrap().is_none());
        assert!(!restarted.finish(&claimed, true, false, "late").unwrap());
        assert!(restarted.claim(now + TimeDelta::days(1)).unwrap().is_some());
    }

    #[test]
    fn a_claim_with_unknown_outcome_survives_restart_without_a_retry() {
        let directory = tempfile::tempdir().unwrap();
        let schedule = Schedule::open(directory.path());
        let now = timestamp("2026-03-01-12-00-00").unwrap();
        let task = Task {
            task_text: "Проверка".into(),
            created_at: "2026-03-01-11-00-00".into(),
            ..Task::default()
        };
        assert_eq!(
            schedule
                .execute(Request::Add(task), &AtomicBool::new(false))
                .outcome,
            "ok"
        );
        let claimed = schedule.claim(now).unwrap().unwrap();
        assert_eq!(claimed.last_status.as_deref(), Some("running"));
        let restarted = Schedule::open(directory.path());
        restarted.recover_interrupted_turns(false).unwrap();
        assert!(restarted.claim(now + TimeDelta::days(1)).unwrap().is_none());
        restarted
            .finish(&claimed, false, true, "Исход неизвестен")
            .unwrap();
        assert!(restarted.claim(now + TimeDelta::days(2)).unwrap().is_none());
        assert!(matches!(
            Request::parse("Напомни выключи компьютер каждый день в 17:00"),
            Some(Request::Add(Task {
                notify_only: true,
                ..
            }))
        ));
    }
}
