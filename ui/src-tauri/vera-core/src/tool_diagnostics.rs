use serde_json::{json, Value};

// Never copy user-controlled object keys or free text into diagnostic fields.
pub(super) fn summary(args: &Value) -> Value {
    let mut result = json!({"fields":args.as_object().map_or(0, |o|o.len())});
    for key in ["items", "sheets", "changes", "files", "slides"] {
        if let Some(values) = args[key].as_array() {
            result[key] = json!(values.len());
        }
    }
    result
}

// The user can inspect commands in the transient chat card, separately from copyable logs.
pub(super) fn command_preview(name: &str, args: &Value) -> Option<Value> {
    // Enumerated browser operations and a bounded basename may reach live chat only.
    // URLs, selectors, query strings, full paths and page content never enter the call preview.
    if name == "browser" {
        let action = args["action"].as_str()?;
        if !matches!(
            action,
            "open" | "observe" | "click" | "back" | "search" | "fill" | "scroll"
        ) {
            return None;
        }
        let mut preview = json!({"action":action});
        if action == "scroll" && matches!(args["direction"].as_str(), Some("up" | "down")) {
            preview["direction"] = args["direction"].clone();
        }
        return Some(preview);
    }
    if matches!(name, "project_write" | "read_text_file" | "read_document") {
        let path = args["path"].as_str()?;
        if path.contains("://") {
            return None;
        }
        let file = path.rsplit(['/', '\\']).next()?;
        if !crate::valid_file_name(file) || file.chars().count() > 160 {
            return None;
        }
        return Some(json!({"filename":file}));
    }
    if !matches!(
        name,
        "shell" | "bash" | "powershell" | "project_terminal" | "run_code"
    ) {
        return None;
    }
    let mut preview = serde_json::Map::new();
    for key in ["command", "script"] {
        if let Some(text) = args[key].as_str() {
            let end = text.floor_char_boundary(text.len().min(8192));
            preview.insert(key.to_string(), Value::String(text[..end].to_owned()));
        }
    }
    (!preview.is_empty()).then_some(Value::Object(preview))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_counts_reach_the_journal() {
        let args = json!({"PRIVATE_KEY":"PRIVATE_VALUE","items":[{"value":"PRIVATE_FACT"}],
            "command":"echo PRIVATE_COMMAND","url":"PRIVATE_URL","path":"PRIVATE_PATH","sheets":[["PRIVATE_CELL"]]});
        let before = args.clone();
        assert_eq!(summary(&args), json!({"fields":6,"items":1,"sheets":1}));
        for tool in [
            "memory_save",
            "create_document",
            "browser",
            "excel_workbook",
            "unknown",
        ] {
            assert_eq!(command_preview(tool, &args), None);
        }
        assert_eq!(
            command_preview("shell", &args),
            Some(json!({"command":"echo PRIVATE_COMMAND"}))
        );
        assert_eq!(
            command_preview(
                "browser",
                &json!({"action":"scroll","direction":"down","url":"PRIVATE","query":"PRIVATE","tab_id":"PRIVATE"})
            ),
            Some(json!({"action":"scroll","direction":"down"}))
        );
        assert_eq!(
            command_preview("browser", &json!({"action":"PRIVATE"})),
            None
        );
        assert_eq!(
            command_preview(
                "project_write",
                &json!({"path":"secret-dir/example.txt","content":"PRIVATE"})
            ),
            Some(json!({"filename":"example.txt"}))
        );
        assert_eq!(
            command_preview(
                "read_document",
                &json!({"path":"https://host.test/doc?token=PRIVATE"})
            ),
            None
        );
        assert_eq!(args, before);
    }
}
