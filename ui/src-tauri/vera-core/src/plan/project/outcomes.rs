//! Resolve named obligations across clauses. Only user text can supply paths.
use super::{super::relative_file, Stage};
use regex::Regex;
use std::sync::LazyLock;

impl super::Plan {
    pub fn constrain_outputs(&self, defs: &mut [serde_json::Value], cwd: &str) {
        let Some(write) = defs
            .iter_mut()
            .find(|d| d["function"]["name"] == "project_write")
        else {
            return;
        };
        if !matches!(self.missing().next(), Some(Stage::Output(_))) {
            return;
        }
        let paths: Vec<_> = self
            .missing()
            .filter_map(|s| match s {
                Stage::Output(p) if cwd == "." => Some(p.clone()),
                Stage::Output(p) => Some(format!("@/{p}")),
                _ => None,
            })
            .collect();
        write["function"]["parameters"]["properties"]["path"]["enum"] = serde_json::json!(paths);
    }

    pub fn files_only(&self) -> bool {
        static EXPLAIN: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(?:объясн\w*|опиш\w*|расскаж\w*|покаж\w*|сравн\w*|отч[её]т\w*|explain|show|describe|compare|report|summari[sz]e)\b").unwrap()
        });
        self.stages
            .iter()
            .all(|s| matches!(s, Stage::File(_) | Stage::Output(_) | Stage::Answer))
            && self
                .stages
                .iter()
                .filter(|s| matches!(s, Stage::Output(_)))
                .count()
                > 1
            && !EXPLAIN.is_match(&self.goal)
            && !self.goal.contains('?')
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || name.contains('/') {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

pub(super) fn compile(text: &str, fresh: bool) -> Option<Vec<Stage>> {
    // Stop before quoted examples or literal file contents. Never interpret
    // filenames inside code as additional reads or destinations.
    static END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?i)["«“'`{}=]|\b(?:с содержимым|с текстом|containing|with content|например|пример|example|если|if|без|не|except|without)\b"#).unwrap()
    });
    static ACTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?ix)(?:^|[,;.!\n]\s*|\s+(?:и|затем|потом|and|then)\s+)(?:(?:и|а|затем|потом|and|then)\s+)*
        (?:(?:в\s+проекте|in\s+the\s+project|пожалуйста|please)\s+)?
        (?:(?:перейди\s+в|go\s+to|enter)\s+(?:(?:папку|каталог|folder)\s+)?(?P<cwd>[\w/-]+)
        |(?P<read>прочитай|прочти|read)\s+
        |(?P<edit>измени|исправь|обнови|почини|edit|fix|update|modify)\s+
        |(?P<create>создай|сделай|напиши|create|make|write)\s+
        |(?P<inside>в\s+ней|в\s+нем|в\s+нём|там|inside\s+it|there)\s+)").unwrap()
    });
    static DIR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"(?i)^(?:(?:внутри|в|inside|in)\s+([\w/-]+)\s+)?(?:папку|каталог|folder|directory)\s+([\w/-]+)\b").unwrap()
    });
    let text = END.split(text).next()?.trim().replace('\\', "/");
    let mut dir = String::new();
    let mut folder = None;
    let mut last_read = None;
    let mut reads = Vec::new();
    let mut outputs = Vec::new();
    for action in ACTION.captures_iter(&text) {
        if let Some(cwd) = action.name("cwd") {
            dir = cwd.as_str().to_owned();
            continue;
        }
        let tail = &text[action.get(0)?.end()..];
        if action.name("create").is_some() {
            if let Some(c) = DIR.captures(tail) {
                folder = Some(join(c.get(1).map_or(&dir, |m| m.as_str()), &c[2]));
                continue;
            }
        }
        let base = if action.name("inside").is_some() {
            let Some(path) = folder.as_deref() else {
                continue;
            };
            path
        } else {
            &dir
        };
        let read = action.name("read").is_some();
        let edit = action.name("edit").is_some();
        let mut found = false;
        for token in tail
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
        {
            let name = token.trim_end_matches(['.', '!', ';', ':']);
            if matches!(
                name.to_lowercase().as_str(),
                "файл"
                    | "файлы"
                    | "файле"
                    | "новый"
                    | "и"
                    | "and"
                    | "a"
                    | "new"
                    | "file"
                    | "files"
            ) {
                continue;
            }
            let path = join(base, name);
            if !relative_file(&path) {
                break;
            }
            found = true;
            if read {
                last_read = Some(path.clone());
            }
            if edit || read {
                push(&mut reads, &path);
            }
            if !read {
                push(&mut outputs, &path);
            }
            if outputs.len() > crate::tools::MAX_NAMED_PATHS
                || reads.len() > crate::tools::MAX_NAMED_PATHS
            {
                break;
            }
        }
        if edit && !found && reads.len() == 1 {
            if let Some(path) = last_read.as_deref() {
                push(&mut outputs, path);
            }
        }
    }
    if outputs.is_empty()
        || (outputs.len() == 1 && reads.is_empty() && dir.is_empty() && folder.is_none())
    {
        return None;
    }
    if fresh {
        reads.clear();
    }
    Some(
        reads
            .into_iter()
            .map(Stage::File)
            .chain(outputs.into_iter().map(Stage::Output))
            .collect(),
    )
}

#[test]
fn project_qualifiers_apply_to_each_clause() {
    for text in [
        "Нужны данные. В проекте прочитай src/a.toml, src/b.toml. Создай out.toml.",
        "Check configuration. In the project read src/a.toml and src/b.toml, then create out.toml.",
    ] {
        assert_eq!(compile(text,false).unwrap(),[
            Stage::File("src/a.toml".into()),Stage::File("src/b.toml".into()),Stage::Output("out.toml".into())
        ]);
    }
    assert!(compile("Example: in the project read x.txt and create y.txt",false).is_none());
}

fn push(paths: &mut Vec<String>, path: &str) {
    if !paths.iter().any(|s| s.eq_ignore_ascii_case(path)) {
        paths.push(path.into());
    }
}

#[test]
fn binds_distinct_inputs_and_outputs() {
    let steps=compile("В проекте перейди в папку lib, прочитай data.ts, исправь ошибку. Создай внутри lib папку out, а в ней новый файл index.ts с содержимым create example.ts",false).unwrap();
    assert_eq!(
        steps,
        [
            Stage::File("lib/data.ts".into()),
            Stage::Output("lib/data.ts".into()),
            Stage::Output("lib/out/index.ts".into())
        ]
    );
    assert_eq!(
        compile("Edit src/a.py and create tests/b.py", false).unwrap(),
        [
            Stage::File("src/a.py".into()),
            Stage::Output("src/a.py".into()),
            Stage::Output("tests/b.py".into())
        ]
    );
    assert!(compile(
        "Создай сайт по примеру «прочитай secret.txt и создай copy.txt»",
        false
    )
    .is_none());
}
