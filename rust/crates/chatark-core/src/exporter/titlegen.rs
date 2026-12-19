//! LLM 主题标题生成：经 stdin 隔离调用本机 claude CLI，带环境白名单、64KB 熔断与 30 分钟认证冷却。

use crate::app_paths::{cooldown_file_path, current_platform, home_dir, resolve_user_data_dir};
use crate::exporter::textutil;
use crate::exporter::titlegen_env::{
    classify_failure, claude_args, quote_for_cmd, sanitize_env_for_claude, FailureKind,
};
use crate::exporter::types::EventData;
use crate::fs::paths::sanitize_title_for_dir;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

pub const MAX_TITLE_LEN: usize = 12;
pub const MAX_DIR_TITLE_LEN: usize = 16;
pub const SINGLE_BUDGET: usize = 6000;
pub const BATCH_BUDGET: usize = 1500;
pub const BATCH_SIZE: usize = 12;
const COOLDOWN_MS: i64 = 30 * 60 * 1000;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const EMPTY_MCP_INLINE: &str = r#"{"mcpServers":{}}"#;

#[derive(Debug, Clone)]
pub struct TitleSource {
    pub cwd: String,
    pub text: String,
    pub existing_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CooldownData {
    reason: String,
    until: i64,
}

static COOLDOWN_MEMO: Lazy<Mutex<Option<(PathBuf, i64)>>> = Lazy::new(|| Mutex::new(None));

static POLLUTION_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(Analyze this conversation|Below is a conversation log|Below is a conversation|Please analyze|Analyze the|你是对话标题生成器|你是\s*(?:Antigravity|Codex|Claude)?\s*会话标题编辑器|为下面\s*\d+\s*个对话各生成)")
        .expect("valid pollution regex")
});

static CODE_FENCE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?s)```.*?```").expect("valid fence regex"));
static TRAILING_PUNCT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[。，、！？；：.,!?;:]+$").expect("valid punct regex"));
static TRAILING_OPEN_PAREN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[（\[「『《(\[\{]+$").expect("valid open paren regex"));
static BATCH_FALLBACK_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"\{\s*"index"\s*:\s*(\d+)\s*,\s*"title"\s*:\s*"((?:\\.|[^"\\])*)"\s*\}"#)
        .expect("valid batch fallback regex")
});

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn is_polluted_prompt(text: &str) -> bool {
    POLLUTION_RE.is_match(text.trim())
}

pub fn is_fallback_allowed(title: Option<&str>) -> bool {
    let t = title.unwrap_or("").trim();
    t.is_empty() || t == "未命名会话" || is_polluted_prompt(t)
}

pub fn is_cooling_down_at(user_data: &Path) -> bool {
    let p = cooldown_file_path(user_data);
    let now = now_ms();
    if let Ok(guard) = COOLDOWN_MEMO.lock() {
        if let Some((ref memo_p, until)) = *guard {
            if memo_p == &p && until > now {
                return true;
            }
        }
    }
    let Ok(raw) = fs::read_to_string(&p) else {
        return false;
    };
    let Ok(data) = serde_json::from_str::<CooldownData>(&raw) else {
        return false;
    };
    if data.until <= now {
        return false;
    }
    if let Ok(mut guard) = COOLDOWN_MEMO.lock() {
        *guard = Some((p, data.until));
    }
    true
}

pub fn is_cooling_down() -> bool {
    is_cooling_down_at(&resolve_user_data_dir())
}

pub fn mark_cooling_down_at(user_data: &Path, reason: &str, ttl_ms: i64) {
    let p = cooldown_file_path(user_data);
    let until = now_ms() + ttl_ms;
    if let Ok(mut guard) = COOLDOWN_MEMO.lock() {
        *guard = Some((p.clone(), until));
    }
    let tmp = user_data.join(format!("titlegen-cooldown.json.{}.tmp", std::process::id()));
    let _ = fs::create_dir_all(user_data);
    let payload = CooldownData {
        reason: reason.to_string(),
        until,
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, &p);
        }
    }
}

fn is_executable_file(p: &Path) -> bool {
    let Ok(meta) = fs::metadata(p) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 定位本机 claude CLI（CHATARK_CLAUDE_BIN 显式覆盖权威优先）。
pub fn find_claude_bin() -> Option<PathBuf> {
    if let Ok(override_path) = std::env::var("CHATARK_CLAUDE_BIN") {
        let p = PathBuf::from(&override_path);
        return if is_executable_file(&p) {
            Some(p)
        } else {
            None
        };
    }

    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd", "claude"]
    } else {
        &["claude"]
    };

    let mut search_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    search_dirs.push(home_dir().join(".local").join("bin"));
    search_dirs.push(PathBuf::from("/opt/homebrew/bin"));
    search_dirs.push(PathBuf::from("/usr/local/bin"));

    for d in search_dirs {
        for name in names {
            let cand = d.join(name);
            if is_executable_file(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

fn empty_mcp_config_arg(user_data: &Path) -> String {
    if !cfg!(windows) {
        return EMPTY_MCP_INLINE.to_string();
    }
    let p = user_data.join("mcp-empty.json");
    if !p.exists() {
        let _ = fs::create_dir_all(user_data);
        let _ = fs::write(&p, EMPTY_MCP_INLINE);
    }
    p.to_string_lossy().into_owned()
}

fn needs_cmd_shell(bin: &Path) -> bool {
    cfg!(windows)
        && bin
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

struct ClaudeRunResult {
    stdout: String,
    stderr: String,
    failed: bool,
    killed: bool,
    overflow: bool,
}

async fn read_capped<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    limit: usize,
) -> (String, bool) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut overflow = false;
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                if buf.len() + n > limit {
                    let take = limit.saturating_sub(buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                    overflow = true;
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(_) => break,
        }
    }
    (String::from_utf8_lossy(&buf).into_owned(), overflow)
}

async fn run_claude(bin: &Path, prompt: &str, timeout_ms: u64, user_data: &Path) -> Option<String> {
    let use_shell = needs_cmd_shell(bin);
    let mcp_cfg = empty_mcp_config_arg(user_data);
    let raw_args = claude_args(&mcp_cfg, Some(""), use_shell);

    let env_map: HashMap<String, String> = std::env::vars().collect();
    let clean_env = sanitize_env_for_claude(&env_map, current_platform());

    let mut cmd = if use_shell {
        let mut c = Command::new("cmd.exe");
        let joined = std::iter::once(quote_for_cmd(&bin.to_string_lossy()))
            .chain(raw_args.into_iter().map(|a| {
                if a.chars().any(char::is_whitespace) {
                    quote_for_cmd(&a)
                } else {
                    a
                }
            }))
            .collect::<Vec<_>>()
            .join(" ");
        c.arg("/C").arg(joined);
        c
    } else {
        let mut c = Command::new(bin);
        c.args(&raw_args);
        c
    };

    cmd.current_dir(std::env::temp_dir())
        .env_clear()
        .envs(&clean_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return None,
    };

    if let Some(mut stdin) = child.stdin.take() {
        let prompt_bytes = prompt.as_bytes().to_vec();
        tokio::spawn(async move {
            let _ = stdin.write_all(&prompt_bytes).await;
            let _ = stdin.shutdown().await;
        });
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let read_fut = async move {
        let out_handle = tokio::spawn(async move {
            match stdout_pipe {
                Some(r) => read_capped(r, MAX_OUTPUT_BYTES).await,
                None => (String::new(), false),
            }
        });
        let err_handle = tokio::spawn(async move {
            match stderr_pipe {
                Some(r) => read_capped(r, MAX_OUTPUT_BYTES).await,
                None => (String::new(), false),
            }
        });
        let status = child.wait().await.ok();
        let (stdout, ov1) = out_handle.await.unwrap_or_default();
        let (stderr, ov2) = err_handle.await.unwrap_or_default();
        let overflow = ov1 || ov2 || (stdout.len() + stderr.len() > MAX_OUTPUT_BYTES);
        let code_ok = status.is_some_and(|s| s.success());
        ClaudeRunResult {
            stdout,
            stderr,
            failed: !code_ok || overflow,
            killed: false,
            overflow,
        }
    };

    let res = match tokio::time::timeout(Duration::from_millis(timeout_ms), read_fut).await {
        Ok(r) => r,
        Err(_) => ClaudeRunResult {
            stdout: String::new(),
            stderr: String::new(),
            failed: true,
            killed: true,
            overflow: false,
        },
    };

    let kind = if res.overflow {
        Some(FailureKind::Other)
    } else {
        classify_failure(&res.stdout, &res.stderr, res.killed)
    };
    if kind == Some(FailureKind::Auth) {
        mark_cooling_down_at(user_data, "auth", COOLDOWN_MS);
        return None;
    }
    if res.failed {
        None
    } else {
        Some(res.stdout)
    }
}

fn trim_trailing_open_paren(s: &str) -> String {
    TRAILING_OPEN_PAREN_RE.replace(s, "").into_owned()
}

pub fn clean_title(raw: &str, max_len: usize) -> Option<String> {
    let no_fence = CODE_FENCE_RE.replace_all(raw, " ");
    let no_quotes: String = no_fence
        .chars()
        .filter(|c| !matches!(c, '"' | '\'' | '`'))
        .collect();
    let collapsed = textutil::collapse(&no_quotes);
    let stripped = TRAILING_PUNCT_RE.replace(&collapsed, "").into_owned();
    if stripped.is_empty() {
        return None;
    }
    let s = sanitize_title_for_dir(&textutil::clean_inline(&stripped));
    if s == "未命名会话" {
        None
    } else {
        let cut = textutil::slice_codepoints(&s, max_len);
        let trimmed = trim_trailing_open_paren(&cut);
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }
}

pub fn fallback_title(src: &TitleSource) -> String {
    let existing = textutil::clean_inline(src.existing_title.as_deref().unwrap_or(""));
    if !existing.is_empty() && existing != "未命名会话" && !is_polluted_prompt(&existing) {
        return textutil::slice_codepoints(&sanitize_title_for_dir(&existing), MAX_TITLE_LEN);
    }
    let segs: Vec<&str> = src
        .cwd
        .trim_end_matches(['/', '\\'])
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let start = segs.len().saturating_sub(2);
    for name in segs[start..].iter().rev() {
        if *name != "~" && *name != "." {
            let cut = textutil::slice_codepoints(&sanitize_title_for_dir(name), MAX_DIR_TITLE_LEN);
            let trimmed = trim_trailing_open_paren(&cut);
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    "未命名会话".to_string()
}

pub async fn generate_title(src: &TitleSource, user_data: &Path) -> Option<String> {
    if is_cooling_down_at(user_data) {
        return None;
    }
    let bin = find_claude_bin()?;
    let cwd_display = if src.cwd.is_empty() {
        "(未知)"
    } else {
        &src.cwd
    };
    let sample = textutil::slice_codepoints(&src.text, SINGLE_BUDGET);
    let prompt = format!(
        "你是对话标题生成器。根据下面的项目路径与对话内容，用中文生成一个不超过 12 个字的主题标题。\n\
         规则：只输出标题本身，不要引号、标点、解释、编号。\n\
         项目路径: {cwd_display}\n\
         对话内容:\n\
         {sample}"
    );
    let out = run_claude(&bin, &prompt, 15_000, user_data).await?;
    clean_title(&out, MAX_TITLE_LEN)
}

pub fn parse_batch_json(raw: Option<&str>) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    let Some(r) = raw else {
        return out;
    };
    let text = r.replace("```json", "").replace("```", "");
    let trimmed = text.trim();
    if let (Some(first), Some(last)) = (trimmed.find('['), trimmed.rfind(']')) {
        if last > first {
            if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&trimmed[first..=last]) {
                for item in arr {
                    if let Some(obj) = item.as_object() {
                        if let (Some(idx), Some(title)) = (
                            obj.get("index").and_then(Value::as_u64),
                            obj.get("title").and_then(Value::as_str),
                        ) {
                            out.insert(idx as usize, title.to_string());
                        }
                    }
                }
                return out;
            }
        }
    }
    for cap in BATCH_FALLBACK_RE.captures_iter(trimmed) {
        if let (Some(i_m), Some(t_m)) = (cap.get(1), cap.get(2)) {
            if let Ok(idx) = i_m.as_str().parse::<usize>() {
                let title = t_m.as_str().replace("\\\"", "\"").replace("\\\\", "\\");
                if !title.is_empty() {
                    out.insert(idx, title);
                }
            }
        }
    }
    out
}

pub async fn generate_titles(
    items: &[TitleSource],
    batch_size: usize,
    user_data: &Path,
) -> Vec<Option<String>> {
    let mut out = vec![None; items.len()];
    if items.is_empty() || is_cooling_down_at(user_data) {
        return out;
    }
    let Some(bin) = find_claude_bin() else {
        return out;
    };
    let step = batch_size.max(1);
    for start in (0..items.len()).step_by(step) {
        let end = (start + step).min(items.len());
        let chunk = &items[start..end];
        let payload: Vec<Value> = chunk
            .iter()
            .enumerate()
            .map(|(k, it)| {
                json!({
                    "index": start + k,
                    "cwd": it.cwd,
                    "content": textutil::slice_codepoints(&it.text, BATCH_BUDGET)
                })
            })
            .collect();
        let prompt = format!(
            "为下面 {} 个对话各生成一个中文主题标题（每个不超过 12 个字，不要引号/标点/解释）。\n\
             只输出一个 JSON 数组，形如 [{{\"index\":0,\"title\":\"...\"}} ,...]，共 {} 项，不要其他文字：\n\
             {}",
            chunk.len(),
            chunk.len(),
            serde_json::to_string(&payload).unwrap_or_default()
        );
        let raw = run_claude(&bin, &prompt, 20_000, user_data).await;
        let parsed = parse_batch_json(raw.as_deref());
        for (idx, title) in parsed {
            if idx >= start && idx < end {
                if let Some(c) = clean_title(&title, MAX_TITLE_LEN) {
                    out[idx] = Some(c);
                }
            }
        }
    }
    out
}

pub fn sample_event_text(events: &[EventData], max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    for e in events {
        if e.text.trim().is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
            count += 1;
        }
        for ch in e.text.chars() {
            if count >= max_chars {
                return out;
            }
            out.push(ch);
            count += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_internal_title_editor_prompts_as_polluted() {
        assert!(is_polluted_prompt(
            "你是 Antigravity 会话标题编辑器。只依据输入 JSON 返回 JSON，不调用任何工具。"
        ));
        assert!(is_polluted_prompt(
            "你是对话标题生成器。根据下面内容生成标题"
        ));
        assert!(!is_polluted_prompt("帮我检查三端自动导出钩子的生效状态"));
    }
}
