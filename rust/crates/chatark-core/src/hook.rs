//! 自动导出钩子安装、升级检测与卸载（Claude Code ~/.claude/settings.json + Codex 只读检测）。

use crate::app_paths::{auto_export_log_path, current_platform, home_dir};
use crate::error::{CoreError, CoreResult};
use chatark_shared::HookStatus;
use once_cell::sync::Lazy;
use serde_json::{json, Map, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

pub const OUR_MARKER: &str = "--export-stdin";
pub const PY_MARKER: &str = "chat_export";
pub const CODEX_EXPORT_MARKER: &str = "codex-project-export";
pub const HOOK_TIMEOUT_SECS: u64 = 10;
const MAX_BACKUPS: usize = 5;
const TMP_STALE_SECS: u64 = 3600;

static HOOK_OP_MUTEX: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn claude_settings_path() -> PathBuf {
    home_dir().join(".claude").join("settings.json")
}

pub fn codex_config_path() -> PathBuf {
    home_dir().join(".codex").join("config.toml")
}

/// Unix 双引号内参数转义（与原 hook/install.ts 一致）。
fn escape_unix_dq(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '"' | '\\' | '`' | '$') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// 构造当前平台对应的原生 Rust 钩子命令（不再依赖 ELECTRON_RUN_AS_NODE 或 headless.js）。
pub fn build_hook_command(exec_path: &Path, user_data: &Path, platform: &str) -> String {
    let exec_str = exec_path.to_string_lossy();
    let ud_str = user_data.to_string_lossy();
    if platform == "win32" {
        format!("\"{exec_str}\" --export-stdin --user-data \"{ud_str}\"")
    } else {
        format!(
            "[ -n \"$CHATARK_TITLEGEN\" ] || \"{}\" --export-stdin --user-data \"{}\"",
            escape_unix_dq(&exec_str),
            escape_unix_dq(&ud_str)
        )
    }
}

/// 只读检查 ~/.codex/config.toml 是否已配置 SessionEnd 导出钩子。
pub fn is_codex_hook_installed_at(config_path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(config_path) else {
        return false;
    };
    raw.contains("[[hooks.SessionEnd]]")
        && (raw.contains(OUR_MARKER) || raw.contains(CODEX_EXPORT_MARKER))
}

enum ReadSettingsResult {
    Absent,
    Ok(Map<String, Value>),
    Corrupt(String),
}

fn read_settings_strict(path: &Path) -> ReadSettingsResult {
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(map)) => ReadSettingsResult::Ok(map),
            Ok(_) => ReadSettingsResult::Corrupt("settings.json 根节点不是 JSON 对象".into()),
            Err(e) => ReadSettingsResult::Corrupt(format!("settings.json 解析失败: {e}")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ReadSettingsResult::Absent,
        Err(e) => ReadSettingsResult::Corrupt(format!("无法读取 settings.json: {e}")),
    }
}

fn extract_hook_commands<'a>(
    hooks_obj: &'a Map<String, Value>,
    event: Option<&str>,
) -> Vec<&'a Map<String, Value>> {
    let mut out = Vec::new();
    for (ev_key, ev_val) in hooks_obj {
        if let Some(target) = event {
            if ev_key != target {
                continue;
            }
        }
        let Some(entries) = ev_val.as_array() else {
            continue;
        };
        for entry in entries {
            let Some(list) = entry.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            for h in list {
                if let Some(map) = h.as_object() {
                    out.push(map);
                }
            }
        }
    }
    out
}

/// 查询当前钩子安装状态。
pub fn get_hook_status(
    settings_path: &Path,
    codex_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> HookStatus {
    let log_path = auto_export_log_path(user_data);
    let log_exists = log_path.is_file();
    let codex_installed = Some(is_codex_hook_installed_at(codex_path));

    let expected_cmd = build_hook_command(exec_path, user_data, current_platform());
    let mut installed = false;
    let mut python_hook_present = false;
    let mut needs_update = false;

    if let ReadSettingsResult::Ok(root) = read_settings_strict(settings_path) {
        if let Some(hooks) = root.get("hooks").and_then(Value::as_object) {
            let all_hooks = extract_hook_commands(hooks, None);
            python_hook_present = all_hooks.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(PY_MARKER))
            });

            let session_end_hooks = extract_hook_commands(hooks, Some("SessionEnd"));
            let our_hooks: Vec<_> = session_end_hooks
                .into_iter()
                .filter(|h| {
                    h.get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|c| c.contains(OUR_MARKER))
                })
                .collect();

            installed = !our_hooks.is_empty();
            if installed && is_packaged {
                needs_update = our_hooks.iter().any(|h| {
                    let cmd_ok = h
                        .get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|c| c == expected_cmd);
                    let timeout_ok = h
                        .get("timeout")
                        .and_then(Value::as_u64)
                        .is_some_and(|t| t == HOOK_TIMEOUT_SECS);
                    let is_async = h.get("async").and_then(Value::as_bool).unwrap_or(false);
                    !cmd_ok || !timeout_ok || is_async
                });
            }
        }
    }

    HookStatus {
        installed,
        python_hook_present,
        needs_update,
        log_path: log_path.to_string_lossy().into_owned(),
        log_exists,
        codex_installed,
    }
}

/// 备份既有 settings.json 并清理多余备份（保留最新 5 份）。
fn backup_settings_and_prune(real_target: &Path) -> CoreResult<()> {
    if !real_target.exists() {
        return Ok(());
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut bak = real_target.as_os_str().to_os_string();
    bak.push(format!(".bak-{ms}"));
    fs::copy(real_target, &bak)?;

    if let (Some(parent), Some(base)) = (
        real_target.parent(),
        real_target.file_name().and_then(|n| n.to_str()),
    ) {
        let prefix = format!("{base}.bak-");
        let mut backups: Vec<PathBuf> = fs::read_dir(parent)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|s| s.starts_with(&prefix))
            })
            .collect();
        backups.sort();
        if backups.len() > MAX_BACKUPS {
            let remove_count = backups.len() - MAX_BACKUPS;
            for old in backups.into_iter().take(remove_count) {
                let _ = fs::remove_file(old);
            }
        }
    }
    Ok(())
}

/// 保留符号链接目标与文件权限（默认 0o600）原子写入 settings.json。
fn atomic_write_settings(settings_path: &Path, root: &Map<String, Value>) -> CoreResult<()> {
    let real_target = if settings_path.exists() {
        fs::canonicalize(settings_path).unwrap_or_else(|_| settings_path.to_path_buf())
    } else {
        settings_path.to_path_buf()
    };

    if let Some(parent) = real_target.parent() {
        fs::create_dir_all(parent)?;
    }

    #[cfg(unix)]
    let mode: u32 = {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(&real_target)
            .map(|m| m.permissions().mode() & 0o777)
            .unwrap_or(0o600)
    };

    backup_settings_and_prune(&real_target)?;

    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp = real_target.as_os_str().to_os_string();
    tmp.push(format!(".{}.{}.{}.tmp", std::process::id(), ms, seq));
    let tmp_path = PathBuf::from(tmp);

    let json = serde_json::to_string_pretty(&Value::Object(root.clone()))
        .map_err(|e| CoreError::Parse(e.to_string()))?;
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(json.as_bytes())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(mode));
    }

    fs::rename(&tmp_path, &real_target)?;
    Ok(())
}

fn strip_marker_from_entries(entries: &mut Vec<Value>, marker: &str) {
    entries.retain_mut(|entry| {
        let Some(hooks) = entry.get_mut("hooks").and_then(Value::as_array_mut) else {
            return true;
        };
        hooks.retain(|h| {
            !h.get("command")
                .and_then(Value::as_str)
                .is_some_and(|c| c.contains(marker))
        });
        !hooks.is_empty()
    });
}

/// 串行安装或升级 Claude Code SessionEnd 自动导出钩子。
pub async fn install_hook(
    settings_path: &Path,
    codex_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
    replace_python: bool,
) -> CoreResult<HookStatus> {
    if !is_packaged {
        return Err(CoreError::InvalidInput(
            "仅打包版应用支持安装自动导出钩子，请先完成打包构建".into(),
        ));
    }
    let _guard = HOOK_OP_MUTEX.lock().await;

    let mut root = match read_settings_strict(settings_path) {
        ReadSettingsResult::Absent => Map::new(),
        ReadSettingsResult::Ok(m) => m,
        ReadSettingsResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| CoreError::Parse("settings.json 的 hooks 字段不是对象".into()))?;

    if replace_python {
        for val in hooks.values_mut() {
            if let Some(arr) = val.as_array_mut() {
                strip_marker_from_entries(arr, PY_MARKER);
            }
        }
    }

    let session_end = hooks
        .entry("SessionEnd")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| CoreError::Parse("SessionEnd 字段不是数组".into()))?;

    strip_marker_from_entries(session_end, OUR_MARKER);

    let cmd = build_hook_command(exec_path, user_data, current_platform());
    session_end.push(json!({
        "matcher": "",
        "hooks": [{
            "type": "command",
            "command": cmd,
            "timeout": HOOK_TIMEOUT_SECS
        }]
    }));

    atomic_write_settings(settings_path, &root)?;
    Ok(get_hook_status(
        settings_path,
        codex_path,
        exec_path,
        user_data,
        is_packaged,
    ))
}

/// 串行卸载所有携带 `--export-stdin` 标记的我方钩子。
pub async fn uninstall_hook(
    settings_path: &Path,
    codex_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> CoreResult<HookStatus> {
    let _guard = HOOK_OP_MUTEX.lock().await;
    let mut root = match read_settings_strict(settings_path) {
        ReadSettingsResult::Absent => {
            return Ok(get_hook_status(
                settings_path,
                codex_path,
                exec_path,
                user_data,
                is_packaged,
            ));
        }
        ReadSettingsResult::Ok(m) => m,
        ReadSettingsResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for val in hooks.values_mut() {
            if let Some(arr) = val.as_array_mut() {
                strip_marker_from_entries(arr, OUR_MARKER);
            }
        }
    }

    atomic_write_settings(settings_path, &root)?;
    Ok(get_hook_status(
        settings_path,
        codex_path,
        exec_path,
        user_data,
        is_packaged,
    ))
}

/// 启动时清理 ~/.claude 目录下超过 1 小时的原子写临时残骸。
pub fn prune_stale_tmp(settings_path: &Path) {
    let real_target = if settings_path.exists() {
        fs::canonicalize(settings_path).unwrap_or_else(|_| settings_path.to_path_buf())
    } else {
        settings_path.to_path_buf()
    };
    let (Some(parent), Some(base)) = (
        real_target.parent(),
        real_target.file_name().and_then(|n| n.to_str()),
    ) else {
        return;
    };
    let prefix = format!("{base}.");
    let now = SystemTime::now();
    if let Ok(rd) = fs::read_dir(parent) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix) && name.ends_with(".tmp") {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(mtime) = meta.modified() {
                        if now.duration_since(mtime).unwrap_or(Duration::ZERO)
                            > Duration::from_secs(TMP_STALE_SECS)
                        {
                            let _ = fs::remove_file(entry.path());
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn installs_detects_and_uninstalls_without_touching_corrupt_json() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let codex = dir.path().join("config.toml");
        let exec = PathBuf::from("/Applications/ChatArk.app/Contents/MacOS/chatark");
        let ud = dir.path().join("userdata");

        // 损坏文件必须拒写
        fs::write(&settings, "{not json").unwrap();
        assert!(install_hook(&settings, &codex, &exec, &ud, true, false)
            .await
            .is_err());

        // 正常安装与卸载
        fs::remove_file(&settings).unwrap();
        let st = install_hook(&settings, &codex, &exec, &ud, true, false)
            .await
            .unwrap();
        assert!(st.installed);
        assert!(!st.needs_update);

        let st2 = uninstall_hook(&settings, &codex, &exec, &ud, true)
            .await
            .unwrap();
        assert!(!st2.installed);
    }
}
