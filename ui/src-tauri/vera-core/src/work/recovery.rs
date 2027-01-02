//! Task-local repair. Schemas describe the current stage, not additional authority.
//! Rejected batches never enter the assistant/tool transcript and have no receipts.
use crate::{Language, Tool, ToolCall, ToolResult};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Failure {
    CorrectInput,
    ReadFailure,
    NeedsInput,
    Blocked,
    Cancelled,
    UnknownEffect,
    Fatal,
}

pub(crate) fn failure(
    tool: Tool,
    args: &Value,
    result: &ToolResult,
    coding: bool,
) -> Option<Failure> {
    use Failure::*;
    let code = result.error_code.unwrap_or("");
    Some(match (result.outcome, code) {
        ("ok", _) => return None,
        (_, "cancelled") => Cancelled,
        ("needs_input", _) => NeedsInput,
        (
            _,
            "access_denied" | "path_not_requested" | "scope_denied" | "project_scope" | "denied"
            | "skill_tool_denied",
        ) => Blocked,
        ("partial", _)
        | (_, "project_uncertain" | "project_partial" | "runner_unknown" | "runner_interrupted") => {
            UnknownEffect
        }
        // A nonzero exit is not proof that the process changed nothing.
        (_, "shell_failed" | "powershell_failed" | "bash_failed") => UnknownEffect,
        // The dispatcher routes shell reads (including invalid commands) through
        // the non-executing Rust grammar; raw programs are ExecShell/Terminal.
        // A rejected read-only duplicate can support a change of strategy, never
        // a rerun of an arbitrary program or other mutation.
        (_, "repeated_call")
            if tool == Tool::Shell
                || super::repeatable_read(tool, args)
                || tool == Tool::Calculator =>
        {
            CorrectInput
        }
        (_, "project_ambiguous" | "project_conflict")
            if coding && tool == Tool::Write && !result.started =>
        {
            CorrectInput
        }
        (_, "preview_resource" | "preview_failed" | "preview_empty" | "browser_load_failed")
            if coding && tool == Tool::Preview =>
        {
            ReadFailure
        }
        (_, "project_input" | "invalid_arguments" | "invalid_command")
            if matches!(
                tool,
                Tool::Context
                    | Tool::Shell
                    | Tool::Calculator
                    | Tool::ReadText
                    | Tool::FindPath
                    | Tool::ReadDocument
                    | Tool::BrowserRead
            ) && !result.started =>
        {
            CorrectInput
        }
        (_, "file_missing" | "directory_missing" | "file_limit" | "no_match" | "file_locked")
            if matches!(
                tool,
                Tool::Shell | Tool::FindPath | Tool::ReadText | Tool::ReadDocument
            ) =>
        {
            ReadFailure
        }
        // Unknown codes fail closed, even if an old tool omitted its started flag.
        _ => Fatal,
    })
}

impl Failure {
    /// For durable assistant text. Raw stderr, scripts, path listings and tool
    /// observations stay in transient tool details, never copied into this notice.
    pub(crate) fn notice(self, code: Option<&str>, lang: Language) -> &'static str {
        match (self,code.unwrap_or("")) {
            (_, "file_missing" | "directory_missing" | "not_found") => lang.pick("Указанный файл или папка не найдены.","The specified file or directory was not found."),
            (_, "file_locked") => lang.pick("Файл занят другим приложением. Повтори запрос, когда файл освободится.","Another application has locked the file. Try again after it is released."),
            (_, "unsupported_format" | "unsupported_document") => lang.pick("Этот формат файла не поддерживается запрошенным инструментом.","The requested tool does not support this file format."),
            (_, "file_limit" | "file_too_large") => lang.pick("Файл превышает лимит инструмента. Нужен меньший фрагмент.","The file exceeds the tool's limit. A smaller excerpt is needed."),
            (_, "invalid_text" | "file_encoding") => lang.pick("Не удалось прочитать файл как текст поддерживаемой кодировки.","The file could not be read as text in a supported encoding."),
            (_, "runner_timeout" | "runner_unknown" | "shell_failed" | "powershell_failed" | "bash_failed") => lang.pick(
                "Команда не завершилась успешно и могла изменить данные. Повторно её не запускаю. Вывод доступен в карточке инструмента.",
                "The command did not finish successfully and may have changed data. I did not run it again. See the tool entry for its output."),
            (_, "project_partial") => lang.pick("Часть папок создана, но операция не завершилась. Не повторяю запись; проверь папку.","Some directories were created, but the operation did not complete. I did not retry the write; please check the directory."),
            (_, "project_uncertain") => lang.pick("Запись не удалось проверить. Не повторяю её; проверь файл.","The write could not be verified. I did not repeat it; please check the file."),
            (_, "runner_cancelled"|"runner_interrupted") => lang.pick("Команда прервана и могла изменить данные. Повторно её не запускаю.","The command was interrupted and may have changed data. I did not run it again."),
            (Self::UnknownEffect, _) => lang.pick("Результат действия не подтверждён. Не повторяю его; подробности в карточке инструмента.","The effect of the action is uncertain. I did not repeat it; see the tool entry for details."),
            (Self::Blocked, _) => lang.pick("Действие не разрешено. Не повторяю его и не обхожу ограничение.","The action is not permitted. I did not retry it or work around the restriction."),
            (Self::Cancelled, _) => lang.pick("Действие отменено.","The action was cancelled."),
            (Self::NeedsInput, _) => lang.pick("Для продолжения нужны данные от тебя. Причина в карточке инструмента.","More input is needed. See the tool entry for details."),
            (Self::CorrectInput, _) => lang.pick("Инструмент отклонил параметры. Запрошенный результат не подтверждён.","The tool rejected the arguments. The requested result was not verified."),
            _ => lang.pick("Не удалось подтвердить результат. Причина в карточке инструмента.","The result could not be verified. See the tool entry for details."),
        }
    }

    pub(crate) fn recoverable(self) -> bool {
        matches!(self, Self::CorrectInput | Self::ReadFailure)
    }
}

/// Show only bounded, executor-owned field names/allowed values, never model arguments.
fn choices<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let mut rendered = Vec::new();
    for item in items.take(5) {
        // Keep only whole values so a clipped destination is never a suggested path.
        if item.len() > 256 || rendered.iter().map(String::len).sum::<usize>() + item.len() > 384 {
            break;
        }
        rendered.push(serde_json::Value::String(item.to_owned()).to_string());
    }
    rendered.join(", ")
}

fn field(schema: &Value, value: &Value, label: &str, lang: Language) -> Result<(), String> {
    let error = |ru: &str, en: &str| format!("{label}: {}", lang.pick(ru, en));
    if let Some(alts) = schema["anyOf"].as_array() {
        if alts
            .iter()
            .any(|alt| field(alt, value, label, lang).is_ok())
        {
            return Ok(());
        }
        return Err(error(
            "тип значения не соответствует схеме",
            "value type does not match the schema",
        ));
    }
    if let Some(kind) = schema["type"].as_str() {
        let valid = match kind {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            _ => true,
        };
        if !valid {
            return Err(format!(
                "{label}: {} {kind}",
                lang.pick("ожидается", "expected")
            ));
        }
    }
    if let Some(values) = schema["enum"].as_array() {
        if !values.contains(value) {
            // Values may be private paths or untrusted resource names. The original
            // offered schema already contains them; never promote them to user text.
            return Err(error(
                "скопируй точное значение из enum этого поля",
                "copy an exact value from this field's enum in the offered schema",
            ));
        }
    }
    if let Some(obj) = value.as_object() {
        if let Some(fields) = schema["required"].as_array() {
            if let Some(name) = fields
                .iter()
                .filter_map(Value::as_str)
                .find(|n| !obj.contains_key(*n))
            {
                return Err(format!(
                    "{label}: {} {name}",
                    lang.pick("нет обязательного поля", "missing required field")
                ));
            }
        }
        let props = schema["properties"].as_object();
        if schema["additionalProperties"] == false
            && obj
                .keys()
                .any(|key| !props.is_some_and(|p| p.contains_key(key)))
        {
            let allowed = choices(props.into_iter().flat_map(|p| p.keys().map(String::as_str)));
            return Err(format!(
                "{label}: {} [{allowed}]",
                lang.pick("лишнее поле; разрешены", "unexpected field; allowed")
            ));
        }
        if let Some(props) = props {
            for (key, def) in props {
                if let Some(v) = obj.get(key) {
                    field(def, v, key, lang)?
                }
            }
        }
    }
    if let Some(array) = value.as_array() {
        if schema["minItems"]
            .as_u64()
            .is_some_and(|n| (array.len() as u64) < n)
            || schema["maxItems"]
                .as_u64()
                .is_some_and(|n| (array.len() as u64) > n)
        {
            return Err(error(
                "число элементов вне указанного диапазона",
                "item count is outside the schema bounds",
            ));
        }
        if let Some(item) = schema.get("items") {
            for v in array {
                field(item, v, label, lang)?
            }
        }
    }
    if let Some(s) = value.as_str() {
        if schema["maxLength"]
            .as_u64()
            .is_some_and(|n| (s.chars().count() as u64) > n)
        {
            return Err(error(
                "превышена длина по схеме",
                "longer than the schema permits",
            ));
        }
    }
    if let Some(n) = value.as_f64() {
        if schema["minimum"].as_f64().is_some_and(|min| n < min)
            || schema["maximum"].as_f64().is_some_and(|max| n > max)
        {
            return Err(error(
                "число вне указанного диапазона",
                "number is outside the schema bounds",
            ));
        }
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) enum Rejection {
    Correctable(String),
    Scope,
}

fn outside_path_syntax(call: &ToolCall) -> bool {
    let Ok(args) = serde_json::from_str::<Value>(&call.function.arguments) else {
        return false;
    };
    let Some(path) = args["path"].as_str() else {
        return false;
    };
    let name = call.function.name.as_str();
    if path.split(['/', '\\']).any(|segment| segment == "..")
        && matches!(
            name,
            "project_write"
                | "project_mkdir"
                | "preview_site"
                | "excel_workbook"
                | "read_text_file"
                | "find_local_path"
                | "read_document"
        )
    {
        return true;
    }
    // Workspace output paths are relative. They cannot change drive, refer
    // to UNC/device roots or select a NTFS stream. The explicit local read
    // tools instead have a separately matched allowlist of complete paths.
    if name == "preview_site"
        && path
            .strip_prefix("server:")
            .is_some_and(|p| p.parse::<u16>().is_ok())
    {
        return false;
    }
    if matches!(
        name,
        "project_write" | "project_mkdir" | "preview_site" | "excel_workbook"
    ) {
        return path.starts_with(['/', '\\']) || path.contains(':');
    }
    false
}

pub(crate) fn validate(
    calls: &mut [ToolCall],
    offered: &[Value],
    lang: Language,
) -> Result<(), Rejection> {
    use crate::tools::local_path::{argument_path, same_path};
    // Scope refusal takes precedence over a correctable shape error elsewhere
    // in the same batch. No tool or resource outside this grant is opened.
    if calls.iter().any(outside_path_syntax) {
        return Err(Rejection::Scope);
    }

    for call in calls {
        let name = match call.function.name.as_str() {
            "bash" => crate::tools::shell::TOOL_NAME,
            name => name,
        };
        let Some(f) = offered
            .iter()
            .map(|d| &d["function"])
            .find(|f| f["name"] == name)
        else {
            let names = choices(
                offered
                    .iter()
                    .filter_map(|d| d["function"]["name"].as_str()),
            );
            return Err(Rejection::Correctable(format!(
                "{} [{names}]",
                lang.pick(
                    "Функция не предложена. Доступны",
                    "Function not offered. Available"
                )
            )));
        };
        let mut args: Value = serde_json::from_str(&call.function.arguments).map_err(|_| {
            Rejection::Correctable(format!(
                "{name}: {}",
                lang.pick("нужен JSON-объект", "expected a JSON object")
            ))
        })?;
        // Normalize only an equivalent explicit read target, never create a new destination.
        if matches!(name, "read_text_file" | "find_local_path" | "read_document") {
            if let (Some(raw), Some(paths)) = (
                args["path"].as_str(),
                f["parameters"]["properties"]["path"]["enum"].as_array(),
            ) {
                if !paths.iter().any(|p| p == raw) {
                    if let Some(path) = argument_path(raw) {
                        if let Some(literal) = paths.iter().filter_map(Value::as_str).find(|p| {
                            argument_path(p).is_some_and(|known| same_path(&path, &known))
                        }) {
                            args["path"] = literal.into();
                            call.function.arguments = args.to_string();
                        }
                    }
                }
            }
        }
        field(&f["parameters"], &args, "arguments", lang)
            .map_err(|msg| Rejection::Correctable(format!("{name}: {msg}")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FunctionCall;
    use serde_json::json;
    #[test]
    fn preflight_uses_current_schema_and_does_not_quote_rejected_values() {
        let defs = [
            json!({"function":{"name":"read_text_file","parameters":{"type":"object","required":["path"],"properties":{"path":{"type":"string","enum":["C:\\work\\named.txt"]}},"additionalProperties":false}}}),
        ];
        let call = |args: Value| ToolCall {
            id: "a".into(),
            kind: "function",
            function: FunctionCall {
                name: "read_text_file".into(),
                arguments: args.to_string(),
            },
        };
        let valid = call(json!({"path":"C:\\work\\named.txt"}));
        for (bad, needle) in [
            (json!({}), "required"),
            (json!({"path":42}), "string"),
            (json!({"path":"untrusted secret"}), "enum"),
            (
                json!({"path":"C:\\work\\named.txt","secret":""}),
                "unexpected",
            ),
        ] {
            let Err(Rejection::Correctable(m)) =
                validate(&mut [valid.clone(), call(bad)], &defs, Language::En)
            else {
                panic!("expected a correctable rejection")
            };
            assert!(
                m.contains(needle) && !m.contains("secret") && !m.contains("named.txt"),
                "{m}"
            );
        }
        let mut normalized = [call(json!({"path":"C:/work/named.txt"}))];
        validate(&mut normalized, &defs, Language::Ru).unwrap();
        assert_eq!(normalized[0].function.arguments, valid.function.arguments);
    }

    #[test]
    fn traversal_or_absolute_workspace_target_is_not_a_correctable_schema_error() {
        let defs = [
            json!({"function":{"name":"excel_workbook","parameters":{"type":"object","properties":{"path":{"type":"string","enum":["Book.xlsx"]}},"required":["path"],"additionalProperties":false}}}),
        ];
        let call = |args: Value| ToolCall {
            id: "test".into(),
            kind: "function",
            function: FunctionCall {
                name: "excel_workbook".into(),
                arguments: args.to_string(),
            },
        };
        for path in [
            "../Other.xlsx",
            "@/../Other.xlsx",
            "..\\Other.xlsx",
            "C:\\Other.xlsx",
            "\\\\server\\Other.xlsx",
            "Book.xlsx:secret",
        ] {
            assert!(matches!(
                validate(
                    &mut [call(json!({})), call(json!({"path":path}))],
                    &defs,
                    Language::En
                ),
                Err(Rejection::Scope)
            ));
        }
        let mut invalid = [call(json!({"path":"Bok.xlsx"}))];
        assert!(matches!(
            validate(&mut invalid, &defs, Language::En),
            Err(Rejection::Correctable(_))
        ));
        // Ensure only the safe, separately dispatched read grammar can steer
        // a rejected command toward an offered typed tool.
        let args = json!({"command":"mkdir generated"});
        let rejected = ToolResult::error("repeated_call", "x");
        assert!(failure(Tool::Shell, &args, &rejected, true)
            .unwrap()
            .recoverable());
        assert!(!failure(Tool::ExecShell, &args, &rejected, true)
            .unwrap()
            .recoverable());
    }

    #[test]
    fn unknown_mutation_and_denials_cannot_be_promoted_to_retries() {
        for r in [
            ToolResult::partial("project_conflict", "x".into()),
            ToolResult::error("access_denied", "x"),
            ToolResult::error("shell_failed", "x"),
            ToolResult::error("repeated_call", "x"),
            ToolResult::error("project_input", "x"),
            ToolResult::needs_input("file_missing", "x".into()),
        ] {
            assert!(!failure(Tool::Write, &json!({}), &r, true)
                .unwrap()
                .recoverable());
        }
        assert!(failure(
            Tool::Write,
            &json!({}),
            &ToolResult::error("project_conflict", "x"),
            true
        )
        .unwrap()
        .recoverable());
    }
}
