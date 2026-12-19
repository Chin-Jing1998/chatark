//! 历史库路径迁移状态机（复制 -> 大小核验 -> 切换配置 -> 旧源进回收站，失败精准回滚）。

use crate::app_paths::migration_lock_path;
use crate::error::{CoreError, CoreResult};
use crate::fs::file_lock::{acquire_file_lock, read_active_lock, release_file_lock};
use crate::fs::sensitive_roots::is_within;
use crate::fs::trash::trash_path;
use chatark_shared::{MigrationOutcome, MigrationPhase, MigrationProgress};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const MIGRATION_LOCK_STALE_MS: i64 = 30 * 60 * 1000;

pub fn acquire_migration_lock(user_data: &Path) -> bool {
    acquire_file_lock(&migration_lock_path(user_data), MIGRATION_LOCK_STALE_MS)
}

pub fn release_migration_lock(user_data: &Path) {
    release_file_lock(&migration_lock_path(user_data));
}

pub fn is_migration_locked(user_data: &Path) -> bool {
    read_active_lock(&migration_lock_path(user_data), MIGRATION_LOCK_STALE_MS).is_some()
}

struct FileEntry {
    rel: PathBuf,
    size: u64,
}

fn collect_regular_files(root: &Path, cur: &Path, out: &mut Vec<FileEntry>) {
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            collect_regular_files(root, &p, out);
        } else if ft.is_file() {
            if let (Ok(rel), Ok(meta)) = (p.strip_prefix(root), fs::metadata(&p)) {
                out.push(FileEntry {
                    rel: rel.to_path_buf(),
                    size: meta.len(),
                });
            }
        }
    }
}

/// 查询目标路径所在分区的可用字节数（向上回溯至首个已存在祖先目录）。
pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if !probe.pop() {
            return None;
        }
    }

    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let c_path = CString::new(probe.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: statvfs 读取只读系统统计信息，c_path 以 NUL 结尾
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if rc == 0 {
            let block_size = if stat.f_frsize > 0 {
                stat.f_frsize as u64
            } else {
                stat.f_bsize as u64
            };
            Some((stat.f_bavail as u64).saturating_mul(block_size))
        } else {
            None
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let wide: Vec<u16> = probe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_avail: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            Some(free_avail)
        } else {
            None
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// 精确回滚：若目标目录原本不存在则整目录删除；若原本存在则仅删除本次拷贝的文件与新建的空子目录。
fn rollback_targets(new_root: &Path, new_root_existed: bool, copied: &[FileEntry]) {
    if !new_root_existed {
        let _ = fs::remove_dir_all(new_root);
        return;
    }
    let mut dirs_to_check: HashSet<PathBuf> = HashSet::new();
    for f in copied {
        let target = new_root.join(&f.rel);
        let _ = fs::remove_file(&target);
        let mut cur = target.parent();
        while let Some(d) = cur {
            if d == new_root || !d.starts_with(new_root) {
                break;
            }
            dirs_to_check.insert(d.to_path_buf());
            cur = d.parent();
        }
    }
    let mut sorted_dirs: Vec<PathBuf> = dirs_to_check.into_iter().collect();
    sorted_dirs.sort_by_key(|a| std::cmp::Reverse(a.as_os_str().len()));
    for d in sorted_dirs {
        let _ = fs::remove_dir(&d); // 仅移除空目录，保留既有文件
    }
}

/// 执行路径迁移。
pub fn migrate_library<F, S>(
    old_root: &Path,
    new_root: &Path,
    mut on_progress: F,
    mut on_switch: S,
) -> CoreResult<MigrationOutcome>
where
    F: FnMut(MigrationProgress),
    S: FnMut() -> CoreResult<()>,
{
    if old_root == new_root || is_within(old_root, new_root) || is_within(new_root, old_root) {
        return Err(CoreError::InvalidInput(
            "新路径与旧路径不能相同或互为嵌套目录".into(),
        ));
    }

    let mut files = Vec::new();
    if old_root.exists() {
        collect_regular_files(old_root, old_root, &mut files);
    }
    let total_files = files.len();
    let total_bytes: u64 = files.iter().map(|f| f.size).sum();

    if let Some(avail) = available_disk_bytes(new_root) {
        let required = ((total_bytes as f64) * 1.05).ceil() as u64;
        if avail < required {
            let msg = format!("目标磁盘空间不足：需要约 {required} 字节，当前可用 {avail} 字节");
            on_progress(MigrationProgress {
                phase: MigrationPhase::Error,
                copied_bytes: 0,
                total_bytes,
                copied_files: 0,
                total_files,
                message: Some(msg.clone()),
            });
            return Err(CoreError::NoSpace(msg));
        }
    }

    let new_root_existed = new_root.exists();
    on_progress(MigrationProgress {
        phase: MigrationPhase::Plan,
        copied_bytes: 0,
        total_bytes,
        copied_files: 0,
        total_files,
        message: Some(format!("计划迁移 {total_files} 个文件")),
    });

    if let Err(e) = fs::create_dir_all(new_root) {
        return Err(CoreError::Io(e));
    }

    // 复制阶段
    let mut copied_bytes = 0u64;
    let mut copied_entries: Vec<FileEntry> = Vec::with_capacity(total_files);
    for (idx, f) in files.iter().enumerate() {
        let src = old_root.join(&f.rel);
        let dst = new_root.join(&f.rel);
        if let Some(parent) = dst.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                rollback_targets(new_root, new_root_existed, &copied_entries);
                return Err(CoreError::Io(e));
            }
        }
        if let Err(e) = fs::copy(&src, &dst) {
            rollback_targets(new_root, new_root_existed, &copied_entries);
            return Err(CoreError::Io(e));
        }
        copied_bytes = copied_bytes.saturating_add(f.size);
        copied_entries.push(FileEntry {
            rel: f.rel.clone(),
            size: f.size,
        });
        let copied_files = idx + 1;
        if copied_files % 10 == 0 || copied_files == total_files {
            on_progress(MigrationProgress {
                phase: MigrationPhase::Copying,
                copied_bytes,
                total_bytes,
                copied_files,
                total_files,
                message: None,
            });
        }
    }

    // 校验阶段
    on_progress(MigrationProgress {
        phase: MigrationPhase::Verifying,
        copied_bytes: total_bytes,
        total_bytes,
        copied_files: total_files,
        total_files,
        message: Some("正在校验已复制文件完整性".into()),
    });
    for f in &files {
        let dst = new_root.join(&f.rel);
        let ok = fs::metadata(&dst)
            .map(|m| m.len() == f.size)
            .unwrap_or(false);
        if !ok {
            rollback_targets(new_root, new_root_existed, &copied_entries);
            let msg = format!("迁移校验失败: {}", f.rel.display());
            on_progress(MigrationProgress {
                phase: MigrationPhase::Error,
                copied_bytes,
                total_bytes,
                copied_files: total_files,
                total_files,
                message: Some(msg.clone()),
            });
            return Err(CoreError::Other(msg));
        }
    }

    // 切换配置阶段
    on_progress(MigrationProgress {
        phase: MigrationPhase::Switching,
        copied_bytes: total_bytes,
        total_bytes,
        copied_files: total_files,
        total_files,
        message: Some("正在切换历史库配置".into()),
    });
    if let Err(e) = on_switch() {
        rollback_targets(new_root, new_root_existed, &copied_entries);
        return Err(e);
    }

    // 将旧根下顶层条目移入系统回收站（保留旧根空壳，失败记录到 source_kept 而不回滚）
    let mut source_kept = Vec::new();
    if let Ok(rd) = fs::read_dir(old_root) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if trash_path(&entry.path()).is_err() {
                source_kept.push(name);
            }
        }
    }

    on_progress(MigrationProgress {
        phase: MigrationPhase::Done,
        copied_bytes: total_bytes,
        total_bytes,
        copied_files: total_files,
        total_files,
        message: Some("迁移完成".into()),
    });

    Ok(MigrationOutcome {
        moved_files: total_files,
        source_kept,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_nested_roots_and_rolls_back_preserving_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let old_r = tmp.path().join("old");
        let new_r = tmp.path().join("new");
        fs::create_dir_all(old_r.join("cat")).unwrap();
        fs::create_dir_all(&new_r).unwrap();
        fs::write(old_r.join("cat").join("a.txt"), "hello").unwrap();
        fs::write(new_r.join("keep.txt"), "existing").unwrap();

        // 嵌套目录拒绝
        assert!(migrate_library(&old_r, &old_r.join("sub"), |_| {}, || Ok(())).is_err());

        // 切换失败时仅清理本次拷贝文件，保留 new_r 原有文件
        let err = migrate_library(
            &old_r,
            &new_r,
            |_| {},
            || Err(CoreError::Other("simulated switch fail".into())),
        );
        assert!(err.is_err());
        assert!(new_r.join("keep.txt").exists());
        assert!(!new_r.join("cat").exists());
    }
}
