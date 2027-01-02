//! Compile verified project outcomes, without giving the model any new capabilities.
use super::{Plan, Stage};
mod outcomes;
use crate::{
    tools::{local_path, project::Intent},
    Tool,
};

// mkdir is a preparatory step unless the request itself is for a directory.
pub(crate) fn folder_only(text: &str) -> bool {
    let w = crate::tools::words_outside_quotes(text);
    let mut tokens = w.iter().map(String::as_str).skip_while(|s| matches!(*s,
        "мне" | "пожалуйста" | "please"));
    matches!(tokens.next(), Some("создай" | "создайте" | "сделай" | "create" | "make"))
        && matches!(tokens.find(|s| !matches!(*s, "a" | "new" | "the" | "мне" | "новую" | "новый" | "пожалуйста")),
            Some("папку" | "каталог" | "директорию" | "folder" | "directory"))
        && !tokens.any(|s| ["файл","напиш","реализ","добав","созда","сдела","затем","потом","код","скрипт","write","create","file","code","script","then","implement","add"].iter().any(|stem| s.starts_with(stem)))
}

pub(crate) fn stages(text: &str, intent: &Intent, fresh: bool) -> Vec<Stage> {
    let mut steps = Vec::new();
    if intent.write && !folder_only(text) {
        steps = outcomes::compile(text, fresh).unwrap_or_else(|| simple_outputs(text, fresh));
    } else if intent.write {
        steps.push(Stage::Edit);
    }
    if intent.run {
        steps.push(if intent.background {
            Stage::Service
        } else {
            Stage::Run
        });
    }
    if intent.preview {
        steps.push(Stage::Site);
        if intent.interact {
            steps.push(Stage::Interaction)
        }
    }
    steps
}

fn simple_outputs(text: &str, fresh: bool) -> Vec<Stage> {
        let mut steps = Vec::new();
        let (edit, mut paths) = targets(text);
        if paths.is_empty() && !edit {
            let w = crate::tools::words_outside_quotes(text);
            if w.iter().any(|s| matches!(s.as_str(), "создай" | "создайте" | "сделай" | "напиши" | "разработай" | "create" | "make" | "write" | "build")) {
                if let Some(split) = crate::tools::new_project::split_web_assets(text) {
                    paths = split;
                }
            }
        }
        if edit && !fresh {
            if paths.is_empty() {
                steps.push(Stage::Project);
            } else {
                steps.extend(paths.iter().cloned().map(Stage::File));
            }
        }
        if paths.is_empty() {
            steps.push(Stage::Edit);
        } else {
            steps.extend(paths.into_iter().map(Stage::Output));
        }
    steps
}

// Only a contiguous list of relative names governed by a write verb. Never
// derive destinations from quoted examples, shell commands or file contents.
fn targets(text: &str) -> (bool, Vec<String>) {
    let mut action = None;
    let mut paths: Vec<String> = vec![];
    for raw in text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
    {
        if raw.chars().any(|c| local_path::end_quote(c).is_some()) {
            break;
        }
        let word = raw.trim_end_matches(['.', '!', ';', ':']);
        let lower = word.to_lowercase();
        if action.is_none() {
            action = match lower.as_str() {
                "измени"
                | "обнови"
                | "исправь"
                | "почини"
                | "отредактируй"
                | "fix"
                | "edit"
                | "change"
                | "replace"
                | "замени"
                | "update" => Some(true),
                "создай" | "напиши" | "сделай" | "create" | "write" => {
                    Some(false)
                }
                _ => None,
            };
            continue;
        }
        if matches!(lower.as_str(), "и" | "and") {
            continue;
        }
        if paths.is_empty()
            && matches!(
                lower.as_str(),
                "в" | "проекте"
                    | "папке"
                    | "файлы"
                    | "файл"
                    | "файлах"
                    | "files"
                    | "file"
                    | "in"
                    | "project"
                    | "the"
            )
        {
            continue;
        }
        let path = word.replace('\\', "/");
        if !super::relative_file(&path) {
            break;
        }
        if !paths.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
            paths.push(path);
        }
        if paths.len() > crate::tools::MAX_NAMED_PATHS {
            break;
        }
    }
    // A property may precede a single unquoted, preposition-bound target.
    if action==Some(true) && paths.is_empty() {
        static LOCATION: std::sync::LazyLock<regex::Regex>=std::sync::LazyLock::new(||
            regex::Regex::new(r"(?i)\b(?:в|in|inside)\s+(?:(?:файле|the|file)\s+)*([\w./\\-]+\.[\w-]+)(?:$|[\s,;.!])").unwrap());
        let clause=text.split(|c:char|local_path::end_quote(c).is_some()||matches!(c,';'|'\n'|'='|'\x60')).next().unwrap_or("");
        let mut names=LOCATION.captures_iter(clause);
        if let Some(name)=names.next(){
            let path=name[1].replace('\\', "/");
            if names.next().is_none() && super::relative_file(&path) {
                paths.push(path);
            }
        }
    }
    (action.unwrap_or(false), paths)
}

// Inspect only the first generated page of a new, empty project. References
// become pending outcomes, never commands, permissions, reads or direct writes.
// Unknown markup falls through to the existing browser verification.
fn page_assets(entry: &str, body: &str) -> Vec<String> {
    use quick_xml::{events::Event, Reader};
    let mut assets = Vec::new();
    if body.len() > 32768 || !super::relative_file(entry) {
        return assets;
    }
    let prefix = entry.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut reader = Reader::from_str(body);
    reader.config_mut().check_end_names = false;
    let mut raw = false;
    for _ in 0..512 {
        let tag = match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) if !raw => tag,
            Ok(Event::End(tag)) if tag.name().as_ref().eq_ignore_ascii_case("script") => {
                raw = false;
                continue;
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => continue,
        };
        let name = tag.name();
        let kind = name.as_ref();
        if kind.eq_ignore_ascii_case("base") {
            return vec![];
        }
        let script = kind.eq_ignore_ascii_case("script");
        if !script && !kind.eq_ignore_ascii_case("link") {
            continue;
        }
        raw = script;
        let attr = |key: &str| {
            tag.try_get_attribute(key)
                .ok()
                .flatten()
                .map(|a| a.value.into_owned())
        };
        if !script && !attr("rel").is_some_and(|s| s.eq_ignore_ascii_case("stylesheet")) {
            continue;
        }
        let Some(url) = attr(if script { "src" } else { "href" }) else {
            continue;
        };
        let path = url.split(['?', '#']).next().unwrap_or_default();
        let path = path.strip_prefix("./").unwrap_or(path);
        if !super::relative_file(path)
            || !path
                .to_ascii_lowercase()
                .ends_with(if script { ".js" } else { ".css" })
        {
            continue;
        }
        let path = if prefix.is_empty() {
            path.to_owned()
        } else {
            format!("{prefix}/{path}")
        };
        if path.len() <= 100
            && !assets
                .iter()
                .any(|a: &String| a.eq_ignore_ascii_case(&path))
        {
            assets.push(path);
            if assets.len() == 3 {
                break;
            }
        }
    }
    assets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tools::project::intent, ToolResult};
    use serde_json::json;

    #[test]
    fn resources_are_local_data_only() {
        let html = r#"<link rel="stylesheet" href="./css/site.css?v=1"><!-- <script src="bad.js"></script> -->
            <script src="../escape.js"></script><script src="https://host/foo.js"></script>
            <script src="app.js"></script><script src="app.js"></script><script src="tool.ps1"></script>"#;
        assert_eq!(
            page_assets("demo/index.html", html),
            ["demo/css/site.css", "demo/app.js"]
        );
        assert!(page_assets("index.html", &format!("<base href='/'> {html}")).is_empty());
    }
    #[test]
    fn separated_web_assets_are_real_pending_outputs() {
        for request in ["Создай HTML игру в отдельных файлах CSS и JS", "Make an HTML game with CSS and JS in separate files"] {
            let i = intent(request, false).unwrap();
            let stages = stages(request, &i, false);
            for name in ["index.html", "style.css", "app.js"] {
                assert!(stages.contains(&Stage::Output(name.into())), "{stages:?}");
            }
            assert!(!crate::tools::new_project::html_artifact(request));
        }
        let request = "Создай в проекте index.html, a.css, b.css, a.js и b.js";
        let i = intent(request, false).unwrap();
        let stages = stages(request, &i, false);
        assert_eq!(stages.iter().filter(|s| matches!(s,Stage::Output(_))).count(), 5);
    }

    #[test]
    fn writes_are_independent_and_verification_is_downstream() {
        let prompt = "Создай в проекте index.html, theme.css и app.js, проверь кнопку в браузере";
        let steps = stages(prompt, &intent(prompt, false).unwrap(), false);
        assert_eq!(
            steps,
            vec![
                Stage::Output("index.html".into()),
                Stage::Output("theme.css".into()),
                Stage::Output("app.js".into()),
                Stage::Site,
                Stage::Interaction
            ]
        );
        let mut p = Plan {
            project_id: None,
            language: crate::Language::Ru,
            goal: prompt.into(),
            origin: None,
            origin_epoch: None,
            previous_checks: vec![],
            named_creates: false,
            uncertain_effect: false,
            resume_create: None,
            root: None,
            stages: steps,
            actions: 0,
            completed_jobs: 0,
            research_before: None,
            checked: vec![],
            extended: false,
            journal: Default::default(),
            guarded: false,
            last_read: None,
        };
        let ok = ToolResult::ok("Содержимое страницы: пример".into());
        for path in ["theme.css", "index.html", "other.js"] {
            p.observe(Tool::Write, &json!({"path":path}), &ok);
        }
        p.observe(Tool::Mkdir, &json!({"path":"app.js"}), &ok);
        p.observe(
            Tool::Write,
            &json!({"path":"app.js"}),
            &ToolResult::error("project_conflict", "x"),
        );
        assert!(!p.ready_for(Tool::Preview) && !p.ready_for(Tool::Terminal));
        let mut p: Plan = serde_json::from_value(serde_json::to_value(p).unwrap()).unwrap();
        p.observe(Tool::Write, &json!({"path":"app.js"}), &ok);
        assert!(p.ready_for(Tool::Preview) && !p.ready_for(Tool::Check));
        p.observe(Tool::Preview, &json!({}), &ok);
        assert!(p.ready_for(Tool::Check));
        p.observe(Tool::Write, &json!({"path":"theme.css"}), &ok);
        assert!(!p.ready_for(Tool::Check));
    }

    #[test]
    fn edit_reads_only_unambiguous_named_targets() {
        let text = "Исправь в проекте src/main.rs и src/lib.rs без запуска";
        assert_eq!(
            stages(text, &intent(text, false).unwrap(), false),
            vec![
                Stage::File("src/main.rs".into()),
                Stage::File("src/lib.rs".into()),
                Stage::Output("src/main.rs".into()),
                Stage::Output("src/lib.rs".into())
            ]
        );
        for s in [
            "Создай в проекте файл «проверь foo.js»",
            "Исправь ../outside.js",
            "Создай сайт по примеру other.html",
        ] {
            assert!(targets(s).1.is_empty(), "{s}");
        }
    }
}

impl Stage {
    pub fn edit(&self) -> bool {
        matches!(self, Self::Edit | Self::Output(_))
    }
    pub fn matches_path(&self, path: &str) -> bool {
        matches!(self, Self::Output(p) if p.eq_ignore_ascii_case(path)
            || path.contains('\\') && p.eq_ignore_ascii_case(&path.replace('\\', "/")))
    }
}

impl Plan {
    pub fn discover_assets(&mut self, args: &serde_json::Value) {
        let (Some(entry), Some(content)) = (args["path"].as_str(), args["content"].as_str()) else {
            return;
        };
        let entry = entry.replace('\\', "/");
        if !entry
            .rsplit_once('.')
            .is_some_and(|(_, e)| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
        {
            return;
        }
        let Some(index) = self.stages.iter().position(|s| *s == Stage::Site) else {
            return;
        };
        let assets = page_assets(&entry, content);
        if assets.is_empty() {
            return;
        }
        // Bind the generic edit to the entry point, so a later asset write
        // does not invalidate the already confirmed HTML.
        if let Some(stage) = self.stages.iter_mut().find(|s| **s == Stage::Edit) {
            *stage = Stage::Output(entry);
        }
        let mut offset = index;
        for path in assets {
            if self.stages.iter().any(|s| s.matches_path(&path)) {
                continue;
            }
            if self.stages.iter().filter(|s| s.edit()).count() >= 4 {
                break;
            }
            self.stages.insert(offset, Stage::Output(path));
            offset += 1;
        }
    }
    // Re-evaluate at dispatch too: a single model response can contain both
    // an edit and a check of the previous revision.
    pub fn ready_for(&self, tool: Tool) -> bool {
        self.missing().all(|s| match s {
            Stage::Inquiry(_) => false,
            Stage::Project
            | Stage::File(_)
            | Stage::Document(_)
            | Stage::Browser
            | Stage::Memory => matches!(
                tool,
                Tool::Shell | Tool::Context | Tool::ReadDocument | Tool::BrowserRead | Tool::Memory
            ),
            Stage::Output(_) | Stage::Edit => !matches!(
                tool,
                Tool::Preview | Tool::Check | Tool::ExecShell | Tool::Terminal
            ),
            Stage::Run | Stage::Service => !matches!(tool, Tool::Preview | Tool::Check),
            Stage::Site => tool != Tool::Check,
            _ => true,
        })
    }
}
