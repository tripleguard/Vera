//! Resolve an explicit request to create a fresh root before giving tools a workspace.
use super::{local_path, project, words_outside_quotes};
use regex::Regex;
use std::{
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        LazyLock,
    },
};

pub(crate) struct Target {
    place: usize,
    name: String,
    pub task: String,
}

const UNCLEAR:&str="Уточните имя новой папки и место, например «Создай на рабочем столе папку „Мой сайт“ и сделай в ней сайт».";

/// A user explicitly requests separated web sources, not simply HTML with CSS.
fn separate_web_sources(text: &str) -> bool {
    let w = words_outside_quotes(text);
    let has = |v: &str| w.iter().any(|s| s == v);
    let web = has("html") || w.iter().any(|s| s.starts_with("сайт") || matches!(s.as_str(),"website"|"site"|"webpage"));
    let separated = w.iter().any(|s| s.starts_with("отдельн") || s.starts_with("раздельн") || s.starts_with("разнес") || s.starts_with("separat") || s.starts_with("split") || s.starts_with("многофайл") || s == "multifile")
        || w.windows(2).any(|p| matches!(p[0].as_str(), "multiple" | "multi" | "несколько") && (p[1] == "file" || p[1] == "files" || p[1].starts_with("файл")));
    web && separated
}

pub(crate) fn split_web_assets(text: &str) -> Option<Vec<String>> {
    if !separate_web_sources(text) { return None; }
    let w = words_outside_quotes(text);
    let has = |v: &str| w.iter().any(|s| s == v);
    let mut paths = Vec::new();
    // Explicit output names are resolved by the normal project plan. If source
    // names occur elsewhere in prose, do not invent an alternate default name.
    // No quoted example or existing source grants a new destination.
    let names_in_prose = text.split_whitespace().any(|token| {
        let token = token.trim_matches(['.', ',', ';', ':', '!', '?', '"', '\'', '«', '»', '`']);
        let lower = token.to_lowercase();
        [".html", ".htm", ".css", ".js"].iter().any(|ext| lower.ends_with(ext))
    });
    if names_in_prose { return None; }
    paths.push("index.html".into());
    if has("css") {paths.push("style.css".into());}
    if has("js") || has("javascript") {paths.push("app.js".into());}
    (paths.len() > 1).then_some(paths)
}

// Only a standalone creation request may select a default destination.
// Existing projects, named paths, edits and examples keep their normal routing.
pub(crate) fn standalone_site(text: &str) -> bool {
    static CREATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(?:(?:вера|пожалуйста|давай|в текущем проекте)[,\s]+)*(?:создай(?:те)?|сделай(?:те)?|разработай|сверстай|напиши|реализуй|create|build)\s+(?:(?:мне|нам|быстро|пожалуйста|новый|простой|красивый|небольшой|одностраничный|статический|a|new|simple)\s+)*(?:(?:html|веб|web)[ -]?)?(?:сайт|лендинг|страницу|website|site|webpage)\b").unwrap()
    });
    CREATE.is_match(text)
        && !separate_web_sources(text)
        && !text.contains(['?', '\\', '/'])
        && !text.to_lowercase().contains(".html")
}
// A request for a NEW self-contained HTML artifact does not authorize inspecting
// arbitrary existing subprojects. Explicit names, references and edits retain
// the normal project workflow. Do not select this mode from tool output.
pub(crate) fn html_artifact(text: &str) -> bool {
    let text = text.trim().trim_end_matches(['.', '!']);
    if text.contains([
        '?', ':', '/', '\\', '.', ';', '"', '\'', '`', '«', '»', '“', '”',
    ]) {
        return false;
    }
    let w = words_outside_quotes(text);
    let mut tokens = w
        .iter()
        .map(String::as_str)
        .skip_while(|s| matches!(*s, "вера" | "пожалуйста" | "давай" | "please"));
    if !matches!(
        tokens.next(),
        Some(
            "создай"
                | "создайте"
                | "сделай"
                | "сделайте"
                | "разработай"
                | "напиши"
                | "реализуй"
                | "сверстай"
                | "create"
                | "write"
                | "make"
                | "implement"
        )
    ) {
        return false;
    }
    // Recognize an output format ("an HTML …" or "… на HTML"), not a
    // catalogue of specific games or examples. "Parse HTML using Python"
    // names an input, not an output. Complex and contextual work is left alone.
    let mut object = tokens.skip_while(|s| {
        matches!(
            *s,
            "мне"
                | "нам"
                | "пожалуйста"
                | "быстро"
                | "быстренько"
                | "простую"
                | "простой"
                | "простое"
                | "маленькую"
                | "небольшую"
                | "новую"
                | "мини"
                | "a"
                | "an"
                | "simple"
                | "new"
        )
    });
    let first = object.next();
    let explicit_format = first == Some("html") && object.next().is_some()
        || first.is_some()
            && w.windows(2)
                .any(|p| matches!(p[0].as_str(), "на" | "in") && p[1] == "html");
    explicit_format
        && !standalone_site(text)
        && !separate_web_sources(text)
        && !w.iter().any(|s| {
            [
                "проект",
                "репозит",
                "папк",
                "каталог",
                "директор",
                "диск",
                "рабоч",
                "стол",
                "документ",
                "загруз",
                "основ",
                "существующ",
                "текущ",
                "моем",
                "моём",
                "этот",
                "этой",
                "этого",
                "вместо",
                "исходник",
                "файл",
                "библиотек",
                "подключ",
                "отдельн",
                "раздельн",
                "разнес",
                "многофайл",
                "separat",
                "file",
                "multifile",
                "multiple",
                "multi",
                "split",
                "pages",
                "затем",
                "потом",
                "пример",
                "перевед",
                "сконверт",
                "project",
                "folder",
                "directory",
                "existing",
                "from",
                "using",
                "reference",
                "repository",
                "previous",
                "перепиш",
                "передел",
                "исправ",
                "измени",
                "доработ",
                "данны",
                "найди",
                "сравни",
                "поиск",
                "посмотри",
                "многостранич",
                "нескольк",
                "backend",
                "сервер",
                "server",
                "package",
                "framework",
                "фреймворк",
            ]
            .iter()
            .any(|stem| s.starts_with(stem))
        })
}

// Probe only candidate entry names (no traversal or file contents); the write
// itself still uses persist_noclobber. Never replace a racing/existing entry.
pub(crate) fn unused_html_entry(root: &std::path::Path) -> Option<String> {
    let _pins = local_path::pin_directory_tree(root).ok()?;
    for n in 1..=64 {
        let name = if n == 1 {
            "index.html".to_owned()
        } else {
            format!("index-{n}.html")
        };
        match fs::symlink_metadata(root.join(&name)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(name),
            Ok(_) => (),
            Err(_) => return None,
        }
    }
    None
}

pub(crate) fn default_site(text: &str) -> Option<Target> {
    if !(standalone_site(text) || html_artifact(text))
        || !project::intent(text, false).is_some_and(|i| i.write && !i.run)
    {
        return None;
    }
    let words = words_outside_quotes(text);
    if words.iter().any(|w| {
        [
            "папк",
            "каталог",
            "директор",
            "проект",
            "репозит",
            "диск",
            "стол",
            "документ",
            "загрузк",
            "существующ",
            "текущ",
            "workspace",
            "folder",
        ]
        .iter()
        .any(|s| w.starts_with(s))
    }) || text.contains(':')
    {
        return None;
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    Some(Target {
        place: 1,
        name: format!("Сайт-{}", &id[..8]),
        task: text.to_owned(),
    })
}

pub(crate) fn parse(text: &str) -> Option<Result<Target, &'static str>> {
    static START: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(?:(?:вера|пожалуйста|давай)[,\s]+)*(?:создай(?:те)?|сделай(?:те)?)\s+(?:(?:мне|нам|быстро|быстренько|пожалуйста)[,\s]+)*(?:(на рабочем столе|в документах|в загрузках)\s+)?(?:новую\s+|новый\s+)?(?:папку|директорию|каталог)\b\s*(?:(?:под названием|с именем|с названием|под именем)\s+)?").unwrap()
    });
    static PLACE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(на рабочем столе|в документах|в загрузках)\b").unwrap()
    });
    static TAIL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:\s+и\s+|[,;]\s*(?:и\s+)?|\.\s+|\s+для\s+)").unwrap());
    let start = START.captures(text)?;
    let words = words_outside_quotes(text).join(" ");
    if !PLACE.is_match(&words) {
        return None;
    }
    if PLACE.find_iter(&words).count() != 1 {
        return Some(Err(UNCLEAR));
    }
    if text.contains('?') || !project::intent(text, false).is_some_and(|i| i.write) {
        return Some(Err(UNCLEAR));
    }
    let rest = text[start.get(0)?.end()..]
        .trim()
        .trim_end_matches(['.', '!'])
        .trim();
    if rest.starts_with("и ")
        || rest.starts_with("для ")
        || rest.starts_with("в ")
        || rest.starts_with("на ")
    {
        return Some(Err(UNCLEAR));
    }
    let (name, task, place) = if let Some(location) = start.get(1) {
        let skip = if rest
            .chars()
            .next()
            .and_then(local_path::end_quote)
            .is_some()
        {
            let Some((_, tail)) = local_path::quoted_literal(rest) else {
                return Some(Err(UNCLEAR));
            };
            rest.len() - tail.len()
        } else {
            0
        };
        let split = TAIL.find_at(rest, skip);
        let (name, task) = split.map_or((rest, ""), |m| (&rest[..m.start()], &rest[m.end()..]));
        (name, task, location.as_str())
    } else {
        let Some(loc) = PLACE.find(rest) else {
            return Some(Err(UNCLEAR));
        };
        let suffix = rest[loc.end()..].trim_start_matches([',', ';', '.', ' ']);
        if TAIL.is_match(&rest[..loc.start()])
            && rest
                .chars()
                .next()
                .and_then(local_path::end_quote)
                .is_none()
        {
            return Some(Err(UNCLEAR));
        }
        (&rest[..loc.start()], suffix, loc.as_str())
    };
    let raw = name.trim();
    let name = if raw.chars().next().and_then(local_path::end_quote).is_some() {
        let Some((inner, tail)) = local_path::quoted_literal(raw) else {
            return Some(Err(UNCLEAR));
        };

        if !tail.trim().is_empty() {
            return Some(Err(UNCLEAR));
        }
        inner
    } else {
        raw
    };
    if name.is_empty()
        || name.trim() != name
        || name.contains(['/', '\\', ':'])
        || name.starts_with('.')
        || name.contains(['«', '»', '“', '”', '„', '"', ',', ';'])
        || PLACE.is_match(task)
        || matches!(
            name.to_lowercase().as_str(),
            "для" | "и" | "в" | "на" | "под названием" | "с именем"
        )
    {
        return Some(Err(UNCLEAR));
    }
    let place = match place.to_lowercase().as_str() {
        "на рабочем столе" => 0,
        "в документах" => 1,
        _ => 2,
    };
    Some(Ok(Target {
        place,
        name: name.into(),
        task: task.trim().to_owned(),
    }))
}

impl Target {
    pub fn create(
        &self,
        roots: &[Option<PathBuf>; 3],
        stop: &AtomicBool,
    ) -> Result<PathBuf, &'static str> {
        let root = roots[self.place]
            .as_ref()
            .ok_or("Windows не сообщила путь к указанной папке.")?;
        let root =
            PathBuf::from(local_path::local_path(root.to_str().ok_or(UNCLEAR)?).ok_or(UNCLEAR)?);
        let dest = project::path(&root, &self.name).ok_or(UNCLEAR)?;
        let _pins = local_path::pin_directory_tree(&root)
            .map_err(|_| "Не удалось безопасно открыть указанную папку Windows.")?;
        if stop.load(Ordering::Acquire) {
            return Err("Отменено.");
        }
        fs::create_dir(&dest).map_err(|err| match err.kind(){
            std::io::ErrorKind::AlreadyExists=>"Это имя уже занято. Укажите другое имя или выберите существующую папку в панели файлов.",
            _=>"Не удалось создать папку. Проверьте имя и права на запись."
        })?;
        local_path::pin_directory(&dest)
            .map_err(|_| "Папка создана, но проверить её не удалось. Работа остановлена.")?;
        Ok(dest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_html_artifacts_have_no_project_discovery() {
        for s in [
            "напиши мне быстренько игру змейка на html",
            "Создай HTML-калькулятор",
            "Сделай простой таймер на HTML",
            "Make a simple HTML game",
        ] {
            assert!(html_artifact(s), "{s}");
        }
        for s in [
            "Исправь игру на HTML",
            "Создай HTML-калькулятор в существующем проекте",
            "Создай игру на HTML по примеру other.html",
            "Переведи: «сделай игру на HTML»",
            "Создай игру на HTML в папке demo",
            "Создай HTML-игру на основе engine.js",
            "Напиши парсер HTML",
            "Создай сайт про Logitech",
            "Make an HTML game with CSS and JS in separate files",
            "Создай HTML-игру с отдельными CSS и JS",
            "Create a multi-file HTML game",
        ] {
            assert!(!html_artifact(s), "{s}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn chooses_only_a_free_entry_and_never_opens_other_projects() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            unused_html_entry(root.path()).as_deref(),
            Some("index.html")
        );
        fs::write(root.path().join("index.html"), "keep").unwrap();
        fs::create_dir(root.path().join("index-2.html")).unwrap();
        assert_eq!(
            unused_html_entry(root.path()).as_deref(),
            Some("index-3.html")
        );
        assert_eq!(
            fs::read_to_string(root.path().join("index.html")).unwrap(),
            "keep"
        );
    }
    #[test]
    fn default_only_for_fresh_sites() {
        assert_eq!(default_site("создай сайт про логитех").unwrap().place, 1);
        for s in [
            "Создай сайт в проекте",
            "Создай сайт на рабочем столе",
            "Создай сайт в папке demo",
            "Как создать сайт?",
            "Исправь сайт",
            "Создай сайт в ответе",
            "Создай сайт?",
            "Создай сайт в D:\\test",
            "Не создавай сайт",
            "Напиши скрипт «создай сайт»",
        ] {
            assert!(default_site(s).is_none(), "{s}");
        }
    }
    #[test]
    fn distinguishes_request_from_example_or_ambiguous_path() {
        for text in [
            "Не создавай на рабочем столе папку demo",
            "Как создать папку Demo на рабочем столе?",
            "Напиши скрипт «создай папку demo на рабочем столе»",
            "Создай папку site в проекте",
            "Создай папку «на рабочем столе»",
        ] {
            assert!(parse(text).is_none(), "{text}");
        }
        for text in [
            "Создай на рабочем столе папку ../outside",
            "Создай на рабочем столе папку и сделай сайт",
            "Создай на рабочем столе папку «demo",
            "Создай папку A на рабочем столе и папку B в документах",
            r"Создай на рабочем столе папку C:\Windows",
        ] {
            assert!(matches!(parse(text), Some(Err(_))), "{text}");
        }
        let target =
            parse("Вера, сделай в загрузках директорию «Сайт и тесты» и напиши в ней index.html")
                .unwrap()
                .unwrap();
        assert_eq!(target.name, "Сайт и тесты");
        assert_eq!(target.place, 2);
        assert_eq!(target.task, "напиши в ней index.html");
    }
    #[cfg(windows)]
    #[test]
    fn creates_only_new_directory_and_honours_stop() {
        let dir = tempfile::tempdir().unwrap();
        let roots = [Some(dir.path().into()), None, None];
        let stop = AtomicBool::new(true);
        let target = parse("Создай папку Demo на рабочем столе")
            .unwrap()
            .unwrap();
        assert!(target.create(&roots, &stop).is_err());
        assert!(!dir.path().join("Demo").exists());
        stop.store(false, Ordering::Release);
        let result = target.create(&roots, &stop).unwrap();
        assert!(result.is_dir());
        assert!(target.create(&roots, &stop).is_err());
        assert!(parse("Создай папку CON на рабочем столе")
            .unwrap()
            .unwrap()
            .create(&roots, &stop)
            .is_err());
    }
}
