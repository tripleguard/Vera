use super::{Routine, Tick};
use crate::{
    native_text,
    tools::{self, ToolResult},
    Event, Kernel, Language,
};
use chrono::{DateTime, Local, NaiveDateTime};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Fixed clocks and Windows stubs are only available in a fixture build and an
/// explicitly enabled isolated fixture profile, never from chat or settings.
impl Kernel {
    pub(crate) fn automation_now(&self) -> DateTime<Local> {
        #[cfg(feature = "web-fixtures")]
        if self.system_fixture.load(Ordering::Acquire) {
            if let Some(t) =
                std::fs::read_to_string(self.profile_dir.join("fixture-automation-clock.txt"))
                    .ok()
                    .filter(|s| s.len() < 64)
                    .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
            {
                return t.with_timezone(&Local);
            }
        }
        Local::now()
    }
    pub(crate) async fn heartbeat_tick(
        &self,
        now: DateTime<Local>,
        previous: Option<NaiveDateTime>,
    ) {
        let wall = now.naive_local();
        for _ in 0..super::MAX_ITEMS {
            let schedule = self.heartbeat.clone();
            let Ok(Ok(Some(tick))) =
                tokio::task::spawn_blocking(move || schedule.poll(wall, previous)).await
            else {
                break;
            };
            let mut task = match tick {
                Tick::Missed(t) => {
                    let en = t
                        .routine
                        .as_ref()
                        .map(Routine::english)
                        .unwrap_or_else(|| self.inner.lock().unwrap().language.is_en());
                    let message = t.missed_message(en);
                    self.publish_reminder(Event::ReminderDue {
                        reminder_id: format!("automation-{}", t.id),
                        timer: false,
                        message,
                    })
                    .await;
                    continue;
                }
                Tick::Ready(t) => t,
            };
            let en = task
                .routine
                .as_ref()
                .map(Routine::english)
                .unwrap_or_else(|| self.inner.lock().unwrap().language.is_en());
            let mut announce = true;
            let result = if task.monitor {
                if let Some(watch) = tools::monitor::Watch::parse(&task.task_text) {
                    let reading = watch
                        .check(
                            &self.web_http,
                            &self.profile_dir,
                            task.last_state.as_deref(),
                        )
                        .await;
                    announce = reading.announce;
                    task.last_state = Some(reading.state);
                    reading.result
                } else {
                    ToolResult::error("invalid_monitor", "Проверьте параметры фоновой задачи.")
                }
            } else if task.notify_only {
                ToolResult::ok(task.task_text.clone())
            } else if let Some(routine) = &task.routine {
                match routine {
                    Routine::News { topic, english } => {
                        let schedule = self.heartbeat.clone();
                        match tokio::task::spawn_blocking(move || schedule.seen()).await {
                            Ok(Ok(seen)) => {
                                let (result, keys) = tools::web::digest::run(
                                    &self.web_http,
                                    &self.profile_dir,
                                    topic,
                                    *english,
                                    now.timestamp(),
                                    &seen,
                                )
                                .await;
                                task.seen.retain(|k| k.fresh(now.timestamp()));
                                task.seen.extend(keys);
                                result
                            }
                            _ => ToolResult::error(
                                "schedule_history",
                                if en {
                                    "News history is unavailable; no digest was sent."
                                } else {
                                    "История подборок недоступна, сводка не отправлена."
                                },
                            ),
                        }
                    }
                    Routine::Launch { app, .. } => {
                        let app = app.clone();
                        let profile = self.profile_dir.clone();
                        let fixture = self.system_fixture.load(Ordering::Acquire);
                        let mut result = tokio::task::spawn_blocking(move || {
                            if let Some(r) = super::steam::open_shortcut(&app, &profile, fixture) {
                                return r;
                            }
                            tools::system::Action::App(tools::system::App::Open, app).execute(
                                &profile,
                                Arc::new(AtomicBool::new(false)),
                                fixture,
                            )
                        })
                        .await
                        .unwrap_or_else(|_| {
                            ToolResult::partial(
                                "scheduled_unknown",
                                if en {
                                    "The result of the launch is unknown."
                                } else {
                                    "Исход запуска неизвестен."
                                }
                                .into(),
                            )
                        });
                        result.message = native_text::tool_text(
                            if en { Language::En } else { Language::Ru },
                            "open_app",
                            &result,
                        )
                        .into_owned();
                        result
                    }
                }
            } else {
                self.perform_scheduled(&task.task_text).await
            };
            let schedule = self.heartbeat.clone();
            let outcome = result.outcome;
            let message = result.message;
            let notification = message.clone();
            let id = task.id.clone();
            let routine = task.routine.is_some();
            let saved = tokio::task::spawn_blocking(move || {
                schedule.finish(&task, outcome == "ok", outcome == "partial", &message)
            })
            .await;
            match saved {
                Ok(Ok(true)) if announce && routine => {
                    // Only the toast is short; a renderer fetches the complete durable digest with links.
                    let toast = if en {
                        "The scheduled task has finished. Open Vera to see its result."
                    } else {
                        "Периодическая задача завершена. Результат доступен в Вере."
                    };
                    self.publish_reminder(Event::ReminderDue {
                        reminder_id: format!("automation-{id}"),
                        timer: false,
                        message: toast.into(),
                    })
                    .await;
                }
                Ok(Ok(true)) if announce => self.background.post(id, notification),
                Ok(Ok(_)) => (),
                _ => self.background.post(
                    id,
                    if en {
                        "Could not save the result of the scheduled task."
                    } else {
                        "Не удалось сохранить результат периодической задачи."
                    }
                    .into(),
                ),
            }
        }
    }
}
