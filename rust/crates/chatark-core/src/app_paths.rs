//! userData、日志、锁目录与默认库根的纯函数定位（GUI 与无头 CLI 共用）。

use chatark_shared::{APP_DIR_NAME, DEFAULT_LIBRARY_REL};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 用户主目录，回退到 HOME / USERPROFILE 环境变量。
pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    })
}

/// 平台默认 userData 目录：
/// - macOS: ~/Library/Application Support/chatark
/// - Windows: %APPDATA%\chatark（回退 ~/AppData/Roaming/chatark）
/// - Linux/其他: $XDG_CONFIG_HOME/chatark（回退 ~/.config/chatark）
pub fn default_user_data_dir_with(
    platform: &str,
    home: &Path,
    env: &HashMap<String, String>,
) -> PathBuf {
    match platform {
        "darwin" => home
            .join("Library")
            .join("Application Support")
            .join(APP_DIR_NAME),
        "win32" => env
            .get("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
            .join(APP_DIR_NAME),
        _ => env
            .get("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join(APP_DIR_NAME),
    }
}

/// 当前平台标识（对齐 NodeJS.Platform：darwin / win32 / linux）。
pub fn current_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "windows") {
        "win32"
    } else {
        "linux"
    }
}

/// 解析 userData 目录：
/// 优先级：`--user-data <dir>` > `CHATARK_USER_DATA` > 平台默认。
pub fn resolve_user_data_dir_from(
    argv: &[String],
    env: &HashMap<String, String>,
    platform: &str,
    home: &Path,
) -> PathBuf {
    for (idx, arg) in argv.iter().enumerate() {
        if arg == "--user-data" {
            if let Some(next) = argv.get(idx + 1) {
                if !next.is_empty() && !next.starts_with("--") {
                    return PathBuf::from(next);
                }
            }
        }
    }
    if let Some(val) = env.get("CHATARK_USER_DATA") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    default_user_data_dir_with(platform, home, env)
}

/// 使用当前进程 argv 与环境变量解析 userData 目录。
pub fn resolve_user_data_dir() -> PathBuf {
    let argv: Vec<String> = std::env::args().collect();
    let env: HashMap<String, String> = std::env::vars().collect();
    resolve_user_data_dir_from(&argv, &env, current_platform(), &home_dir())
}

/// 默认历史库根：`~/claude code 编程项目研究/claude code历史对话记录`。
pub fn default_library_root() -> PathBuf {
    let mut p = home_dir();
    for seg in DEFAULT_LIBRARY_REL {
        p.push(seg);
    }
    p
}

pub fn config_path(user_data: &Path) -> PathBuf {
    user_data.join("config.json")
}

pub fn auto_export_log_path(user_data: &Path) -> PathBuf {
    user_data.join("logs").join("auto-export.log")
}

pub fn locks_dir(user_data: &Path) -> PathBuf {
    user_data.join("locks")
}

pub fn migration_lock_path(user_data: &Path) -> PathBuf {
    user_data.join("migration.lock")
}

pub fn titlegen_lock_path(user_data: &Path) -> PathBuf {
    locks_dir(user_data).join("titlegen.lock")
}

pub fn cooldown_file_path(user_data: &Path) -> PathBuf {
    user_data.join("titlegen-cooldown.json")
}

pub fn session_lock_path(user_data: &Path, sid: &str) -> PathBuf {
    let safe: String = sid
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let name = if safe.is_empty() { "unknown" } else { &safe };
    locks_dir(user_data).join(format!("session-{name}.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_user_data_precedence() {
        let home = PathBuf::from("/Users/tester");
        let mut env = HashMap::new();
        env.insert("CHATARK_USER_DATA".into(), "/env/data".into());
        let argv = vec!["chatark".into(), "--user-data".into(), "/arg/data".into()];
        assert_eq!(
            resolve_user_data_dir_from(&argv, &env, "darwin", &home),
            PathBuf::from("/arg/data")
        );
        let argv_flag_next = vec!["chatark".into(), "--user-data".into(), "--export".into()];
        assert_eq!(
            resolve_user_data_dir_from(&argv_flag_next, &env, "darwin", &home),
            PathBuf::from("/env/data")
        );
        env.clear();
        assert_eq!(
            resolve_user_data_dir_from(&[], &env, "darwin", &home),
            PathBuf::from("/Users/tester/Library/Application Support/chatark")
        );
    }
}
