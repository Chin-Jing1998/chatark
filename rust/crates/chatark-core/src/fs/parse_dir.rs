//! 单个对话目录解析与完整性诊断（与原 parse-dir.ts 保持一致）。

use crate::org::read_org_meta;
use chatark_shared::{
    parse_dir_name, ConversationFiles, ConversationRecord, FileKind, FilePresence, Integrity,
    MetaJson, SourceClient,
};

/// 根据 meta.json 字段推断历史会话来源（兼容早期未写入 sourceClient 的导出包）。
pub fn infer_source_client(meta: &MetaJson) -> SourceClient {
    if let Some(s) = meta.source_client {
        return s;
    }
    let src = meta.source_path.as_deref().unwrap_or("").to_lowercase();
    if src.contains("/.gemini/antigravity/") || src.contains("\\.gemini\\antigravity\\") {
        return SourceClient::Agy;
    }
    if src.contains("/.codex/") || src.contains("\\.codex\\") || src.contains("rollout-") {
        return SourceClient::Codex;
    }
    let mdl = meta.model.as_deref().unwrap_or("").to_lowercase();
    if mdl.starts_with("gpt-")
        || mdl.starts_with("o1")
        || mdl.starts_with("o3")
        || mdl.starts_with("o4")
        || mdl.contains("codex")
    {
        return SourceClient::Codex;
    }
    if mdl.starts_with("gemini-") || mdl.contains("antigravity") {
        return SourceClient::Agy;
    }
    SourceClient::Claude
}
use sha1::{Digest, Sha1};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn system_time_to_ms(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn stat_file(path: &Path) -> FilePresence {
    match fs::metadata(path) {
        Ok(m) if m.is_file() => FilePresence {
            exists: true,
            size_bytes: m.len(),
            mtime_ms: m.modified().map(system_time_to_ms).unwrap_or(0.0),
        },
        _ => FilePresence::default(),
    }
}

/// 按精确顺序 `meta | md | html` 计算 16 位小写 SHA-1 指纹。
pub fn compute_fingerprint(files: &ConversationFiles) -> String {
    let raw = format!(
        "{}:{}|{}:{}|{}:{}",
        files.meta.size_bytes,
        files.meta.mtime_ms.round() as i64,
        files.md.size_bytes,
        files.md.mtime_ms.round() as i64,
        files.html.size_bytes,
        files.html.mtime_ms.round() as i64,
    );
    let mut hasher = Sha1::new();
    hasher.update(raw.as_bytes());
    let hex_str = hex::encode(hasher.finalize());
    hex_str[..16].to_string()
}

/// 解析单个对话目录为 ConversationRecord。
pub fn parse_conversation_dir(
    abs_dir: &Path,
    category: &str,
    rel_path: &str,
    indexed_at: i64,
) -> ConversationRecord {
    let dir_name = abs_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let files = ConversationFiles {
        html: stat_file(&abs_dir.join(FileKind::Html.file_name())),
        jsonl: stat_file(&abs_dir.join(FileKind::Jsonl.file_name())),
        data_js: stat_file(&abs_dir.join(FileKind::DataJs.file_name())),
        md: stat_file(&abs_dir.join(FileKind::Md.file_name())),
        meta: stat_file(&abs_dir.join(FileKind::Meta.file_name())),
    };

    let mut missing_files = Vec::new();
    for kind in FileKind::ALL {
        if !files.get(kind).exists {
            missing_files.push(kind);
        }
    }

    let mut meta_parse_error: Option<String> = None;
    let meta: MetaJson = if files.meta.exists {
        match fs::read_to_string(abs_dir.join(FileKind::Meta.file_name())) {
            Ok(raw) => match serde_json::from_str::<MetaJson>(&raw) {
                Ok(parsed) => parsed,
                Err(e) => {
                    meta_parse_error = Some(e.to_string());
                    MetaJson::default()
                }
            },
            Err(e) => {
                meta_parse_error = Some(e.to_string());
                MetaJson::default()
            }
        }
    } else {
        MetaJson::default()
    };

    let created_at_ms = fs::metadata(abs_dir)
        .ok()
        .and_then(|m| m.created().ok().or_else(|| m.modified().ok()))
        .map(system_time_to_ms)
        .unwrap_or(0.0);

    let parsed_name = parse_dir_name(&dir_name);
    let title = meta
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| parsed_name.as_ref().map(|p| p.title.to_string()))
        .unwrap_or_else(|| dir_name.clone());

    let session_id = meta
        .session_id
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    let id = if !session_id.is_empty() {
        session_id.clone()
    } else {
        format!("dir:{rel_path}")
    };

    let category_mismatch = meta
        .category
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .is_some_and(|c| c != category);

    let org = read_org_meta(abs_dir);
    let total_size_bytes = files.total_size_bytes();
    let fingerprint = compute_fingerprint(&files);
    let source = infer_source_client(&meta);

    let to_local_iso = |raw: Option<&str>| -> String {
        let s = raw.unwrap_or("").trim();
        if s.is_empty() {
            return String::new();
        }
        crate::exporter::timeutil::parse_iso(Some(s))
            .map(|dt| {
                dt.with_timezone(&chrono::Local)
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
            })
            .unwrap_or_else(|| s.to_string())
    };

    ConversationRecord {
        id,
        session_id,
        dir_name,
        abs_path: abs_dir.to_string_lossy().into_owned(),
        rel_path: rel_path.to_string(),
        category: category.to_string(),
        title,
        model: meta.model.clone().unwrap_or_default(),
        started_at: to_local_iso(meta.started_at.as_deref()),
        ended_at: to_local_iso(meta.ended_at.as_deref()),
        message_count: meta.message_count.unwrap_or(0),
        user_prompt_count: meta.user_prompt_count.unwrap_or(0),
        assistant_count: meta.assistant_count.unwrap_or(0),
        any_truncated: meta.any_truncated.unwrap_or(false),
        meta,
        files,
        total_size_bytes,
        fingerprint,
        integrity: Integrity {
            missing_files,
            category_mismatch,
            duplicate_session_id: false,
            meta_parse_error,
        },
        org,
        created_at_ms,
        indexed_at,
        source,
        readonly: false,
    }
}
