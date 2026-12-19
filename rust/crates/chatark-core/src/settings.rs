//! 应用设置读写（<userData>/config.json，采用原子写落盘）。

use crate::app_paths::{config_path, default_library_root, resolve_user_data_dir};
use crate::error::CoreResult;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_root: Option<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// 读取指定 userData 下的配置；缺失或损坏时回退默认值。
pub fn load_settings(user_data: &Path) -> AppSettings {
    let path = config_path(user_data);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return AppSettings::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// 原子写入配置（临时文件 + sync_all + rename）。
pub fn save_settings(user_data: &Path, settings: &AppSettings) -> CoreResult<()> {
    std::fs::create_dir_all(user_data)?;
    let target = config_path(user_data);
    let tmp = user_data.join(format!(".config.{}.tmp", std::process::id()));
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| crate::error::CoreError::Parse(e.to_string()))?;
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(json.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, &target)?;
    Ok(())
}

/// 获取指定 userData 的当前历史库根。
pub fn get_library_root_for(user_data: &Path) -> PathBuf {
    let s = load_settings(user_data);
    match s.history_root.as_deref().map(str::trim) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => default_library_root(),
    }
}

/// 获取当前进程环境对应的历史库根。
pub fn get_library_root() -> PathBuf {
    get_library_root_for(&resolve_user_data_dir())
}

/// 更新指定 userData 的历史库根。
pub fn set_library_root_for(user_data: &Path, new_root: &Path) -> CoreResult<()> {
    let mut s = load_settings(user_data);
    s.history_root = Some(new_root.to_string_lossy().into_owned());
    save_settings(user_data, &s)
}

/// 更新当前进程环境对应的历史库根。
pub fn set_library_root(new_root: &Path) -> CoreResult<()> {
    set_library_root_for(&resolve_user_data_dir(), new_root)
}
