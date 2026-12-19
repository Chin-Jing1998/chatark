//! Antigravity (AGY) transcript.jsonl 转录适配层：将 AGY 轨迹归一为标准对话导出记录。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::agy::{clean_agy_tool_output, extract_agy_user_text};
use crate::exporter::types::RawRecord;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::Path;

const AGY_KNOWN_TYPES: &[&str] = &[
    "USER_INPUT",
    "PLANNER_RESPONSE",
    "GENERIC",
    "SYSTEM_MESSAGE",
    "CHECKPOINT",
    "EPHEMERAL_MESSAGE",
];

/// 判断记录流是否为 Antigravity (AGY) transcript.jsonl 格式。
pub fn is_agy_transcript(records: &[RawRecord]) -> bool {
    let mut has_agy_marker = false;
    for r in records {
        let t = r.get("type").and_then(Value::as_str);
        if matches!(
            t,
            Some(
                "user"
                    | "assistant"
                    | "custom-title"
                    | "session_meta"
                    | "turn_context"
                    | "response_item"
            )
        ) {
            return false;
        }
        if r.get("step_index").and_then(Value::as_u64).is_some()
            && t.is_some_and(|kind| AGY_KNOWN_TYPES.contains(&kind))
        {
            has_agy_marker = true;
        }
    }
    has_agy_marker
}

#[derive(Debug, Default)]
pub struct AgyNormalizeOptions<'a> {
    pub source_path: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub title: Option<&'a str>,
}

/// 从 `.../.gemini/antigravity/brain/<cid>/.system_generated/logs/transcript.jsonl` 推导 conversationId。
fn infer_session_id_from_path(source_path: &str) -> String {
    let p = Path::new(source_path);
    let comps: Vec<&str> = p
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    if let Some(pos) = comps.iter().rposition(|&s| s == "brain") {
        if let Some(cid) = comps.get(pos + 1) {
            if !cid.is_empty() && !cid.starts_with('.') {
                return (*cid).to_string();
            }
        }
    }
    String::new()
}

fn detect_tool_error(text: &str) -> bool {
    let head = text.trim_start();
    if head.starts_with("Encountered error")
        || head.starts_with("Error:")
        || head.contains("\"status\":\"error\"")
        || head.contains("\"status\": \"error\"")
    {
        return true;
    }
    if let Some(rest) = head.strip_prefix("Command exited with code ") {
        let code_str: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        if let Ok(code) = code_str.parse::<i32>() {
            return code != 0;
        }
    }
    false
}

/// 将 AGY 原始 JSONL 记录流归一为 Claude 兼容记录流，复用统一导出、Markdown 渲染与门禁逻辑。
pub fn normalize_agy_records(
    records: &[RawRecord],
    opts: AgyNormalizeOptions<'_>,
) -> Vec<RawRecord> {
    let session_id = opts
        .session_id
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| opts.source_path.map(infer_session_id_from_path))
        .unwrap_or_default();
    let cwd = opts.cwd.unwrap_or("").to_string();

    let mut out: Vec<RawRecord> = Vec::with_capacity(records.len() + 1);
    if let Some(title) = opts.title.map(str::trim).filter(|s| !s.is_empty()) {
        let mut ct = Map::new();
        ct.insert("type".into(), json!("custom-title"));
        ct.insert("customTitle".into(), json!(title));
        if !session_id.is_empty() {
            ct.insert("sessionId".into(), json!(session_id));
        }
        if !cwd.is_empty() {
            ct.insert("cwd".into(), json!(cwd));
        }
        out.push(ct);
    }

    let mut pending_tool_ids: VecDeque<String> = VecDeque::new();
    let mut tool_seq = 0usize;

    for rec in records {
        let ev_type = rec.get("type").and_then(Value::as_str).unwrap_or("");
        let source = rec.get("source").and_then(Value::as_str).unwrap_or("");
        let ts = rec
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        match ev_type {
            "USER_INPUT" => {
                let raw = rec.get("content").and_then(Value::as_str).unwrap_or("");
                let cleaned = extract_agy_user_text(raw);
                if cleaned.is_empty() {
                    continue;
                }
                let mut m = Map::new();
                m.insert("type".into(), json!("user"));
                if !session_id.is_empty() {
                    m.insert("sessionId".into(), json!(session_id));
                }
                if !cwd.is_empty() {
                    m.insert("cwd".into(), json!(cwd));
                }
                if !ts.is_empty() {
                    m.insert("timestamp".into(), json!(ts));
                }
                m.insert(
                    "message".into(),
                    json!({ "role": "user", "content": cleaned }),
                );
                out.push(m);
            }
            "PLANNER_RESPONSE" => {
                let mut blocks: Vec<Value> = Vec::new();
                if let Some(thinking) = rec.get("thinking").and_then(Value::as_str) {
                    let t = thinking.trim();
                    if !t.is_empty() {
                        blocks.push(json!({ "type": "thinking", "thinking": t }));
                    }
                }
                if let Some(tcs) = rec.get("tool_calls").and_then(Value::as_array) {
                    for tc in tcs {
                        tool_seq += 1;
                        let tuid = format!("agy_tool_{tool_seq}");
                        let name = tc.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let args = tc.get("args").cloned().unwrap_or_else(|| json!({}));
                        pending_tool_ids.push_back(tuid.clone());
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": tuid,
                            "name": name,
                            "input": args
                        }));
                    }
                }
                if let Some(content) = rec.get("content").and_then(Value::as_str) {
                    let c = content.trim();
                    if !c.is_empty() {
                        blocks.push(json!({ "type": "text", "text": c }));
                    }
                }
                if blocks.is_empty() {
                    continue;
                }
                let model = rec
                    .get("model")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Antigravity");
                let mut m = Map::new();
                m.insert("type".into(), json!("assistant"));
                if !session_id.is_empty() {
                    m.insert("sessionId".into(), json!(session_id));
                }
                if !cwd.is_empty() {
                    m.insert("cwd".into(), json!(cwd));
                }
                if !ts.is_empty() {
                    m.insert("timestamp".into(), json!(ts));
                }
                m.insert(
                    "message".into(),
                    json!({
                        "role": "assistant",
                        "model": model,
                        "content": blocks
                    }),
                );
                out.push(m);
            }
            "GENERIC" if source == "MODEL" => {
                let raw = rec.get("content").and_then(Value::as_str).unwrap_or("");
                let cleaned = clean_agy_tool_output(raw);
                let tuid = pending_tool_ids.pop_front().unwrap_or_default();
                if cleaned.is_empty() {
                    continue;
                }
                let is_error = detect_tool_error(&cleaned);
                let mut m = Map::new();
                m.insert("type".into(), json!("user"));
                if !session_id.is_empty() {
                    m.insert("sessionId".into(), json!(session_id));
                }
                if !cwd.is_empty() {
                    m.insert("cwd".into(), json!(cwd));
                }
                if !ts.is_empty() {
                    m.insert("timestamp".into(), json!(ts));
                }
                m.insert(
                    "message".into(),
                    json!({
                        "role": "user",
                        "content": [{
                            "type": "tool_result",
                            "tool_use_id": tuid,
                            "content": cleaned,
                            "is_error": is_error
                        }]
                    }),
                );
                out.push(m);
            }
            _ => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use crate::exporter::{engine, gate, jsonl_parser};
    use chatark_shared::SourceClient;

    #[test]
    fn detects_and_normalizes_agy_transcript() {
        let sample = concat!(
            r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-19T02:00:00Z","content":"<USER_REQUEST>\n实现三端项目导出\n</USER_REQUEST>"}"#,
            "\n",
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-19T02:00:02Z","model":"gemini-4-neon","thinking":"规划导出链路","tool_calls":[{"name":"read_file","args":{"Path":"/tmp/a.rs"}}],"content":"已完成检查。"}"#,
            "\n",
            r#"{"step_index":2,"source":"MODEL","type":"GENERIC","created_at":"2026-12-19T02:00:03Z","content":"Created At: 2026-12-19T10:00:03+08:00\nOK"}"#,
            "\n"
        );
        let parsed = jsonl_parser::parse_text(
            sample,
            Some("/Users/tester/.gemini/antigravity/brain/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee/.system_generated/logs/transcript.jsonl"),
        );
        assert_eq!(parsed.source_client, SourceClient::Agy);
        assert!(gate::should_export(&parsed));
        let conv = engine::build_from_records(&parsed.records, Some(parsed.stats), "");
        assert_eq!(conv.session_id, "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee");
        assert_eq!(conv.model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(conv.user_prompt_count, 1);
        assert_eq!(conv.assistant_count, 3);
    }
}
