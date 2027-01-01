use crate::{context, skills, tools::ToolResult};
use serde::Deserialize;

#[cfg(test)]
#[path = "resource_tests.rs"]
mod tests;
use serde_json::{json, Value};

pub(crate) const READ: &str = "read_skill_resource";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    path: String,
    #[serde(default)]
    offset: usize,
}
pub(crate) fn definition(s: &skills::Skill) -> Option<Value> {
    if s.resources.is_empty() || !s.permits(READ, &Value::Null) {
        return None;
    }
    Some(json!({"type":"function","function":{"name":READ,
 "description":"Read a reference or asset from this active skill only when relevant. Return text by byte offset; use next_offset for more. Media is described, never executed.",
 "parameters":{"type":"object","properties":{"path":{"type":"string","enum":s.resources},"offset":{"type":"integer","minimum":0}},"required":["path"],"additionalProperties":false}}}))
}
pub(crate) fn read(
    profile: &std::path::Path,
    s: &skills::Skill,
    args: &Value,
    budget: usize,
) -> ToolResult {
    let Ok(req) = serde_json::from_value::<Read>(args.clone()) else {
        return ToolResult::error("invalid_arguments", "Expected {path,offset?}.");
    };
    if !s.permits(READ, args) || !s.resources.contains(&req.path) {
        return ToolResult::error(
            "skill_resource_denied",
            "Resource is not in this active skill.",
        );
    }
    let value =
        match skills::manager::read_pinned_resource(profile, &s.name, &s.revision, &req.path) {
            Ok(v) => v,
            Err(e) => return ToolResult::error("skill_resource_unavailable", e),
        };
    let Some(text) = value["content"].as_str() else {
        return ToolResult::ok(
            json!({"path":req.path,"media_type":value["mediaType"],"size":value["size"],
   "notice":"Binary asset; text generation cannot view these pixels."})
            .to_string(),
        );
    };
    let Some(tail) = text.get(req.offset..) else {
        return ToolResult::error("invalid_offset", "Use the returned next_offset.");
    };
    let chunk = context::prefix(tail, budget.clamp(64, 1600));
    let end = req.offset + chunk.len();
    ToolResult::ok(json!({"path":req.path,"content":chunk,"next_offset":if end<text.len(){Some(end)}else{None},"complete":end==text.len()}).to_string())
}
