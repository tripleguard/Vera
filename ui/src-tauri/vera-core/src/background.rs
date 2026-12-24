//! Completion events wake the existing turn loop. Only dependent work needs inference.
use crate::{Event, Kernel};
use std::{collections::VecDeque, sync::Mutex};
use tokio::sync::Notify;

// A single-use capability lives only until the specific shell operation exits.
// Its sender belongs to the output reader, never to the model or the renderer.
pub(crate) struct Signal {
    pub inbox: std::sync::Arc<Inbox>,
    pub sender: Option<tokio::sync::oneshot::Sender<Option<String>>>,
}
impl From<std::sync::Arc<Inbox>> for Signal {
    fn from(inbox: std::sync::Arc<Inbox>) -> Self {
        Self {
            inbox,
            sender: None,
        }
    }
}
impl Signal {
    pub fn finish(self, project: &str, status: Option<bool>, output: &[u8]) {
        let success = status == Some(true);
        if let Some(tx) = self.sender {
            let tail = success.then(|| {
                String::from_utf8_lossy(&output[output.len().saturating_sub(1200)..])
                    .trim()
                    .to_owned()
            });
            if tx.send(tail).is_ok() && success {
                self.inbox.wake.notify_one();
                return;
            }
        }
        let outcome = match status {
            Some(true) => "команда завершилась успешно",
            Some(false) => "команда завершилась с ошибкой",
            None => "терминал закрыт, результат неизвестен",
        };
        self.inbox.post(
            uuid::Uuid::new_v4().simple().to_string(),
            format!("{project} — {outcome}."),
        );
    }
}

pub(super) struct Pending {
    pub request: crate::Request,
    pub message_id: u64,
    pub scope: String,
    pub epoch:String,
    pub receiver: tokio::sync::oneshot::Receiver<Option<String>>,
}
pub(super) struct Evidence {
    pub message_id: u64,
    pub tail: String,
    pub previous: crate::plan::Plan,
    pub empty_root: bool,
}

impl crate::Inner {
    pub(super) fn forget_pending(&mut self, session: &str) {
        self.waiting.retain(|p| p.request.session_id != session);
    }
    pub(super) fn next_request(
        &mut self,
        inbox: &Inbox,
    ) -> Option<(crate::Request, Option<Evidence>)> {
        if let Some(request) = self.queue.pop_front() {
            return Some((request, None));
        }
        if self.pending_speech.is_some()
            || matches!(
                self.voice.speech,
                crate::SpeechPhase::Synthesizing | crate::SpeechPhase::Playing
            )
        {
            return None;
        }
        use tokio::sync::oneshot::error::TryRecvError;
        for _ in 0..self.waiting.len() {
            let mut item = self.waiting.pop_front()?;
            match item.receiver.try_recv() {
                Err(TryRecvError::Empty) => self.waiting.push_back(item),
                Ok(Some(tail)) => {
                    if !self.history.scope_now(&item.request.session_id).ok().flatten().is_some_and(|s|s.epoch==item.epoch) || item
                        .request
                        .workspace
                        .as_deref()
                        .and_then(crate::tools::project_memory::scope)
                        .as_ref()
                        != Some(&item.scope)
                    {
                        inbox.post(
                            item.request.task_id,
                            "Папка проекта изменилась. Продолжение отменено.".into(),
                        );
                        continue;
                    }
                    let Ok(Some((previous, false))) =
                        self.history.load_plan(&item.request.session_id)
                    else {
                        inbox.post(
                            item.request.task_id,
                            "Сохранённый план недоступен. Продолжение отменено.".into(),
                        );
                        continue;
                    };
                    if !previous.stages.contains(&crate::plan::Stage::FollowUp) {
                        continue;
                    }
                    // begin() already runs on the blocking worker. Look at most one entry.
                    let empty_root = item
                        .request
                        .workspace
                        .as_deref()
                        .and_then(|path| std::fs::read_dir(path).ok())
                        .is_some_and(|mut dir| dir.next().is_none());
                    return Some((
                        item.request,
                        Some(Evidence {
                            message_id: item.message_id,
                            tail,
                            previous,
                            empty_root,
                        }),
                    ));
                }
                Ok(None) | Err(TryRecvError::Closed) => {}
            }
        }
        None
    }
}

// A shared launch verb can govern several unordered outcomes. Compile only
// an unambiguous set of operations on the current project. Qualifiers such as
// a specific package, a shell command or negation must never be dropped.
fn joint(text: &str, recent: bool) -> Option<(String, String, crate::tools::project::Intent)> {
    use crate::tools::project;
    if text.len() > 512
        || !text
            .chars()
            .all(|c| c.is_alphabetic() || c.is_whitespace() || ",.!".contains(c))
    {
        return None;
    }
    let words = crate::tools::words_outside_quotes(text);
    let mut terms = words.iter().map(String::as_str).filter(|w| {
        !matches!(
            *w,
            "пожалуйста"
                | "проекта"
                | "проект"
                | "проекте"
                | "в"
                | "фоне"
                | "фоново"
                | "project"
                | "the"
                | "background"
                | "in"
        )
    });
    // A noun governed by "compile" alone does not grant test execution.
    match (
        terms.next(),
        terms.next(),
        terms.next(),
        terms.next(),
        terms.next(),
    ) {
        (
            Some("запусти" | "выполни" | "прогони" | "run"),
            Some(a),
            Some("и" | "and"),
            Some(b),
            None,
        ) if matches!(
            (a, b),
            ("сборку" | "компиляцию" | "build", "тесты" | "tests")
                | ("тесты" | "tests", "сборку" | "компиляцию" | "build")
        ) =>
        {
            ()
        }
        (
            Some("собери" | "скомпилируй"),
            Some("с"),
            Some("запуском" | "прогоном"),
            Some("тестов"),
            None,
        ) => (),
        _ => return None,
    }
    let i = project::intent(text, recent)?;
    if !i.run || i.write || i.preview {
        return None;
    }
    let first = "Собери проект в фоне".to_owned();
    let intent = project::intent(&first, true)?;
    let next = if i.background {
        "Запусти тесты проекта в фоне"
    } else {
        "Запусти тесты проекта"
    };
    Some((first, next.into(), intent))
}

// Split only an explicit sequence after a finite project command. Quoted examples,
// shell strings and long-lived servers must never become another instruction.
pub(super) fn sequence(
    text: &str,
    recent: bool,
) -> Option<(String, String, crate::tools::project::Intent)> {
    use crate::tools::{local_path, project, words_outside_quotes};
    static THEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)(?:[.,;!]?\s+)(?:(?:и|а)\s+)?(?:затем|потом|далее|после\s+(?:этого|завершения(?:\s+(?:сборки|команды|процесса))?|сборки|компиляции)|по\s+завершении|then)\b[\s,:—-]+|,?\s+и\s+"
    ).unwrap()
    });
    for m in THEN.find_iter(text) {
        let first = text[..m.start()].trim();
        let rest = text[m.end()..].trim();
        let mut quote = None;
        for c in first.chars() {
            if quote == Some(c) {
                quote = None
            } else if quote.is_none() {
                quote = local_path::end_quote(c)
            }
        }
        if quote.is_some() || rest.is_empty() {
            continue;
        }
        // A bare conjunction may simply join arguments of one command.
        if m.as_str()
            .trim_matches(|c: char| c.is_whitespace() || c == ',')
            .to_lowercase()
            == "и"
            && project::intent(rest, true).is_none()
        {
            continue;
        }
        if let Some((build, tests, intent)) = joint(first, recent) {
            return Some((build, format!("{tests}, затем {rest}"), intent));
        }
        let Some(mut i) = project::intent(first, recent) else {
            continue;
        };
        if !i.run {
            continue;
        }
        if i.preview
            || !(i.background || i.may_detach)
            || words_outside_quotes(first)
                .iter()
                .any(|w| w.starts_with("сервер") || w == "server")
        {
            return None;
        }
        i.terminal = true;
        i.background = true;
        return Some((first.into(), rest.into(), i));
    }
    joint(text, recent)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unordered_goals_require_explicit_execution() {
        for text in [
            "Запусти сборку и тесты проекта",
            "Выполни тесты и сборку проекта",
            "Собери проект с прогоном тестов",
        ] {
            let (build, tests, intent) = sequence(text, false).unwrap_or_else(|| panic!("{text}"));
            assert!(intent.terminal && intent.background && !intent.write);
            assert!(build.starts_with("Собери") && !build.contains("тест"));
            assert!(tests.starts_with("Запусти тесты"));
        }
        for text in [
            "Собери проект с тестами",
            "Собери проект и тесты",
            "Запусти сборку без тестов",
            "Объясни сборку и тесты проекта",
            "Запусти сборку и тесты проекта в другом каталоге",
            "Напиши инструкцию «Запусти тесты и сборку проекта»",
            "Запусти сборку и тесты проекта?",
        ] {
            assert!(sequence(text, false).is_none(), "{text}");
        }
    }

    #[test]
    fn only_a_finite_execution_creates_a_follow_up() {
        for text in [
            "Собери проект, затем проверь результат",
            "Выполни тесты проекта в фоне, после завершения создай файл итог.txt",
            "Собери проект и запусти тесты проекта",
        ] {
            let (_, rest, i) = sequence(text, false).unwrap_or_else(|| panic!("{text}"));
            assert!(i.background && i.terminal && !rest.is_empty());
        }
        for text in [
            "Объясни «собери проект, затем запусти тесты»",
            "Выполни в терминале проекта «echo foo, затем удали файл»",
            "Не запускай сборку, затем запусти тесты",
            "Запусти сервер проекта в фоне и проверь сайт",
            "Собери проект и дождись результата",
            "Напиши код проекта, затем выполни его",
        ] {
            assert!(sequence(text, false).is_none(), "{text}");
        }
    }
}

#[derive(Default)]
pub(crate) struct Inbox {
    pub wake: Notify,
    items: Mutex<VecDeque<(String, String)>>,
}
impl Inbox {
    pub fn post(&self, key: String, text: String) {
        let mut items = self.items.lock().unwrap();
        items.retain(|(id, _)| id != &key);
        if items.len() >= 32 {
            items.pop_front();
        }
        items.push_back((key, text.chars().take(360).collect()));
        drop(items);
        self.wake.notify_one();
    }
    #[cfg(test)]
    pub fn pop(&self) -> Option<(String, String)> {
        self.items.lock().unwrap().pop_front()
    }
}
impl Kernel {
    // The final Chat and TaskStatus events and this delivery share the turn lock.
    // A pending user turn always takes precedence over a completion.
    pub(crate) fn deliver_background(&self) -> Option<String> {
        let inner = self.inner.lock().unwrap();
        if inner.active.is_some()
            || !inner.queue.is_empty()
            || inner.pending_speech.is_some()
            || matches!(
                inner.voice.speech,
                crate::SpeechPhase::Synthesizing | crate::SpeechPhase::Playing
            )
        {
            return None;
        }
        let mut items = self.background.items.lock().unwrap();
        if items.is_empty() {
            return None;
        }
        let count = items.len();
        let mut message = items
            .drain(..)
            .rev()
            .take(5)
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n");
        if count > 5 {
            message.push_str(&format!("\nЕщё событий — {}", count - 5))
        }
        self.emit(Event::ReminderDue {
            reminder_id: format!("background-{}", uuid::Uuid::new_v4().simple()),
            timer: false,
            message: message.clone(),
        });
        Some(message)
    }
}
