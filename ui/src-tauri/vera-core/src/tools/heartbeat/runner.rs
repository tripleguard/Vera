use super::{Routine, Task, Tick};
use crate::{
    native_text,
    tools::{self, ToolResult},
    Event, Kernel, Language, Request, Role,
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
    fn delivery_folder(&self) -> std::io::Result<std::path::PathBuf> {
        use crate::tools::local_path::{local_path,pin_directory_tree};
        use std::{fs,io,path::PathBuf};
        // Profile paths can contain mixed separators on Windows (e.g. join("Vera/data")).
        // Normalize the spelling before checking a handle, never resolve through aliases or reparse points.
        let root=self.profile_dir.to_str().and_then(local_path).map(PathBuf::from).ok_or(io::ErrorKind::InvalidInput)?;
        let _profile=pin_directory_tree(&root)?;
        let bucket=root.join("scheduled-deliveries");
        match fs::create_dir(&bucket){Ok(())=>(),Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(),Err(e)=>return Err(e)}
        let _bucket=pin_directory_tree(&bucket)?;
        let folder=bucket.join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&folder)?;
        Ok(folder)
    }
    fn scheduled_request(task: &Task) -> Request {
        Request {
            task_id: format!("scheduled-{}", uuid::Uuid::new_v4()),
            session_id: format!("schedule-{}", task.id),
            text: task.task_text.clone(),
            workspace: None,
            attachment_id: None,
            thinking_level: Default::default(),
            voice_input: false,
            background_voice: false,
        }
    }

    fn record_scheduled_reply(&self, request: &Request, message: &str) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        inner.history.scheduled_session(&request.session_id, &request.text)?;
        let id = inner.history.append_with_tools(&request.session_id, &request.task_id, Role::Assistant, message, &[])?;
        self.emit(request.message(Role::Assistant, message.into(), id, None));
        self.emit(request.event(crate::TaskState::Completed, None));
        Ok(())
    }

    fn queue_scheduled_turn(self: &Arc<Self>, task: Task, en: bool) {
        let mut request = Self::scheduled_request(&task);
        let id = request.task_id.clone();
        let label = if task.name.is_empty() { &task.task_text } else { &task.name };
        let (done, result) = tokio::sync::oneshot::channel();
        let submitted = self.inner.lock().unwrap().history.scheduled_session(&request.session_id, label);
        let submitted = submitted.and_then(|_| {
            if request.text.trim_start().starts_with('/') {
                return Err(if en { "Service commands cannot be scheduled." } else { "Служебные команды нельзя запускать по расписанию." }.into());
            }
            if crate::plan::report::Report::parse(&request.text).is_some() || crate::tools::artifact::Request::parse(&request.text).is_some() {
                // A new directory per run prevents overwrites even when successive reports have one name.
                let folder=self.delivery_folder().map_err(|e| if en {format!("Could not prepare the delivery folder ({e}).")} else {format!("Не удалось подготовить папку для результата ({e}).")})?;
                request.workspace=Some(folder);
            }
            self.scheduled_turns.lock().unwrap().insert(id.clone(), done);
            self.submit(request)
        });
        if submitted.is_err() {
            self.scheduled_turns.lock().unwrap().remove(&id);
        }
        // The normal chat queue bounds concurrent work. No polling, second model or stream copies.
        let kernel = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = match submitted {
                Ok(()) => result.await.unwrap_or_else(|_| Err(String::new())),
                Err(reason) => Err(reason),
            };
            let success = outcome.is_ok();
            let message = match outcome {
                Ok(()) => if en { "Result saved in chat." } else { "Результат сохранён в чате." }.to_owned(),
                Err(reason) if !reason.is_empty() => reason,
                Err(_) => if en { "Task cancelled or failed." } else { "Задача отменена или завершилась с ошибкой." }.to_owned(),
            };
            let schedule = kernel.heartbeat.clone();
            let notice = format!("{label} — {message}", label = if task.name.is_empty() { &task.task_text } else { &task.name });
            let saved = tokio::task::spawn_blocking(move || schedule.finish(&task, success, false, &message)).await;
            match saved {
                Ok(Ok(true)) => kernel.background.post(id, notice),
                Ok(Ok(false)) => (),
                _ => kernel.background.post(id, if en { "Schedule status could not be saved." } else { "Не удалось сохранить статус запуска." }.into()),
            }
        });
    }

    pub(crate) async fn heartbeat_tick(
        self: &Arc<Self>,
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
            if task.agent_task && !task.notify_only && !task.monitor && task.routine.is_none() {
                self.queue_scheduled_turn(task, en);
                continue;
            }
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
            let chat = (announce && !task.notify_only && !task.monitor).then(|| Self::scheduled_request(&task));
            let saved = tokio::task::spawn_blocking(move || {
                schedule.finish(&task, outcome == "ok", outcome == "partial", &message)
            })
            .await;
            if matches!(saved, Ok(Ok(true))) {
                if let Some(request) = chat {
                    if let Err(reason) = self.record_scheduled_reply(&request, &notification) {
                        self.background.post(format!("delivery-{id}"), reason);
                    }
                }
            }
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
