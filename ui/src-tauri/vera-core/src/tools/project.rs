use super::{local_path, words_outside_quotes, ToolResult};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_intent() {
        for s in [
            "Пример: создай сайт",
            "Напиши скрипт Bash для анализа файлов проекта",
            "Напиши отчёт о проверке проекта",
            "Объясни как запустить проект",
            "Не запускай сайт",
            "Покажи команду «создай проект»",
            "Выполни команду в Bash в рабочей папке",
            "Открой сайт https://example.org",
            "Я создал проект",
            "Ты можешь создать сайт?",
            "Добавь сайт в закладки",
            "Открой страницу в браузере",
            "Напиши код для сайта в ответе",
            "Создай презентацию о сайтах",
            "Создай файл «заметка.txt» с текстом «Привет»",
        ] {
            assert!(intent(s, false).is_none(), "{s}");
        }
        assert!(intent("What is the exact name of the test environment in our fictional project? Return only the name.",false).is_none());
        assert!(intent("Please test the project",false).unwrap().run);
        let write = intent(
            "Создай в проекте demo/index.html, внутри только заголовок",
            false,
        )
        .unwrap();
        assert!(write.write && !write.preview && !write.run && write.auto_preview);
        for text in [
            "Создай сайт, но не открывай его",
            "Создай сайт без запуска",
            "Создай index.html без предпросмотра",
        ] {
            let i = intent(text, false).unwrap();
            assert!(i.write && !i.preview && !i.auto_preview && !i.run);
        }
        let files = intent("В проекте создай список без пробелов и без кавычек.", false).unwrap();
        assert!(files.write && !files.run && !files.preview && !files.auto_preview);
        for text in ["В проекте не создай файл без комментариев",
            "В проекте создай список без пробелов и без разрешения", "In the project do not write files without headers"] {
            assert!(intent(text, false).is_none());
        }
        let launch = intent("Запусти сайт в браузере", false).unwrap();
        assert!(launch.preview && !launch.run && !launch.write);
        let ps = intent("Выполни тесты проекта в PowerShell", false).unwrap();
        assert!(ps.ps && ps.run && !ps.write);
        let service = intent(
            "Запусти сервер проекта в фоне и проверь сайт в браузере",
            false,
        )
        .unwrap();
        assert!(service.terminal && service.background && service.preview && !service.write);
        assert!(intent("Через терминал покажи версию Node", false).unwrap().terminal);
        assert!(intent("Не проверяй версию в терминале", false).is_none());
        let shell = intent("Выполни тесты в постоянном терминале", false).unwrap();
        assert!(shell.terminal && !shell.background && !shell.preview && shell.may_detach);
        assert!(
            !intent("Выполни тесты проекта и дождись результата", false)
                .unwrap()
                .may_detach
        );
        assert!(intent("Не запускай сервер в фоне", false).is_none());
        assert!(intent("Собери проект", false).unwrap().background);
        assert!(
            !intent("Собери проект и дождись окончания", false)
                .unwrap()
                .background
        );
    }
    #[cfg(windows)]
    #[test]
    fn verified_mutation_distinguishes_noop_directory_and_same_length_edit(){
        use serde_json::json;
        let d=tempfile::tempdir().unwrap();
        let stop=AtomicBool::new(false);
        let dir=json!({"path":"src"});
        let first=change(d.path(),dir.clone(),true,&stop);
        let again=change(d.path(),dir,true,&stop);
        assert_eq!(first.outcome,"ok");assert!(first.project_changed);
        assert_eq!(again.outcome,"ok");assert!(!again.project_changed);
        let created=change(d.path(),json!({"path":"src/a.txt","content":"alpha"}),false,&stop);
        let same=change(d.path(),json!({"path":"src/a.txt","old":"alpha","content":"alpha"}),false,&stop);
        let changed=change(d.path(),json!({"path":"src/a.txt","old":"alpha","content":"bravo"}),false,&stop);
        assert!(created.project_changed);assert_eq!(same.outcome,"ok");assert!(!same.project_changed);
        assert_eq!(created.verified_artifact("project_write").as_deref(), Some("src/a.txt"));
        assert!(created.verified_artifact("project_read").is_none());
        assert!(changed.project_changed);assert_eq!(fs::read_to_string(d.path().join("src/a.txt")).unwrap(),"bravo");
        stop.store(true,Ordering::Release);
        assert!(!change(d.path(),json!({"path":"src/a.txt","old":"bravo","content":"alpha"}),false,&stop).project_changed);
    }
    #[cfg(windows)]
    #[test]
    fn scoped_edits() {
        use serde_json::json;
        let d = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let apply = |args| change(d.path(), args, false, &stop);
        for p in [
            "../f",
            "C:/f",
            ".git/config",
            "dir/NUL.js",
            "a:b",
            "dir/.env",
            "a/../f",
            "/tmp/x",
        ] {
            assert_eq!(
                apply(json!({"path":p,"content":"bad"})).outcome,
                "error",
                "{p}"
            );
        }
        let p = "проект/test.js";
        let nested = "проект/директория";
        assert_eq!(
            change(d.path(), json!({"path":nested}), true, &stop).outcome,
            "ok"
        );
        assert!(d.path().join(nested).is_dir());
        let crlf = "проект/строки.js";
        fs::write(d.path().join(crlf), "a\r\nb\r\n").unwrap();
        assert_eq!(
            apply(json!({"path":crlf,"old":"a\nb","content":"a\nc"})).outcome,
            "ok"
        );
        assert_eq!(
            fs::read_to_string(d.path().join(crlf)).unwrap(),
            "a\r\nc\r\n"
        );
        let create = json!({"path":p,"content":"one two one"});
        assert_eq!(apply(create.clone()).outcome, "ok");
        assert_eq!(apply(create).outcome, "error");
        assert_eq!(
            apply(json!({"path":p,"old":"one","content":"bad"})).outcome,
            "error"
        );
        assert_eq!(
            apply(json!({"path":p,"old":"two","content":"2"})).outcome,
            "ok"
        );
        let a = apply(json!({"path":p,"old":"one","content":"first","all":true}));
        assert_eq!(a.outcome, "ok");
        let a = apply(json!({"path":p,"old":"first","content":"one","all":true}));
        assert_eq!(a.outcome, "ok");
        stop.store(true, Ordering::Release);
        assert_eq!(
            apply(json!({"path":p,"old":"2","content":"bad"})).outcome,
            "error"
        );
        assert_eq!(fs::read_to_string(d.path().join(p)).unwrap(), "one 2 one");
    }
}

#[derive(Debug, Default)]
pub(crate) struct Intent {
    pub auto_preview: bool,
    pub write: bool,
    pub run: bool,
    pub preview: bool,
    pub ps: bool,
    pub terminal: bool,
    pub background: bool,
    pub may_detach: bool,
    pub interact: bool,
}
pub(crate) fn intent(text: &str, recent: bool) -> Option<Intent> {
    let w = words_outside_quotes(text);
    let has = |stems: &[&str]| w.iter().any(|a| stems.iter().any(|s| a.starts_with(s)));
    let is = |list: &[&str]| w.iter().any(|a| list.contains(&a.as_str()));
    if is(&[
        "пример",
        "объясни",
        "представь",
        "допустим",
        "example",
        "never",
        "don",
        "нельзя",
        "никогда",
        "инструкция",
        "промпт",
        "процитируй",
        "переведи",
        "расскажи",
        "explain",
        "how",
        "как",
    ]) || w.first().is_some_and(|s| s == "что")
    {
        return None;
    }
    if is(&[
        "закладки",
        "историю",
        "заметку",
        "напоминание",
        "память",
        "презентацию",
        "ответе",
        "чате",
        "цитата",
        "цитату",
        "ли",
        "можешь",
        "умеешь",
    ]) {
        return None;
    }
    let project = has(&[
        "проект",
        "репозит",
        "workspace",
        "project",
        "repo",
        "директор",
        "каталог",
        "папк",
        "folder",
        "directory",
        "исходник",
    ]);
    let site =
        has(&["сайт", "лендинг", "страниц", "website", "webpage"]) || is(&["html", "htm", "site"]);
    let source = is(&[
        "py", "js", "jsx", "ts", "tsx", "rs", "css", "json", "vue", "go", "cpp", "java", "ps",
        "sh", "toml", "yaml", "sql", "mdx", "php", "svelte", "cs", "rb", "kt", "swift", "scss",
        "bat", "cmd",
    ]);
    let ps = is(&["powershell", "pwsh", "пауэршелл"]);
    let action = is(&[
        "создай",
        "сделай",
        "реализуй",
        "добавь",
        "разработай",
        "напиши",
        "исправь",
        "отредактируй",
        "измени",
        "замени",
        "обнови",
        "сверстай",
        "почини",
        "сохрани",
        "создайте",
        "сделайте",
        "исправьте",
        "измените",
        "create",
        "build",
        "make",
        "implement",
        "write",
        "edit",
        "fix",
        "replace",
        "update",
        "add",
    ]);
    let no_launch = w.windows(2).any(|p| {
        (p[0] == "не"
            && matches!(
                p[1].as_str(),
                "запускай" | "выполняй" | "открывай" | "проверяй"
            ))
            || (p[0] == "без"
                && matches!(
                    p[1].as_str(),
                    "запуска" | "выполнения" | "открытия" | "проверки" | "предпросмотра"
                ))
    });
    // A negative output modifier can restrict the representation of a file.
    // It must never relax a prohibition on an action or enable execution.
    let format_only = project && action && is(&["без", "without"])
        && !is(&["не","not"])
        && w.iter().enumerate().all(|(i,word)| match word.as_str() {
            "без" | "without" => w.get(i+1).is_some_and(|s| matches!(s.as_str(),
                "заголовка" | "заголовков" | "префикса" | "суффикса" | "кавычек" |
                "пробелов" | "отступов" | "комментариев" | "разметки" | "пояснений" |
                "headers" | "prefixes" | "suffixes" | "quotes" | "spaces" | "indentation" |
                "comments" | "markup" | "explanations")),
            _ => true,
        });
    let blocked = !format_only && is(&["не", "without", "not", "без"])
        && !(no_launch
            && w.iter()
                .filter(|x| matches!(x.as_str(), "не" | "без"))
                .count()
                == 1)
        || w.windows(2).any(|p| {
            matches!(p[0].as_str(), "только" | "only")
                && matches!(
                    p[1].as_str(),
                    "покажи"
                        | "напиши"
                        | "код"
                        | "объясни"
                        | "прочитай"
                        | "чтение"
                        | "анализ"
                        | "ответ"
                        | "в"
                        | "read"
                )
        });
    if blocked {
        return None;
    }
    if has(&["отчёт", "отчет", "презентац", "доклад", "статью", "рассказ"]) && !source
    {
        return None;
    }
    if is(&["напиши", "write"]) && !site && !source && !is(&["в", "in", "файл", "file"])
    {
        return None;
    }
    let write = action
        && (project
            || source
            || site
            || recent
                && has(&[
                    "файл",
                    "кнопк",
                    "цвет",
                    "текст",
                    "стил",
                    "заголов",
                    "код",
                    "функц",
                    "туда",
                    "добав",
                    "исправ",
                    "измени",
                ]));
    if no_launch || format_only {
        return write.then_some(Intent {
            write,
            ..Default::default()
        });
    }
    let explicit_terminal = w.windows(2).any(|p| matches!(
        (p[0].as_str(), p[1].as_str()),
        ("через", "терминал") | ("в", "терминале") | ("in", "terminal")
    ));
    // "the test environment" / "test results" are nouns, not permission to
    // run anything. Accept English "test" here only as an imperative verb.
    let test_command=w.first().is_some_and(|s|s=="test")||w.windows(2).any(|p|matches!(p[0].as_str(),"please"|"then"|"and"|"also")&&p[1]=="test");
    let launch = test_command || (explicit_terminal && !write && !is(&["напиши", "создай", "составь"])
        && is(&["проверь", "покажи", "выведи", "узнай", "посмотри", "check", "show"]))
        || is(&[
        "запусти",
        "выполни",
        "собери",
        "скомпилируй",
        "прогони",
        "протестируй",
        "run",
        "execute",
    ]);
    if is(&["bash"]) && !ps && !write {
        return None;
    }
    let local = write
        || has(&["сервер", "server"])
        || recent
        || project
        || is(&[
            "запусти",
            "html",
            "htm",
            "локальный",
            "локальную",
            "локально",
            "предпросмотр",
        ]);
    let interact = has(&["кнопк", "button"])
        && has(&[
            "проверь",
            "нажми",
            "кликни",
            "протестируй",
            "click",
            "check",
        ]);
    let preview = local
        && !text.contains("://")
        && (site || (recent || has(&["сервер", "server"])) && has(&["браузер", "предпросмотр"]))
        && (launch
            || has(&["открой", "предпросмотр", "preview", "open"])
            || interact
            || has(&["проверь", "check"]) && has(&["браузер", "browser"]));
    let wait = is(&["дождись", "жди", "синхронно", "дожидайся", "wait"]);
    let background = launch
        && (is(&["фоне", "фоново", "background"])
            || has(&["сервер", "devserver", "server"])
            || !preview
                && !wait
                && (is(&["скомпилируй", "build"])
                    || is(&["собери"])
                        && (project || source || recent || is(&["cargo", "npm", "приложение"]))));
    let terminal =
        background || launch && (has(&["постоянн", "сесси", "терминал"]) || is(&["terminal"]));
    let run = terminal
        || launch
            && (ps
                || is(&[
                    "bash",
                    "npm",
                    "cargo",
                    "python",
                    "node",
                    "тесты",
                    "tests",
                    "терминале",
                    "терминал",
                ])
                || !preview && (project || source || recent));
    (write || preview || run).then_some(Intent {
        auto_preview: write && !preview && !run && !launch,
        write,
        run,
        preview,
        ps,
        terminal,
        background,
        may_detach: run && !background && !preview && !write && !ps && !wait,
        interact,
    })
}

mod receipts;
pub(crate) use receipts::Writes;

pub(crate) fn path(root: &Path, rel: &str) -> Option<PathBuf> {
    if root.parent().is_none()
        || !root.is_absolute()
        || rel.len() > 220
        || rel.split(['/', '\\']).any(|s| {
            s.is_empty()
                || s.starts_with('.')
                || s.contains(':')
                || s.eq_ignore_ascii_case("node_modules")
                || s.eq_ignore_ascii_case("target")
        })
    {
        return None;
    }
    if rel.split(['/', '\\']).any(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "id_rsa" | "id_ed25519" | "credentials" | "secrets.json"
        ) || s.to_ascii_lowercase().ends_with(".pem")
    }) {
        return None;
    }
    let p = root.join(rel);
    local_path::local_path(p.to_str()?).map(PathBuf::from)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    path: String,
    content: String,
    #[serde(default)]
    old: String,
    #[serde(default)]
    all: bool,
}
#[cfg(test)]
fn change(root: &Path, args: serde_json::Value, dir: bool, stop: &AtomicBool) -> ToolResult {
    record_change(root, args, dir, false, None, stop, |_, _, _| {})
}
// Small models sometimes return an entire corrected source file for one matched
// fragment. Only strip context if both unchanged sides are present verbatim.
fn repair_fragment<'a>(source: &str, old: &str, replacement: &'a str) -> Option<&'a str> {
    let (left, right) = source.split_once(old)?;
    let left = left.trim_start();
    let right = right.trim_end();
    let candidate = replacement.trim();
    if left.len() + right.len() < 96 || candidate.len() < 96 {
        return Some(replacement);
    }
    let prefix = candidate.strip_prefix(left);
    let suffix = candidate.strip_suffix(right);
    if let Some(inner) = prefix.and_then(|s| s.strip_suffix(right)) {
        return Some(inner);
    }
    if left.len() >= 96 && prefix.is_some() || right.len() >= 96 && suffix.is_some() {
        return None;
    }
    Some(replacement)
}
#[test]
fn patch_does_not_duplicate_source() {
    let left = "const item = 1;\n".repeat(10);
    let source = format!("\n    {left}broken();\nrender();\n");
    let fixed = source.replace("broken", "working");
    assert_eq!(
        repair_fragment(&source, "broken", fixed.trim()),
        Some("working")
    );
    assert_eq!(
        repair_fragment(&source, "broken", "working"),
        Some("working")
    );
    assert_eq!(
        repair_fragment(&source, "broken", &fixed.replace("render", "other")),
        None
    );
}
pub(crate) fn record_change(
    root: &Path,
    args: serde_json::Value,
    dir: bool,
    repair: bool,
    format: Option<&crate::requirements::Format>,
    stop: &AtomicBool,
    record: impl FnOnce(&str, Option<String>, String),
) -> ToolResult {
    let invalid = || {
        ToolResult::error(
            "project_input",
            "Нужен относительный путь в проекте без .. и скрытых папок.",
        )
    };
    if dir && !args.as_object().is_some_and(|o| o.len() == 1) {
        return invalid();
    }
    let Ok(Change {
        path: rel,
        content,
        old,
        all,
    }) = serde_json::from_value(if dir {
        serde_json::json!({"path":args["path"],"content":""})
    } else {
        args
    })
    else {
        return invalid();
    };
    let Some(dest) = path(root, &rel) else {
        return invalid();
    };
    let Ok(mut pins) = local_path::pin_directory_tree(root) else {
        return invalid();
    };
    let target = if dir {
        dest.as_path()
    } else {
        dest.parent().unwrap()
    };
    let mut parent = root.to_owned();
    let mut created_directory = false;
    let Ok(parts) = target.strip_prefix(root) else {
        return invalid();
    };
    for part in parts {
        if stop.load(Ordering::Acquire) {
            return ToolResult::error("cancelled", "Отменено.");
        }
        parent.push(part);
        if !parent.exists() {
            if fs::create_dir(&parent).is_err() { return invalid(); }
            created_directory=true;
        }
        let Ok(handle) = local_path::pin_directory(&parent) else {
            return invalid();
        };
        pins.push(handle);
    }
    if dir {
        let mut result=ToolResult::ok(format!("Папка {rel} готова."));
        result.project_changed=created_directory;
        return result;
    }
    let conflict = || {
        ToolResult::error(
            "project_conflict",
            "Файл изменился или фрагмент не уникален. Прочитай файл и укажи точный old.",
        )
    };
    let read = || -> Option<String> {
        let mut s = String::new();
        local_path::pin_file(dest.to_str()?)
            .ok()?
            .take(262145)
            .read_to_string(&mut s)
            .ok()?;
        (s.len() <= 262144 && !s.contains('\0')).then_some(s)
    };
    let existing = if old.is_empty() {
        if dest.exists() {
            return ToolResult::error(
                "project_conflict",
                "Файл существует. Для замены прочитай его и укажи уникальный old.",
            );
        }
        None
    } else {
        read()
    };
    let mut data = if let Some(s) = &existing {
        let crlf = s.contains("\r\n");
        let normalize = |v: &str| {
            if crlf {
                v.replace("\r\n", "\n").replace('\n', "\r\n")
            } else {
                v.to_owned()
            }
        };
        let old = normalize(&old);
        let count = s.matches(&old).count();
        if count == 0 {
            return conflict();
        }
        if count > 1 && !all {
            let samples = s
                .lines()
                .enumerate()
                .filter(|(_, l)| l.contains(&old))
                .take(4)
                .map(|(i, l)| format!("{} | {}", i + 1, l.chars().take(128).collect::<String>()))
                .collect::<Vec<_>>()
                .join("\n");
            return ToolResult::error("project_ambiguous",format!("В {rel} найдено {count} совпадений. Вызови project_write с уникальным old из этих строк или all=true для замены всех совпадений.\n{samples}"));
        }
        let replacement = normalize(&content);
        let new = if repair && count == 1 {
            let Some(fragment) = repair_fragment(s, &old, &replacement) else {
                return ToolResult::error(
                    "project_conflict",
                    "В content повторяется окружающий код. Передай только замену фрагмента old.",
                );
            };
            fragment
        } else {
            replacement.as_str()
        };
        if s.len() - count * old.len() + count.saturating_mul(new.len()) > 262144 {
            return invalid();
        }
        s.replace(&old, new)
    } else if !old.is_empty() {
        return conflict();
    } else {
        content
    };
    if data.len() > 262144 || data.contains('\0') {
        return invalid();
    }
    let failed = || {
        ToolResult::error(
            "project_io",
            "Не удалось записать файл. Проверьте права доступа.",
        )
    };
    if format.is_some_and(|spec| !spec.prepare_file(&mut data, existing.is_none())) {
        return ToolResult::error("output_format", "Файл не записан. Содержимое не соответствует заданному формату.");
    }
    let Ok(mut temp) = tempfile::NamedTempFile::new_in(target) else {
        return failed();
    };
    if temp.write_all(data.as_bytes()).is_err() || temp.flush().is_err() {
        return failed();
    }
    if stop.load(Ordering::Acquire) {
        return ToolResult::error("cancelled", "Отменено.");
    }
    let publish = if existing.is_some() {
        if read() != existing {
            return conflict();
        }
        temp.persist(&dest)
    } else {
        temp.persist_noclobber(&dest)
    };
    if publish.is_err() {
        return failed();
    }
    if read().as_ref() != Some(&data) {
        return ToolResult::error(
            "project_uncertain",
            "Запись выполнена, проверка не прошла. Проверьте файл вручную.",
        );
    }
    let size = data.len();
    let changed=created_directory || existing.as_deref()!=Some(data.as_str());
    record(&rel, existing, data);
    let mut result=ToolResult::ok(format!("Записан и проверен {rel}, {size} байт."));
    result.project_changed=changed;
    result.reference=Some(rel.to_string());
    result
}
