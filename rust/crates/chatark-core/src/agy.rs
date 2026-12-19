//! Antigravity (AGY) 历史会话只读发现、元数据聚合、原生详情解析与可选归档。
//! 严格只读访问 `~/.gemini/antigravity/`，绝不修改原数据库或 brain 目录。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::app_paths::home_dir;
use crate::error::{CoreError, CoreResult};
use crate::exporter::classifier::classify_by_hints;
use crate::exporter::timeutil;
use chatark_shared::{
    ConversationDetail, ConversationFiles, ConversationRecord, ExtractedArtifact, FilePresence,
    Integrity, MetaJson, NativeEvent, NativeEventKind, OrgMeta, OrgMetaPatch, SourceClient,
    SourceFileMeta,
};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const LIVE_ORG_FILE: &str = "live-org.json";
const MAX_DETAIL_EVENTS: usize = 800;
const MAX_EVENT_TEXT_CHARS: usize = 24_000;
const MAX_JSONL_PREVIEW_LINES: usize = 300;

pub fn agy_root() -> PathBuf {
    home_dir().join(".gemini").join("antigravity")
}

pub fn agy_brain_dir(root: &Path) -> PathBuf {
    root.join("brain")
}

pub fn agy_summaries_db(root: &Path) -> PathBuf {
    root.join("conversation_summaries.db")
}

#[derive(Debug, Clone, Deserialize)]
struct AgyDbRow {
    conversation_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    preview: String,
    #[serde(default)]
    step_count: usize,
    #[serde(default)]
    last_modified_time: String,
    #[serde(default)]
    workspace_uris: String,
    #[serde(default)]
    parent_conversation_id: String,
    #[serde(default)]
    nesting_depth: i64,
}

fn normalize_db_timestamp(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    let candidate = if s.len() > 10 && s.as_bytes()[10] == b' ' {
        format!("{}T{}", &s[..10], &s[11..])
    } else {
        s.to_string()
    };
    if let Some(dt) = timeutil::parse_iso(Some(&candidate)) {
        dt.with_timezone(&chrono::Local)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    } else {
        candidate
    }
}

fn decode_workspace_cwd(workspace_uris_json: &str) -> String {
    let Ok(uris) = serde_json::from_str::<Vec<String>>(workspace_uris_json) else {
        return String::new();
    };
    let mut fallback = String::new();
    for u in uris {
        let stripped = u.strip_prefix("file://").unwrap_or(&u);
        let decoded = percent_decode_str(stripped)
            .decode_utf8_lossy()
            .into_owned();
        if decoded.is_empty() {
            continue;
        }
        if fallback.is_empty() {
            fallback = decoded.clone();
        }
        if !decoded.ends_with("/.agents") && !decoded.ends_with("\\.agents") {
            return decoded;
        }
    }
    fallback
}

/// 单条 AGY 会话的轻量摘要元数据（供自动导出过滤子代理、取标题与回退工作区）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgySummaryInfo {
    pub title: String,
    pub cwd: String,
    pub is_subagent: bool,
}

/// 严格只读查询单条 AGY 会话的摘要信息；数据库缺失或查无此记录返回 None。
pub fn load_agy_summary_info(agy_root: &Path, conversation_id: &str) -> Option<AgySummaryInfo> {
    if conversation_id.is_empty()
        || !conversation_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let db = agy_summaries_db(agy_root);
    if !db.is_file() {
        return None;
    }
    let sql = format!(
        "SELECT conversation_id, \
         COALESCE(title, '') AS title, \
         COALESCE(preview, '') AS preview, \
         COALESCE(step_count, 0) AS step_count, \
         COALESCE(last_modified_time, '') AS last_modified_time, \
         COALESCE(workspace_uris, '[]') AS workspace_uris, \
         COALESCE(parent_conversation_id, '') AS parent_conversation_id, \
         COALESCE(nesting_depth, 0) AS nesting_depth \
         FROM conversation_summaries \
         WHERE conversation_id = '{conversation_id}' LIMIT 1;"
    );
    let out = Command::new("sqlite3")
        .arg("-readonly")
        .arg("-json")
        .arg(&db)
        .arg(sql)
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let rows: Vec<AgyDbRow> = serde_json::from_slice(&out.stdout).ok()?;
    let row = rows.into_iter().next()?;
    Some(AgySummaryInfo {
        title: clean_title(&row.title),
        cwd: decode_workspace_cwd(&row.workspace_uris),
        is_subagent: !row.parent_conversation_id.trim().is_empty() || row.nesting_depth > 0,
    })
}

/// 通过系统 sqlite3 以严格只读模式读取 conversation_summaries 表；缺失或失败时返回空映射。
fn load_summaries_map(agy_root: &Path) -> HashMap<String, AgyDbRow> {
    let db = agy_summaries_db(agy_root);
    if !db.is_file() {
        return HashMap::new();
    }
    let output = Command::new("sqlite3")
        .arg("-readonly")
        .arg("-json")
        .arg(&db)
        .arg(
            "SELECT conversation_id, \
             COALESCE(title, '') AS title, \
             COALESCE(preview, '') AS preview, \
             COALESCE(step_count, 0) AS step_count, \
             COALESCE(last_modified_time, '') AS last_modified_time, \
             COALESCE(workspace_uris, '[]') AS workspace_uris, \
             COALESCE(parent_conversation_id, '') AS parent_conversation_id, \
             COALESCE(nesting_depth, 0) AS nesting_depth \
             FROM conversation_summaries;",
        )
        .output();

    let Ok(out) = output else {
        return HashMap::new();
    };
    if !out.status.success() || out.stdout.is_empty() {
        return HashMap::new();
    }
    let Ok(rows) = serde_json::from_slice::<Vec<AgyDbRow>>(&out.stdout) else {
        return HashMap::new();
    };
    rows.into_iter()
        .map(|r| (r.conversation_id.clone(), r))
        .collect()
}

/// 读取实时 AGY 会话的本地组织元数据覆盖层（存放在 ChatArk userData 目录，不触碰 AGY 目录）。
pub fn read_live_org_map(user_data: &Path) -> BTreeMap<String, OrgMeta> {
    let path = user_data.join(LIVE_ORG_FILE);
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// 更新单条实时 AGY 会话的组织元数据（置顶/收藏/归档/标签）。
pub fn update_live_org(
    user_data: &Path,
    conv_id: &str,
    patch: &OrgMetaPatch,
) -> CoreResult<OrgMeta> {
    fs::create_dir_all(user_data)?;
    let mut map = read_live_org_map(user_data);
    let entry = map.entry(conv_id.to_string()).or_default();
    if let Some(pinned) = patch.pinned {
        entry.pinned = pinned;
    }
    if let Some(favorite) = patch.favorite {
        entry.favorite = favorite;
    }
    if let Some(archived) = patch.archived {
        entry.archived = archived;
    }
    if let Some(ref tags) = patch.tags {
        entry.tags = tags.clone();
    }
    let updated = entry.clone();

    let target = user_data.join(LIVE_ORG_FILE);
    let tmp = user_data.join(format!(".{LIVE_ORG_FILE}.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(&map).map_err(|e| CoreError::Parse(e.to_string()))?;
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }
    fs::rename(&tmp, &target)?;
    Ok(updated)
}

fn system_time_to_ms(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn system_time_to_iso(t: SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

fn clean_title(raw: &str) -> String {
    let s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.chars().count() > 64 {
        let head: String = trimmed.chars().take(63).collect();
        format!("{head}…")
    } else {
        trimmed.to_string()
    }
}

/// 抽取 AGY USER_INPUT 中的真实用户请求文本，剥离附加元数据与系统上下文块。
pub fn extract_agy_user_text(raw: &str) -> String {
    if let Some(start) = raw.find("<USER_REQUEST>") {
        let after = &raw[start + "<USER_REQUEST>".len()..];
        let body = if let Some(end) = after.find("</USER_REQUEST>") {
            &after[..end]
        } else if let Some(meta) = after.find("<ADDITIONAL_METADATA>") {
            &after[..meta]
        } else {
            after
        };
        return body.trim().to_string();
    }
    if raw.trim_start().starts_with("<CONTEXT_SUMMARY>") {
        return String::new();
    }
    let before_meta = raw
        .find("<ADDITIONAL_METADATA>")
        .map(|idx| &raw[..idx])
        .unwrap_or(raw);
    before_meta.trim().to_string()
}

/// 清理 AGY GENERIC 工具返回中的时间戳前缀与 hook 注入的系统消息块。
pub fn clean_agy_tool_output(raw: &str) -> String {
    let mut text = raw;
    if let Some(sys_idx) = text.find("\n\nThe following is a <SYSTEM_MESSAGE>") {
        text = &text[..sys_idx];
    } else if let Some(sys_idx) = text.find("<SYSTEM_MESSAGE>") {
        text = &text[..sys_idx];
    }
    let mut lines = text.lines().peekable();
    while let Some(&line) = lines.peek() {
        let t = line.trim();
        if t.starts_with("Created At:") || t.starts_with("Completed At:") {
            lines.next();
        } else {
            break;
        }
    }
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

fn probe_first_prompt_and_model(transcript: &Path) -> (String, String, String) {
    let Ok(file) = fs::File::open(transcript) else {
        return (String::new(), String::new(), String::new());
    };
    let reader = BufReader::new(file);
    let mut first_prompt = String::new();
    let mut first_ts = String::new();
    let mut model = String::new();
    for line in reader.lines().take(80).map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if first_ts.is_empty() {
            if let Some(ts) = v.get("created_at").and_then(Value::as_str) {
                if !ts.is_empty() {
                    first_ts = ts.to_string();
                }
            }
        }
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        if first_prompt.is_empty() && kind == "USER_INPUT" {
            if let Some(c) = v.get("content").and_then(Value::as_str) {
                let extracted = extract_agy_user_text(c);
                if !extracted.is_empty() {
                    first_prompt = clean_title(&extracted);
                }
            }
        }
        if model.is_empty() && kind == "PLANNER_RESPONSE" {
            if let Some(m) = v.get("model").and_then(Value::as_str) {
                if !m.is_empty() {
                    model = m.to_string();
                }
            }
        }
        if !first_prompt.is_empty() && !model.is_empty() && !first_ts.is_empty() {
            break;
        }
    }
    (first_prompt, model, first_ts)
}

/// 扫描 `~/.gemini/antigravity/brain/*/.system_generated/logs/transcript.jsonl`，生成只读 AGY 会话列表。
pub fn scan_agy_records(
    agy_root: &Path,
    existing_session_ids: &HashSet<String>,
    live_org: &BTreeMap<String, OrgMeta>,
) -> Vec<ConversationRecord> {
    let brain = agy_brain_dir(agy_root);
    let Ok(rd) = fs::read_dir(&brain) else {
        return Vec::new();
    };

    let summaries = load_summaries_map(agy_root);
    let indexed_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let mut out = Vec::new();
    for entry in rd.flatten() {
        if !entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
            continue;
        }
        let cid = entry.file_name().to_string_lossy().into_owned();
        if cid.starts_with('.') || existing_session_ids.contains(&cid) {
            continue;
        }

        let conv_dir = entry.path();
        let transcript = conv_dir
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        let Ok(t_meta) = fs::metadata(&transcript) else {
            continue;
        };
        if !t_meta.is_file() || t_meta.len() < 16 {
            continue;
        }

        let db_row = summaries.get(&cid);
        // 过滤子代理内部派生会话，保持顶层历史列表清晰
        if let Some(row) = db_row {
            if !row.parent_conversation_id.trim().is_empty() || row.nesting_depth > 0 {
                continue;
            }
        }

        let mtime_sys = t_meta.modified().unwrap_or(UNIX_EPOCH);
        let mtime_ms = system_time_to_ms(mtime_sys);
        let ctime_ms = t_meta
            .created()
            .ok()
            .map(system_time_to_ms)
            .unwrap_or(mtime_ms);

        let (cwd, db_title, db_preview, step_count, db_modified) = match db_row {
            Some(row) => (
                decode_workspace_cwd(&row.workspace_uris),
                clean_title(&row.title),
                clean_title(&row.preview),
                row.step_count,
                normalize_db_timestamp(&row.last_modified_time),
            ),
            None => (
                String::new(),
                String::new(),
                String::new(),
                0,
                String::new(),
            ),
        };

        // 仅当 DB 缺少标题时探测首行，避免扫描阶段逐文件全读
        let (probed_title, probed_model, probed_start) = if db_title.is_empty() {
            probe_first_prompt_and_model(&transcript)
        } else {
            (String::new(), String::new(), String::new())
        };

        let title = if !db_title.is_empty() {
            db_title
        } else if !probed_title.is_empty() {
            probed_title
        } else if !db_preview.is_empty() {
            db_preview
        } else {
            format!("AGY 会话 {}", &cid[..cid.len().min(8)])
        };

        let ended_at = if !db_modified.is_empty() {
            db_modified
        } else {
            system_time_to_iso(mtime_sys)
        };
        let started_at = if !probed_start.is_empty() {
            probed_start
        } else {
            ended_at.clone()
        };
        let model = if !probed_model.is_empty() {
            probed_model
        } else {
            "Antigravity".to_string()
        };
        let category = classify_by_hints(&cwd, &title);
        let size_bytes = t_meta.len();
        let fingerprint = format!("agy:{}:{}", size_bytes, mtime_ms.round() as i64);
        let org = live_org.get(&cid).cloned().unwrap_or_default();

        let files = ConversationFiles {
            jsonl: FilePresence {
                exists: true,
                size_bytes,
                mtime_ms,
            },
            ..Default::default()
        };

        let meta = MetaJson {
            schema_version: Some(1),
            session_id: Some(cid.clone()),
            title: Some(title.clone()),
            category: Some(category.clone()),
            model: Some(model.clone()),
            cwd: (!cwd.is_empty()).then_some(cwd),
            started_at: Some(started_at.clone()),
            ended_at: Some(ended_at.clone()),
            message_count: Some(step_count.max(1)),
            source_path: Some(transcript.to_string_lossy().into_owned()),
            source_client: Some(SourceClient::Agy),
            ..Default::default()
        };

        let rel_path = format!("AGY/{cid}");
        out.push(ConversationRecord {
            id: cid.clone(),
            session_id: cid.clone(),
            dir_name: cid,
            abs_path: conv_dir.to_string_lossy().into_owned(),
            rel_path,
            category,
            title,
            model,
            started_at,
            ended_at,
            message_count: step_count.max(1),
            user_prompt_count: 1,
            assistant_count: 1,
            any_truncated: false,
            meta,
            files,
            total_size_bytes: size_bytes,
            fingerprint,
            integrity: Integrity::default(),
            org,
            created_at_ms: ctime_ms,
            indexed_at,
            source: SourceClient::Agy,
            readonly: true,
        });
    }

    out.sort_by(|a, b| b.ended_at.cmp(&a.ended_at));
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> (String, bool) {
    if s.chars().count() <= max_chars {
        return (s.to_string(), false);
    }
    let head: String = s.chars().take(max_chars).collect();
    (format!("{head}\n… [内容较长已按视图上限截断]"), true)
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

/// 将单条 AGY 会话的 transcript.jsonl 解析为原生非 HTML 的 ConversationDetail。
pub fn load_agy_detail(rec: &ConversationRecord) -> CoreResult<ConversationDetail> {
    let conv_dir = PathBuf::from(&rec.abs_path);
    let logs_dir = conv_dir.join(".system_generated").join("logs");
    let transcript_path = logs_dir.join("transcript.jsonl");
    if !transcript_path.is_file() {
        return Err(CoreError::NotFound(format!(
            "未找到 AGY 转录文件: {}",
            transcript_path.display()
        )));
    }

    let file = fs::File::open(&transcript_path)?;
    let reader = BufReader::new(file);

    let mut events: Vec<NativeEvent> = Vec::new();
    let mut jsonl_lines: Vec<String> = Vec::new();
    let mut total_jsonl_lines = 0usize;
    let mut seq = 0usize;
    let mut detected_model: Option<String> = None;
    let mut first_ts: Option<String> = None;
    let mut last_ts: Option<String> = None;
    let mut any_truncated = false;

    for line_res in reader.lines() {
        let Ok(line) = line_res else {
            continue;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        total_jsonl_lines += 1;
        if jsonl_lines.len() < MAX_JSONL_PREVIEW_LINES {
            let (preview_line, _) = truncate_chars(trimmed, 800);
            jsonl_lines.push(preview_line);
        }

        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");
        let source = v.get("source").and_then(Value::as_str).unwrap_or("");
        let created_at = v
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if !created_at.is_empty() {
            if first_ts.is_none() {
                first_ts = Some(created_at.clone());
            }
            last_ts = Some(created_at.clone());
        }
        let time_short =
            timeutil::fmt_time((!created_at.is_empty()).then_some(created_at.as_str()));

        match ev_type {
            "USER_INPUT" => {
                let raw = v.get("content").and_then(Value::as_str).unwrap_or("");
                let cleaned = extract_agy_user_text(raw);
                if cleaned.is_empty() {
                    continue;
                }
                let orig = cleaned.len();
                let (text, trunc) = truncate_chars(&cleaned, MAX_EVENT_TEXT_CHARS);
                any_truncated |= trunc;
                seq += 1;
                events.push(NativeEvent {
                    seq,
                    kind: NativeEventKind::UserPrompt,
                    role: "user".into(),
                    time: time_short,
                    time_raw: created_at,
                    offset_secs: 0.0,
                    duration_secs: 0.0,
                    text,
                    tool_name: None,
                    tool_input: None,
                    is_error: false,
                    truncated: trunc,
                    original_bytes: orig,
                });
            }
            "PLANNER_RESPONSE" => {
                if detected_model.is_none() {
                    if let Some(m) = v.get("model").and_then(Value::as_str) {
                        if !m.is_empty() {
                            detected_model = Some(m.to_string());
                        }
                    }
                }
                if let Some(thinking) = v.get("thinking").and_then(Value::as_str) {
                    let t = thinking.trim();
                    if !t.is_empty() {
                        let orig = t.len();
                        let (text, trunc) = truncate_chars(t, MAX_EVENT_TEXT_CHARS);
                        any_truncated |= trunc;
                        seq += 1;
                        events.push(NativeEvent {
                            seq,
                            kind: NativeEventKind::Thinking,
                            role: "assistant".into(),
                            time: time_short.clone(),
                            time_raw: created_at.clone(),
                            offset_secs: 0.0,
                            duration_secs: 0.0,
                            text,
                            tool_name: None,
                            tool_input: None,
                            is_error: false,
                            truncated: trunc,
                            original_bytes: orig,
                        });
                    }
                }
                if let Some(tcs) = v.get("tool_calls").and_then(Value::as_array) {
                    for tc in tcs {
                        let name = tc
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("tool")
                            .to_string();
                        let args = tc.get("args").cloned();
                        let args_text = args
                            .as_ref()
                            .and_then(|a| serde_json::to_string_pretty(a).ok())
                            .unwrap_or_default();
                        let orig = args_text.len();
                        let (text, trunc) = truncate_chars(&args_text, 8_000);
                        any_truncated |= trunc;
                        seq += 1;
                        events.push(NativeEvent {
                            seq,
                            kind: NativeEventKind::ToolCall,
                            role: "assistant".into(),
                            time: time_short.clone(),
                            time_raw: created_at.clone(),
                            offset_secs: 0.0,
                            duration_secs: 0.0,
                            text,
                            tool_name: Some(name),
                            tool_input: args,
                            is_error: false,
                            truncated: trunc,
                            original_bytes: orig,
                        });
                    }
                }
                if let Some(content) = v.get("content").and_then(Value::as_str) {
                    let c = content.trim();
                    if !c.is_empty() {
                        let orig = c.len();
                        let (text, trunc) = truncate_chars(c, MAX_EVENT_TEXT_CHARS);
                        any_truncated |= trunc;
                        seq += 1;
                        events.push(NativeEvent {
                            seq,
                            kind: NativeEventKind::Answer,
                            role: "assistant".into(),
                            time: time_short,
                            time_raw: created_at,
                            offset_secs: 0.0,
                            duration_secs: 0.0,
                            text,
                            tool_name: None,
                            tool_input: None,
                            is_error: false,
                            truncated: trunc,
                            original_bytes: orig,
                        });
                    }
                }
            }
            "GENERIC" if source == "MODEL" => {
                let raw = v.get("content").and_then(Value::as_str).unwrap_or("");
                let cleaned = clean_agy_tool_output(raw);
                if cleaned.is_empty() {
                    continue;
                }
                let is_error = detect_tool_error(&cleaned);
                let orig = cleaned.len();
                let (text, trunc) = truncate_chars(&cleaned, 12_000);
                any_truncated |= trunc;
                seq += 1;
                events.push(NativeEvent {
                    seq,
                    kind: NativeEventKind::ToolResult,
                    role: "tool".into(),
                    time: time_short,
                    time_raw: created_at,
                    offset_secs: 0.0,
                    duration_secs: 0.0,
                    text,
                    tool_name: None,
                    tool_input: None,
                    is_error,
                    truncated: trunc,
                    original_bytes: orig,
                });
            }
            _ => {}
        }
    }

    // 超长会话保留首段与末尾关键记录，保障原生 DOM 流畅渲染
    if events.len() > MAX_DETAIL_EVENTS {
        any_truncated = true;
        let head_keep = 160;
        let tail_keep = MAX_DETAIL_EVENTS - head_keep;
        let split_start = events.len() - tail_keep;
        let mut trimmed_events = Vec::with_capacity(MAX_DETAIL_EVENTS);
        trimmed_events.extend_from_slice(&events[..head_keep]);
        trimmed_events.extend_from_slice(&events[split_start..]);
        events = trimmed_events;
    }

    let started_at = first_ts.unwrap_or_else(|| rec.started_at.clone());
    let ended_at = last_ts.unwrap_or_else(|| rec.ended_at.clone());
    let duration_secs = crate::detail::fill_event_timings(&mut events, &started_at, &ended_at);

    // 补充 brain/<cid> 下的原生制品文件（如 implementation_plan.md / walkthrough.md）
    let mut artifacts = crate::detail::extract_artifacts(&events);
    let mut seen_paths: HashSet<String> = artifacts.iter().map(|a| a.path.clone()).collect();
    if let Ok(rd) = fs::read_dir(&conv_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().into_owned();
            if name.starts_with('.')
                || name.ends_with(".metadata.json")
                || name.ends_with(".resolved")
            {
                continue;
            }
            let abs = p.to_string_lossy().into_owned();
            if seen_paths.insert(abs.clone()) {
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                artifacts.insert(
                    0,
                    ExtractedArtifact {
                        name,
                        path: abs,
                        role: "deliverable".into(),
                        ext,
                        ok: true,
                    },
                );
            }
        }
    }
    artifacts.truncate(18);

    let tool_stats = crate::detail::compute_tool_stats(&events);
    let mut source_files: Vec<SourceFileMeta> = Vec::new();
    for fname in ["transcript.jsonl", "transcript_full.jsonl"] {
        let p = logs_dir.join(fname);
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

    let model = detected_model.unwrap_or_else(|| rec.model.clone());
    let raw_markdown = crate::detail::synthesize_markdown(&rec.title, &model, &events);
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
        id: rec.id.clone(),
        session_id: rec.session_id.clone(),
        title: rec.title.clone(),
        category: rec.category.clone(),
        source: SourceClient::Agy,
        readonly: rec.readonly,
        model,
        cwd: rec.meta.cwd.clone().unwrap_or_default(),
        git_branch: rec.meta.git_branch.clone().unwrap_or_default(),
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
        any_truncated,
        abs_path: rec.abs_path.clone(),
        org: rec.org.clone(),
        events,
        artifacts,
        tool_stats,
        source_files,
        raw_markdown,
        jsonl_lines,
        total_jsonl_lines,
    })
}

/// 为全文搜索提取 AGY transcript.jsonl 的纯文本内容（跳过系统提示与超长原始输出）。
pub async fn extract_agy_searchable_text(transcript_path: &Path) -> String {
    let path = transcript_path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let Ok(file) = fs::File::open(&path) else {
            return String::new();
        };
        let reader = BufReader::new(file);
        let mut buf = String::new();
        for line in reader.lines().map_while(Result::ok) {
            if buf.len() >= 120_000 {
                break;
            }
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            match v.get("type").and_then(Value::as_str).unwrap_or("") {
                "USER_INPUT" => {
                    if let Some(c) = v.get("content").and_then(Value::as_str) {
                        let t = extract_agy_user_text(c);
                        if !t.is_empty() {
                            buf.push_str(&t);
                            buf.push('\n');
                        }
                    }
                }
                "PLANNER_RESPONSE" => {
                    if let Some(c) = v.get("content").and_then(Value::as_str) {
                        if !c.trim().is_empty() {
                            buf.push_str(c.trim());
                            buf.push('\n');
                        }
                    }
                }
                _ => {}
            }
        }
        buf
    })
    .await
    .unwrap_or_default()
}

/// 供单元测试和前端校验的只读检查辅助。
#[allow(dead_code)]
pub fn agy_transcript_path(conv_dir: &Path) -> PathBuf {
    conv_dir
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_agy_user_request_and_strips_metadata() {
        let raw = "<USER_REQUEST>\n分析三端架构\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nlocal time\n</ADDITIONAL_METADATA>";
        assert_eq!(extract_agy_user_text(raw), "分析三端架构");
        assert_eq!(extract_agy_user_text("<CONTEXT_SUMMARY>\nfoo"), "");
    }

    #[test]
    fn cleans_agy_tool_output_and_detects_error() {
        let raw = "Created At: 2026-12-19T10:00:00+08:00\nCompleted At: 2026-12-19T10:00:02+08:00\nCommand exited with code 1\nfailed\n\nThe following is a <SYSTEM_MESSAGE>\nhook\n</SYSTEM_MESSAGE>";
        let cleaned = clean_agy_tool_output(raw);
        assert_eq!(cleaned, "Command exited with code 1\nfailed");
        assert!(detect_tool_error(&cleaned));
    }

    #[test]
    fn scans_and_loads_synthetic_agy_brain_session() {
        let tmp = tempfile::tempdir().unwrap();
        let cid = "11111111-2222-3333-4444-555555555555";
        let logs = tmp
            .path()
            .join("brain")
            .join(cid)
            .join(".system_generated")
            .join("logs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            logs.join("transcript.jsonl"),
            concat!(
                r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-19T02:00:00Z","content":"<USER_REQUEST>\n验证 AGY 解析\n</USER_REQUEST>"}"#,
                "\n",
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-19T02:00:03Z","model":"gemini-4-neon","thinking":"先检查文件","tool_calls":[{"name":"read_file","args":{"Path":"/tmp/demo.rs"}}],"content":"已完成 AGY 原生解析。"} "#,
                "\n",
                r#"{"step_index":2,"source":"MODEL","type":"GENERIC","created_at":"2026-12-19T02:00:04Z","content":"Created At: 2026-12-19T10:00:04+08:00\nOK"}"#,
                "\n"
            ),
        )
        .unwrap();

        let recs = scan_agy_records(tmp.path(), &HashSet::new(), &BTreeMap::new());
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].source, SourceClient::Agy);
        assert!(recs[0].readonly);
        assert_eq!(recs[0].title, "验证 AGY 解析");

        let detail = load_agy_detail(&recs[0]).unwrap();
        assert_eq!(detail.source, SourceClient::Agy);
        assert_eq!(detail.model, "gemini-4-neon");
        assert_eq!(detail.user_prompt_count, 1);
        assert_eq!(detail.tool_call_count, 1);
        assert_eq!(detail.thinking_count, 1);
        assert_eq!(detail.events.len(), 5);
        assert!(detail.duration_secs >= 3.9);
    }
}
