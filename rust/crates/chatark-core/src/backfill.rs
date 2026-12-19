//! 补录服务：扫描未导出原始会话、批量补导出与外部对话包导入。

use crate::error::CoreResult;
use crate::exporter::export_session::{export_session, ExportArgs, TitleMode};
use crate::exporter::paths::{MIN_ASSISTANT, MIN_SUBSTANTIVE};
use crate::exporter::session_locator::{active_session_ids, list_sessions, quick_info};
use crate::exporter::textutil;
use crate::exporter::timeutil;
use crate::exporter::titlegen::is_polluted_prompt;
use crate::fs::move_op::copy_dir_recursive;
use crate::fs::parse_dir::parse_conversation_dir;
use crate::fs::paths::{find_free_target, sanitize_title_for_dir};
use crate::library::LibraryService;
use chatark_shared::{
    parse_dir_name, BackfillProgress, ImportResult, ImportStatus, ReexportResult,
    UnexportedSession, UNCATEGORIZED,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// 扫描尚未入库且非活跃中的原始会话（过滤 haiku、污染 prompt 与过短会话）。
pub async fn find_unexported(library: &LibraryService) -> Vec<UnexportedSession> {
    let existing = library.all_session_ids().await;
    let active = tokio::task::spawn_blocking(|| active_session_ids(180))
        .await
        .unwrap_or_default();
    let sessions = tokio::task::spawn_blocking(list_sessions)
        .await
        .unwrap_or_default();

    let candidates: Vec<_> = sessions
        .into_iter()
        .filter(|s| !existing.contains(&s.session_id) && !active.contains(&s.session_id))
        .collect();

    let min_turns = (MIN_ASSISTANT + 1).max(MIN_SUBSTANTIVE);
    let sem = Arc::new(Semaphore::new(6));
    let mut handles = Vec::with_capacity(candidates.len());

    for entry in candidates {
        let sem_c = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire_owned().await.ok();
            let path_c = entry.path.clone();
            let info = tokio::task::spawn_blocking(move || quick_info(&path_c))
                .await
                .ok()
                .flatten();
            if let Some(info) = info {
                if info
                    .model
                    .as_deref()
                    .is_some_and(|m| m.to_lowercase().contains("haiku"))
                {
                    return None;
                }
                if is_polluted_prompt(&info.title) {
                    return None;
                }
                if info.turns < min_turns {
                    return None;
                }
                Some(UnexportedSession {
                    session_id: info.session_id,
                    path: entry.path.to_string_lossy().into_owned(),
                    title: info.title,
                    cwd: info.cwd,
                    turns: info.turns,
                    model: info.model,
                    mtime_ms: entry.mtime_ms,
                    source: Some(info.source),
                })
            } else {
                Some(UnexportedSession {
                    session_id: entry.session_id,
                    path: entry.path.to_string_lossy().into_owned(),
                    title: "未命名会话".into(),
                    cwd: String::new(),
                    turns: 0,
                    model: None,
                    mtime_ms: entry.mtime_ms,
                    source: Some(entry.source),
                })
            }
        }));
    }

    let mut out = Vec::new();
    for h in handles {
        if let Ok(Some(item)) = h.await {
            out.push(item);
        }
    }
    out.sort_by(|a, b| {
        b.mtime_ms
            .partial_cmp(&a.mtime_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// 串行补导出选定 sessionIds 并回推进度。
pub async fn reexport_sessions<F>(
    library: &LibraryService,
    session_ids: &[String],
    on_progress: F,
) -> ReexportResult
where
    F: Fn(BackfillProgress) + Send + Sync,
{
    let sessions = tokio::task::spawn_blocking(list_sessions)
        .await
        .unwrap_or_default();
    let by_sid: HashMap<String, PathBuf> = sessions
        .into_iter()
        .map(|s| (s.session_id, s.path))
        .collect();

    let total = session_ids.len();
    let mut result = ReexportResult::default();
    let history_root = library.get_root();
    let user_data = library.user_data().to_path_buf();

    library
        .run_suppressed(|| async {
            for (idx, sid) in session_ids.iter().enumerate() {
                if let Some(src_path) = by_sid.get(sid) {
                    let out = export_session(ExportArgs {
                        source_jsonl: src_path.clone(),
                        history_root: history_root.clone(),
                        user_data: Some(user_data.clone()),
                        title_mode: TitleMode::Llm,
                        use_title_lock: true,
                        on_log: None,
                    })
                    .await;
                    if out.ok {
                        result.exported += 1;
                    } else if out.skipped.unwrap_or(false) {
                        result.skipped += 1;
                    } else {
                        result.failed += 1;
                    }
                } else {
                    result.failed += 1;
                }
                on_progress(BackfillProgress {
                    done: idx + 1,
                    total,
                });
            }
        })
        .await;

    let _ = library.rescan().await;
    result
}

/// 导入单个对话包目录至历史库（拷贝模式，自动去重与目录名规范化）。
pub async fn import_package_dir(
    library: &LibraryService,
    src_dir: &Path,
) -> CoreResult<ImportResult> {
    if !src_dir.is_dir() {
        return Ok(ImportResult {
            status: ImportStatus::Invalid,
            session_id: None,
            dir: None,
            message: Some("所选路径不是有效目录".into()),
        });
    }
    let dir_name = src_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parsed = parse_conversation_dir(src_dir, "其他", &dir_name, 0);
    if parsed.session_id.is_empty() {
        return Ok(ImportResult {
            status: ImportStatus::Invalid,
            session_id: None,
            dir: None,
            message: Some("缺少有效 meta.json 或 sessionId".into()),
        });
    }

    let existing = library.all_session_ids().await;
    if existing.contains(&parsed.session_id) {
        return Ok(ImportResult {
            status: ImportStatus::SkippedDuplicate,
            session_id: Some(parsed.session_id),
            dir: None,
            message: Some("库中已存在同 sessionId 的对话".into()),
        });
    }

    let category = parsed
        .meta
        .category
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != UNCATEGORIZED)
        .unwrap_or("其他")
        .to_string();

    let target_name = if parse_dir_name(&dir_name).is_some() {
        dir_name
    } else {
        let ts = timeutil::folder_timestamp(parsed.meta.started_at.as_deref(), None);
        let title = sanitize_title_for_dir(&textutil::clean_inline(&parsed.title));
        let sid_clean: String = parsed
            .session_id
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        let hash8: String = if sid_clean.len() >= 8 {
            sid_clean[sid_clean.len() - 8..].to_lowercase()
        } else {
            format!("{:0>8}", sid_clean.to_lowercase())
        };
        format!("{ts}_{title}_{hash8}")
    };

    let cat_dir = library.get_root().join(&category);
    let src_owned = src_dir.to_path_buf();
    let target = library
        .run_suppressed(|| async {
            tokio::task::spawn_blocking(move || -> std::io::Result<PathBuf> {
                std::fs::create_dir_all(&cat_dir)?;
                let dst = find_free_target(&cat_dir.join(target_name));
                copy_dir_recursive(&src_owned, &dst)?;
                Ok(dst)
            })
            .await
            .map_err(|e| crate::error::CoreError::Other(e.to_string()))?
            .map_err(crate::error::CoreError::Io)
        })
        .await?;

    let _ = library.rescan().await;
    Ok(ImportResult {
        status: ImportStatus::Imported,
        session_id: Some(parsed.session_id),
        dir: Some(target.to_string_lossy().into_owned()),
        message: None,
    })
}
