use serde::Serialize;
use std::{collections::BTreeMap, fs, io::Read, path::Path};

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

#[derive(Clone, Serialize)]
pub(crate) struct Skill {
    name: String,
    title: String,
    description: String,
    allowed_tools: Vec<String>,
    source: &'static str,
    activation: String,
    model_profile: String,
    #[serde(skip)]
    instructions: String,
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
            if let Some((title, description)) = known { self.title=title.into(); self.description=description.into(); }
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

fn parse(text: &str, fallback: &str, source: &'static str) -> Option<Skill> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let mut fields = BTreeMap::new();
    let mut body = text;
    if let Some((header, contents)) = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))
        .and_then(|tail| tail.split_once("\n---"))
    {
        let mut metadata = false;
        for line in header.lines() {
            let Some((key, value)) = line.trim().split_once(':') else {
                continue;
            };
            if line.starts_with(char::is_whitespace) && !metadata {
                continue;
            }
            if !line.starts_with(char::is_whitespace) {
                metadata = key == "metadata";
            }
            fields.insert(key, value.trim().trim_matches(['\'', '"']));
        }
        body = contents.trim();
    }
    let field = |key| fields.get(key).copied().unwrap_or_default();
    let name = fields
        .get("name")
        .copied()
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback);
    if name.is_empty() || name.len() > 128 || !name.chars().all(name_char) || body.is_empty() {
        return None;
    }
    Some(Skill {
        name: name.into(),
        title: body
            .lines()
            .find_map(|line| line.trim().strip_prefix("# "))
            .map(|title| title.trim().chars().take(120).collect())
            .unwrap_or_else(|| name.replace(['-', '_'], " ")),
        description: field("description").chars().take(512).collect(),
        allowed_tools: field("allowed-tools")
            .split(|ch: char| ch.is_whitespace() || ch == ',')
            .filter(|item| !item.is_empty())
            .take(32)
            .map(str::to_owned)
            .collect(),
        source,
        activation: field("vera.activation").chars().take(64).collect(),
        model_profile: field("vera.model-profile").chars().take(64).collect(),
        instructions: body.chars().take(6000).collect(),
    })
}

fn open_skill(path: &Path) -> Option<String> {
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

pub(crate) fn catalog(profile: &Path) -> BTreeMap<String, Skill> {
    let mut skills = BTreeMap::new();
    for (name, text) in BUILTIN {
        if let Some(skill) = parse(text, name, "builtin") {
            skills.insert(skill.name.to_lowercase(), skill);
        }
    }
    if let Some(entries) = profile
        .parent()
        .and_then(|root| fs::read_dir(root.join("skills")).ok())
    {
        let mut entries: Vec<_> = entries.take(128).flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            if let Some(skill) = open_skill(&entry.path().join("SKILL.md"))
                .and_then(|text| parse(&text, &entry.file_name().to_string_lossy(), "user"))
            {
                skills.insert(skill.name.to_lowercase(), skill);
            }
        }
    }
    skills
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

impl Skill {
    pub(crate) fn is_browser(&self) -> bool { self.name == "browser" && self.allowed_tools.iter().any(|tool| tool == "browser") }

    pub(crate) fn allowed_tools(&self) -> impl Iterator<Item = &str> {
        self.allowed_tools.iter().map(String::as_str)
    }

    pub(crate) fn permits(&self, tool: &str, args: &serde_json::Value) -> bool {
        self.allowed_tools().any(|allowed| {
            allowed == tool
                || (tool == "shell" && args["command"].as_str().is_some_and(|c| {
                    let read = crate::tools::shell::read_only(c) || crate::tools::shell::navigation_command(c);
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
