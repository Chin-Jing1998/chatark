//! 渲染 data.js 与内嵌数据（Python json.dumps 风格 `, ` / `: ` 字节对齐）。

use crate::exporter::timeutil;
use crate::exporter::types::Conversation;
use serde_json::{json, Value};

/// 以 Python `json.dumps(ensure_ascii=False)` 风格格式化 serde_json::Value。
pub fn py_json(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string()),
        Value::Array(arr) => {
            let inner: Vec<String> = arr.iter().map(py_json).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Object(map) => {
            let inner: Vec<String> = map
                .iter()
                .map(|(k, val)| {
                    let ks = serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string());
                    format!("{ks}: {}", py_json(val))
                })
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

/// 严格按原键顺序序列化结构体数组/对象，避免 BTreeMap 默认字典序改变键序。
fn py_json_pairs(pairs: &[(&str, Value)]) -> String {
    let inner: Vec<String> = pairs
        .iter()
        .map(|(k, v)| {
            let ks = serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string());
            format!("{ks}: {}", py_json(v))
        })
        .collect();
    format!("{{{}}}", inner.join(", "))
}

fn serialize_event(ev: &crate::exporter::types::EventData) -> String {
    let atts_vec: Vec<String> = ev
        .attachments
        .iter()
        .map(|a| {
            py_json_pairs(&[
                ("kind", json!(a.kind)),
                ("mediaType", json!(a.media_type)),
                ("bytes", json!(a.bytes)),
                ("placeholder", json!(a.placeholder)),
            ])
        })
        .collect();
    let atts_raw = format!("[{}]", atts_vec.join(", "));
    let pairs: Vec<(&str, String)> = vec![
        ("seq", ev.seq.to_string()),
        ("type", py_json(&json!(ev.etype.as_str()))),
        ("role", py_json(&json!(ev.role))),
        (
            "time",
            py_json(&json!(timeutil::fmt_time(ev.timestamp.as_deref()))),
        ),
        (
            "timeRaw",
            py_json(
                &ev.timestamp
                    .as_ref()
                    .map(|t| json!(t))
                    .unwrap_or(Value::Null),
            ),
        ),
        ("text", py_json(&json!(ev.text))),
        (
            "toolName",
            py_json(
                &ev.tool_name
                    .as_ref()
                    .map(|t| json!(t))
                    .unwrap_or(Value::Null),
            ),
        ),
        (
            "toolInput",
            py_json(ev.tool_input.as_ref().unwrap_or(&Value::Null)),
        ),
        (
            "isError",
            if ev.is_error { "true" } else { "false" }.to_string(),
        ),
        (
            "truncated",
            if ev.truncated { "true" } else { "false" }.to_string(),
        ),
        ("originalBytes", ev.original_bytes.to_string()),
        (
            "paired",
            if ev.paired { "true" } else { "false" }.to_string(),
        ),
        ("attachments", atts_raw),
    ];
    let inner: Vec<String> = pairs
        .into_iter()
        .map(|(k, v)| format!("\"{k}\": {v}"))
        .collect();
    format!("{{{}}}", inner.join(", "))
}

/// 经安全转义的 JSON 字符串（转义 `<` 为 `\u003c` 及 U+2028/U+2029）。
pub fn serialize(conv: &Conversation, live: bool) -> String {
    let title = if conv.title.is_empty() {
        "未命名会话"
    } else {
        &conv.title
    };
    let cat = if conv.category.is_empty() {
        "其他"
    } else {
        &conv.category
    };
    let meta = py_json_pairs(&[
        ("sessionId", json!(conv.session_id)),
        ("title", json!(title)),
        ("category", json!(cat)),
        (
            "model",
            conv.model.as_ref().map(|m| json!(m)).unwrap_or(Value::Null),
        ),
        ("cwd", json!(conv.cwd)),
        ("gitBranch", json!(conv.git_branch)),
        (
            "startedAt",
            conv.started_at
                .as_ref()
                .map(|s| json!(s))
                .unwrap_or(Value::Null),
        ),
        (
            "endedAt",
            conv.ended_at
                .as_ref()
                .map(|s| json!(s))
                .unwrap_or(Value::Null),
        ),
        (
            "startedAtLocal",
            json!(timeutil::fmt_full(conv.started_at.as_deref())),
        ),
        (
            "endedAtLocal",
            json!(timeutil::fmt_full(conv.ended_at.as_deref())),
        ),
        ("messageCount", json!(conv.message_count)),
        ("userPromptCount", json!(conv.user_prompt_count)),
        ("anyTruncated", json!(conv.any_truncated)),
        ("sourcePath", json!(conv.source_path)),
        ("live", json!(live)),
    ]);
    let events_inner: Vec<String> = conv.events.iter().map(serialize_event).collect();
    let body = format!(
        "{{\"meta\": {meta}, \"events\": [{}]}}",
        events_inner.join(", ")
    );
    body.replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn render(conv: &Conversation, live: bool) -> String {
    format!("window.CONVERSATION = {};\n", serialize(conv, live))
}
