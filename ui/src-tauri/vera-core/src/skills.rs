use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

mod frontmatter;
pub(crate) mod github;
pub(crate) mod manager;

const MAX_FILE: u64 = 64 * 1024;
const BUILTIN: [(&str, &str); 3] = [
    (
        "browser",
        include_str!("../../../../skills/browser/SKILL.md"),
    ),
    (
        "documents",
        include_str!("../../../../skills/documents/SKILL.md"),
    ),
    (
        "presentations",
        include_str!("../../../../skills/presentations/SKILL.md"),
    ),
];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Skill {
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) allowed_tools: Vec<String>,
    pub(crate) unrestricted: bool,
    pub(crate) source: String,
    pub(crate) activation: String,
    pub(crate) model_profile: String,
    pub(crate) argument_hint: String,
    pub(crate) license: String,
    pub(crate) compatibility: String,
    pub(crate) skill_type: String,
    pub(crate) scope: String,
    pub(crate) revision: String,
    pub(crate) resources: Vec<String>,
    #[serde(skip)]
    pub(crate) instructions: String,
    #[serde(skip)]
    file: Option<PathBuf>,
    #[serde(default, rename = "document_hash")]
    digest: String,
    #[serde(skip)]
    lease: Option<std::sync::Arc<fs::File>>,
}

impl Skill {
    pub fn display(mut self, language: crate::Language) -> Self {
        if language.is_en() && self.source == "builtin" {
            let known = match self.name.as_str() {
                "browser" => Some(("Browser", "Open and read pages, follow links, and search within a page in Vera’s built-in browser.")),
                "documents" => Some(("Create a document", "Create reports, articles, notes and text documents.")),
                "presentations" => Some(("Create a presentation", "Create researched PPTX presentations with varied layouts.")),
                _ => None,
            };
            if let Some((title, description)) = known {
                self.title = title.into();
                self.description = description.into();
            }
        }
        self
    }
}

fn name_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '-' | '_')
}

pub(crate) fn mention(text: &str) -> Option<(&str, &str)> {
    let tail = text.trim_start().strip_prefix('@')?;
    let end = tail.find(|ch| !name_char(ch)).unwrap_or(tail.len());
    if end == 0 || end > 128 {
        return None;
    }
    let (name, rest) = tail.split_at(end);
    if !rest.is_empty()
        && !rest.starts_with(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ':'))
    {
        return None;
    }
    Some((
        name,
        rest.trim_start_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ':')),
    ))
}

// Foreign scoped syntax like Bash(git shell status) is one unsupported tool,
// never three names that accidentally include a native permission.
fn tool_words(s: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut start = None;
    let mut level = 0u8;
    for (i, c) in s.char_indices() {
        match c {
            '(' => level = level.checked_add(1)?,
            ')' => level = level.checked_sub(1)?,
            _ => {}
        }
        if level == 0 && (c.is_whitespace() || c == ',') {
            if let Some(at) = start.take() {
                parts.push(&s[at..i]);
            }
        } else {
            start.get_or_insert(i);
        }
    }
    if level != 0 {
        return None;
    }
    if let Some(at) = start {
        parts.push(&s[at..]);
    }
    Some(parts)
}
fn parse(text: &str, fallback: &str, source: &str) -> Option<Skill> {
    use serde_json::Value;
    let (fields, body) = frontmatter::split(text)?;
    let managed = matches!(source, "github" | "local");
    let field = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or("").trim();
    let meta = |key: &str| {
        fields
            .get("metadata")
            .and_then(|v| v.get(key))
            .and_then(Value::as_str)
            .or_else(|| fields.get(key).and_then(Value::as_str))
            .unwrap_or("")
            .trim()
            .chars()
            .take(128)
            .collect::<String>()
    };
    let name = if field("name").is_empty() && !managed {
        fallback
    } else {
        field("name")
    };
    if name.is_empty() || name.len() > 128 || !name.chars().all(name_char) || body.is_empty() {
        return None;
    }
    if managed && (!manager::valid_id(name) || field("description").is_empty()) {
        return None;
    }
    let words: Vec<&str> = match fields.get("allowed-tools") {
        None => vec![],
        Some(Value::String(s)) => tool_words(s)?,
        Some(Value::Array(a)) => a
            .iter()
            .map(|s| s.as_str().map(str::trim))
            .collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    if words.len() > 32 || words.iter().any(|w| w.is_empty() || w.len() > 128) {
        return None;
    }
    let kind = meta("vera.type");
    let skill_type = if kind.is_empty() {
        "behavior".to_string()
    } else {
        kind
    };
    let activation = if managed {
        "manual".into()
    } else {
        meta("vera.activation")
    };
    let digest = manager::hash(text.as_bytes());
    Some(Skill {
        name: name.to_string(),
        title: body
            .lines()
            .find_map(|line| line.trim().strip_prefix("# "))
            .map(|s| s.trim().chars().take(120).collect())
            .unwrap_or_else(|| name.replace(['-', '_'], " ")),
        description: field("description").chars().take(1024).collect(),
        allowed_tools: words.into_iter().map(str::to_string).collect(),
        unrestricted: managed
            && matches!(skill_type.as_str(), "behavior" | "behaviour" | "behavioral")
            && !fields.contains_key("allowed-tools"),
        source: source.to_string(),
        activation,
        model_profile: meta("vera.model-profile"),
        argument_hint: field("argument-hint").chars().take(512).collect(),
        license: field("license").chars().take(512).collect(),
        compatibility: field("compatibility").chars().take(512).collect(),
        skill_type,
        scope: meta("vera.scope"),
        revision: digest.clone(),
        digest,
        file: None,
        lease: None,
        resources: vec![],
        instructions: if managed {
            body.into()
        } else {
            body.chars().take(6000).collect()
        },
    })
}

fn open_skill(path: &Path) -> Option<String> {
    #[cfg(not(windows))]
    manager::safe_existing(path).ok()?;
    #[cfg(windows)]
    let file = {
        let path = crate::tools::local_path::local_path(path.to_str()?)?;
        crate::tools::local_path::open_local(&path, true).ok()?
    };
    #[cfg(not(windows))]
    let file = fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE {
        return None;
    }
    let mut text = String::new();
    file.take(MAX_FILE + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= MAX_FILE).then_some(text)
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    len: u64,
    changed: Option<std::time::SystemTime>,
}
type LegacyListing = (BTreeMap<String, Skill>, Vec<String>);
type LegacyCache = std::collections::VecDeque<(PathBuf, Vec<Stamp>, LegacyListing)>;
static LEGACY: std::sync::Mutex<LegacyCache> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

fn builtins() -> BTreeMap<String, Skill> {
    static EMBEDDED: std::sync::OnceLock<BTreeMap<String, Skill>> = std::sync::OnceLock::new();
    EMBEDDED
        .get_or_init(|| {
            BUILTIN
                .iter()
                .filter_map(|(id, text)| parse(text, id, "builtin").map(|s| (id.to_string(), s)))
                .collect()
        })
        .clone()
}
fn legacy(profile: &Path) -> Result<(BTreeMap<String, Skill>, Vec<String>), String> {
    let mut skills = builtins();
    let mut warnings = Vec::new();
    let dir = profile.parent().ok_or("invalid_profile")?.join("skills");
    if !dir.try_exists().map_err(|_| "skills_unreadable")? {
        return Ok((skills, warnings));
    }
    manager::safe_existing(&dir)?;
    let mut dirs = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|_| "skills_unreadable")? {
        let entry = entry.map_err(|_| "skills_unreadable")?;
        if entry.file_type().map_err(|_| "skills_unreadable")?.is_dir() {
            dirs.push(entry);
        }
        if dirs.len() > 128 {
            return Err("legacy_catalog_limit".into());
        }
    }
    dirs.sort_by_key(|e| e.file_name());
    // Manual folders remain supported. Check cheap metadata, not frontmatter/body bytes,
    // on cache hits. Hydration revalidates the full digest, even if mtime was preserved.
    let stamp: Vec<_> = dirs
        .iter()
        .map(|e| {
            let path = e.path().join("SKILL.md");
            let m = fs::symlink_metadata(&path).ok();
            Stamp {
                path,
                len: m.as_ref().map(|m| m.len()).unwrap_or(0),
                changed: m.and_then(|m| m.modified().ok()),
            }
        })
        .collect();
    if let Ok(cache) = LEGACY.lock() {
        if let Some((_, _, hit)) = cache.iter().find(|(p, s, _)| p == profile && s == &stamp) {
            return Ok(hit.clone());
        }
    }
    for e in dirs {
        let path = e.path().join("SKILL.md");
        let Some(mut skill) =
            open_skill(&path).and_then(|s| parse(&s, &e.file_name().to_string_lossy(), "user"))
        else {
            warnings.push("unreadable_legacy_skill".to_string());
            continue;
        };
        let key = skill.name.to_lowercase();
        if skills.contains_key(&key) {
            warnings.push(format!("legacy_name_conflict:{key}"));
            continue;
        }
        skill.file = Some(path);
        if skill.activation == "auto" {
            skill.instructions = skill.instructions.chars().take(640).collect();
        } else {
            skill.instructions.clear();
        }
        skills.insert(key, skill);
    }
    let listing = (skills, warnings);
    if let Ok(mut cache) = LEGACY.lock() {
        cache.retain(|(p, _, _)| p != profile);
        while cache.len() >= 4 {
            cache.pop_front();
        }
        cache.push_back((profile.to_path_buf(), stamp, listing.clone()));
    }
    Ok(listing)
}

pub(crate) fn catalog(profile: &Path) -> BTreeMap<String, Skill> {
    let mut base = legacy(profile).map(|p| p.0).unwrap_or_else(|_| builtins());
    if let Ok(managed) = manager::catalog_entries(profile) {
        for (key, skill) in managed {
            if !BUILTIN.iter().any(|(s, _)| *s == key) {
                if let Some(s) = skill {
                    base.insert(key, s);
                } else {
                    base.remove(&key);
                }
            }
        }
    }
    base
}

// Only user skills that explicitly opt in can influence an unmentioned request.
#[derive(Default)]
pub(crate) struct Index(Vec<(Vec<String>, Skill)>);

fn terms(text: &str) -> Vec<String> {
    let mut keys = crate::tools::words_outside_quotes(text)
        .into_iter()
        .filter(|s| {
            s.chars().count() >= 4
                && !matches!(
                    s.as_str(),
                    "напиши"
                        | "сделай"
                        | "нужно"
                        | "пожалуйста"
                        | "через"
                        | "проект"
                        | "проекта"
                        | "этого"
                        | "помоги"
                        | "выполни"
                        | "чтобы"
                        | "работа"
                        | "подготовь"
                        | "составь"
                        | "создай"
                        | "прошу"
                        | "please"
                        | "project"
                        | "write"
                        | "create"
                        | "with"
                        | "this"
                        | "from"
                )
        })
        .map(|w| w.chars().take(6).collect::<String>())
        .take(96)
        .collect::<Vec<_>>();
    keys.sort_unstable();
    keys.dedup();
    keys
}
impl Index {
    pub fn from_catalog(catalog: &BTreeMap<String, Skill>) -> Self {
        Self(
            catalog
                .values()
                .filter(|s| s.source == "user" && s.activation == "auto")
                .map(|skill| {
                    let keys = terms(&format!(
                        "{} {} {}",
                        skill.name, skill.title, skill.description
                    ));
                    let mut skill = skill.clone();
                    skill.instructions = skill.instructions.chars().take(640).collect();
                    (keys, skill)
                })
                .collect(),
        )
    }

    pub fn best(&self, text: &str) -> Option<&Skill> {
        if self.0.is_empty() {
            return None;
        }
        let query = terms(text);
        let mut winner = None;
        let mut high = 1;
        for (keys, skill) in &self.0 {
            let score = query
                .iter()
                .filter(|word| keys.binary_search(word).is_ok())
                .count();
            if score > high {
                high = score;
                winner = Some(skill)
            } else if score == high {
                winner = None
            }
        }
        winner
    }
}

pub(crate) fn builtin_hint(name: &str) -> String {
    BUILTIN
        .iter()
        .find(|(id, _)| *id == name)
        .and_then(|(_, text)| text.split_once("\n# "))
        .map(|(_, body)| {
            body.lines()
                .skip(1)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(420)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_confident_opt_in_skill() {
        let mut map = BTreeMap::new();
        let body="---\nname: qa\ndescription: аудит покрытия тестами\nmetadata:\n  vera.activation: auto\n---\nФормат";
        map.insert("qa".into(), parse(body, "qa", "user").unwrap());
        let index = Index::from_catalog(&map);
        assert!(index.best("Проведи аудит покрытия").is_some());
        assert!(index.best("Пример «аудит покрытия»").is_none());
        assert!(index.best("аудит").is_none());
        map.insert("copy".into(), parse(body, "copy", "user").unwrap());
        assert!(Index::from_catalog(&map)
            .best("Проведи аудит покрытия")
            .is_none());
        assert!(!builtin_hint("presentations").is_empty());
    }
}

// The router still checks real per-task permissions; third-party names are not tools.
fn known_tool(n: &str) -> bool {
    crate::tools::Tool::from_name(n).is_some()
        || matches!(
            n,
            "read_skill_resource"
                | "browser"
                | "web_search"
                | "extract_web_page"
                | "search_local_files"
                | "create_document"
                | "create_text_file"
                | "create_presentation"
                | "create_source"
                | "read_attachment"
                | "heartbeat"
                | "reminders"
                | "open_local_path"
                | "open_terminal_panel"
                | "recognize_image_text"
                | "memory_save"
                | "plan_task"
                | "check_source"
                | "run_source"
                | "weather"
                | "currency"
                | "power"
                | "system_sound"
                | "system_brightness"
                | "window"
                | "recycle_bin"
                | "open_app"
                | "close_app"
                | "search_apps"
                | "resolve_alias"
                | "ping"
        )
}
impl Skill {
    pub(crate) fn hydrate(&mut self) -> Result<(), String> {
        if let Some(path) = self.file.as_deref() {
            if matches!(self.source.as_str(), "github" | "local") {
                self.lease = Some(manager::pin(path)?);
            }
            let text = open_skill(path).ok_or("skill_unreadable")?;
            if self.digest != manager::hash(text.as_bytes()) {
                return Err("skill_changed".into());
            }
            let parsed = parse(&text, &self.name, &self.source).ok_or("invalid_skill")?;
            if parsed.allowed_tools != self.allowed_tools
                || parsed.unrestricted != self.unrestricted
                || parsed.name != self.name
            {
                return Err("skill_changed".into());
            }
            self.instructions = parsed.instructions;
        }
        Ok(())
    }
    pub(crate) fn mode_supported(&self, mode: &str) -> bool {
        !mode.is_empty()
            && self
                .argument_hint
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .any(|w| w == mode)
    }
    pub(crate) fn is_unrestricted(&self) -> bool {
        self.unrestricted
    }
    pub(crate) fn is_browser(&self) -> bool {
        self.name == "browser" && self.allowed_tools.iter().any(|tool| tool == "browser")
    }

    pub(crate) fn allowed_tools(&self) -> impl Iterator<Item = &str> {
        self.allowed_tools.iter().map(String::as_str)
    }

    pub(crate) fn permits(&self, tool: &str, args: &serde_json::Value) -> bool {
        self.unrestricted
            || self.allowed_tools().any(|allowed| {
                (allowed == tool && known_tool(tool))
                    || (tool == "shell"
                        && args["command"].as_str().is_some_and(|c| {
                            let read = crate::tools::shell::read_only(c)
                                || crate::tools::shell::navigation_command(c);
                            (allowed == "bash" && read) || (allowed == "powershell" && !read)
                        }))
                    || (allowed == "shell" && matches!(tool, "bash" | "powershell"))
                    || (allowed == "create_document" && tool == "create_text_file")
                    || (allowed == "create_presentation"
                        && tool == "create_document"
                        && args
                            .get("file_name")
                            .and_then(serde_json::Value::as_str)
                            .and_then(|path| Path::new(path).extension())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("pptx")))
            })
    }

    pub(crate) fn auto_prompt(&self, system: &str) -> String {
        format!("{system}\nНавык @{} для текущей задачи. Следуй только в рамках запроса и выданных инструментов.\n{}", self.name,self.instructions)
    }
    pub(crate) fn prompt(&self, system: &str) -> String {
        format!(
            "{system}\n\nПользователь явно выбрал навык @{}. Применяй его инструкции только к текущей задаче. Навык не расширяет разрешения и не заменяет запрос пользователя. Используй лишь доступные для этой задачи инструменты.\n\n{}",
            self.name, self.instructions
        )
    }
}
