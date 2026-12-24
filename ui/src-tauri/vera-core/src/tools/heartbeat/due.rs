use super::*;

/// A missed slot is a question, not an instruction to replay an action.
/// Waiting slots are coalesced; the newest eligible occurrence replaces older unanswered ones.
pub(crate) enum Tick {
    Missed(Task),
    Ready(Task),
}
impl Task {
    fn latest(&self, now: Stamp) -> Option<Stamp> {
        if !self.enabled
            || self.routine.is_none()
                && !self.monitor
                && self.last_status.as_deref() == Some("running")
        {
            return None;
        }
        let created = timestamp(&self.created_at)?;
        let slot = if matches!(self.recurring.as_str(), "daily" | "weekdays" | "weekends") {
            (0..=7).find_map(|days| {
                let d = now.date().checked_sub_days(Days::new(days))?;
                let wd = d.weekday().number_from_monday();
                let t = d.and_time(clock(&self.time)?);
                (t <= now
                    && t >= created
                    && (self.recurring != "weekdays" || wd <= 5)
                    && (self.recurring != "weekends" || wd > 5))
                    .then_some(t)
            })?
        } else {
            self.due(now)?
        };
        if slot > now {
            return None;
        }
        let last = self
            .last_slot
            .as_deref()
            .or(self.last_run.as_deref())
            .and_then(timestamp);
        (!last.is_some_and(|last| last >= slot)).then_some(slot)
    }
    pub fn next_wall(&self, after: Stamp) -> Option<Stamp> {
        if self.recurring != "daily" {
            return None;
        }
        let first = after.date().and_time(clock(&self.time)?);
        if first >= after {
            Some(first)
        } else {
            first.checked_add_days(Days::new(1))
        }
    }
    pub fn missed_message(&self, english: bool) -> String {
        let when = self
            .pending_slot
            .as_deref()
            .and_then(timestamp)
            .map_or_else(String::new, |s| s.format("%Y-%m-%d %H:%M").to_string());
        if english {
            format!("Vera missed “{}” at {when}. Run it now?", self.task_text)
        } else {
            format!(
                "Вера пропустила «{}» ({when}). Выполнить сейчас?",
                self.task_text
            )
        }
    }
}
impl Schedule {
    pub fn poll(&self, now: Stamp, previous: Option<Stamp>) -> io::Result<Option<Tick>> {
        let _guard = self.guard.lock().unwrap();
        let mut tasks = self.load()?;
        let mut due: Vec<_> = tasks
            .iter()
            .enumerate()
            .filter_map(|(i, t)| Some((i, t.latest(now)?)))
            .collect();
        due.sort_by_key(|(_, t)| *t);
        for (i, slot) in due {
            let t = &mut tasks[i];
            let stamp = slot.format(FORMAT).to_string();
            let pending = t.pending_slot.as_deref() == Some(stamp.as_str());
            let approved = pending
                && t.approved_at
                    .as_deref()
                    .and_then(timestamp)
                    .is_some_and(|at| at <= now && now - at <= TimeDelta::minutes(10));
            // No grace interval on startup: even a one-second-old action needs permission.
            // A continuously running 30s heartbeat may legitimately wake after the scheduled second.
            let timely = slot == now
                || previous
                    .is_some_and(|p| p <= slot && now >= p && now - p <= TimeDelta::seconds(75));
            if !t.monitor && !approved && (pending || !timely) {
                if pending && t.approved_at.is_none() {
                    continue;
                }
                t.pending_slot = Some(stamp);
                t.approved_at = None;
                let task = t.clone();
                self.store(&tasks)?;
                return Ok(Some(Tick::Missed(task)));
            }
            t.last_slot = Some(stamp);
            t.pending_slot = None;
            t.approved_at = None;
            t.last_run = Some(now.format(FORMAT).to_string());
            t.last_status = Some("running".into());
            t.last_error = None;
            if t.recurring == "once" {
                t.enabled = false
            }
            let task = t.clone();
            self.store(&tasks)?;
            return Ok(Some(Tick::Ready(task)));
        }
        Ok(None)
    }
    pub fn decide(&self, id: &str, slot: &str, run: bool, now: Stamp) -> Result<Value, String> {
        let _guard = self.guard.lock().unwrap();
        let mut tasks = self.load().map_err(|_| "schedule_unavailable".to_owned())?;
        let t = tasks
            .iter_mut()
            .find(|t| t.id == id && t.enabled)
            .ok_or("schedule_changed")?;
        if t.pending_slot.as_deref() != Some(slot)
            || t.approved_at.is_some()
            || t.latest(now)
                .is_none_or(|latest| latest.format(FORMAT).to_string() != slot)
        {
            return Err("schedule_changed".into());
        }
        if run {
            t.approved_at = Some(now.format(FORMAT).to_string())
        } else {
            t.last_slot = Some(slot.to_owned());
            t.last_run = Some(now.format(FORMAT).to_string());
            t.pending_slot = None;
            t.approved_at = None;
            t.last_status = Some("skipped".into());
            if t.recurring == "once" {
                t.enabled = false
            }
        }
        self.store(&tasks)
            .map_err(|_| "schedule_save_failed".to_owned())?;
        Ok(json!({"status":if run {"approved"}else{"skipped"}}))
    }
    pub fn seen(&self) -> io::Result<Vec<NewsKey>> {
        let _guard = self.guard.lock().unwrap();
        Ok(self.load()?.into_iter().flat_map(|t| t.seen).collect())
    }
    pub fn notices(&self) -> Result<Value, String> {
        let _guard = self.guard.lock().unwrap();
        let tasks = self.load().map_err(|_| "schedule_unavailable".to_owned())?;
        Ok(json!(tasks.iter().filter(|t|t.enabled && t.pending_slot.is_some()||t.routine.is_some() && t.last_result.is_some()).map(|t|
            json!({"id":t.id,"label":t.task_text,"pending":if t.enabled{t.pending_slot.as_ref()}else{None},"approved":t.approved_at.is_some(),"run":t.result_at,"message":t.last_result,"status":t.last_status})
        ).collect::<Vec<_>>()))
    }
}
