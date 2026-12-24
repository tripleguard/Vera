use super::ToolResult;
use crate::{profile::atomic_write, Event};
use chrono::{DateTime, Days, Local, NaiveDateTime, NaiveTime, TimeZone};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        LazyLock, Mutex,
    },
    time::Duration,
};
use tokio::sync::Notify;

pub(crate) const NAME: &str = "reminders";
const FORMAT: &str = "%Y-%m-%d-%H-%M-%S";
const MAX_FILE: u64 = 512 * 1024;
const MAX_ITEMS: usize = 200;
const DURATION: &str = r"(?:(\d{1,6}|один|одну|два|две|три|четыре|пять|десять|a|an|one|two|three|four|five|six|seven|eight|nine|ten)\s+)?([а-яёa-z]+)";
const CLOCK: &str = r"(\d{1,2})[:.](\d{1,2})";

#[derive(Clone, Serialize, Deserialize)]
struct Reminder {
    ts: Timestamp,
    message: String,
    #[serde(default)]
    is_timer: bool,
    #[serde(default = "identifier")]
    id: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Timestamp {
    Local(String),
    Epoch(f64),
}

impl Timestamp {
    fn seconds(&self) -> Option<i64> {
        match self {
            Self::Epoch(seconds) if seconds.is_finite() => Some(*seconds as i64),
            Self::Epoch(_) => None,
            Self::Local(value) => [FORMAT, "%Y-%m-%d-%H-%M"]
                .iter()
                .find_map(|format| NaiveDateTime::parse_from_str(value, format).ok())
                .and_then(|time| Local.from_local_datetime(&time).earliest())
                .map(|time| time.timestamp()),
        }
    }
}

fn identifier() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

enum When {
    After(i64),
    At(NaiveTime),
}

enum Filter {
    All(bool),
    LatestTimer,
    At(NaiveTime),
    Timer(String),
}

pub(crate) struct Request(Action, crate::Language);

enum Action {
    Add {
        when: When,
        message: String,
        timer: bool,
        label: String,
    },
    Remove(Filter),
    List,
    Invalid,
}

static CREATE_TIMER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(?:(?:(?:включи|поставь|установи|запусти)\s+)?таймер\s+(?:на\s+)?|(?:(?:set|start)\s+(?:a\s+)?)?timer\s+(?:for\s+)?){DURATION}$"
    ))
    .unwrap()
});
static DELETE_TIMER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(?:(?:удали|отмени|сбрось)\s+таймер\s+(?:на\s+)?|(?:cancel|delete|reset)\s+(?:the\s+)?timer\s+(?:for\s+)?){DURATION}$"
    ))
    .unwrap()
});
static REMINDER_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(?:напомни|поставь напоминание|remind me(?: to)?)\s+(.+?)\s+(?:через|in)\s+{DURATION}$"
    ))
    .unwrap()
});
static REMINDER_LEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)^(?:напомни\s+через|remind me in)\s+{DURATION}\s+(?:to\s+)?(.+)$")).unwrap());
static REMINDER_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(?:(?:поставь\s+)?напоминание\s+на|remind me at|set (?:a )?reminder (?:for|at))\s+{CLOCK}(?:\s+(?:to )?(.+))?$"
    ))
    .unwrap()
});
static DELETE_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)^(?:(?:удали|отмени)\s+напоминание\s+на|(?:delete|cancel) (?:the )?reminder (?:for|at))\s+{CLOCK}$"
    ))
    .unwrap()
});

pub(crate) fn interval(number: Option<&str>, unit: &str) -> Option<(i64, String)> {
    let number = match number.unwrap_or("1").to_lowercase().as_str() {
        "один" | "одну" | "a" | "an" | "one" => 1,
        "два" | "две" | "two" => 2,
        "три" | "three" => 3,
        "четыре" | "four" => 4,
        "пять" | "five" => 5, "six" => 6, "seven" => 7, "eight" => 8, "nine" => 9,
        "десять" | "ten" => 10,
        number => number.parse::<i64>().ok()?,
    };
    let unit = unit.to_lowercase();
    let multiplier = match unit.as_str() {
        "сек" | "секунда" | "секунду" | "секунды" | "секунд" | "s" | "sec" | "second" | "seconds" => 1,
        "мин" | "минута" | "минуту" | "минуты" | "минут" | "min" | "minute" | "minutes" => 60,
        "ч" | "час" | "часа" | "часов" | "h" | "hr" | "hour" | "hours" => 3600,
        "сутки" | "день" | "дня" | "дней" | "day" | "days" => 86400,
        _ => return None,
    };
    let seconds = number.checked_mul(multiplier)?;
    (1..=31_536_000)
        .contains(&seconds)
        .then(|| (seconds, format!("{number} {unit}")))
}

fn clock(hour: &str, minute: &str) -> Option<NaiveTime> {
    NaiveTime::from_hms_opt(hour.parse().ok()?, minute.parse().ok()?, 0)
}

impl Request {
    pub fn parse(raw: &str) -> Option<Self> {
        let text = raw.trim().trim_end_matches(['.', '?', '!']);
        let lower = text.to_lowercase();
        let language = if text.starts_with(|c: char| c.is_ascii_alphabetic()) { crate::Language::En } else { crate::Language::Ru };
        let timer_text = |label: &str| if language.is_en() { format!("Your {label} timer is complete.") } else { format!("Таймер {label} завершён.") };
        let action = match lower.as_str() {
            "покажи напоминания"
            | "покажи таймеры"
            | "список напоминаний"
            | "какие напоминания" | "list reminders" | "show my reminders" | "list timers" | "show timers" => Action::List,
            "удали все напоминания" | "отмени все напоминания" | "очисти все напоминания" | "cancel all reminders" | "delete all reminders" => {
                Action::Remove(Filter::All(false))
            }
            "удали все таймеры" | "отмени все таймеры" | "сбрось все таймеры" | "cancel all timers" | "clear all timers" => {
                Action::Remove(Filter::All(true))
            }
            "удали таймер" | "отмени таймер" | "сбрось таймер" | "cancel the timer" | "cancel timer" | "cancel my timer" => {
                Action::Remove(Filter::LatestTimer)
            }
            _ => {
                if let Some(m) = CREATE_TIMER.captures(text) {
                    interval(m.get(1).map(|item| item.as_str()), &m[2]).map_or(
                        Action::Invalid,
                        |(seconds, label)| Action::Add {
                            when: When::After(seconds),
                            message: timer_text(&label),
                            timer: true,
                            label,
                        },
                    )
                } else if let Some(m) = DELETE_TIMER.captures(text) {
                    interval(m.get(1).map(|item| item.as_str()), &m[2]).map_or(
                        Action::Invalid,
                        |(_, label)| {
                            Action::Remove(Filter::Timer(timer_text(&label)))
                        },
                    )
                } else if let Some(m) = REMINDER_AFTER.captures(text) {
                    reminder(&m[1], m.get(2).map(|item| item.as_str()), &m[3])
                } else if let Some(m) = REMINDER_LEADING.captures(text) {
                    reminder(&m[3], m.get(1).map(|item| item.as_str()), &m[2])
                } else if let Some(m) = REMINDER_AT.captures(text) {
                    clock(&m[1], &m[2]).map_or(Action::Invalid, |time| Action::Add {
                        when: When::At(time),
                        message: m.get(3).map_or(language.pick("Напоминание", "Reminder"), |item| item.as_str()).into(),
                        timer: false,
                        label: String::new(),
                    })
                } else if let Some(m) = DELETE_AT.captures(text) {
                    clock(&m[1], &m[2])
                        .map_or(Action::Invalid, |time| Action::Remove(Filter::At(time)))
                } else {
                    return None;
                }
            }
        };
        Some(Self(action, language))
    }

    pub fn with_language(mut self, language: crate::Language) -> Self { self.1 = language; self }

    pub fn arguments(&self) -> Value {
        json!({"action": match self.0 {
            Action::Add { timer: true, .. } => "create_timer",
            Action::Add { .. } => "create_reminder",
            Action::Remove(_) => "cancel",
            Action::List => "list",
            Action::Invalid => "invalid",
        }})
    }
}

fn reminder(message: &str, number: Option<&str>, unit: &str) -> Action {
    interval(number, unit).map_or(Action::Invalid, |(seconds, label)| Action::Add {
        when: When::After(seconds),
        message: message.trim().into(),
        timer: false,
        label,
    })
}

#[derive(Clone)]
pub(crate) struct Schedule {
    file: PathBuf,
    state: std::sync::Arc<Mutex<Option<Vec<Reminder>>>>,
    pub wake: std::sync::Arc<Notify>,
}

impl Schedule {
    pub fn open(profile: &Path) -> Self {
        Self {
            file: profile.join("reminders.json"),
            state: Default::default(),
            wake: Default::default(),
        }
    }

    fn load(&self, cache: &mut Option<Vec<Reminder>>) -> io::Result<()> {
        if cache.is_some() {
            return Ok(());
        }
        let mut bytes = Vec::new();
        let reminders = match File::open(&self.file) {
            Ok(file) => {
                file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_FILE {
                    return Err(io::Error::other("reminders limit"));
                }
                serde_json::from_slice::<Vec<Reminder>>(&bytes)?
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        if reminders.len() > MAX_ITEMS || reminders.iter().any(|entry| entry.ts.seconds().is_none())
        {
            return Err(io::Error::other("invalid reminders"));
        }
        *cache = Some(reminders);
        Ok(())
    }

    fn store(&self, cache: &mut Option<Vec<Reminder>>, updated: Vec<Reminder>) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&updated)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(io::Error::other("reminders limit"));
        }
        atomic_write(&self.file, &bytes)?;
        *cache = Some(updated);
        self.wake.notify_one();
        Ok(())
    }

    pub fn execute(&self, request: Request, stop: &AtomicBool) -> ToolResult {
        self.apply(request, stop, Local::now()).unwrap_or_else(|_| {
            ToolResult::error(
                "reminders_io",
                "Не удалось прочитать или сохранить расписание напоминаний.",
            )
        })
    }

    fn apply(
        &self,
        request: Request,
        stop: &AtomicBool,
        now: DateTime<Local>,
    ) -> io::Result<ToolResult> {
        let mut cache = self.state.lock().unwrap();
        self.load(&mut cache)?;
        let current = cache.as_ref().unwrap();
        let language = request.1;
        if matches!(request.0, Action::List) {
            let mut active: Vec<_> = current
                .iter()
                .filter_map(|entry| {
                    let stamp = entry.ts.seconds()?;
                    (stamp > now.timestamp()).then_some((stamp, entry))
                })
                .collect();
            active.sort_by_key(|(stamp, _)| *stamp);
            if active.is_empty() {
                return Ok(ToolResult::ok(language.pick("Активных напоминаний нет.", "You have no active reminders or timers.").into()));
            }
            let mut result = if language.is_en() { format!("Active reminders and timers: {}", active.len()) } else { format!("Активных напоминаний и таймеров: {}", active.len()) };
            for (stamp, entry) in active.into_iter().take(12) {
                let Some(at) = Local.timestamp_opt(stamp, 0).single() else {
                    continue;
                };
                let text: String = entry.message.chars().take(160).collect();
                result.push_str(&format!("\n{} — {}", at.format("%d.%m %H:%M:%S"), text));
            }
            return Ok(ToolResult::ok(result));
        }
        let mut updated = current.clone();
        let result = match request.0 {
            Action::Add {
                when,
                message,
                timer,
                label,
            } => {
                if updated.len() >= MAX_ITEMS || !(1..=500).contains(&message.chars().count()) {
                    return Ok(ToolResult::error(
                        "reminders_limit",
                        "Достигнут лимит напоминаний или длины текста.",
                    ));
                }
                let Some(at) = next_time(when, now) else {
                    return Ok(invalid_time());
                };
                let id = identifier();
                updated.push(Reminder {
                    ts: Timestamp::Epoch(at.timestamp() as f64),
                    message,
                    is_timer: timer,
                    id: id.clone(),
                });
                let result = if timer {
                    if language.is_en() { format!("Timer set for {label}.") } else { format!("Таймер на {label} установлен.") }
                } else if language.is_en() { format!("Reminder set for {}.", at.format("%Y-%m-%d %H:%M:%S")) } else {
                    format!(
                        "Напоминание на {} установлено.",
                        at.format("%d.%m %H:%M:%S")
                    )
                };
                ToolResult::resource(result, id)
            }
            Action::Remove(filter) => {
                let count = updated.len();
                match filter {
                    Filter::All(timer) => updated.retain(|entry| entry.is_timer != timer),
                    Filter::At(time) => updated.retain(|entry| {
                        entry.is_timer
                            || entry
                                .ts
                                .seconds()
                                .and_then(|ts| Local.timestamp_opt(ts, 0).single())
                                .is_none_or(|ts| {
                                    ts.time().format("%H:%M").to_string()
                                        != time.format("%H:%M").to_string()
                                })
                    }),
                    Filter::Timer(message) => {
                        if let Some(index) = updated
                            .iter()
                            .position(|entry| entry.is_timer && entry.message == message)
                        {
                            updated.remove(index);
                        }
                    }
                    Filter::LatestTimer => {
                        if let Some(index) = updated.iter().rposition(|entry| entry.is_timer) {
                            updated.remove(index);
                        }
                    }
                }
                if updated.len() == count {
                    return Ok(ToolResult::ok(
                        language.pick("Подходящих напоминаний или таймеров нет.", "No matching reminders or timers.").into(),
                    ));
                }
                ToolResult::ok(format!("{}{}", language.pick("Отменено напоминаний или таймеров: ", "Reminders or timers cancelled: "), count - updated.len()))
            }
            Action::Invalid => return Ok(invalid_time()),
            Action::List => unreachable!(),
        };
        if stop.load(Ordering::Acquire) {
            return Ok(ToolResult::error(
                "cancelled",
                "Изменение расписания отменено.",
            ));
        }
        self.store(&mut cache, updated)?;
        Ok(result)
    }

    pub fn next_timer(&self) -> Option<i64> {
        let mut cache = self.state.lock().unwrap();
        self.load(&mut cache).ok()?;
        let now = Local::now().timestamp();
        cache
            .as_ref()?
            .iter()
            .filter(|item| item.is_timer)
            .filter_map(|item| item.ts.seconds())
            .filter(|&stamp| stamp > now)
            .min()
    }

    pub fn tick(&self) -> io::Result<(Vec<Event>, Duration)> {
        let mut cache = self.state.lock().unwrap();
        self.load(&mut cache)?;
        let now = Local::now().timestamp();
        let current = cache.as_ref().unwrap();
        let (due, future): (Vec<_>, Vec<_>) = current
            .iter()
            .cloned()
            .partition(|entry| entry.ts.seconds().is_some_and(|stamp| stamp <= now));
        let next = future.iter().filter_map(|entry| entry.ts.seconds()).min();
        let wait = Duration::from_secs(next.map_or(60, |stamp| (stamp - now).clamp(1, 60)) as u64);
        if due.is_empty() {
            return Ok((Vec::new(), wait));
        }
        self.store(&mut cache, future)?;
        let events = due
            .into_iter()
            .map(|entry| Event::ReminderDue {
                reminder_id: entry.id,
                timer: entry.is_timer,
                message: entry.message,
            })
            .collect();
        Ok((events, wait))
    }
}

fn next_time(when: When, now: DateTime<Local>) -> Option<DateTime<Local>> {
    match when {
        When::After(seconds) => now.checked_add_signed(chrono::TimeDelta::seconds(seconds)),
        When::At(time) => {
            let today = now.date_naive().and_time(time);
            let tomorrow = today.checked_add_days(Days::new(1))?;
            [today, tomorrow]
                .into_iter()
                .filter_map(|candidate| Local.from_local_datetime(&candidate).earliest())
                .find(|candidate| *candidate > now)
        }
    }
}

fn invalid_time() -> ToolResult {
    ToolResult::needs_input(
        "invalid_schedule",
        "Укажите время в формате ЧЧ:ММ или положительную длительность.".into(),
    )
}
