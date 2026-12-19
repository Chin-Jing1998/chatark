//! titlegen 子进程环境白名单净化与参数构造（纯函数）。

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::{HashMap, HashSet};

pub const TITLEGEN_ENV_MARK: &str = "CHATARK_TITLEGEN";
const DISABLE_TRAFFIC_ENV: &str = "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC";

static ALLOW_EXACT: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    [
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "TMPDIR",
        "TERM",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NO_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "no_proxy",
        "all_proxy",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "NODE_EXTRA_CA_CERTS",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLOUD_ML_REGION",
    ]
    .into_iter()
    .collect()
});

const ALLOW_PREFIX: &[&str] = &["LC_", "ANTHROPIC_", "AWS_", "GOOGLE_"];

static ALLOW_WIN32: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    [
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "TEMP",
        "TMP",
        "PROGRAMDATA",
        "USERNAME",
    ]
    .into_iter()
    .collect()
});

static AUTH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)not logged in|please run /login|OAuth session expired|Failed to authenticate|Invalid API key|authentication_error")
        .expect("valid auth regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Auth,
    Timeout,
    Other,
}

/// 按白名单裁剪环境并强制注入 CHATARK_TITLEGEN=1 与关闭非必要流量标记。
pub fn sanitize_env_for_claude(
    env: &HashMap<String, String>,
    platform: &str,
) -> HashMap<String, String> {
    let is_win = platform == "win32";
    let mut out = HashMap::new();
    for (k, v) in env {
        let probe = if is_win { k.to_uppercase() } else { k.clone() };
        let allowed = ALLOW_EXACT.contains(probe.as_str())
            || ALLOW_PREFIX.iter().any(|p| probe.starts_with(p))
            || (is_win && ALLOW_WIN32.contains(probe.as_str()));
        if allowed {
            out.insert(k.clone(), v.clone());
        }
    }
    out.insert(TITLEGEN_ENV_MARK.into(), "1".into());
    out.insert(DISABLE_TRAFFIC_ENV.into(), "1".into());
    out
}

pub fn claude_args(
    mcp_config: &str,
    setting_sources: Option<&str>,
    via_shell: bool,
) -> Vec<String> {
    let empty_arg = if via_shell { "\"\"" } else { "" };
    let mut args = vec![
        "-p".to_string(),
        "--output-format".to_string(),
        "text".to_string(),
        "--model".to_string(),
        "haiku".to_string(),
        "--tools".to_string(),
        empty_arg.to_string(),
        "--strict-mcp-config".to_string(),
        "--mcp-config".to_string(),
        mcp_config.to_string(),
        "--no-session-persistence".to_string(),
    ];
    if let Some(ss) = setting_sources {
        args.push("--setting-sources".to_string());
        args.push(if ss.is_empty() {
            empty_arg.to_string()
        } else {
            ss.to_string()
        });
    }
    args
}

pub fn quote_for_cmd(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\\\""))
}

pub fn classify_failure(stdout: &str, stderr: &str, killed: bool) -> Option<FailureKind> {
    if killed {
        return Some(FailureKind::Timeout);
    }
    let merged = format!("{stdout}\n{stderr}");
    if AUTH_RE.is_match(&merged) {
        return Some(FailureKind::Auth);
    }
    if !merged.trim().is_empty() {
        Some(FailureKind::Other)
    } else {
        None
    }
}
