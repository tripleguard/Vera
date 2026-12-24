use super::*;
use crate::{history::Role, Language};
fn at(s: &str) -> Stamp {
    timestamp(s).unwrap()
}
fn ask(s: &str, en: bool) -> Option<Request> {
    conversational_request(
        &[(Role::User, s.into())],
        if en { Language::En } else { Language::Ru },
        at("2026-03-10-10-00-00"),
    )
}
fn clear(s: &str, reply: &str, en: bool) -> Option<Request> {
    conversational_request(
        &[
            (Role::User, s.into()),
            (
                Role::Assistant,
                if en { dialog::ASK_EN } else { dialog::ASK_RU }.into(),
            ),
            (Role::User, reply.into()),
        ],
        if en { Language::En } else { Language::Ru },
        at("2026-03-10-10-00-00"),
    )
}
#[test]
fn explicit_daily_requests_need_a_time_not_a_default() {
    for s in [
        "Каждое утро выдавай сводку новостей",
        "присылай мне новости по теме ИТ каждый день",
        "запускай доту каждый день",
    ] {
        assert!(matches!(ask(s, false), Some(Request::Clarify(_))), "{s}")
    }
    for s in [
        "every morning give me an IT news roundup",
        "launch Dota every day",
    ] {
        assert!(matches!(ask(s, true), Some(Request::Clarify(_))), "{s}")
    }
    let Some(Request::Add(t)) = clear("каждое утро выдавай сводку новостей", "В 8:30", false)
    else {
        panic!()
    };
    assert_eq!(t.time, "08:30");
    assert_eq!(t.task_text, "Главные новости");
    let Some(Request::Add(t)) = ask("запускай доту каждый день в 5 вечера", false)
    else {
        panic!()
    };
    assert_eq!(t.time, "17:00");
    assert_eq!(t.task_text, "Запуск Dota 2");
    let Some(Request::Add(t)) = ask("Every day at 5 pm launch Dota", true) else {
        panic!()
    };
    assert_eq!(t.time, "17:00");
    let Some(Request::Add(t)) = clear("Every morning give me defence news", "8", true) else {
        panic!()
    };
    assert_eq!(t.task_text, "Defence news");
    let Some(Request::Add(t)) = clear(
        "каждое утро присылай новости по военному делу",
        "08:30",
        false,
    ) else {
        panic!()
    };
    assert_eq!(t.task_text, "Новости обороны");
    for s in [
        "Не запускай Доту каждый день в 17:00",
        "что значит запускай доту каждый день в 17:00?",
        "напиши код: every day open app",
        "скажи «открой приложение каждый день»",
        "запускай доту и выключай компьютер каждый день в 17:00",
    ] {
        assert!(ask(s, false).is_none(), "{s}")
    }
    for invalid in ["25:90", "5", "15 pm"] {
        assert!(
            matches!(
                clear("запускай доту каждый день", invalid, false),
                Some(Request::Clarify(_))
            ),
            "{invalid}"
        )
    }
    assert!(ask("08:30", false).is_none());
    assert!(clear(
        "каждое утро выдавай сводку новостей",
        "расскажи анекдот",
        false
    )
    .is_none());
}
#[test]
fn overdue_slots_require_scoped_consent_after_restart_and_execute_at_most_once() {
    let root = tempfile::tempdir().unwrap();
    let stop = AtomicBool::new(false);
    let s = Schedule::open(root.path());
    let now = at("2026-03-10-18-10-00");
    let Some(Request::Add(mut task)) = ask("запускай доту каждый день в 5 вечера", false)
    else {
        panic!()
    };
    task.created_at = now.format(FORMAT).to_string();
    let id = task.id.clone();
    s.execute(Request::Add(task.clone()), &stop);
    s.execute(Request::Add(task), &stop);
    assert_eq!(s.list().unwrap().as_array().unwrap().len(), 1);
    assert!(
        s.poll(now, None).unwrap().is_none(),
        "no retroactive run on creation"
    );
    let late = at("2026-03-11-18-10-00");
    let Some(Tick::Missed(t)) = s.poll(late, None).unwrap() else {
        panic!()
    };
    let slot = t.pending_slot.unwrap();
    let restarted = Schedule::open(root.path());
    assert_eq!(restarted.notices().unwrap()[0]["pending"], slot);
    assert!(
        restarted.poll(late, None).unwrap().is_none(),
        "restart cannot run or double-prompt"
    );
    assert!(restarted
        .decide(&id, "2026-03-10-17-00-00", true, late)
        .is_err());
    restarted.decide(&id, &slot, false, late).unwrap();
    assert!(restarted.poll(late, None).unwrap().is_none());
    let again = at("2026-03-12-19-40-00");
    let Some(Tick::Missed(t)) = restarted.poll(again, None).unwrap() else {
        panic!()
    };
    let slot = t.pending_slot.unwrap();
    restarted.decide(&id, &slot, true, again).unwrap();
    assert!(restarted.decide(&id, &slot, true, again).is_err());
    let Some(Tick::Ready(t)) = restarted.poll(again, None).unwrap() else {
        panic!()
    };
    assert!(restarted.poll(again, None).unwrap().is_none());
    restarted.finish(&t, true, false, "test launch").unwrap();
    assert_eq!(restarted.list().unwrap()[0]["run_count"], 1);
    let next = at("2026-03-13-17-00-05");
    let Some(Tick::Ready(t)) = restarted
        .poll(next, Some(next - TimeDelta::seconds(30)))
        .unwrap()
    else {
        panic!()
    };
    restarted.finish(&t, true, false, "test launch").unwrap();
    assert_eq!(restarted.list().unwrap()[0]["run_count"], 2);
    assert!(restarted.poll(next, None).unwrap().is_none());
}
#[test]
fn repeated_time_clarification_keeps_its_original_scope() {
    let c = vec![
        (Role::User, "Every morning give me IT news".into()),
        (Role::Assistant, dialog::ASK_EN.into()),
        (Role::User, "25:90".into()),
        (Role::Assistant, dialog::ASK_EN.into()),
        (Role::User, "08:40".into()),
    ];
    let Some(Request::Add(t)) = conversational_request(&c, Language::En, at("2026-03-10-10-00-00"))
    else {
        panic!()
    };
    assert_eq!(t.time, "08:40");
    assert_eq!(t.task_text, "IT news");
}
#[test]
fn settings_creates_native_news_only_in_explicit_action_mode() {
    let dir = tempfile::tempdir().unwrap();
    let s = Schedule::open(dir.path());
    let t = Task {
        task_text: "сводку новостей по ИТ".into(),
        ..Task::default()
    };
    let reminder = Task {
        task_text: "запускай доту".into(),
        notify_only: true,
        ..Task::default()
    };
    s.replace(json!([t, reminder])).unwrap();
    let data = s.list().unwrap();
    assert_eq!(data[0]["routine"]["topic"], "tech");
    assert!(data[1].get("routine").is_none());
    assert_eq!(data[1]["notify_only"], true);
}
#[test]
fn no_profile_edit_can_forge_catch_up_consent_or_dedup_state() {
    let root = tempfile::tempdir().unwrap();
    let s = Schedule::open(root.path());
    let stop = AtomicBool::new(false);
    let Some(Request::Add(t)) = ask("Every day at 5 pm launch Dota", true) else {
        panic!()
    };
    s.execute(Request::Add(t), &stop);
    let now = at("2026-03-10-18-00-00");
    let Some(Tick::Missed(_)) = s.poll(now, None).unwrap() else {
        panic!()
    };
    let mut list = s.list().unwrap();
    list[0]["approved_at"] = json!("2026-03-10-18-00-00");
    list[0]["run_count"] = json!(12);
    list[0]["result_at"] = json!("fake");
    s.replace(list).unwrap();
    assert!(s.poll(now, None).unwrap().is_none());
    assert_eq!(s.list().unwrap()[0]["run_count"], 0);
}

#[test]
fn schedule_names_are_optional_and_independent_from_instructions() {
    let root = tempfile::tempdir().unwrap();
    let schedule = Schedule::open(root.path());
    let tasks = ["Пришли главные новости", "Пришли ИТ-новости"].map(|text| Task {
        task_text: text.into(),
        ..Task::default()
    });
    let mut list = json!(tasks);
    assert!(list[0].get("name").is_none());
    list[1]["name"] = json!("Утренняя сводка");
    schedule.replace(list).unwrap();
    let mut saved = Schedule::open(root.path()).list().unwrap();
    assert!(saved[0].get("name").is_none());
    assert_eq!(saved[1]["name"], "Утренняя сводка");
    assert_eq!(saved[1]["task_text"], "Пришли ИТ-новости");
    assert_eq!(saved[1]["routine"]["topic"], "tech");
    assert!(saved[0].get("routine").is_some());
    saved[1]["name"] = json!("я".repeat(101));
    assert!(schedule.replace(saved).is_err());
}
