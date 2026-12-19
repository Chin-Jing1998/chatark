//! 移入系统回收站（用户数据绝不直接 rm -rf）。

use crate::error::{CoreError, CoreResult};
use std::path::Path;

pub fn trash_path(path: &Path) -> CoreResult<()> {
    if !path.exists() {
        return Err(CoreError::NotFound(path.display().to_string()));
    }
    trash::delete(path).map_err(|e| CoreError::NoTrash(format!("移入回收站失败: {e}")))
}
