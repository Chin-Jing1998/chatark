//! Codex rollout JSONL 转录适配层（完整移植自 src/main/services/exporter/codex.ts）。

use crate::exporter::paths::{codex_archived_root, codex_session_index_path, codex_sessions_root};
use crate::exporter::textutil;
use crate::exporter::types::RawRecord;
use crate::fs::sensitive_roots::is_within;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

const CODEX_TOP_TYPES: &[&str] = &[
    "session_meta",
    "turn_context",
    "response_item",
    "event_msg",
    "world_state",
    "token_usage_record",
    "compacted",
    "retained_context",
];

const CODEX_SYSTEM_TAGS: &[&str] = &[
    "INSTRUCTIONS",
    "environment_context",
    "skills_instructions",
    "permissions instructions",
    "collaboration_mode",
    "apps_instructions",
    "external_codex_apps_open_page",
    "subagent_notification",
    "turn_aborted",
];

static CODEX_SYSTEM_TAG_RES: Lazy<Vec<Regex>> = Lazy::new(|| {
    CODEX_SYSTEM_TAGS
        .iter()
        .map(|tag| {
            Regex::new(&format!(r"(?is)<{tag}[^>]*>.*?</{tag}>")).expect("valid codex tag regex")
        })
        .collect()
});

static AGENTS_HEADER_AND_BLOCK_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?is)(?:^|\n)#\s*AGENTS\.md instructions[^\n]*\n*(?:<INSTRUCTIONS>.*?</INSTRUCTIONS>\s*)?")
        .expect("valid agents header regex")
});

static COMPACTION_SUFFIX_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)Another language model started to solve this problem and produced a summary of its thinking process\..*$")
        .expect("valid compaction suffix regex")
});

static QUESTION_REPLY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?is)<send_user_message_question_reply>\s*(.*?)\s*</send_user_message_question_reply>",
    )
    .expect("valid question reply regex")
});

static UUID_TAIL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$")
        .expect("valid uuid regex")
});

/// 剥离前导 Emoji + 可选 U+FE0F + 空白（如 `🧵 标题` -> `标题`）。
fn strip_leading_emoji(s: &str) -> &str {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return s;
    };
    let cp = first as u32;
    let is_emoji = (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || (0x2300..=0x23FF).contains(&cp);
    if !is_emoji {
        return s;
    }
    let mut rest = chars.as_str();
    if let Some(after_vs) = rest.strip_prefix('\u{FE0F}') {
        rest = after_vs;
    }
    let trimmed = rest.trim_start();
    if trimmed.len() < rest.len() {
        trimmed
    } else {
        s
    }
}

/// 判断记录列表是否为 Codex rollout JSONL 格式。
pub fn is_codex_transcript(records: &[RawRecord]) -> bool {
    for r in records {
        let t = r.get("type").and_then(Value::as_str);
        if matches!(t, Some("session_meta" | "turn_context" | "response_item"))
            && r.get("payload").is_some_and(Value::is_object)
        {
            return true;
        }
        if matches!(t, Some("user" | "assistant" | "custom-title")) {
            return false;
        }
        if let Some(ts) = t {
            if !CODEX_TOP_TYPES.contains(&ts) {
                return false;
            }
        }
    }
    false
}

fn format_question_reply(raw: &str) -> String {
    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(raw) {
        let mut lines = Vec::new();
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let ans = obj
                .get("answer")
                .or_else(|| obj.get("value"))
                .or_else(|| obj.get("selected"));
            match ans {
                Some(Value::String(s)) if !s.trim().is_empty() => lines.push(s.trim().to_string()),
                Some(Value::Array(list)) => {
                    let joined: Vec<String> = list
                        .iter()
                        .map(|v| match v {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .collect();
                    lines.push(joined.join("、"));
                }
                _ => {}
            }
        }
        if !lines.is_empty() {
            return lines.join("\n");
        }
    }
    raw.trim().to_string()
}

/// 剥离 Codex 系统注入文本与压缩交接尾段。
pub fn strip_codex_injected_text(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut s = AGENTS_HEADER_AND_BLOCK_RE
        .replace_all(raw, "\n")
        .into_owned();
    for re in CODEX_SYSTEM_TAG_RES.iter() {
        s = re.replace_all(&s, "\n").into_owned();
    }
    s = COMPACTION_SUFFIX_RE.replace_all(&s, "").into_owned();
    s = QUESTION_REPLY_RE
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            format_question_reply(caps.get(1).map(|m| m.as_str()).unwrap_or(""))
        })
        .into_owned();
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.starts_with("# AGENTS.md instructions") {
        return String::new();
    }
    trimmed.to_string()
}

fn is_under_codex_root(file_path: Option<&str>) -> bool {
    let Some(fp) = file_path else {
        return false;
    };
    let p = Path::new(fp);
    is_within(&codex_sessions_root(), p) || is_within(&codex_archived_root(), p)
}

/// 从 ~/.codex/session_index.jsonl 查找指定 sessionId 最新 thread_name。
pub fn lookup_codex_thread_title(session_id: &str, index_path: Option<&Path>) -> Option<String> {
    if session_id.is_empty() {
        return None;
    }
    let path = index_path
        .map(Path::to_path_buf)
        .unwrap_or_else(codex_session_index_path);
    let content = fs::read_to_string(path).ok()?;
    let mut found = None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || !line.contains(session_id) {
            continue;
        }
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(line) {
            if obj.get("id").and_then(Value::as_str) == Some(session_id) {
                if let Some(tn) = obj.get("thread_name").and_then(Value::as_str) {
                    let cleaned = strip_leading_emoji(tn).trim();
                    if !cleaned.is_empty() {
                        found = Some(cleaned.to_string());
                    }
                }
            }
        }
    }
    found
}

/// 从 rollout 文件名提取 UUID 作为 sessionId。
pub fn extract_codex_session_id_from_filename(file_path: &str) -> String {
    let base = Path::new(file_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = if base.len() >= 6 && base[base.len() - 6..].eq_ignore_ascii_case(".jsonl") {
        &base[..base.len() - 6]
    } else {
        &base
    };
    UUID_TAIL_RE
        .captures(stem)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| stem.to_string())
}

fn normalize_codex_tool_output(output: Option<&Value>) -> Value {
    let Some(val) = output else {
        return Value::String(String::new());
    };
    match val {
        Value::String(s) => Value::String(s.clone()),
        Value::Array(arr) => {
            let mut out = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str() {
                    out.push(json!({ "type": "text", "text": s }));
                    continue;
                }
                let Some(b) = item.as_object() else {
                    continue;
                };
                match b.get("type").and_then(Value::as_str) {
                    Some("input_text" | "output_text" | "text") => {
                        let t = b.get("text").and_then(Value::as_str).unwrap_or("");
                        out.push(json!({ "type": "text", "text": t }));
                    }
                    Some("input_image" | "image") => {
                        let url = b
                            .get("image_url")
                            .and_then(Value::as_str)
                            .or_else(|| b.get("data").and_then(Value::as_str))
                            .unwrap_or("");
                        let media = b
                            .get("media_type")
                            .and_then(Value::as_str)
                            .unwrap_or("image/png");
                        out.push(json!({
                            "type": "image",
                            "source": { "media_type": media, "data": url }
                        }));
                    }
                    _ => {
                        out.push(json!({
                            "type": "text",
                            "text": serde_json::to_string(b).unwrap_or_default()
                        }));
                    }
                }
            }
            Value::Array(out)
        }
        Value::Null => Value::String(String::new()),
        other => Value::String(serde_json::to_string_pretty(other).unwrap_or_default()),
    }
}

#[derive(Debug, Default)]
pub struct CodexNormalizeOptions<'a> {
    pub source_path: Option<&'a str>,
    pub thread_title: Option<Option<&'a str>>,
    pub session_index_path: Option<&'a Path>,
}

/// 将 Codex rollout JSONL 记录流归一化为标准 Claude Code RawRecord 序列。
pub fn normalize_codex_records(
    records: &[RawRecord],
    opts: CodexNormalizeOptions<'_>,
) -> Vec<RawRecord> {
    let mut out: Vec<RawRecord> = Vec::new();
    let mut session_id = opts
        .source_path
        .map(extract_codex_session_id_from_filename)
        .unwrap_or_default();
    let mut cwd = String::new();
    let mut git_branch = String::new();
    let mut model: Option<String> = None;

    for r in records {
        let kind = r.get("type").and_then(Value::as_str);
        let Some(p) = r.get("payload").and_then(Value::as_object) else {
            continue;
        };
        if kind == Some("session_meta") {
            if let Some(sid) = p
                .get("id")
                .or_else(|| p.get("session_id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                session_id = sid.to_string();
            }
            if let Some(c) = p
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                cwd = c.to_string();
            }
            if let Some(br) = p
                .get("git")
                .and_then(Value::as_object)
                .and_then(|g| g.get("branch"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                git_branch = br.to_string();
            }
        } else if kind == Some("turn_context") {
            if cwd.is_empty() {
                if let Some(c) = p
                    .get("cwd")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    cwd = c.to_string();
                }
            }
            if model.is_none() {
                if let Some(m) = p
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    model = Some(m.to_string());
                }
            }
        }
    }

    let resolved_title: Option<String> = match opts.thread_title {
        Some(explicit) => explicit.map(str::to_string),
        None => {
            if opts.session_index_path.is_some() || is_under_codex_root(opts.source_path) {
                lookup_codex_thread_title(&session_id, opts.session_index_path)
            } else {
                None
            }
        }
    };
    if let Some(t) = resolved_title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let mut m = Map::new();
        m.insert("type".into(), json!("custom-title"));
        m.insert("customTitle".into(), json!(t));
        m.insert("sessionId".into(), json!(session_id));
        out.push(m);
    }

    for (i, r) in records.iter().enumerate() {
        let kind = r.get("type").and_then(Value::as_str);
        let Some(p) = r.get("payload").and_then(Value::as_object) else {
            continue;
        };
        if kind == Some("session_meta") {
            if let Some(sid) = p
                .get("id")
                .or_else(|| p.get("session_id"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                session_id = sid.to_string();
            }
            if let Some(c) = p
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                cwd = c.to_string();
            }
            if let Some(br) = p
                .get("git")
                .and_then(Value::as_object)
                .and_then(|g| g.get("branch"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                git_branch = br.to_string();
            }
            continue;
        }
        if kind == Some("turn_context") {
            if let Some(c) = p
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                cwd = c.to_string();
            }
            if let Some(m) = p
                .get("model")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                model = Some(m.to_string());
            }
            continue;
        }
        if kind != Some("response_item") {
            continue;
        }

        let ts = r.get("timestamp").and_then(Value::as_str);
        let item_type = p.get("type").and_then(Value::as_str);
        let mut role: Option<&str> = None;
        let mut blocks: Vec<Value> = Vec::new();

        match item_type {
            Some("message") => {
                if let Some(msg_role) = p
                    .get("role")
                    .and_then(Value::as_str)
                    .filter(|r| *r == "user" || *r == "assistant")
                {
                    role = Some(msg_role);
                    if let Some(arr) = p.get("content").and_then(Value::as_array) {
                        for blk_raw in arr {
                            let Some(b) = blk_raw.as_object() else {
                                continue;
                            };
                            match b.get("type").and_then(Value::as_str) {
                                Some("input_text" | "output_text" | "text") => {
                                    let raw_text =
                                        b.get("text").and_then(Value::as_str).unwrap_or("");
                                    let cleaned = if msg_role == "user" {
                                        strip_codex_injected_text(raw_text)
                                    } else {
                                        raw_text.to_string()
                                    };
                                    if cleaned.trim().is_empty() {
                                        continue;
                                    }
                                    if msg_role == "user" && textutil::is_noise(&cleaned) {
                                        continue;
                                    }
                                    blocks.push(json!({ "type": "text", "text": cleaned }));
                                }
                                Some("input_image" | "image") => {
                                    let url = b
                                        .get("image_url")
                                        .and_then(Value::as_str)
                                        .or_else(|| b.get("data").and_then(Value::as_str))
                                        .unwrap_or("");
                                    let media = b
                                        .get("media_type")
                                        .and_then(Value::as_str)
                                        .unwrap_or("image/png");
                                    blocks.push(json!({
                                        "type": "image",
                                        "source": { "media_type": media, "data": url }
                                    }));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            Some("reasoning") => {
                let mut parts = Vec::new();
                for key in ["summary", "content"] {
                    if let Some(arr) = p.get(key).and_then(Value::as_array) {
                        for item in arr {
                            if let Some(t) = item
                                .as_object()
                                .and_then(|o| o.get("text"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                parts.push(t.to_string());
                            }
                        }
                    }
                }
                let thinking = parts.join("\n\n");
                if !thinking.trim().is_empty() {
                    role = Some("assistant");
                    blocks.push(json!({ "type": "thinking", "thinking": thinking.trim() }));
                }
            }
            Some("function_call" | "custom_tool_call" | "tool_search_call") => {
                role = Some("assistant");
                let raw_args = p
                    .get("arguments")
                    .or_else(|| p.get("input"))
                    .or_else(|| p.get("query"));
                let parsed_input: Value = match raw_args {
                    Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                        Ok(Value::Object(obj)) => Value::Object(obj),
                        _ => json!({ "input": s }),
                    },
                    Some(Value::Object(obj)) => Value::Object(obj.clone()),
                    Some(other) => json!({ "input": other }),
                    None => json!({}),
                };
                let default_name = if item_type == Some("tool_search_call") {
                    "tool_search"
                } else {
                    "tool"
                };
                let id_str = p
                    .get("call_id")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let name_str = p
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(default_name);
                blocks.push(json!({
                    "type": "tool_use",
                    "id": id_str,
                    "name": name_str,
                    "input": parsed_input
                }));
            }
            Some("function_call_output" | "custom_tool_call_output" | "tool_search_output") => {
                role = Some("user");
                let id_str = p
                    .get("call_id")
                    .or_else(|| p.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let output_val = p.get("output").or_else(|| p.get("tools"));
                blocks.push(json!({
                    "type": "tool_result",
                    "tool_use_id": id_str,
                    "content": normalize_codex_tool_output(output_val)
                }));
            }
            _ => {}
        }

        if let Some(r_role) = role {
            if !blocks.is_empty() {
                let mut hasher = Sha256::new();
                hasher.update(format!("{session_id}:{i}").as_bytes());
                let uuid = hex::encode(hasher.finalize());

                let mut msg = Map::new();
                msg.insert("role".into(), json!(r_role));
                if r_role == "assistant" {
                    if let Some(ref m) = model {
                        msg.insert("model".into(), json!(m));
                    }
                }
                msg.insert("content".into(), Value::Array(blocks));

                let mut rec = Map::new();
                rec.insert("type".into(), json!(r_role));
                rec.insert("uuid".into(), json!(uuid));
                rec.insert("sessionId".into(), json!(session_id));
                rec.insert("cwd".into(), json!(cwd));
                rec.insert(
                    "gitBranch".into(),
                    if git_branch.is_empty() {
                        Value::Null
                    } else {
                        json!(git_branch)
                    },
                );
                rec.insert(
                    "timestamp".into(),
                    ts.map(|t| json!(t)).unwrap_or(Value::Null),
                );
                rec.insert("message".into(), Value::Object(msg));
                out.push(rec);
            }
        }
    }

    if out.is_empty() && (!session_id.is_empty() || !cwd.is_empty()) {
        let mut meta = Map::new();
        meta.insert("type".into(), json!("meta"));
        meta.insert("isMeta".into(), json!(true));
        meta.insert("sessionId".into(), json!(session_id));
        meta.insert("cwd".into(), json!(cwd));
        meta.insert(
            "gitBranch".into(),
            if git_branch.is_empty() {
                Value::Null
            } else {
                json!(git_branch)
            },
        );
        out.push(meta);
    }

    out
}
