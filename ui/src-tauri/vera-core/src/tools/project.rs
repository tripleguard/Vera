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
    fn scope_modifiers_and_nouns_do_not_grant_actions(){
        for q in ["Inspect the project and read the build number","Find the release identifier in this project",
            "Do not change the workspace","Не меняй файл в проекте","Change directory to src in the project",
            "Explain how to build a project","Find the build identifier in the project workspace"]{
            assert!(intent(q,false).is_none(),"{q}");
        }
        for q in ["В папке проекта измени только размер в config.toml, ничего больше не меняй.",
            "In the project workspace, change only the size in config.toml. Do not change anything else."]{
            let i=intent(q,false).unwrap();
            assert!(i.write&&!i.run&&!i.terminal);
            let steps=crate::plan::project::stages(q,&i,false);
            assert_eq!(steps,[crate::plan::Stage::File("config.toml".into()),crate::plan::Stage::Output("config.toml".into())]);
        }
    }
    #[test]
    fn held_out_project_intents_keep_scope_and_nested_targets() {
        for q in [
            "Read the project version and build metadata",
            "Find the release tag and build number in the repository",
            "Show the project revision and build hash",
            "Inspect the project source and explain how to build it",
            "Read the repository; do not write files",
            "В проекте только прочитай конфигурацию, не запускай её.",
        ] {
            assert!(intent(q,false).is_none(), "{q}");
        }
        for q in ["Inspect the project and build the executable", "Please build the project", "Build version 2 of the project"] {
            assert!(intent(q,false).is_some(), "{q}");
        }
        for q in [
            r"In the project workspace, change the timeout in config\client.toml. Do not change anything else.",
            r"В папке проекта измени только таймаут в config\client.toml, ничего больше не меняй.",
            "Edit the retry limit in config/client.toml in this project",
        ] {
            let i=intent(q,false).unwrap_or_else(||panic!("{q}"));
            assert!(i.write&&!i.run&&!i.terminal,"{q}");
            let steps=crate::plan::project::stages(q,&i,false);
            assert_eq!(steps,[crate::plan::Stage::File("config/client.toml".into()),crate::plan::Stage::Output("config/client.toml".into())],"{q}");
        }
    }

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
    // Strip only a complete trailing scope restriction, never a negated action.
    let mut words = w.as_slice();
    for suffix in ["ничего больше не меняй","больше ничего не меняй","ничего другого не меняй",
        "do not change anything else","don t change anything else","change nothing else"] {
        let n = suffix.split_whitespace().count();
        if words.len()>n && words[words.len()-n..].iter().map(String::as_str).eq(suffix.split_whitespace()) {
            words=&words[..words.len()-n];
            break;
        }
    }
    let w=words;
    // Coordinated metadata nouns ("release tag and build number") are not
    // commands. The verb still works when followed by an explicit object.
    let build=w.iter().enumerate().any(|(i,word)| word=="build"
        && (i==0 || matches!(w[i-1].as_str(),"please"|"then"|"now")
            || matches!(w[i-1].as_str(),"and"|"also")
                && !w.get(i+1).is_some_and(|object|matches!(object.as_str(),
                    "id"|"identifier"|"number"|"metadata"|"hash"|"version"|"date"|"tag"|"status"))));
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
    let change = w.iter().enumerate().any(|(i,s)|s=="change" &&
        !w.get(i+1).is_some_and(|s|matches!(s.as_str(),"directory"|"folder"|"directories"|"to"))
        && (i==0 || matches!(w[i-1].as_str(),"workspace"|"project"|"repository"|"please"|"then"|"and"|"now")));
    let action = build || change || is(&[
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
                && (build || is(&["скомпилируй"])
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

pub(crate) fn operation(language:crate::Language, tools:&[serde_json::Value], discover:bool, read:bool)->String {
    let offered=|name:&str| tools.iter().any(|d| d["function"]["name"]==name);
    let mut hints=Vec::new();
    if offered("shell"){
        hints.push(super::shell::workflow(language.is_en()));
        if discover && !read {
            hints.push(language.pick(
                "Список корня не доказывает отсутствия файла. Прочитай подходящий файл по относительному пути из дерева. Если список неполный, уточни поиск.",
                "A root listing cannot prove absence. Read the relevant file using its relative path from the tree. Narrow the search if incomplete."));
        } else if read {
            hints.push(language.pick("Копируй точные значения целиком, сохраняя дефисы и начальные нули.",
                "Copy exact values intact, including hyphens and leading zeros."));
        }
    }
    if tools.iter().any(|d|d["function"]["name"]=="project_write" && d.pointer("/function/parameters/properties/content").is_some()){
        hints.push(language.pick(
            "Для правки прочитай файл и передай в project_write точный уникальный old и замену content. content — только замена old, без окружающих строк. Сохрани остальные данные. Для нового файла нужны path и content.",
            "For edits read the file and pass the exact unique old fragment and its replacement content to project_write. content is only the replacement for old, not the surrounding lines. Preserve other data. New files need path and content."));
    }
    if offered("project_mkdir"){
        hints.push(language.pick("project_mkdir не меняет каталог.","project_mkdir does not change the working directory."));
    }
    hints.join(" ")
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
    if left.is_empty() && right.is_empty() {
        return Some(replacement); // Explicit whole-file replacement.
    }
    let has_context = |side: &str| !side.trim().is_empty()
        && (side.contains('\n') || side.len() >= 96);
    let mut repeated = false;
    // Some models omit the file's outer whitespace when returning a full
    // corrected file. Try exact boundaries first; relaxed boundaries affect
    // only unchanged source context, never the replacement itself.
    let outer_left=left.trim_start_matches('\u{feff}').trim_start();
    for (l, r) in [(left,right), (outer_left,right),
                    (left,right.trim_end()),(outer_left,right.trim_end())] {
        let prefix = replacement.strip_prefix(l);
        let suffix = replacement.strip_suffix(r);
        if !(has_context(l) && prefix.is_some() || has_context(r) && suffix.is_some()) {
            continue;
        }
        repeated=true;
        if let Some(inner)=prefix.and_then(|s|s.strip_suffix(r)) {
            // A copied file with unchanged/empty or multiline inner text
            // could instead be an intentional insertion. Ask for the exact
            // fragment rather than silently deleting or duplicating data.
            return (!inner.is_empty() && inner!=old && (old.contains('\n') || !inner.contains('\n')))
                .then_some(inner);
        }
    }
    if repeated {
        return None;
    }
    // A model may flatten mixed LF/CRLF when returning surrounding context.
    // Detect that ambiguity, but never rewrite such a candidate implicitly.
    if source.contains("\r\n") || replacement.contains("\r\n") {
        let flat=replacement.replace("\r\n","\n");
        let l=left.replace("\r\n","\n");
        let r=right.replace("\r\n","\n");
        let l=l.trim_start_matches('\u{feff}').trim_start();
        let r=r.trim_end();
        if has_context(l) && flat.starts_with(l) || has_context(r) && flat.ends_with(r) {
            return None;
        }
    }
    Some(replacement)
}

#[test]
fn patch_does_not_duplicate_source() {
    let boundary="transport=safe\nretry=07\ntimeout=11\n";
    let changed=boundary.replace("timeout=11","timeout=23");
    assert_eq!(repair_fragment(boundary,"timeout=11",&changed),Some("timeout=23"));
    let changed_first=boundary.replace("transport=safe","transport=fast");
    assert_eq!(repair_fragment(boundary,"transport=safe",&changed_first),Some("transport=fast"));
    assert_eq!(repair_fragment(boundary,boundary," first\n"),Some(" first\n"));
    assert_eq!(repair_fragment(boundary,"timeout=11","timeout=23\nwait=5"),Some("timeout=23\nwait=5"));
    assert_eq!(repair_fragment(boundary,"retry=07","retry=07\nretry=07"),Some("retry=07\nretry=07"));
    // Deliberate neighboring-context duplication is ambiguous without an explicit old fragment.
    assert_eq!(repair_fragment(boundary,"timeout=11",boundary.trim_end()),None);
    let without_nl=boundary.trim_end();
    let changed_without_nl=without_nl.replace("timeout=11","timeout=23");
    assert_eq!(repair_fragment(without_nl,"timeout=11",&changed_without_nl),Some("timeout=23"));
    assert_eq!(repair_fragment("  old\nline\nend\n","  old","    new\nline\nend\n"),Some("    new"));
    assert_eq!(repair_fragment("before\nmore\nold","old","before\nmore\nnew  "),Some("new  "));
    assert_eq!(repair_fragment(boundary,"timeout=11","transport=safe\nretry=07\ntimeout=23\n\n"),None);
    assert_eq!(repair_fragment("a\r\nb\nold\r\n","old","a\r\nb\r\nnew\r\n"),None);
    let crlf=boundary.replace('\n',"\r\n");
    let changed_crlf=crlf.replace("timeout=11","timeout=23");
    assert_eq!(repair_fragment(&crlf,"timeout=11",&changed_crlf),Some("timeout=23"));
    assert_eq!(repair_fragment(boundary,"retry=07","transport=safe\nretry=08\ntimeout=99"),None);
    let source="first=one\nnext=two\nlast=three\n";
    let edited=source.replace("two","new");
    assert_eq!(repair_fragment(source,"next=two",&edited),Some("next=new"));
    assert_eq!(repair_fragment(source,"two",&edited),Some("new"));
    assert_eq!(repair_fragment(source,"two","new"),Some("new"));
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
#[cfg(windows)]
#[test]
fn edited_file_bytes_and_conflicts_are_verified() {
    let root=tempfile::tempdir().unwrap();
    let file=root.path().join("probe.txt");
    let stop=AtomicBool::new(false);
    let write=|old:&str,content:&str| change(root.path(),serde_json::json!({"path":"probe.txt","old":old,"content":content}),false,&stop);
    let source="\u{feff}transport=safe\nretry=07\ntimeout=11\n";
    std::fs::write(&file,source).unwrap();
    assert_eq!(write("timeout=11","transport=safe\nretry=07\ntimeout=23").outcome,"ok");
    assert_eq!(std::fs::read(&file).unwrap(),source.replace("timeout=11","timeout=23").as_bytes());
    let saved=std::fs::read(&file).unwrap();
    assert_eq!(write("retry=07","transport=safe\nretry=08\ntimeout=99").error_code,Some("project_conflict"));
    assert_eq!(std::fs::read(&file).unwrap(),saved);
    let source="  old\r\nline\r\nend\r\n";
    std::fs::write(&file,source).unwrap();
    assert_eq!(write("  old","    new\nline\nend\n").outcome,"ok");
    assert_eq!(std::fs::read(&file).unwrap(),source.replace("  old","    new").as_bytes());
    let source="a\r\nb\nold\r\n";
    std::fs::write(&file,source).unwrap();
    assert_eq!(write("old","a\r\nb\r\nnew\r\n").error_code,Some("project_conflict"));
    assert_eq!(std::fs::read(&file).unwrap(),source.as_bytes());
}
#[cfg(windows)]
#[test]
fn rejected_edits_do_not_create_folders_or_leak_other_matches() {
    use serde_json::json;
    use std::os::windows::fs::OpenOptionsExt;
    let tmp=tempfile::tempdir().unwrap();
    let root=tmp.path();
    let stop=AtomicBool::new(false);
    let rel="new/nested/f.txt";
    let run=|args| change(root,args,false,&stop);
    let spec=crate::requirements::Format::file("Создай файл. Формат файла: Z|{id}").unwrap();
    let invalid=record_change(root,json!({"path":rel,"content":"Z|1\nwrong"}),false,false,Some(&spec),&stop,|_,_,_|panic!("rejected write recorded"));
    assert_eq!(invalid.error_code,Some("output_format"));
    assert_eq!(run(json!({"path":rel,"content":"\0"})).error_code,Some("file_limit"));
    assert_eq!(run(json!({"path":rel,"old":"a","content":"b"})).error_code,Some("file_missing"));
    assert_eq!(run(json!({"path":"../private.txt","content":"b"})).error_code,Some("project_scope"));
    assert!(!root.join("new").exists());
    let p=root.join("kept.txt");
    let bytes=b"private-marker A\r\nprivate-marker A\r\n";
    fs::write(&p,bytes).unwrap();
    let edit=|| run(json!({"path":"kept.txt","old":"A","content":"B"}));
    let ambiguous=edit();
    assert_eq!(ambiguous.error_code, Some("project_ambiguous"));
    assert!(!ambiguous.message.contains("private-marker") && !ambiguous.message.contains("all=true"));
    let lock=fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
    assert_eq!(edit().error_code, Some("file_locked"));
    drop(lock);
    assert_eq!(fs::read(&p).unwrap(),bytes);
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
    if stop.load(Ordering::Acquire) {
        return ToolResult::error("cancelled", "Отменено.");
    }
    let invalid = || ToolResult::error("invalid_arguments", if dir {
        "Для создания папки нужен только path."
    } else {
        "Для project_write нужны path и content; для замены укажи уникальный old."
    });
    if dir && !args.as_object().is_some_and(|o| o.len() == 1) {
        return invalid();
    }
    let Ok(Change {
        path: rel,
        mut content,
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
        return ToolResult::error("project_scope", "Путь не разрешён в этом проекте.");
    };
    let size_error = || ToolResult::error("file_limit", "Нужен текст без NUL объёмом до 256 КиБ.");
    if content.len() > 262144 || content.contains('\0') { return size_error(); }
    let bad_format = || ToolResult::error("output_format", "Файл не записан. Содержимое не соответствует заданному формату.");
    if !dir && old.is_empty() && format.is_some_and(|spec| !spec.prepare_file(&mut content, true)) { return bad_format(); }
    if content.len() > 262144 { return size_error(); }
    let mut created_directory = false;
    let result = (|| {
    let mut pins = match local_path::pin_directory_tree(root) {
        Ok(pins) => pins,
        Err(e) => return local_path::open_error(&e, "project_root_missing", "Рабочая папка недоступна."),
    };
    let target = if dir {
        dest.as_path()
    } else {
        dest.parent().unwrap()
    };
    let mut parent = root.to_owned();
    let Ok(parts) = target.strip_prefix(root) else {
        return invalid();
    };
    for part in parts {
        if stop.load(Ordering::Acquire) {
            return ToolResult::error("cancelled", "Отменено.");
        }
        parent.push(part);
        match local_path::pin_directory(&parent) {
            Ok(handle) => pins.push(handle),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && (dir || old.is_empty()) => {
                match fs::create_dir(&parent) {
                    Ok(()) => created_directory = true,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                    Err(e) => return local_path::open_error(&e, "project_root_missing", "Рабочая папка недоступна."),
                }
                match local_path::pin_directory(&parent) {
                    Ok(handle) => pins.push(handle),
                    Err(e) => return local_path::open_error(&e, "project_root_missing", "Рабочая папка недоступна."),
                }
            }
            Err(e) => return local_path::open_error(&e, "file_missing", "Файл не найден. Проверь относительный путь."),
        }
    }
    if dir {
        let mut result=ToolResult::ok(format!("Папка {rel} готова."));
        result.project_changed=created_directory;
        return result;
    }
    let conflict = || {
        ToolResult::error(
            "project_conflict",
            "Фрагмент old не совпадает с текущей версией. Прочитай этот же файл и укажи точный old.",
        )
    };
    let read = || -> Result<String, ToolResult> {
        let mut s = String::new();
        let f = local_path::pin_file(dest.to_str().ok_or_else(invalid)?)
            .map_err(|e| local_path::open_error(&e, "file_missing", "Файл не найден. Проверь относительный путь."))?;
        f.take(262145).read_to_string(&mut s).map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidData { ToolResult::error("invalid_text", "Для правки нужен файл UTF-8.") }
            else { local_path::open_error(&e, "file_missing", "Файл не найден.") }
        })?;
        if s.len() > 262144 || s.contains('\0') { return Err(size_error()); }
        Ok(s)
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
        match read() { Ok(s) => Some(s), Err(e) => return e }
    };
    let mut data = if let Some(s) = &existing {
        let crlf = s.contains("\r\n") && !s.as_bytes().iter().enumerate().any(|(i,b)| *b==b'\n' && (i==0 || s.as_bytes()[i-1]!=b'\r'));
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
            return ToolResult::error("project_ambiguous", format!("Фрагмент old найден {count} раз. Прочитай тот же файл и выбери уникальный old; если место неясно, уточни у пользователя."));
        }
        let replacement = normalize(&content);
        let new = if count == 1 && (repair || replacement.contains('\n') && !old.contains('\n')) {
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
            return size_error();
        }
        s.replace(&old, new)
    } else {
        content
    };
    if data.len() > 262144 || data.contains('\0') {
        return size_error();
    }
    let failed = || {
        ToolResult::error(
            "project_io",
            "Не удалось записать файл. Проверьте права доступа.",
        )
    };
    if existing.is_some() && format.is_some_and(|spec| !spec.prepare_file(&mut data, false)) {
        return bad_format();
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
        match read() {
            Ok(s) if Some(&s) == existing.as_ref() => (),
            Ok(_) => return conflict(),
            Err(e) => return e,
        }
        temp.persist(&dest)
    } else {
        temp.persist_noclobber(&dest)
    };
    if publish.is_err() {
        return failed();
    }
    if read().ok().as_ref() != Some(&data) {
        return ToolResult::partial(
            "project_uncertain",
            "Запись выполнена, проверка не прошла. Не повторяй запись; проверь файл.".into(),
        );
    }
    let size = data.len();
    let changed=created_directory || existing.as_deref()!=Some(data.as_str());
    record(&rel, existing, data);
    let mut result=ToolResult::ok(format!("Записан и проверен {rel}, {size} байт."));
    result.project_changed=changed;
    result.reference=Some(rel.to_string());
    result
    })();
    if created_directory && result.outcome != "ok" && result.error_code != Some("project_uncertain") {
        let mut partial = ToolResult::partial("project_partial", "Созданы промежуточные папки, но операция не завершена. Проверь состояние; не повторяй запись.".into());
        partial.project_changed = true;
        return partial;
    }
    result
}
