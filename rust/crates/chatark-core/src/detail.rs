//! 非 HTML 原生会话详情解析器与安全原生文件预览加载器。
//! 直接从 data.js / transcript.jsonl / 对话.md 构建结构化 ConversationDetail，彻底摒弃对话.html 与 iframe。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::agy::load_agy_detail;
use crate::error::{CoreError, CoreResult};
use crate::exporter::{engine, jsonl_parser, timeutil, types::EventType};
use crate::fs::sensitive_roots::is_within_canonical;
use crate::protocol::file_view::image_mime;
use chatark_shared::{
    ConversationDetail, ConversationRecord, ExtractedArtifact, FilePreviewKind, NativeEvent,
    NativeEventKind, NativeFilePreview, SourceClient, SourceFileMeta, ToolFrequency, FILE_DATA_JS,
    FILE_JSONL, FILE_MD, FILE_META,
};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

const MAX_DETAIL_EVENTS: usize = 800;
const MAX_JSONL_PREVIEW_LINES: usize = 300;
const MAX_NATIVE_PREVIEW_BYTES: u64 = 1_500_000;

static PATH_TOKEN_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?x)
        ((?:/[\w.\-\u4e00-\u9fff@+]+)+
         \.(?:rs|tsx|ts|jsx|mjs|jsonl|json|js|py|markdown|md|toml|yaml|yml|scss|css|html|htm|docx|pdf|zip|xml|csv|tsv|sql|sh|zsh|png|jpeg|jpg|webp|svg|txt|log))
        "#,
    )
    .expect("valid path regex")
});

static FILE_NAME_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"([\w.\-\u4e00-\u9fff]+\.(?:docx|pdf|zip|xlsx|pptx|markdown|md|jsonl|json|rs|tsx|ts|py|html|css|toml|png|svg))"#,
    )
    .expect("valid filename regex")
});

/// 为事件序列回填相对起始秒数与单步耗时，并返回总时长（秒）。
pub fn fill_event_timings(events: &mut [NativeEvent], started_at: &str, ended_at: &str) -> f64 {
    let parsed_times: Vec<Option<i64>> = events
        .iter()
        .map(|e| timeutil::parse_iso(Some(&e.time_raw)).map(|dt| dt.timestamp_millis()))
        .collect();

    let t0 = timeutil::parse_iso(Some(started_at))
        .map(|dt| dt.timestamp_millis())
        .or_else(|| parsed_times.iter().flatten().copied().min());
    let t_end = timeutil::parse_iso(Some(ended_at))
        .map(|dt| dt.timestamp_millis())
        .or_else(|| parsed_times.iter().flatten().copied().max());

    let Some(base_ms) = t0 else {
        return 0.0;
    };

    for i in 0..events.len() {
        if let Some(ms) = parsed_times[i] {
            events[i].offset_secs = ((ms - base_ms).max(0) as f64) / 1000.0;
            let next_ms = parsed_times[i + 1..].iter().flatten().copied().next();
            if let Some(nms) = next_ms {
                events[i].duration_secs = ((nms - ms).max(0) as f64) / 1000.0;
            }
        }
    }

    match t_end {
        Some(end_ms) if end_ms >= base_ms => ((end_ms - base_ms) as f64) / 1000.0,
        _ => events.last().map(|e| e.offset_secs).unwrap_or(0.0),
    }
}

/// 统计工具调用频次与报错数（按频次降序）。
pub fn compute_tool_stats(events: &[NativeEvent]) -> Vec<ToolFrequency> {
    let mut counts: HashMap<String, (usize, usize)> = HashMap::new();
    for (idx, ev) in events.iter().enumerate() {
        if ev.kind == NativeEventKind::ToolCall {
            let name = ev
                .tool_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "tool".into());
            let next_err = events
                .get(idx + 1)
                .is_some_and(|n| n.kind == NativeEventKind::ToolResult && n.is_error);
            let entry = counts.entry(name).or_insert((0, 0));
            entry.0 += 1;
            if next_err {
                entry.1 += 1;
            }
        }
    }
    let mut list: Vec<ToolFrequency> = counts
        .into_iter()
        .map(|(name, (count, errors))| ToolFrequency {
            name,
            count,
            errors,
        })
        .collect();
    list.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    list
}

fn push_artifact(
    out: &mut Vec<ExtractedArtifact>,
    seen: &mut HashSet<String>,
    path: &str,
    role: &str,
    ok: bool,
) {
    let cleaned = path
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '`' | ')' | ',' | ';'));
    if cleaned.is_empty() || cleaned.len() > 260 {
        return;
    }
    let name = Path::new(cleaned)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| cleaned.to_string());
    if name.starts_with('.') || name.len() < 3 || name == "对话.html" {
        return;
    }
    let key = if cleaned.starts_with('/') {
        cleaned.to_string()
    } else {
        name.clone()
    };
    if !seen.insert(key) {
        return;
    }
    let ext = Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    out.push(ExtractedArtifact {
        name,
        path: cleaned.to_string(),
        role: role.to_string(),
        ext,
        ok,
    });
}

fn extract_paths_from_json(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            if s.starts_with('/') && s.contains('.') && !s.contains('\n') && s.len() < 260 {
                out.push(s.clone());
            } else {
                for cap in PATH_TOKEN_RE.captures_iter(s) {
                    if let Some(m) = cap.get(1) {
                        out.push(m.as_str().to_string());
                    }
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                extract_paths_from_json(item, out);
            }
        }
        Value::Object(map) => {
            for (k, val) in map {
                let kl = k.to_lowercase();
                if matches!(
                    kl.as_str(),
                    "path"
                        | "file_path"
                        | "targetfile"
                        | "target_file"
                        | "command"
                        | "commandline"
                        | "cwd"
                ) {
                    extract_paths_from_json(val, out);
                }
            }
        }
        _ => {}
    }
}

/// 从结构化事件流自动提取产物文件与涉及路径，供 03 瓷白资产台、02 检视台与 05 双联书桌直接展示。
pub fn extract_artifacts(events: &[NativeEvent]) -> Vec<ExtractedArtifact> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // 1. 优先从最终答复与写入类工具提取核心交付产物
    for ev in events.iter().rev() {
        if ev.kind == NativeEventKind::Answer {
            for cap in PATH_TOKEN_RE.captures_iter(&ev.text) {
                if let Some(m) = cap.get(1) {
                    push_artifact(&mut out, &mut seen, m.as_str(), "deliverable", true);
                }
            }
            for cap in FILE_NAME_RE.captures_iter(&ev.text) {
                if let Some(m) = cap.get(1) {
                    let fname = m.as_str();
                    if !out.iter().any(|a| a.name == fname) {
                        push_artifact(&mut out, &mut seen, fname, "deliverable", true);
                    }
                }
            }
        }
        if out.len() >= 12 {
            break;
        }
    }

    // 2. 补充工具调用参数中直接触及的文件
    for (idx, ev) in events.iter().enumerate() {
        if ev.kind != NativeEventKind::ToolCall {
            continue;
        }
        let ok = !events
            .get(idx + 1)
            .is_some_and(|n| n.kind == NativeEventKind::ToolResult && n.is_error);
        let role = match ev.tool_name.as_deref().unwrap_or("") {
            "Write" | "Edit" | "MultiEdit" | "write_file" | "edit_file" | "write_to_file" => {
                "deliverable"
            }
            _ => "touched",
        };
        if let Some(ref input) = ev.tool_input {
            let mut paths = Vec::new();
            extract_paths_from_json(input, &mut paths);
            for p in paths {
                push_artifact(&mut out, &mut seen, &p, role, ok);
            }
        }
        if out.len() >= 16 {
            break;
        }
    }

    out.truncate(16);
    out
}

/// 当缺失 对话.md 或读取实时 AGY 会话时，从原生事件合成干净 Markdown 文本。
pub fn synthesize_markdown(title: &str, model: &str, events: &[NativeEvent]) -> String {
    let mut md = String::new();
    md.push_str("# ");
    md.push_str(title);
    md.push_str("\n\n");
    if !model.is_empty() {
        md.push_str("> 模型：`");
        md.push_str(model);
        md.push_str("`\n\n");
    }
    for ev in events {
        match ev.kind {
            NativeEventKind::UserPrompt => {
                md.push_str("## 用户指令");
                if !ev.time.is_empty() {
                    md.push('（');
                    md.push_str(&ev.time);
                    md.push('）');
                }
                md.push_str("\n\n");
                md.push_str(ev.text.trim());
                md.push_str("\n\n");
            }
            NativeEventKind::Answer => {
                md.push_str("### 助手答复");
                if !ev.time.is_empty() {
                    md.push('（');
                    md.push_str(&ev.time);
                    md.push('）');
                }
                md.push_str("\n\n");
                md.push_str(ev.text.trim());
                md.push_str("\n\n");
            }
            NativeEventKind::ToolCall => {
                let name = ev.tool_name.as_deref().unwrap_or("tool");
                md.push_str("- **工具调用** `");
                md.push_str(name);
                md.push('`');
                if !ev.time.is_empty() {
                    md.push_str(" · ");
                    md.push_str(&ev.time);
                }
                md.push('\n');
            }
            _ => {}
        }
    }
    md
}

fn parse_data_js(path: &Path) -> Option<(Value, Vec<NativeEvent>)> {
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    let json_body = trimmed
        .strip_prefix("window.CONVERSATION =")
        .or_else(|| trimmed.strip_prefix("window.CONVERSATION="))
        .unwrap_or(trimmed)
        .trim()
        .trim_end_matches(';');
    let root: Value = serde_json::from_str(json_body).ok()?;
    let meta = root.get("meta").cloned().unwrap_or(Value::Null);
    let ev_arr = root.get("events").and_then(Value::as_array)?;

    let mut events = Vec::with_capacity(ev_arr.len().min(MAX_DETAIL_EVENTS));
    for (idx, item) in ev_arr.iter().enumerate() {
        let kind_str = item.get("type").and_then(Value::as_str).unwrap_or("");
        let kind = match kind_str {
            "user_prompt" => NativeEventKind::UserPrompt,
            "thinking" => NativeEventKind::Thinking,
            "tool_call" => NativeEventKind::ToolCall,
            "tool_result" => NativeEventKind::ToolResult,
            "answer" => NativeEventKind::Answer,
            _ => continue,
        };
        let seq = item
            .get("seq")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(idx + 1);
        let role = item
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let time = item
            .get("time")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let time_raw = item
            .get("timeRaw")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let tool_name = item
            .get("toolName")
            .and_then(Value::as_str)
            .map(str::to_string);
        let tool_input = item.get("toolInput").filter(|v| !v.is_null()).cloned();
        let is_error = item
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let truncated = item
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let original_bytes = item
            .get("originalBytes")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or_else(|| text.len());

        events.push(NativeEvent {
            seq,
            kind,
            role,
            time,
            time_raw,
            offset_secs: 0.0,
            duration_secs: 0.0,
            text,
            tool_name,
            tool_input,
            is_error,
            truncated,
            original_bytes,
        });
    }

    if events.len() > MAX_DETAIL_EVENTS {
        let head = 160;
        let tail = MAX_DETAIL_EVENTS - head;
        let start = events.len() - tail;
        let mut kept = Vec::with_capacity(MAX_DETAIL_EVENTS);
        kept.extend_from_slice(&events[..head]);
        kept.extend_from_slice(&events[start..]);
        events = kept;
    }

    Some((meta, events))
}

fn read_jsonl_preview(path: &Path) -> (Vec<String>, usize) {
    let Ok(file) = fs::File::open(path) else {
        return (Vec::new(), 0);
    };
    let reader = BufReader::new(file);
    let mut lines = Vec::new();
    let mut total = 0usize;
    for l in reader.lines().map_while(Result::ok) {
        let t = l.trim();
        if t.is_empty() {
            continue;
        }
        total += 1;
        if lines.len() < MAX_JSONL_PREVIEW_LINES {
            let truncated = if t.chars().count() > 800 {
                let s: String = t.chars().take(800).collect();
                format!("{s}…")
            } else {
                t.to_string()
            };
            lines.push(truncated);
        }
    }
    (lines, total)
}

/// 加载任意会话（Claude Code / Codex / AGY）的非 HTML 原生详情。
pub async fn load_conversation_detail(rec: &ConversationRecord) -> CoreResult<ConversationDetail> {
    if rec.source == SourceClient::Agy && rec.readonly {
        let rec_owned = rec.clone();
        return tokio::task::spawn_blocking(move || load_agy_detail(&rec_owned))
            .await
            .map_err(|e| CoreError::Other(e.to_string()))?;
    }

    let abs_dir = PathBuf::from(&rec.abs_path);
    let rec_owned = rec.clone();

    // 若缺少 data.js 但存在 transcript.jsonl，异步解析 JSONL 兜底
    let data_js_path = abs_dir.join(FILE_DATA_JS);
    let jsonl_path = abs_dir.join(FILE_JSONL);
    let md_path = abs_dir.join(FILE_MD);

    let fallback_jsonl_events: Option<Vec<NativeEvent>> =
        if !data_js_path.is_file() && jsonl_path.is_file() {
            if let Ok(parsed) = jsonl_parser::read_all(&jsonl_path).await {
                let src = jsonl_path.to_string_lossy().into_owned();
                let conv = engine::build_from_records(&parsed.records, Some(parsed.stats), &src);
                Some(
                    conv.events
                        .into_iter()
                        .map(|e| NativeEvent {
                            seq: e.seq,
                            kind: match e.etype {
                                EventType::UserPrompt => NativeEventKind::UserPrompt,
                                EventType::Thinking => NativeEventKind::Thinking,
                                EventType::Answer => NativeEventKind::Answer,
                                EventType::ToolCall => NativeEventKind::ToolCall,
                                EventType::ToolResult => NativeEventKind::ToolResult,
                            },
                            role: e.role,
                            time: timeutil::fmt_time(e.timestamp.as_deref()),
                            time_raw: e.timestamp.unwrap_or_default(),
                            offset_secs: 0.0,
                            duration_secs: 0.0,
                            text: e.text,
                            tool_name: e.tool_name,
                            tool_input: e.tool_input,
                            is_error: e.is_error,
                            truncated: e.truncated,
                            original_bytes: e.original_bytes,
                        })
                        .collect(),
                )
            } else {
                None
            }
        } else {
            None
        };

    tokio::task::spawn_blocking(move || -> CoreResult<ConversationDetail> {
        let (data_meta, mut events) = if data_js_path.is_file() {
            parse_data_js(&data_js_path).unwrap_or_else(|| (Value::Null, Vec::new()))
        } else if let Some(evs) = fallback_jsonl_events {
            (Value::Null, evs)
        } else {
            (Value::Null, Vec::new())
        };

        let raw_md_disk = fs::read_to_string(&md_path).ok().unwrap_or_default();
        if events.is_empty() && !raw_md_disk.trim().is_empty() {
            events.push(NativeEvent {
                seq: 1,
                kind: NativeEventKind::Answer,
                role: "assistant".into(),
                time: timeutil::fmt_time(Some(&rec_owned.started_at)),
                time_raw: rec_owned.started_at.clone(),
                offset_secs: 0.0,
                duration_secs: 0.0,
                text: raw_md_disk.clone(),
                tool_name: None,
                tool_input: None,
                is_error: false,
                truncated: false,
                original_bytes: raw_md_disk.len(),
            });
        }

        let started_at = data_meta
            .get("startedAt")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| rec_owned.started_at.clone());
        let ended_at = data_meta
            .get("endedAt")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| rec_owned.ended_at.clone());
        let model = data_meta
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| rec_owned.model.clone());
        let cwd = data_meta
            .get("cwd")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| rec_owned.meta.cwd.clone())
            .unwrap_or_default();
        let git_branch = data_meta
            .get("gitBranch")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| rec_owned.meta.git_branch.clone())
            .unwrap_or_default();

        let duration_secs = fill_event_timings(&mut events, &started_at, &ended_at);
        let artifacts = extract_artifacts(&events);
        let tool_stats = compute_tool_stats(&events);

        // 仅暴露结构化源文件（刻意排除 对话.html）
        let mut source_files = Vec::new();
        for fname in [FILE_DATA_JS, FILE_MD, FILE_META, FILE_JSONL] {
            let p = abs_dir.join(fname);
            if let Ok(m) = fs::metadata(&p) {
                if m.is_file() {
                    source_files.push(SourceFileMeta {
                        name: fname.to_string(),
                        abs_path: p.to_string_lossy().into_owned(),
                        size_bytes: m.len(),
                    });
                }
            }
        }

        let (jsonl_lines, total_jsonl_lines) = read_jsonl_preview(&jsonl_path);
        let raw_markdown = if !raw_md_disk.trim().is_empty() {
            raw_md_disk
        } else {
            synthesize_markdown(&rec_owned.title, &model, &events)
        };

        let user_prompt_count = events
            .iter()
            .filter(|e| e.kind == NativeEventKind::UserPrompt)
            .count();
        let tool_call_count = events
            .iter()
            .filter(|e| e.kind == NativeEventKind::ToolCall)
            .count();
        let thinking_count = events
            .iter()
            .filter(|e| e.kind == NativeEventKind::Thinking)
            .count();
        let error_count = events.iter().filter(|e| e.is_error).count();

        Ok(ConversationDetail {
            id: rec_owned.id,
            session_id: rec_owned.session_id,
            title: rec_owned.title,
            category: rec_owned.category,
            source: rec_owned.source,
            readonly: rec_owned.readonly,
            model,
            cwd,
            git_branch,
            started_at_local: timeutil::fmt_full(Some(&started_at)),
            ended_at_local: timeutil::fmt_full(Some(&ended_at)),
            started_at,
            ended_at,
            duration_secs,
            message_count: events.len(),
            user_prompt_count,
            tool_call_count,
            thinking_count,
            error_count,
            any_truncated: rec_owned.any_truncated,
            abs_path: rec_owned.abs_path,
            org: rec_owned.org,
            events,
            artifacts,
            tool_stats,
            source_files,
            raw_markdown,
            jsonl_lines,
            total_jsonl_lines,
        })
    })
    .await
    .map_err(|e| CoreError::Other(e.to_string()))?
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn is_sensitive_file(path: &Path) -> bool {
    let s = path.to_string_lossy().to_lowercase();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    s.contains("/.ssh/")
        || s.contains("/.aws/")
        || s.contains("/.gnupg/")
        || name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || name == "id_rsa"
        || name == "id_ed25519"
        || name == ".npmrc"
}

/// 校验路径白名单后以原生结构返回文件内容（零 iframe 预览）。
pub async fn read_native_file_preview(
    abs_path: &Path,
    allowed_roots: &[PathBuf],
) -> NativeFilePreview {
    let abs_str = abs_path.to_string_lossy().into_owned();
    let name = abs_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| abs_str.clone());
    let ext = abs_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();

    let err_resp = |msg: &str| NativeFilePreview {
        abs_path: abs_str.clone(),
        name: name.clone(),
        ext: ext.clone(),
        size_bytes: 0,
        kind: FilePreviewKind::Error,
        content: msg.to_string(),
        language: None,
    };

    if !abs_path.is_absolute() || is_sensitive_file(abs_path) {
        return err_resp("安全策略禁止预览该路径");
    }

    let Ok(canon) = fs::canonicalize(abs_path) else {
        return err_resp("文件不存在或无法访问");
    };
    let in_allowed = allowed_roots
        .iter()
        .any(|root| is_within_canonical(root, &canon));
    if !in_allowed {
        return err_resp("路径不在已授权工作区或历史库范围内");
    }

    let Ok(meta) = fs::metadata(&canon) else {
        return err_resp("无法读取文件属性");
    };
    if !meta.is_file() {
        return err_resp("目标路径不是普通文件");
    }
    let size_bytes = meta.len();

    if let Some(mime) = image_mime(&ext) {
        if size_bytes > 5_000_000 {
            return NativeFilePreview {
                abs_path: abs_str,
                name,
                ext,
                size_bytes,
                kind: FilePreviewKind::TooLarge,
                content: "图片体积超过 5 MB，请使用外部程序查看".into(),
                language: None,
            };
        }
        return match tokio::fs::read(&canon).await {
            Ok(bytes) => NativeFilePreview {
                abs_path: abs_str,
                name,
                ext,
                size_bytes,
                kind: FilePreviewKind::Image,
                content: format!("data:{mime};base64,{}", encode_base64(&bytes)),
                language: None,
            },
            Err(e) => err_resp(&format!("图片读取失败：{e}")),
        };
    }

    if size_bytes > MAX_NATIVE_PREVIEW_BYTES {
        return NativeFilePreview {
            abs_path: abs_str,
            name,
            ext,
            size_bytes,
            kind: FilePreviewKind::TooLarge,
            content: format!(
                "文件大小 {:.1} MB，超过内置预览上限",
                size_bytes as f64 / 1e6
            ),
            language: None,
        };
    }

    let Ok(bytes) = tokio::fs::read(&canon).await else {
        return err_resp("文件读取失败");
    };
    let check_len = bytes.len().min(8192);
    if bytes[..check_len].contains(&0) {
        return NativeFilePreview {
            abs_path: abs_str,
            name,
            ext,
            size_bytes,
            kind: FilePreviewKind::Binary,
            content: "二进制文件，请点击「在访达中定位」使用对应应用打开".into(),
            language: None,
        };
    }

    let content = String::from_utf8_lossy(&bytes).into_owned();
    let kind = if matches!(ext.as_str(), "md" | "markdown") {
        FilePreviewKind::Markdown
    } else if matches!(
        ext.as_str(),
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "py"
            | "json"
            | "jsonl"
            | "toml"
            | "yaml"
            | "yml"
            | "css"
            | "scss"
            | "html"
            | "htm"
            | "xml"
            | "sh"
            | "bash"
            | "zsh"
            | "sql"
            | "go"
            | "c"
            | "cpp"
            | "swift"
    ) {
        FilePreviewKind::Code
    } else {
        FilePreviewKind::Text
    };

    NativeFilePreview {
        abs_path: abs_str,
        name,
        ext: ext.clone(),
        size_bytes,
        kind,
        content,
        language: (!ext.is_empty()).then_some(ext),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::parse_dir::parse_conversation_dir;

    #[tokio::test]
    async fn loads_archived_data_js_without_html() {
        let dir = tempfile::tempdir().unwrap();
        let conv_dir = dir.path().join("20261218_100000_示例验证_12345678");
        fs::create_dir_all(&conv_dir).unwrap();
        fs::write(
            conv_dir.join("meta.json"),
            r#"{"sessionId":"sess-1","title":"示例验证","category":"编程开发","model":"claude-opus-4-6","startedAt":"2026-12-18T02:00:00Z","endedAt":"2026-12-18T02:00:38Z"}"#,
        )
        .unwrap();
        fs::write(
            conv_dir.join("data.js"),
            r#"window.CONVERSATION = {"meta": {"sessionId": "sess-1", "title": "示例验证", "model": "claude-opus-4-6", "startedAt": "2026-12-18T02:00:00Z", "endedAt": "2026-12-18T02:00:38Z"}, "events": [{"seq": 1, "type": "user_prompt", "role": "user", "time": "10:00:00", "timeRaw": "2026-12-18T02:00:00Z", "text": "帮我验证 MarkFlow 导出", "toolName": null, "toolInput": null, "isError": false, "truncated": false, "originalBytes": 20}, {"seq": 2, "type": "tool_call", "role": "assistant", "time": "10:00:05", "timeRaw": "2026-12-18T02:00:05Z", "text": "", "toolName": "Bash", "toolInput": {"command": "ls /tmp/合成.zip"}, "isError": false, "truncated": false, "originalBytes": 20}, {"seq": 3, "type": "tool_result", "role": "tool", "time": "10:00:08", "timeRaw": "2026-12-18T02:00:08Z", "text": "ok", "toolName": null, "toolInput": null, "isError": false, "truncated": false, "originalBytes": 2}, {"seq": 4, "type": "answer", "role": "assistant", "time": "10:00:38", "timeRaw": "2026-12-18T02:00:38Z", "text": "已生成 /tmp/合成.zip 与 合成.docx", "toolName": null, "toolInput": null, "isError": false, "truncated": false, "originalBytes": 30}]};"#,
        )
        .unwrap();
        fs::write(conv_dir.join("对话.md"), "# 示例验证\n\n已生成产物。").unwrap();
        // 即便目录里存在旧 对话.html，也不应出现在 source_files 中
        fs::write(conv_dir.join("对话.html"), "<html>legacy</html>").unwrap();

        let rec = parse_conversation_dir(
            &conv_dir,
            "编程开发",
            "编程开发/20261218_100000_示例验证_12345678",
            0,
        );
        let detail = load_conversation_detail(&rec).await.unwrap();
        assert_eq!(detail.events.len(), 4);
        assert_eq!(detail.tool_call_count, 1);
        assert!((detail.duration_secs - 38.0).abs() < 0.1);
        assert!(detail.artifacts.iter().any(|a| a.name == "合成.zip"));
        assert!(!detail.source_files.iter().any(|f| f.name == "对话.html"));
        assert!(detail.source_files.iter().any(|f| f.name == "data.js"));
    }
}
