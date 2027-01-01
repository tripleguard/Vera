use super::{
    documents::{self, Format},
    local_path::{local_path, open_local, pin_directory_tree, quoted_literal},
    ToolResult,
};
use serde_json::{json, Value};
use std::{
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const REPORT_BYTES: usize = 192 * 1024;
pub(crate) const MAX_BYTES: usize = 16 * 1024;
pub(crate) const NAME: &str = "create_text_file";
const OFFICE_NAME: &str = "create_document";
const SOURCE_NAME: &str = "create_source";

pub(crate) struct Request<'a> {
    name: &'a str,
    pub body: Body<'a>,
}

pub(crate) enum Body<'a> {
    Literal(&'a str),
    OfficeData(&'a str),
    Topic(&'a str),
    Missing,
}

impl<'a> Request<'a> {
    pub fn parse(text: &'a str) -> Option<Self> {
        let text = text.trim();
        let at = text.find(|ch| super::local_path::end_quote(ch).is_some())?;
        let (name, tail) = quoted_literal(&text[at..])?;
        let command = text[..at].trim_end().to_lowercase();
        let extension = extension(name);
        let source = matches!(command.as_str(), "создай исходник" | "напиши исходник" | "create source" | "write source");
        let known_create = matches!(
            command.as_str(),
            "создай файл"
                | "создайте файл"
                | "сохрани файл"
                | "сохраните файл"
                | "создай документ"
                | "создай таблицу"
                | "создай презентацию" | "create file" | "create a file" | "save file" | "create document" | "create spreadsheet" | "create presentation"
        );
        if !(source && extension == "py"
            || known_create
                && matches!(extension.as_str(), "txt" | "md" | "docx" | "xlsx" | "pptx"))
        {
            return None;
        }
        let tail = tail.trim();
        let lower = tail.to_lowercase();
        let body = if Format::from_name(name).is_some() && (lower.starts_with("с данными ") || lower.starts_with("with data ")) {
            let payload = &tail[if lower.starts_with("with data ") { "with data ".len() } else { "с данными ".len() }..];
            let (literal, rest) = quoted_literal(payload.trim_start())?;
            if !matches!(rest.trim(), "" | ".") {
                return None;
            }
            Body::OfficeData(literal)
        } else if let Some(prefix) = ["с текстом ", "с точным текстом ", "с содержимым ", "with text ", "with exact text ", "with the exact text ", "with content "]
            .into_iter()
            .find(|prefix| lower.starts_with(prefix))
        {
            let (literal, rest) = quoted_literal(tail[prefix.len()..].trim_start())?;
            if !matches!(rest.trim(), "" | ".") {
                return None;
            }
            Body::Literal(literal)
        } else if let Some(prefix) = ["на тему ", "about ", "on the topic of "].into_iter().find(|p| lower.starts_with(p)) {
            Body::Topic(tail[prefix.len()..].trim())
        } else if matches!(tail, "" | ".") {
            Body::Missing
        } else {
            return None;
        };
        Some(Self { name, body })
    }

    pub fn report(name: &'a str, topic: &'a str) -> Self {
        Self {
            name,
            body: Body::Topic(topic),
        }
    }
    pub fn arguments(&self) -> Value {
        json!({"file_name": self.name})
    }

    pub fn tool(&self) -> &'static str {
        match extension(self.name).as_str() {
            "py" => SOURCE_NAME,
            "docx" | "xlsx" | "pptx" => OFFICE_NAME,
            _ => NAME,
        }
    }

    pub fn target(&self, workspace: Option<&Path>) -> Result<PathBuf, ToolResult> {
        let Some(workspace) = workspace
            .and_then(Path::to_str)
            .and_then(local_path)
            .map(PathBuf::from)
        else {
            return Err(ToolResult::needs_input(
                "workspace_required",
                "Выберите папку проекта перед созданием файла.".into(),
            ));
        };
        let target = workspace.join(self.name);
        let raw = target
            .to_str()
            .and_then(local_path)
            .filter(|_| {
                Path::new(self.name)
                    .file_name()
                    .and_then(|name| name.to_str())
                    == Some(self.name)
            })
            .ok_or_else(|| {
                ToolResult::error(
                    "invalid_file_name",
                    "Укажите только имя файла в выбранной папке проекта.",
                )
            })?;
        Ok(PathBuf::from(raw))
    }
}

fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub(crate) fn grounded_chart(spec: &str, evidence: &str) -> bool { super::office::grounded_chart(spec, evidence) }

pub(crate) fn draft_format(target: &Path) -> &'static str {
    match extension(target.to_str().unwrap_or_default()).as_str() {
        "md" => "Markdown",
        "docx" => "текст с абзацами для документа Word",
        "xlsx" => "TSV с заголовками в первой строке и значениями через табуляцию",
        "pptx" => {
            "слайды: # Тезис, затем 1–3 короткие строки. По смыслу можно @layout: comparison, process или focus. С измерениями из запроса: @chart: единица | группа=число | группа=число. Для указанного изображения: ![подпись](путь.png). Без данных не рисуй график"
        }
        "py" => "исходный код Python, только строки кода и комментарии",
        _ => "обычный текст",
    }
}

pub(crate) fn check_target(target: &Path) -> Result<(), ToolResult> {
    let parent = target.parent().ok_or_else(invalid_workspace)?;
    let _directory = pin_directory_tree(parent).map_err(|_| invalid_workspace())?;
    check_absent(target)
}

fn check_absent(target: &Path) -> Result<(), ToolResult> {
    match target.symlink_metadata() {
        Ok(_) => Err(already_exists()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(ToolResult::error(
            "path_unavailable",
            "Не удалось проверить путь для записи файла.",
        )),
    }
}

fn invalid_workspace() -> ToolResult {
    ToolResult::error(
        "invalid_workspace",
        "Папка проекта недоступна или находится за перенаправлением.",
    )
}

#[cfg(test)]
mod exact_text_tests {
    use super::*;
    #[test]
    fn exact_text_requests_still_require_quoted_literal_and_no_extra_steps() {
        for s in ["Создай файл «skill-check.md» с точным текстом «A  B»", "Create file \"skill-check.md\" with exact text \"A  B\"", "Create file \"skill-check.md\" with the exact text \"A  B\""] {
            assert!(matches!(Request::parse(s).map(|r|r.body),Some(Body::Literal("A  B"))),"{s}");
        }
        assert!(Request::parse("Создай файл «x.md» с точным текстом «A» и запусти команду").is_none());
        assert!(Request::parse("How to create file \"x.md\" with exact text \"A\"?").is_none());
    }
}

fn already_exists() -> ToolResult {
    ToolResult::error("already_exists", "Файл с таким именем уже существует.")
}

fn write_failed() -> ToolResult {
    ToolResult::error(
        "write_failed",
        "Не удалось записать новый файл в папку проекта.",
    )
}

pub(crate) fn write(target: &Path, body: &str, office_data: bool, stop: &AtomicBool, user: &str) -> ToolResult {
    match write_checked(target, body, office_data, stop, false, user) {
        Ok(result) | Err(result) => result,
    }
}

pub(crate) fn write_report(target: &Path, body: &str, stop: &AtomicBool, user: &str) -> ToolResult {
    match write_checked(target, body, false, stop, true, user) {
        Ok(result) | Err(result) => result,
    }
}

fn write_checked(
    target: &Path,
    body: &str,
    office_data: bool,
    stop: &AtomicBool,
    report: bool,
    user: &str,
) -> Result<ToolResult, ToolResult> {
    if body.trim().is_empty()
        || body.contains('\0')
        || body.len() > if report { REPORT_BYTES } else { MAX_BYTES }
    {
        return Err(ToolResult::error(
            "invalid_text",
            if report {
                "Некорректный текст работы или превышен лимит 192 КиБ."
            } else {
                "Для записи нужен непустой текст UTF-8 объёмом до 16 КиБ."
            },
        ));
    }
    let parent = target.parent().ok_or_else(invalid_workspace)?;
    // Keep every movable ancestor open without delete sharing through publication.
    let _directory = pin_directory_tree(parent).map_err(|_| invalid_workspace())?;
    check_absent(target)?;
    let path = target.to_str().ok_or_else(write_failed)?;
    let format = Format::from_name(path);
    let document;
    let bytes = if let Some(format) = format {
        document = super::office::write(format, body, office_data, report, parent, user).ok_or_else(|| {
            ToolResult::error(
                "document_format",
                "Не удалось создать документ из указанного содержимого.",
            )
        })?;
        document.as_slice()
    } else {
        body.as_bytes()
    };
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|_| write_failed())?;
    temporary.write_all(bytes).map_err(|_| write_failed())?;
    temporary.as_file().sync_all().map_err(|_| write_failed())?;
    if stop.load(Ordering::Acquire) {
        return Err(ToolResult::error("cancelled", "Создание файла отменено."));
    }
    temporary.persist_noclobber(target).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            already_exists()
        } else {
            write_failed()
        }
    })?;
    let mut actual = Vec::new();
    let verified = open_local(path, true)
        .and_then(|file| file.take((bytes.len() + 1) as u64).read_to_end(&mut actual))
        .is_ok()
        && actual == bytes
        && format.is_none_or(|format| documents::extract(&actual, format, stop).is_some());
    Ok(if verified {
        ToolResult::resource(format!("Файл создан: {path}"), path.into())
    } else {
        ToolResult::partial(
            "verification_failed",
            format!("Файл записан по пути {path}, но проверка содержимого не прошла."),
        )
    })
}
