//! 导出单根落盘：目录命名、严格两层幂等定位与原子写入。

use crate::error::{CoreError, CoreResult};
use crate::exporter::types::{Conversation, TextArtifacts};
use crate::exporter::{engine, textutil, timeutil};
use chatark_shared::{
    MetaJson, TitleSourceKind, FILE_DATA_JS, FILE_HTML, FILE_JSONL, FILE_MD, FILE_META,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tokio::sync::Semaphore;

const LIBRARY_DEPTH: usize = 2;

fn sid_safe(session_id: &str) -> String {
    session_id
        .chars()
        .filter(|&c| c.is_alphanumeric() || c == '-' || c == '_')
        .collect()
}

/// 生成目录名 `<YYYYMMDD_HHMMSS>_<净化标题>_<sessionId末8>`。
pub fn folder_name(conv: &Conversation) -> String {
    let fallback = if !conv.source_path.is_empty() {
        fs::metadata(&conv.source_path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
    } else {
        None
    };
    let ts = timeutil::folder_timestamp(conv.started_at.as_deref(), fallback);
    let title_src = if conv.title.is_empty() {
        "未命名会话"
    } else {
        &conv.title
    };
    let title = textutil::sanitize_filename(title_src, 50, "未命名");
    let safe = sid_safe(&conv.session_id);
    let sid_chars: Vec<char> = safe.chars().collect();
    let tail8: String = sid_chars
        .iter()
        .skip(sid_chars.len().saturating_sub(8))
        .collect();
    if tail8.is_empty() {
        format!("{ts}_{title}")
    } else {
        format!("{ts}_{title}_{tail8}")
    }
}

fn list_meta_files_depth2(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        for ent in rd.flatten() {
            let Ok(ft) = ent.file_type() else {
                continue;
            };
            let full = ent.path();
            if ft.is_dir() {
                if depth < LIBRARY_DEPTH {
                    walk(&full, depth + 1, out);
                }
            } else if ft.is_file()
                && depth == LIBRARY_DEPTH
                && ent.file_name().to_str() == Some(FILE_META)
            {
                out.push(full);
            }
        }
    }
    walk(root, 0, &mut out);
    out
}

pub async fn read_existing_meta(dir: &Path) -> Option<MetaJson> {
    let raw = tokio::fs::read_to_string(dir.join(FILE_META)).await.ok()?;
    serde_json::from_str::<MetaJson>(&raw).ok()
}

pub async fn transcript_unchanged(dir: &Path, source_jsonl: &Path) -> bool {
    let Some(meta) = read_existing_meta(dir).await else {
        return false;
    };
    if meta.light.unwrap_or(false) {
        return false;
    }
    let (Ok(snap), Ok(src)) = (
        tokio::fs::metadata(dir.join(FILE_JSONL)).await,
        tokio::fs::metadata(source_jsonl).await,
    ) else {
        return false;
    };
    snap.is_file() && src.is_file() && snap.len() == src.len()
}

/// 严格按深度 2 并发查找同 sessionId 的既有导出目录。
pub async fn find_existing(root: &Path, session_id: &str) -> Option<PathBuf> {
    if session_id.is_empty() || !root.is_dir() {
        return None;
    }
    let root_owned = root.to_path_buf();
    let metas = tokio::task::spawn_blocking(move || list_meta_files_depth2(&root_owned))
        .await
        .ok()?;
    let sem = Arc::new(Semaphore::new(8));
    let mut handles = Vec::with_capacity(metas.len());
    for mp in metas {
        let sem_c = Arc::clone(&sem);
        let target_sid = session_id.to_string();
        handles.push(tokio::spawn(async move {
            let _permit = sem_c.acquire_owned().await.ok();
            let raw = tokio::fs::read_to_string(&mp).await.ok()?;
            let meta = serde_json::from_str::<MetaJson>(&raw).ok()?;
            if meta.session_id.as_deref() == Some(target_sid.as_str()) {
                mp.parent().map(Path::to_path_buf)
            } else {
                None
            }
        }));
    }
    for h in handles {
        if let Ok(Some(dir)) = h.await {
            return Some(dir);
        }
    }
    None
}

fn tmp_path_for(file_path: &Path) -> PathBuf {
    let parent = file_path.parent().unwrap_or_else(|| Path::new("."));
    let name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    parent.join(format!(".{name}.{}.tmp", std::process::id()))
}

pub fn atomic_write_bytes(file_path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = tmp_path_for(file_path);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, file_path)?;
    Ok(())
}

fn atomic_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    let tmp = tmp_path_for(dst);
    fs::copy(src, &tmp)?;
    fs::rename(&tmp, dst)?;
    Ok(())
}

pub struct WriteResult {
    pub dir: PathBuf,
    pub meta: MetaJson,
}

pub fn write_export(
    conv: &Conversation,
    arts: &TextArtifacts,
    target_dir: &Path,
    transcript_src: Option<&Path>,
    light: bool,
    title_source: TitleSourceKind,
) -> CoreResult<WriteResult> {
    fs::create_dir_all(target_dir)?;

    atomic_write_bytes(&target_dir.join(FILE_MD), arts.md.as_bytes())?;
    atomic_write_bytes(&target_dir.join(FILE_HTML), arts.html.as_bytes())?;
    atomic_write_bytes(&target_dir.join(FILE_DATA_JS), arts.data_js.as_bytes())?;

    if !light {
        if let Some(src) = transcript_src {
            if src.exists() {
                let _ = atomic_copy(src, &target_dir.join(FILE_JSONL));
            }
        }
    }

    let mut meta = engine::meta_dict(conv);
    meta.light = Some(light);
    meta.title_source = Some(title_source);
    let meta_json =
        serde_json::to_string_pretty(&meta).map_err(|e| CoreError::Parse(e.to_string()))?;
    atomic_write_bytes(&target_dir.join(FILE_META), meta_json.as_bytes())?;

    Ok(WriteResult {
        dir: target_dir.to_path_buf(),
        meta,
    })
}
