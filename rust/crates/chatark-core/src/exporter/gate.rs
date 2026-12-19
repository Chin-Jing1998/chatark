//! 导出门槛判定（至少 1 个助手实质回合且至少 2 条实质消息）。

use crate::exporter::paths::{MIN_ASSISTANT, MIN_SUBSTANTIVE};
use crate::exporter::textutil;
use crate::exporter::types::ParseResult;
use serde_json::Value;

fn assistant_substantive(content: Option<&Value>) -> bool {
    let Some(val) = content else {
        return false;
    };
    if let Some(s) = val.as_str() {
        return !s.trim().is_empty();
    }
    if let Some(arr) = val.as_array() {
        return arr.iter().any(|b| {
            b.as_object()
                .and_then(|o| o.get("type"))
                .and_then(Value::as_str)
                .is_some_and(|t| matches!(t, "text" | "thinking" | "tool_use"))
        });
    }
    false
}

fn user_prompt(content: Option<&Value>) -> bool {
    let Some(val) = content else {
        return false;
    };
    if let Some(s) = val.as_str() {
        return !s.trim().is_empty() && !textutil::is_noise(s);
    }
    if let Some(arr) = val.as_array() {
        let has_prompt_block = arr.iter().any(|b| {
            b.is_string()
                || b.as_object()
                    .and_then(|o| o.get("type"))
                    .and_then(Value::as_str)
                    .is_some_and(|t| matches!(t, "text" | "image"))
        });
        if !has_prompt_block {
            return false;
        }
        let texts: Vec<&str> = arr
            .iter()
            .filter_map(|b| {
                if let Some(s) = b.as_str() {
                    Some(s)
                } else {
                    let obj = b.as_object()?;
                    if obj.get("type").and_then(Value::as_str) == Some("text") {
                        Some(obj.get("text").and_then(Value::as_str).unwrap_or(""))
                    } else {
                        None
                    }
                }
            })
            .collect();
        let joined = texts.join("\n");
        if joined.trim().is_empty() {
            return arr.iter().any(|b| {
                b.as_object()
                    .and_then(|o| o.get("type"))
                    .and_then(Value::as_str)
                    == Some("image")
            });
        }
        return !textutil::is_noise(&joined);
    }
    false
}

/// 统计 `(assistant 实质回合数, 实质消息数)`。
pub fn stats(parsed: &ParseResult) -> (usize, usize) {
    let mut assistants = 0usize;
    let mut substantive = 0usize;
    for o in &parsed.records {
        if o.get("isSidechain")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || o.get("isMeta").and_then(Value::as_bool).unwrap_or(false)
        {
            continue;
        }
        let t = o.get("type").and_then(Value::as_str);
        let content = o
            .get("message")
            .and_then(Value::as_object)
            .and_then(|m| m.get("content"));
        if t == Some("assistant") && assistant_substantive(content) {
            assistants += 1;
            substantive += 1;
        } else if t == Some("user") && user_prompt(content) {
            substantive += 1;
        }
    }
    (assistants, substantive)
}

pub fn should_export(parsed: &ParseResult) -> bool {
    let (a, s) = stats(parsed);
    a >= MIN_ASSISTANT && s >= MIN_SUBSTANTIVE
}
