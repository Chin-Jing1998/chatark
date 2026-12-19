//! 三端自动导出钩子安装、升级检测与卸载：
//! - Claude Code: ~/.claude/settings.json（Stop + SessionEnd）
//! - Codex: ~/.codex/hooks.json（Stop + SessionEnd）
//! - Antigravity (AGY): ~/.gemini/config/hooks.json（Stop）
//!
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::app_paths::{auto_export_log_path, current_platform, home_dir};
use crate::error::{CoreError, CoreResult};
use crate::project_export::{
    AGY_PROJECT_ARCHIVE_DIR, CODEX_PROJECT_ARCHIVE_DIR, PROJECT_ARCHIVE_DIR,
};
use chatark_shared::{AgentHookStatus, HookStatus, HookTarget, SourceClient};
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
pub const CLAUDE_PROJECT_EXPORT_MARKER: &str = "claude-project-export";
pub const CODEX_EXPORT_MARKER: &str = "codex-project-export";
pub const AGY_HOOK_KEY: &str = "chatark-auto-export";
pub const HOOK_TIMEOUT_SECS: u64 = 10;
pub const CODEX_SESSION_END_TIMEOUT_SECS: u64 = 3;
const MAX_BACKUPS: usize = 5;
const TMP_STALE_SECS: u64 = 3600;

static HOOK_OP_MUTEX: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));
static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct HookPaths {
    pub claude_settings: PathBuf,
    pub codex_hooks: PathBuf,
    pub codex_config: PathBuf,
    pub agy_hooks: PathBuf,
}

impl HookPaths {
    pub fn default_paths() -> Self {
        Self {
            claude_settings: claude_settings_path(),
            codex_hooks: codex_hooks_path(),
            codex_config: codex_config_path(),
            agy_hooks: agy_hooks_path(),
        }
    }
}

pub fn claude_settings_path() -> PathBuf {
    home_dir().join(".claude").join("settings.json")
}

pub fn codex_hooks_path() -> PathBuf {
    home_dir().join(".codex").join("hooks.json")
}

pub fn codex_config_path() -> PathBuf {
    home_dir().join(".codex").join("config.toml")
}

pub fn agy_hooks_path() -> PathBuf {
    home_dir().join(".gemini").join("config").join("hooks.json")
}

/// Unix 双引号内参数转义。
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

/// 构造指定 Agent 与平台对应的原生 Rust 钩子命令。
pub fn build_hook_command_for(
    exec_path: &Path,
    user_data: &Path,
    platform: &str,
    agent: SourceClient,
) -> String {
    let exec_str = exec_path.to_string_lossy();
    let ud_str = user_data.to_string_lossy();
    let agent_str = agent.as_str();
    if platform == "win32" {
        format!("\"{exec_str}\" --export-stdin --agent {agent_str} --user-data \"{ud_str}\"")
    } else {
        format!(
            "if [ -n \"$CHATARK_TITLEGEN\" ]; then printf '{{}}\\n'; else \"{}\" --export-stdin --agent {} --user-data \"{}\"; fi",
            escape_unix_dq(&exec_str),
            agent_str,
            escape_unix_dq(&ud_str)
        )
    }
}

/// 向后兼容旧签名：默认生成 Claude Code 钩子命令。
pub fn build_hook_command(exec_path: &Path, user_data: &Path, platform: &str) -> String {
    build_hook_command_for(exec_path, user_data, platform, SourceClient::Claude)
}

/// 只读检查旧版 ~/.codex/config.toml 是否残留 SessionEnd 导出钩子。
pub fn is_codex_legacy_config_installed_at(config_path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(config_path) else {
        return false;
    };
    raw.contains("[[hooks.SessionEnd]]")
        && (raw.contains(OUR_MARKER) || raw.contains(CODEX_EXPORT_MARKER))
}

enum ReadJsonResult {
    Absent,
    Ok(Map<String, Value>),
    Corrupt(String),
}

fn read_json_strict(path: &Path, label: &str) -> ReadJsonResult {
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(map)) => ReadJsonResult::Ok(map),
            Ok(_) => ReadJsonResult::Corrupt(format!("{label} 根节点不是 JSON 对象")),
            Err(e) => ReadJsonResult::Corrupt(format!("{label} 解析失败: {e}")),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => ReadJsonResult::Absent,
        Err(e) => ReadJsonResult::Corrupt(format!("无法读取 {label}: {e}")),
    }
}

fn extract_grouped_hook_commands<'a>(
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

fn event_has_exact_hook(
    hooks_obj: &Map<String, Value>,
    event: &str,
    expected_cmd: &str,
    expected_timeout: u64,
) -> (bool, bool) {
    let list = extract_grouped_hook_commands(hooks_obj, Some(event));
    let ours: Vec<_> = list
        .into_iter()
        .filter(|h| {
            h.get("command")
                .and_then(Value::as_str)
                .is_some_and(|c| c.contains(OUR_MARKER))
        })
        .collect();
    if ours.is_empty() {
        return (false, false);
    }
    let all_exact = ours.iter().all(|h| {
        let cmd_ok = h
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|c| c == expected_cmd);
        let timeout_ok = h
            .get("timeout")
            .and_then(Value::as_u64)
            .is_some_and(|t| t == expected_timeout);
        let is_async = h.get("async").and_then(Value::as_bool).unwrap_or(false);
        cmd_ok && timeout_ok && !is_async
    });
    (true, all_exact)
}

fn inspect_claude_status(
    settings_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> (AgentHookStatus, bool) {
    let expected_cmd = build_hook_command_for(
        exec_path,
        user_data,
        current_platform(),
        SourceClient::Claude,
    );
    let mut installed = false;
    let mut needs_update = false;
    let mut python_hook_present = false;

    if let ReadJsonResult::Ok(root) = read_json_strict(settings_path, "settings.json") {
        if let Some(hooks) = root.get("hooks").and_then(Value::as_object) {
            let all_hooks = extract_grouped_hook_commands(hooks, None);
            python_hook_present = all_hooks.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(PY_MARKER))
            });
            let has_legacy_project_hook = all_hooks.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(CLAUDE_PROJECT_EXPORT_MARKER))
            });

            let (stop_present, stop_exact) =
                event_has_exact_hook(hooks, "Stop", &expected_cmd, HOOK_TIMEOUT_SECS);
            let (end_present, end_exact) =
                event_has_exact_hook(hooks, "SessionEnd", &expected_cmd, HOOK_TIMEOUT_SECS);

            installed = stop_present || end_present || has_legacy_project_hook;
            if installed && is_packaged {
                needs_update = !(stop_present && stop_exact && end_present && end_exact)
                    || has_legacy_project_hook;
            }
        }
    }

    (
        AgentHookStatus {
            installed,
            needs_update,
            config_path: settings_path.to_string_lossy().into_owned(),
            events: vec!["Stop".into(), "SessionEnd".into()],
            archive_dir: PROJECT_ARCHIVE_DIR.into(),
            requires_trust_hint: false,
        },
        python_hook_present,
    )
}

fn inspect_codex_status(
    codex_hooks_path: &Path,
    codex_config_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> AgentHookStatus {
    let expected_cmd = build_hook_command_for(
        exec_path,
        user_data,
        current_platform(),
        SourceClient::Codex,
    );
    let mut installed = false;
    let mut needs_update = false;

    if let ReadJsonResult::Ok(root) = read_json_strict(codex_hooks_path, "hooks.json") {
        if let Some(hooks) = root.get("hooks").and_then(Value::as_object) {
            let all_hooks = extract_grouped_hook_commands(hooks, None);
            let has_legacy = all_hooks.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(CODEX_EXPORT_MARKER))
            });
            let (stop_present, stop_exact) =
                event_has_exact_hook(hooks, "Stop", &expected_cmd, HOOK_TIMEOUT_SECS);
            let (end_present, end_exact) = event_has_exact_hook(
                hooks,
                "SessionEnd",
                &expected_cmd,
                CODEX_SESSION_END_TIMEOUT_SECS,
            );
            installed = stop_present || end_present || has_legacy;
            if installed && is_packaged {
                needs_update =
                    !(stop_present && stop_exact && end_present && end_exact) || has_legacy;
            }
        }
    }

    if !installed && is_codex_legacy_config_installed_at(codex_config_path) {
        installed = true;
        needs_update = is_packaged;
    }

    AgentHookStatus {
        installed,
        needs_update,
        config_path: codex_hooks_path.to_string_lossy().into_owned(),
        events: vec!["Stop".into(), "SessionEnd".into()],
        archive_dir: CODEX_PROJECT_ARCHIVE_DIR.into(),
        requires_trust_hint: true,
    }
}

fn inspect_agy_status(
    agy_hooks_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> AgentHookStatus {
    let expected_cmd =
        build_hook_command_for(exec_path, user_data, current_platform(), SourceClient::Agy);
    let mut installed = false;
    let mut needs_update = false;

    if let ReadJsonResult::Ok(root) = read_json_strict(agy_hooks_path, "hooks.json") {
        if let Some(entry) = root.get(AGY_HOOK_KEY).and_then(Value::as_object) {
            let enabled = entry
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if let Some(stop_arr) = entry.get("Stop").and_then(Value::as_array) {
                let ours: Vec<_> = stop_arr
                    .iter()
                    .filter_map(Value::as_object)
                    .filter(|h| {
                        h.get("command")
                            .and_then(Value::as_str)
                            .is_some_and(|c| c.contains(OUR_MARKER))
                    })
                    .collect();
                if enabled && !ours.is_empty() {
                    installed = true;
                    if is_packaged {
                        needs_update = ours.iter().any(|h| {
                            let cmd_ok = h
                                .get("command")
                                .and_then(Value::as_str)
                                .is_some_and(|c| c == expected_cmd);
                            let timeout_ok = h
                                .get("timeout")
                                .and_then(Value::as_u64)
                                .is_some_and(|t| t == HOOK_TIMEOUT_SECS);
                            !cmd_ok || !timeout_ok
                        });
                    }
                }
            }
        }
    }

    AgentHookStatus {
        installed,
        needs_update,
        config_path: agy_hooks_path.to_string_lossy().into_owned(),
        events: vec!["Stop".into()],
        archive_dir: AGY_PROJECT_ARCHIVE_DIR.into(),
        requires_trust_hint: false,
    }
}

/// 查询三端自动导出钩子状态。
pub fn get_hook_status_all(
    paths: &HookPaths,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> HookStatus {
    let log_path = auto_export_log_path(user_data);
    let log_exists = log_path.is_file();

    let (claude, python_hook_present) =
        inspect_claude_status(&paths.claude_settings, exec_path, user_data, is_packaged);
    let codex = inspect_codex_status(
        &paths.codex_hooks,
        &paths.codex_config,
        exec_path,
        user_data,
        is_packaged,
    );
    let agy = inspect_agy_status(&paths.agy_hooks, exec_path, user_data, is_packaged);

    let installed = claude.installed || codex.installed || agy.installed;
    let needs_update = claude.needs_update || codex.needs_update || agy.needs_update;

    HookStatus {
        installed,
        python_hook_present,
        needs_update,
        log_path: log_path.to_string_lossy().into_owned(),
        log_exists,
        codex_installed: Some(codex.installed),
        claude,
        codex,
        agy,
    }
}

/// 向后兼容旧签名。
pub fn get_hook_status(
    settings_path: &Path,
    codex_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> HookStatus {
    let paths = HookPaths {
        claude_settings: settings_path.to_path_buf(),
        codex_hooks: codex_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("hooks.json"),
        codex_config: codex_path.to_path_buf(),
        agy_hooks: agy_hooks_path(),
    };
    get_hook_status_all(&paths, exec_path, user_data, is_packaged)
}

/// 备份既有配置文件并清理多余备份（保留最新 5 份）。
fn backup_file_and_prune(real_target: &Path) -> CoreResult<()> {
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

/// 保留符号链接目标与文件权限（默认 0o600）原子写入 JSON 配置文件。
fn atomic_write_json(target_path: &Path, root: &Map<String, Value>) -> CoreResult<()> {
    let real_target = if target_path.exists() {
        fs::canonicalize(target_path).unwrap_or_else(|_| target_path.to_path_buf())
    } else {
        target_path.to_path_buf()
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

    backup_file_and_prune(&real_target)?;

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

fn strip_marker_from_grouped_entries(entries: &mut Vec<Value>, marker: &str) {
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

fn install_claude_hook_inner(
    settings_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    replace_python: bool,
) -> CoreResult<()> {
    let mut root = match read_json_strict(settings_path, "Claude settings.json") {
        ReadJsonResult::Absent => Map::new(),
        ReadJsonResult::Ok(m) => m,
        ReadJsonResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| CoreError::Parse("settings.json 的 hooks 字段不是对象".into()))?;

    for val in hooks.values_mut() {
        if let Some(arr) = val.as_array_mut() {
            if replace_python {
                strip_marker_from_grouped_entries(arr, PY_MARKER);
            }
            strip_marker_from_grouped_entries(arr, CLAUDE_PROJECT_EXPORT_MARKER);
        }
    }

    let cmd = build_hook_command_for(
        exec_path,
        user_data,
        current_platform(),
        SourceClient::Claude,
    );
    for event_name in ["Stop", "SessionEnd"] {
        let arr = hooks
            .entry(event_name)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| CoreError::Parse(format!("Claude {event_name} 字段不是数组")))?;
        strip_marker_from_grouped_entries(arr, OUR_MARKER);
        arr.push(json!({
            "matcher": "",
            "hooks": [{
                "type": "command",
                "command": cmd,
                "timeout": HOOK_TIMEOUT_SECS
            }]
        }));
    }

    atomic_write_json(settings_path, &root)
}

fn uninstall_claude_hook_inner(settings_path: &Path) -> CoreResult<()> {
    let mut root = match read_json_strict(settings_path, "Claude settings.json") {
        ReadJsonResult::Absent => return Ok(()),
        ReadJsonResult::Ok(m) => m,
        ReadJsonResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for val in hooks.values_mut() {
            if let Some(arr) = val.as_array_mut() {
                strip_marker_from_grouped_entries(arr, OUR_MARKER);
                strip_marker_from_grouped_entries(arr, CLAUDE_PROJECT_EXPORT_MARKER);
            }
        }
    }

    atomic_write_json(settings_path, &root)
}

fn install_codex_hook_inner(
    codex_hooks_path: &Path,
    exec_path: &Path,
    user_data: &Path,
) -> CoreResult<()> {
    let mut root = match read_json_strict(codex_hooks_path, "Codex hooks.json") {
        ReadJsonResult::Absent => Map::new(),
        ReadJsonResult::Ok(m) => m,
        ReadJsonResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    let hooks = root
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| CoreError::Parse("Codex hooks.json 的 hooks 字段不是对象".into()))?;

    for val in hooks.values_mut() {
        if let Some(arr) = val.as_array_mut() {
            strip_marker_from_grouped_entries(arr, CODEX_EXPORT_MARKER);
        }
    }

    let cmd = build_hook_command_for(
        exec_path,
        user_data,
        current_platform(),
        SourceClient::Codex,
    );
    for (event_name, timeout_secs) in [
        ("Stop", HOOK_TIMEOUT_SECS),
        ("SessionEnd", CODEX_SESSION_END_TIMEOUT_SECS),
    ] {
        let arr = hooks
            .entry(event_name)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| CoreError::Parse(format!("Codex {event_name} 字段不是数组")))?;
        strip_marker_from_grouped_entries(arr, OUR_MARKER);
        arr.push(json!({
            "hooks": [{
                "type": "command",
                "command": cmd,
                "timeout": timeout_secs
            }]
        }));
    }

    atomic_write_json(codex_hooks_path, &root)
}

fn uninstall_codex_hook_inner(codex_hooks_path: &Path) -> CoreResult<()> {
    let mut root = match read_json_strict(codex_hooks_path, "Codex hooks.json") {
        ReadJsonResult::Absent => return Ok(()),
        ReadJsonResult::Ok(m) => m,
        ReadJsonResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for val in hooks.values_mut() {
            if let Some(arr) = val.as_array_mut() {
                strip_marker_from_grouped_entries(arr, OUR_MARKER);
                strip_marker_from_grouped_entries(arr, CODEX_EXPORT_MARKER);
            }
        }
    }

    atomic_write_json(codex_hooks_path, &root)
}

fn install_agy_hook_inner(
    agy_hooks_path: &Path,
    exec_path: &Path,
    user_data: &Path,
) -> CoreResult<()> {
    let mut root = match read_json_strict(agy_hooks_path, "Antigravity hooks.json") {
        ReadJsonResult::Absent => Map::new(),
        ReadJsonResult::Ok(m) => m,
        ReadJsonResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    let cmd = build_hook_command_for(exec_path, user_data, current_platform(), SourceClient::Agy);
    root.insert(
        AGY_HOOK_KEY.into(),
        json!({
            "enabled": true,
            "Stop": [{
                "type": "command",
                "command": cmd,
                "timeout": HOOK_TIMEOUT_SECS
            }]
        }),
    );

    atomic_write_json(agy_hooks_path, &root)
}

fn uninstall_agy_hook_inner(agy_hooks_path: &Path) -> CoreResult<()> {
    let mut root = match read_json_strict(agy_hooks_path, "Antigravity hooks.json") {
        ReadJsonResult::Absent => return Ok(()),
        ReadJsonResult::Ok(m) => m,
        ReadJsonResult::Corrupt(msg) => return Err(CoreError::Parse(msg)),
    };

    if root.remove(AGY_HOOK_KEY).is_some() {
        atomic_write_json(agy_hooks_path, &root)?;
    }
    Ok(())
}

/// 串行安装或升级指定端（或全部三端）的自动导出钩子。
pub async fn install_hooks(
    paths: &HookPaths,
    target: HookTarget,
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

    match target {
        HookTarget::All => {
            install_claude_hook_inner(
                &paths.claude_settings,
                exec_path,
                user_data,
                replace_python,
            )?;
            install_codex_hook_inner(&paths.codex_hooks, exec_path, user_data)?;
            install_agy_hook_inner(&paths.agy_hooks, exec_path, user_data)?;
        }
        HookTarget::Claude => {
            install_claude_hook_inner(
                &paths.claude_settings,
                exec_path,
                user_data,
                replace_python,
            )?;
        }
        HookTarget::Codex => {
            install_codex_hook_inner(&paths.codex_hooks, exec_path, user_data)?;
        }
        HookTarget::Agy => {
            install_agy_hook_inner(&paths.agy_hooks, exec_path, user_data)?;
        }
    }

    Ok(get_hook_status_all(
        paths,
        exec_path,
        user_data,
        is_packaged,
    ))
}

/// 串行卸载指定端（或全部三端）由 ChatArk 安装的自动导出钩子。
pub async fn uninstall_hooks(
    paths: &HookPaths,
    target: HookTarget,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> CoreResult<HookStatus> {
    let _guard = HOOK_OP_MUTEX.lock().await;

    match target {
        HookTarget::All => {
            uninstall_claude_hook_inner(&paths.claude_settings)?;
            uninstall_codex_hook_inner(&paths.codex_hooks)?;
            uninstall_agy_hook_inner(&paths.agy_hooks)?;
        }
        HookTarget::Claude => {
            uninstall_claude_hook_inner(&paths.claude_settings)?;
        }
        HookTarget::Codex => {
            uninstall_codex_hook_inner(&paths.codex_hooks)?;
        }
        HookTarget::Agy => {
            uninstall_agy_hook_inner(&paths.agy_hooks)?;
        }
    }

    Ok(get_hook_status_all(
        paths,
        exec_path,
        user_data,
        is_packaged,
    ))
}

/// 向后兼容旧签名：默认操作全部三端。
pub async fn install_hook(
    settings_path: &Path,
    codex_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
    replace_python: bool,
) -> CoreResult<HookStatus> {
    let paths = HookPaths {
        claude_settings: settings_path.to_path_buf(),
        codex_hooks: codex_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("hooks.json"),
        codex_config: codex_path.to_path_buf(),
        agy_hooks: agy_hooks_path(),
    };
    install_hooks(
        &paths,
        HookTarget::Claude,
        exec_path,
        user_data,
        is_packaged,
        replace_python,
    )
    .await
}

/// 向后兼容旧签名。
pub async fn uninstall_hook(
    settings_path: &Path,
    codex_path: &Path,
    exec_path: &Path,
    user_data: &Path,
    is_packaged: bool,
) -> CoreResult<HookStatus> {
    let paths = HookPaths {
        claude_settings: settings_path.to_path_buf(),
        codex_hooks: codex_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("hooks.json"),
        codex_config: codex_path.to_path_buf(),
        agy_hooks: agy_hooks_path(),
    };
    uninstall_hooks(
        &paths,
        HookTarget::Claude,
        exec_path,
        user_data,
        is_packaged,
    )
    .await
}

/// 启动时清理配置目录下超过 1 小时的原子写临时残骸。
pub fn prune_stale_tmp(target_path: &Path) {
    let real_target = if target_path.exists() {
        fs::canonicalize(target_path).unwrap_or_else(|_| target_path.to_path_buf())
    } else {
        target_path.to_path_buf()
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
    async fn installs_detects_and_uninstalls_all_three_agents_preserving_foreign_hooks() {
        let dir = tempfile::tempdir().unwrap();
        let paths = HookPaths {
            claude_settings: dir.path().join("claude/settings.json"),
            codex_hooks: dir.path().join("codex/hooks.json"),
            codex_config: dir.path().join("codex/config.toml"),
            agy_hooks: dir.path().join("gemini/config/hooks.json"),
        };
        let exec = PathBuf::from("/Applications/ChatArk.app/Contents/MacOS/chatark");
        let ud = dir.path().join("userdata");

        // 损坏文件必须拒写
        fs::create_dir_all(paths.claude_settings.parent().unwrap()).unwrap();
        fs::write(&paths.claude_settings, "{not json").unwrap();
        assert!(
            install_hooks(&paths, HookTarget::Claude, &exec, &ud, true, false)
                .await
                .is_err()
        );

        // 预置三端第三方钩子，确保安装/卸载不破坏任何既有条目
        fs::write(
            &paths.claude_settings,
            r#"{"hooks":{"Stop":[{"matcher":"*","hooks":[{"type":"command","command":"echo keep-claude"}]}]}}"#,
        )
        .unwrap();
        fs::create_dir_all(paths.codex_hooks.parent().unwrap()).unwrap();
        fs::write(
            &paths.codex_hooks,
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo keep-codex"}]}]}}"#,
        )
        .unwrap();
        fs::create_dir_all(paths.agy_hooks.parent().unwrap()).unwrap();
        fs::write(
            &paths.agy_hooks,
            r#"{"other-plugin":{"enabled":true,"Stop":[{"type":"command","command":"echo keep-agy"}]}}"#,
        )
        .unwrap();

        let st = install_hooks(&paths, HookTarget::All, &exec, &ud, true, false)
            .await
            .unwrap();
        assert!(st.claude.installed && !st.claude.needs_update);
        assert!(st.codex.installed && !st.codex.needs_update);
        assert!(st.agy.installed && !st.agy.needs_update);
        assert!(st.installed && !st.needs_update);

        // 第三方钩子完好无损
        assert!(fs::read_to_string(&paths.claude_settings)
            .unwrap()
            .contains("keep-claude"));
        assert!(fs::read_to_string(&paths.codex_hooks)
            .unwrap()
            .contains("keep-codex"));
        assert!(fs::read_to_string(&paths.agy_hooks)
            .unwrap()
            .contains("keep-agy"));

        // 单独卸载 Codex，不影响 Claude 与 AGY
        let st_mid = uninstall_hooks(&paths, HookTarget::Codex, &exec, &ud, true)
            .await
            .unwrap();
        assert!(st_mid.claude.installed);
        assert!(!st_mid.codex.installed);
        assert!(st_mid.agy.installed);

        // 全部卸载后三端均清空且第三方钩子仍在
        let st_end = uninstall_hooks(&paths, HookTarget::All, &exec, &ud, true)
            .await
            .unwrap();
        assert!(!st_end.claude.installed);
        assert!(!st_end.codex.installed);
        assert!(!st_end.agy.installed);
        assert!(!st_end.installed);
        assert!(fs::read_to_string(&paths.agy_hooks)
            .unwrap()
            .contains("keep-agy"));
    }
}
