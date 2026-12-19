//! 规范化中间表示：将原始 JSONL 记录流转为 Conversation / EventData。

use crate::exporter::agy_export::{is_agy_transcript, normalize_agy_records, AgyNormalizeOptions};
use crate::exporter::codex::{is_codex_transcript, normalize_codex_records, CodexNormalizeOptions};
use crate::exporter::paths::TRUNCATE_LIMIT_DATA;
use crate::exporter::types::{
    Attachment, BuildOptions, Conversation, EventData, EventType, RawRecord,
};
use crate::exporter::{textutil, timeutil};
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::HashMap;

enum TsSortKey<'a> {
    Parsed(i64),
    Raw(&'a str),
}

fn ts_sort_key(ts: &str) -> TsSortKey<'_> {
    match timeutil::parse_iso(Some(ts)) {
        Some(dt) => TsSortKey::Parsed(dt.timestamp_millis()),
        None => TsSortKey::Raw(ts),
    }
}

fn cmp_ts_key(a: &TsSortKey<'_>, b: &TsSortKey<'_>) -> Ordering {
    match (a, b) {
        (TsSortKey::Parsed(x), TsSortKey::Parsed(y)) => x.cmp(y),
        (TsSortKey::Parsed(_), TsSortKey::Raw(_)) => Ordering::Less,
        (TsSortKey::Raw(_), TsSortKey::Parsed(_)) => Ordering::Greater,
        (TsSortKey::Raw(x), TsSortKey::Raw(y)) => x.cmp(y),
    }
}

fn pick_model(model_order: &[String], counts: &HashMap<String, usize>) -> Option<String> {
    let mut ranked = model_order.to_vec();
    ranked.sort_by(|a, b| {
        let cb = counts.get(b).copied().unwrap_or(0);
        let ca = counts.get(a).copied().unwrap_or(0);
        cb.cmp(&ca)
    });
    ranked.into_iter().find(|m| m != "<synthetic>")
}

/// 将记录流归一为 Conversation。
pub fn build_conversation(records: &[RawRecord], opts: &BuildOptions) -> Conversation {
    let owned_normalized;
    let slice: &[RawRecord] = if is_codex_transcript(records) {
        owned_normalized = normalize_codex_records(
            records,
            CodexNormalizeOptions {
                source_path: opts.source_path.as_deref(),
                ..Default::default()
            },
        );
        &owned_normalized
    } else if is_agy_transcript(records) {
        owned_normalized = normalize_agy_records(
            records,
            AgyNormalizeOptions {
                source_path: opts.source_path.as_deref(),
                ..Default::default()
            },
        );
        &owned_normalized
    } else {
        records
    };

    let data_limit = opts.data_limit.unwrap_or(TRUNCATE_LIMIT_DATA);
    let mut conv = Conversation::new(opts.source_path.as_deref().unwrap_or(""));

    let mut seq = 0usize;
    let mut pending: HashMap<String, usize> = HashMap::new(); // tool_use_id -> conv.events index
    let mut custom_title: Option<String> = None;
    let mut model_counts: HashMap<String, usize> = HashMap::new();
    let mut model_order: Vec<String> = Vec::new();

    for rec in slice {
        let rtype = rec.get("type").and_then(Value::as_str).unwrap_or("");

        if conv.session_id.is_empty() {
            if let Some(s) = rec.get("sessionId").and_then(Value::as_str) {
                conv.session_id = s.to_string();
            }
        }
        if conv.cwd.is_empty() {
            if let Some(s) = rec.get("cwd").and_then(Value::as_str) {
                conv.cwd = s.to_string();
            }
        }
        if conv.git_branch.is_empty() {
            if let Some(s) = rec.get("gitBranch").and_then(Value::as_str) {
                conv.git_branch = s.to_string();
            }
        }

        if rtype == "custom-title" {
            if let Some(ct) = rec.get("customTitle").and_then(Value::as_str) {
                if !ct.is_empty() {
                    custom_title = Some(ct.to_string());
                }
            }
            continue;
        }

        if rec.get("isMeta").and_then(Value::as_bool).unwrap_or(false)
            || rec
                .get("isSidechain")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            continue;
        }

        let ts = rec
            .get("timestamp")
            .and_then(Value::as_str)
            .map(str::to_string);
        let msg = rec.get("message").and_then(Value::as_object);

        if rtype == "assistant" {
            if let Some(m_obj) = msg {
                if let Some(mdl) = m_obj.get("model").and_then(Value::as_str) {
                    if !mdl.is_empty() {
                        if !model_counts.contains_key(mdl) {
                            model_order.push(mdl.to_string());
                        }
                        *model_counts.entry(mdl.to_string()).or_insert(0) += 1;
                    }
                }
                match m_obj.get("content") {
                    Some(Value::Array(arr)) => {
                        for blk_raw in arr {
                            let Some(blk) = blk_raw.as_object() else {
                                continue;
                            };
                            match blk.get("type").and_then(Value::as_str) {
                                Some("thinking") => {
                                    let tt =
                                        blk.get("thinking").and_then(Value::as_str).unwrap_or("");
                                    if !tt.trim().is_empty() {
                                        seq += 1;
                                        let mut ev = EventData::new(
                                            seq,
                                            EventType::Thinking,
                                            "assistant",
                                            ts.clone(),
                                        );
                                        ev.text = tt.to_string();
                                        conv.events.push(ev);
                                    }
                                }
                                Some("text") => {
                                    let txt = blk.get("text").and_then(Value::as_str).unwrap_or("");
                                    if !txt.trim().is_empty() {
                                        seq += 1;
                                        let mut ev = EventData::new(
                                            seq,
                                            EventType::Answer,
                                            "assistant",
                                            ts.clone(),
                                        );
                                        ev.text = txt.to_string();
                                        conv.events.push(ev);
                                    }
                                }
                                Some("tool_use") => {
                                    seq += 1;
                                    let tool_name = blk
                                        .get("name")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let tool_use_id = blk
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let tool_input = match blk.get("input") {
                                        Some(Value::Object(obj)) => Value::Object(obj.clone()),
                                        Some(other) => json!({ "_raw": other }),
                                        None => json!({ "_raw": Value::Null }),
                                    };
                                    let mut ev = EventData::new(
                                        seq,
                                        EventType::ToolCall,
                                        "assistant",
                                        ts.clone(),
                                    );
                                    ev.tool_name = Some(tool_name);
                                    ev.tool_use_id = Some(tool_use_id.clone());
                                    ev.tool_input = Some(tool_input);
                                    ev.paired = false;
                                    let idx = conv.events.len();
                                    conv.events.push(ev);
                                    if !tool_use_id.is_empty() {
                                        pending.insert(tool_use_id, idx);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    Some(Value::String(s)) if !s.trim().is_empty() => {
                        seq += 1;
                        let mut ev =
                            EventData::new(seq, EventType::Answer, "assistant", ts.clone());
                        ev.text = s.clone();
                        conv.events.push(ev);
                    }
                    _ => {}
                }
            }
        } else if rtype == "user" {
            if let Some(m_obj) = msg {
                match m_obj.get("content") {
                    Some(Value::String(s)) => {
                        if !s.trim().is_empty() && !textutil::is_noise(s) {
                            seq += 1;
                            let mut ev =
                                EventData::new(seq, EventType::UserPrompt, "user", ts.clone());
                            ev.text = s.clone();
                            conv.events.push(ev);
                        }
                    }
                    Some(Value::Array(arr)) => {
                        let mut buf_text: Vec<String> = Vec::new();
                        let mut buf_atts: Vec<Attachment> = Vec::new();
                        for blk_raw in arr {
                            if let Some(s) = blk_raw.as_str() {
                                buf_text.push(s.to_string());
                                continue;
                            }
                            let Some(blk) = blk_raw.as_object() else {
                                continue;
                            };
                            match blk.get("type").and_then(Value::as_str) {
                                Some("tool_result") => {
                                    let tuid = blk
                                        .get("tool_use_id")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let (raw_text, atts) =
                                        textutil::normalize_tool_result_content(blk.get("content"));
                                    let (text, trunc, orig, shown) =
                                        textutil::truncate_bytes(&raw_text, data_limit);
                                    let paired_call_idx = pending.remove(&tuid);
                                    let tool_name = if let Some(idx) = paired_call_idx {
                                        conv.events[idx].paired = true;
                                        conv.events[idx].tool_name.clone()
                                    } else {
                                        None
                                    };
                                    seq += 1;
                                    let mut ev = EventData::new(
                                        seq,
                                        EventType::ToolResult,
                                        "user",
                                        ts.clone(),
                                    );
                                    ev.text = text;
                                    ev.tool_name = tool_name;
                                    ev.tool_use_id = Some(tuid);
                                    ev.is_error = blk
                                        .get("is_error")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false);
                                    ev.truncated = trunc;
                                    ev.original_bytes = orig;
                                    ev.shown_bytes = shown;
                                    ev.paired = paired_call_idx.is_some();
                                    ev.attachments = atts;
                                    conv.events.push(ev);
                                }
                                Some("text") => {
                                    buf_text.push(
                                        blk.get("text")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string(),
                                    );
                                }
                                Some("image") => {
                                    let src = blk.get("source").and_then(Value::as_object);
                                    let data = src
                                        .and_then(|s| s.get("data"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let media = src
                                        .and_then(|s| s.get("media_type"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string();
                                    let placeholder = format!("[用户图片 {media}]");
                                    buf_atts.push(Attachment {
                                        kind: "image".into(),
                                        media_type: media,
                                        bytes: data.len(),
                                        data,
                                        placeholder,
                                    });
                                }
                                _ => {}
                            }
                        }
                        let joined: String = buf_text
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n");
                        if (!joined.trim().is_empty() || !buf_atts.is_empty())
                            && !textutil::is_noise(&joined)
                        {
                            seq += 1;
                            let mut ev =
                                EventData::new(seq, EventType::UserPrompt, "user", ts.clone());
                            ev.text = joined;
                            ev.attachments = buf_atts;
                            conv.events.push(ev);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 起止时间：只统计产生了事件的记录
    let event_ts: Vec<&str> = conv
        .events
        .iter()
        .filter_map(|e| e.timestamp.as_deref())
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(&first) = event_ts.first() {
        let mut min_ts = first;
        let mut max_ts = first;
        for &cur in &event_ts[1..] {
            if cmp_ts_key(&ts_sort_key(cur), &ts_sort_key(min_ts)) == Ordering::Less {
                min_ts = cur;
            }
            if cmp_ts_key(&ts_sort_key(cur), &ts_sort_key(max_ts)) == Ordering::Greater {
                max_ts = cur;
            }
        }
        conv.started_at = Some(min_ts.to_string());
        conv.ended_at = Some(max_ts.to_string());
    }

    conv.title = custom_title.unwrap_or_default();
    conv.model = pick_model(&model_order, &model_counts);
    conv.message_count = conv.events.len();
    conv.user_prompt_count = conv
        .events
        .iter()
        .filter(|e| e.etype == EventType::UserPrompt)
        .count();
    conv.assistant_count = conv
        .events
        .iter()
        .filter(|e| {
            matches!(
                e.etype,
                EventType::Answer | EventType::Thinking | EventType::ToolCall
            )
        })
        .count();
    conv.any_truncated = conv.events.iter().any(|e| e.truncated);
    conv
}
