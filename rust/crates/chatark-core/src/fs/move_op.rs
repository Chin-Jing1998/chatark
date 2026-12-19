//! 改分类移动操作（含路径穿越防护与跨分区 EXDEV 安全拷贝回滚）。

use crate::error::{CoreError, CoreResult};
use crate::fs::sensitive_roots::is_within;
use chatark_shared::UNCATEGORIZED;
use std::fs;
use std::path::{Path, PathBuf};

/// 递归拷贝目录（不展开符号链接，出错立即中断）。
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if file_type.is_file() {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 将对话目录移动到目标分类目录，返回新绝对路径。
pub fn move_to_category(root: &Path, abs_dir: &Path, to_category: &str) -> CoreResult<PathBuf> {
    let cat = to_category.trim();
    if cat.is_empty() || cat == UNCATEGORIZED {
        return Err(CoreError::InvalidInput(format!(
            "无效的目标分类: {to_category}"
        )));
    }
    if cat.contains('/') || cat.contains('\\') || cat == "." || cat == ".." {
        return Err(CoreError::InvalidInput(format!(
            "分类名包含非法路径字符: {cat}"
        )));
    }

    let dir_name = abs_dir
        .file_name()
        .ok_or_else(|| CoreError::InvalidInput("无效的对话目录路径".into()))?;

    let target_cat_dir = root.join(cat);
    if !is_within(root, &target_cat_dir) || target_cat_dir == root {
        return Err(CoreError::InvalidInput("目标分类越界".into()));
    }

    if abs_dir.parent().is_some_and(|p| p == target_cat_dir) {
        return Ok(abs_dir.to_path_buf());
    }

    fs::create_dir_all(&target_cat_dir)?;
    let target = target_cat_dir.join(dir_name);
    if target.exists() {
        return Err(CoreError::NameCollision(format!(
            "目标分类下已存在同名对话目录: {}",
            target.display()
        )));
    }

    match fs::rename(abs_dir, &target) {
        Ok(()) => Ok(target),
        Err(err) => {
            // 跨文件系统挂载点回退：拷贝完成后删除源；任一步失败立即清理 target 回滚
            let is_exdev = {
                #[cfg(unix)]
                {
                    err.raw_os_error() == Some(libc::EXDEV)
                }
                #[cfg(not(unix))]
                {
                    err.kind() == std::io::ErrorKind::CrossesDevices
                }
            };
            if !is_exdev {
                return Err(CoreError::Io(err));
            }
            if let Err(copy_err) = copy_dir_recursive(abs_dir, &target) {
                let _ = fs::remove_dir_all(&target);
                return Err(CoreError::Io(copy_err));
            }
            if let Err(rm_err) = fs::remove_dir_all(abs_dir) {
                let _ = fs::remove_dir_all(&target);
                return Err(CoreError::Io(rm_err));
            }
            Ok(target)
        }
    }
}
