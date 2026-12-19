//! 对话重命名（原子更新 meta.json 并尝试同步目录名标题段）。

use crate::error::{CoreError, CoreResult};
use crate::fs::paths::sanitize_title_for_dir;
use chatark_shared::{parse_dir_name, MetaJson, TitleSourceKind, FILE_META};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 重命名对话：先原子写入 meta.json，再按规范目录名尝试改名；
/// 目录名冲突或失败时保留新 meta.json 并返回原路径。
pub fn rename_conversation(
    abs_dir: &Path,
    new_title: &str,
    source: TitleSourceKind,
) -> CoreResult<PathBuf> {
    let title = new_title.trim();
    if title.is_empty() {
        return Err(CoreError::InvalidInput("标题不能为空".into()));
    }
    if !abs_dir.is_dir() {
        return Err(CoreError::NotFound(abs_dir.display().to_string()));
    }

    let meta_path = abs_dir.join(FILE_META);
    let mut meta: MetaJson = match fs::read_to_string(&meta_path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => MetaJson::default(),
    };
    meta.title = Some(title.to_string());
    meta.title_source = Some(source);

    let tmp = abs_dir.join(format!(".{FILE_META}.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(&meta).map_err(|e| CoreError::Parse(e.to_string()))?;
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }
    fs::rename(&tmp, &meta_path)?;

    let Some(dir_name) = abs_dir.file_name().and_then(|n| n.to_str()) else {
        return Ok(abs_dir.to_path_buf());
    };
    let Some(parsed) = parse_dir_name(dir_name) else {
        return Ok(abs_dir.to_path_buf());
    };
    let safe_title = sanitize_title_for_dir(title);
    let next_name = format!(
        "{}_{}_{}_{}",
        parsed.date, parsed.time, safe_title, parsed.hash8
    );
    if next_name == dir_name {
        return Ok(abs_dir.to_path_buf());
    }
    let Some(parent) = abs_dir.parent() else {
        return Ok(abs_dir.to_path_buf());
    };
    let next_path = parent.join(next_name);
    if next_path.exists() {
        return Ok(abs_dir.to_path_buf());
    }
    match fs::rename(abs_dir, &next_path) {
        Ok(()) => Ok(next_path),
        Err(_) => Ok(abs_dir.to_path_buf()),
    }
}
