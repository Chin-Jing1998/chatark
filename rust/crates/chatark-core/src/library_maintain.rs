//! 存量库维护服务（Haiku 轻量清理 + 批量 LLM 重命名与全 null 熔断）。

use crate::app_paths::resolve_user_data_dir;
use crate::exporter::titlegen::{
    fallback_title, generate_titles, is_fallback_allowed, TitleSource, BATCH_BUDGET, BATCH_SIZE,
};
use crate::exporter::{jsonl_parser, textutil};
use crate::fs::rename::rename_conversation;
use chatark_shared::{MetaJson, TitleSourceKind, FILE_JSONL, FILE_META};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct MaintainOptions {
    pub dry_run: bool,
    pub confirm: bool,
    pub limit: Option<usize>,
    pub user_data: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintainReport {
    pub root: String,
    pub scanned: usize,
    pub haiku_candidates: usize,
    pub haiku_moved: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haiku_trash_dir: Option<String>,
    pub renamed_llm: usize,
    pub renamed_local: usize,
    pub aborted_llm: bool,
    pub dry_run: bool,
    pub warnings: Vec<String>,
}

fn scan_depth2_metas(root: &Path) -> Vec<(PathBuf, MetaJson)> {
    let mut out = Vec::new();
    let Ok(level1) = fs::read_dir(root) else {
        return out;
    };
    for cat in level1.flatten() {
        let cat_name = cat.file_name().to_string_lossy().into_owned();
        if cat_name.starts_with('.') || !cat.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let Ok(level2) = fs::read_dir(cat.path()) else {
            continue;
        };
        for conv in level2.flatten() {
            let cname = conv.file_name().to_string_lossy().into_owned();
            if cname.starts_with('.') || !conv.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let dir = conv.path();
            let meta_path = dir.join(FILE_META);
            if let Ok(raw) = fs::read_to_string(&meta_path) {
                if let Ok(meta) = serde_json::from_str::<MetaJson>(&raw) {
                    out.push((dir, meta));
                }
            }
        }
    }
    out
}

async fn sample_transcript(dir: &Path, max_chars: usize) -> String {
    let jsonl = dir.join(FILE_JSONL);
    let Ok(parsed) = jsonl_parser::read_all(&jsonl).await else {
        return String::new();
    };
    let mut out = String::new();
    let mut count = 0usize;
    for rec in parsed.records {
        if rec.get("isMeta").and_then(Value::as_bool).unwrap_or(false)
            || rec
                .get("isSidechain")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            continue;
        }
        let txt = textutil::extract_text(
            rec.get("message")
                .and_then(Value::as_object)
                .and_then(|m| m.get("content")),
        );
        if txt.trim().is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
            count += 1;
        }
        for ch in txt.chars() {
            if count >= max_chars {
                return out;
            }
            out.push(ch);
            count += 1;
        }
    }
    out
}

pub async fn run_library_maintain(root: &Path, opts: MaintainOptions) -> MaintainReport {
    let user_data = opts.user_data.unwrap_or_else(resolve_user_data_dir);
    let mut metas = scan_depth2_metas(root);
    if let Some(limit) = opts.limit {
        metas.truncate(limit);
    }

    let scanned = metas.len();
    let mut haiku_candidates = Vec::new();
    let mut remain = Vec::new();
    for (dir, meta) in metas {
        let is_haiku = meta
            .model
            .as_deref()
            .is_some_and(|m| m.to_lowercase().contains("haiku"));
        let msg_small = meta.message_count.is_some_and(|c| c <= 10);
        if is_haiku && msg_small {
            haiku_candidates.push((dir, meta));
        } else {
            remain.push((dir, meta));
        }
    }

    let haiku_count = haiku_candidates.len();
    let mut haiku_moved = 0usize;
    let mut haiku_trash_dir = None;
    let mut warnings = Vec::new();

    if !opts.dry_run && opts.confirm && !haiku_candidates.is_empty() {
        let stamp = Local::now().format("%Y%m%d%H%M%S");
        let trash_dir = root.join(format!(".trash-haiku-{stamp}"));
        if fs::create_dir_all(&trash_dir).is_ok() {
            for (dir, _) in &haiku_candidates {
                if let Some(base) = dir.file_name() {
                    if fs::rename(dir, trash_dir.join(base)).is_ok() {
                        haiku_moved += 1;
                    }
                }
            }
            haiku_trash_dir = Some(trash_dir.to_string_lossy().into_owned());
        } else {
            warnings.push("无法创建 .trash-haiku 清理目录".into());
        }
    }

    let mut renamed_llm = 0usize;
    let mut renamed_local = 0usize;
    let mut aborted_llm = false;

    if !opts.dry_run && !remain.is_empty() {
        let mut sources = Vec::with_capacity(remain.len());
        for (dir, meta) in &remain {
            let text = sample_transcript(dir, BATCH_BUDGET).await;
            sources.push(TitleSource {
                cwd: meta.cwd.clone().unwrap_or_default(),
                text,
                existing_title: meta.title.clone(),
            });
        }
        let generated = generate_titles(&sources, BATCH_SIZE, &user_data).await;
        if generated.iter().all(Option::is_none) {
            aborted_llm = true;
            warnings.push("LLM 不可用，已中止本轮批量重命名以保护现有标题".into());
        } else {
            for ((dir, meta), (src, maybe_llm)) in remain.iter().zip(sources.iter().zip(generated))
            {
                if let Some(llm_title) = maybe_llm {
                    if rename_conversation(dir, &llm_title, TitleSourceKind::Llm).is_ok() {
                        renamed_llm += 1;
                    }
                } else if is_fallback_allowed(meta.title.as_deref()) {
                    let fb = fallback_title(src);
                    if rename_conversation(dir, &fb, TitleSourceKind::Local).is_ok() {
                        renamed_local += 1;
                    }
                }
            }
        }
    }

    MaintainReport {
        root: root.to_string_lossy().into_owned(),
        scanned,
        haiku_candidates: haiku_count,
        haiku_moved,
        haiku_trash_dir,
        renamed_llm,
        renamed_local,
        aborted_llm,
        dry_run: opts.dry_run,
        warnings,
    }
}
