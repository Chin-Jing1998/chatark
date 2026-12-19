//! 本机原始会话发现（Claude Code 与 Codex 双端）及轻量信息探测。

use crate::exporter::codex::{
    extract_codex_session_id_from_filename, is_codex_transcript, normalize_codex_records,
    CodexNormalizeOptions,
};
use crate::exporter::paths::{
    claude_projects_root, claude_sessions_root, codex_archived_root, codex_sessions_root,
};
use crate::exporter::textutil;
use crate::exporter::types::RawRecord;
use chatark_shared::SourceClient;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct RawSessionEntry {
    pub session_id: String,
    pub path: PathBuf,
    pub mtime_ms: f64,
    pub source: SourceClient,
}

#[derive(Debug, Clone)]
pub struct QuickSessionInfo {
    pub session_id: String,
    pub cwd: String,
    pub title: String,
    pub turns: usize,
    pub model: Option<String>,
    pub source: SourceClient,
}

fn mtime_ms(p: &Path) -> f64 {
    fs::metadata(p)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn collect_jsonl_recursive(dir: &Path, max_depth: usize, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        let p = ent.path();
        if ft.is_dir() {
            if depth < max_depth {
                collect_jsonl_recursive(&p, max_depth, depth + 1, out);
            }
        } else if ft.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
        {
            out.push(p);
        }
    }
}

/// 枚举本机 ~/.claude/projects/*/*.jsonl 与 ~/.codex/(sessions|archived_sessions) 原始转录，按 sessionId 去重保留最新 mtime。
pub fn list_sessions() -> Vec<RawSessionEntry> {
    let mut by_sid: HashMap<String, RawSessionEntry> = HashMap::new();

    // 1. Claude Code: ~/.claude/projects/*/*.jsonl
    let claude_root = claude_projects_root();
    if let Ok(rd) = fs::read_dir(&claude_root) {
        for proj in rd.flatten() {
            if !proj.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            if let Ok(files) = fs::read_dir(proj.path()) {
                for ent in files.flatten() {
                    let p = ent.path();
                    if !ent.file_type().map(|t| t.is_file()).unwrap_or(false) {
                        continue;
                    }
                    if !p
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
                    {
                        continue;
                    }
                    let sid = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if sid.is_empty() {
                        continue;
                    }
                    let mt = mtime_ms(&p);
                    let replace = by_sid.get(&sid).is_none_or(|old| mt > old.mtime_ms);
                    if replace {
                        by_sid.insert(
                            sid.clone(),
                            RawSessionEntry {
                                session_id: sid,
                                path: p,
                                mtime_ms: mt,
                                source: SourceClient::Claude,
                            },
                        );
                    }
                }
            }
        }
    }

    // 2. Codex: ~/.codex/sessions (深 4 层) + ~/.codex/archived_sessions (深 1 层)
    let mut codex_files = Vec::new();
    collect_jsonl_recursive(&codex_sessions_root(), 4, 0, &mut codex_files);
    collect_jsonl_recursive(&codex_archived_root(), 1, 0, &mut codex_files);
    for p in codex_files {
        let sid = extract_codex_session_id_from_filename(&p.to_string_lossy());
        if sid.is_empty() {
            continue;
        }
        let mt = mtime_ms(&p);
        let replace = by_sid.get(&sid).is_none_or(|old| mt > old.mtime_ms);
        if replace {
            by_sid.insert(
                sid.clone(),
                RawSessionEntry {
                    session_id: sid,
                    path: p,
                    mtime_ms: mt,
                    source: SourceClient::Codex,
                },
            );
        }
    }

    let mut list: Vec<RawSessionEntry> = by_sid.into_values().collect();
    list.sort_by(|a, b| {
        b.mtime_ms
            .partial_cmp(&a.mtime_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    list
}

/// 读取 ~/.claude/sessions/*.json 识别活跃中的 sessionId（默认 180 秒窗口）。
pub fn active_session_ids(window_secs: u64) -> HashSet<String> {
    let mut out = HashSet::new();
    let dir = claude_sessions_root();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0);
    let win_ms = (window_secs as f64) * 1000.0;

    let Ok(rd) = fs::read_dir(dir) else {
        return out;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&p) else {
            continue;
        };
        let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let sid = obj
            .get("sessionId")
            .or_else(|| obj.get("session_id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if sid.is_empty() {
            continue;
        }
        let status = obj
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let active_status = matches!(status.as_str(), "busy" | "running" | "active");
        let updated_at = obj
            .get("updatedAt")
            .or_else(|| obj.get("updated_at"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if active_status || (updated_at > 0.0 && (now_ms - updated_at) < win_ms) {
            out.insert(sid.to_string());
        }
    }
    out
}

/// 轻量扫描单个 JSONL 获取会话标题、cwd、轮次与主导模型。
pub fn quick_info(jsonl_path: &Path) -> Option<QuickSessionInfo> {
    let file = fs::File::open(jsonl_path).ok()?;
    let reader = BufReader::new(file);
    let mut raw_records: Vec<RawRecord> = Vec::new();
    for line in reader.lines().map_while(Result::ok) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(t) {
            raw_records.push(obj);
        }
    }
    let is_codex = is_codex_transcript(&raw_records);
    let source = if is_codex {
        SourceClient::Codex
    } else {
        SourceClient::Claude
    };
    let src_str = jsonl_path.to_string_lossy();
    let records = if is_codex {
        normalize_codex_records(
            &raw_records,
            CodexNormalizeOptions {
                source_path: Some(src_str.as_ref()),
                ..Default::default()
            },
        )
    } else {
        raw_records
    };

    let mut session_id = String::new();
    let mut cwd = String::new();
    let mut custom_title: Option<String> = None;
    let mut first_prompt: Option<String> = None;
    let mut turns = 0usize;
    let mut model_counts: HashMap<String, usize> = HashMap::new();
    let mut model_order: Vec<String> = Vec::new();

    for rec in &records {
        if session_id.is_empty() {
            if let Some(s) = rec.get("sessionId").and_then(Value::as_str) {
                session_id = s.to_string();
            }
        }
        if cwd.is_empty() {
            if let Some(c) = rec.get("cwd").and_then(Value::as_str) {
                cwd = c.to_string();
            }
        }
        let rtype = rec.get("type").and_then(Value::as_str).unwrap_or("");
        if rtype == "custom-title" {
            if let Some(ct) = rec.get("customTitle").and_then(Value::as_str) {
                let cleaned = textutil::clean_inline(ct);
                if !cleaned.is_empty() {
                    custom_title = Some(textutil::slice_codepoints(&cleaned, 40));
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
        let msg = rec.get("message").and_then(Value::as_object);
        if rtype == "user" {
            let txt = textutil::extract_text(msg.and_then(|m| m.get("content")));
            if !txt.trim().is_empty() && !textutil::is_noise(&txt) {
                turns += 1;
                if first_prompt.is_none() {
                    let cleaned = textutil::clean_inline(&txt);
                    if !cleaned.is_empty() {
                        first_prompt = Some(textutil::slice_codepoints(&cleaned, 40));
                    }
                }
            }
        } else if rtype == "assistant" {
            if let Some(m_obj) = msg {
                if let Some(mdl) = m_obj.get("model").and_then(Value::as_str) {
                    if !mdl.is_empty() {
                        if !model_counts.contains_key(mdl) {
                            model_order.push(mdl.to_string());
                        }
                        *model_counts.entry(mdl.to_string()).or_insert(0) += 1;
                    }
                }
                let has_substantive = match m_obj.get("content") {
                    Some(Value::String(s)) => !s.trim().is_empty(),
                    Some(Value::Array(arr)) => arr.iter().any(|b| {
                        b.as_object()
                            .and_then(|o| o.get("type"))
                            .and_then(Value::as_str)
                            .is_some_and(|t| matches!(t, "text" | "thinking" | "tool_use"))
                    }),
                    _ => false,
                };
                if has_substantive {
                    turns += 1;
                }
            }
        }
    }

    if session_id.is_empty() {
        session_id = if is_codex {
            extract_codex_session_id_from_filename(&src_str)
        } else {
            jsonl_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
    }

    model_order.sort_by(|a, b| {
        model_counts
            .get(b)
            .copied()
            .unwrap_or(0)
            .cmp(&model_counts.get(a).copied().unwrap_or(0))
    });
    let model = model_order.into_iter().find(|m| m != "<synthetic>");
    let title = custom_title
        .or(first_prompt)
        .unwrap_or_else(|| "未命名会话".into());

    Some(QuickSessionInfo {
        session_id,
        cwd,
        title,
        turns,
        model,
        source,
    })
}
