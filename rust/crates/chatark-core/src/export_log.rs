//! 自动导出诊断日志（<userData>/logs/auto-export.log）：单行 k=v + 1 MiB 轮转。

use chrono::Local;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

pub const MAX_LOG_BYTES: u64 = 1_048_576;

/// 当日志文件超过 1 MiB 时轮转为 `.1`（静默忽略任何失败）。
pub fn rotate_if_large(log_path: &Path) {
    if let Ok(meta) = fs::metadata(log_path) {
        if meta.len() > MAX_LOG_BYTES {
            let mut backup = log_path.as_os_str().to_os_string();
            backup.push(".1");
            let _ = fs::rename(log_path, backup);
        }
    }
}

/// 按原 export-log.ts 规则转义单值：空串或含空白/`=`/`"`/`\` 则加双引号并转义。
pub fn format_kv_value(val: &str) -> String {
    let needs_quote = val.is_empty()
        || val
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '=' | '"' | '\\'));
    if !needs_quote {
        return val.to_string();
    }
    let mut out = String::with_capacity(val.len() + 2);
    out.push('"');
    for ch in val.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// 构造单行诊断日志文本（不含末尾换行）。
pub fn format_log_line(fields: &[(&str, String)]) -> String {
    let ts = Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
    let pid = std::process::id();
    let mut parts = Vec::with_capacity(fields.len() + 2);
    parts.push(format!("ts={ts}"));
    parts.push(format!("pid={pid}"));
    for (k, v) in fields {
        parts.push(format!("{k}={}", format_kv_value(v)));
    }
    parts.join(" ")
}

/// 追加一行诊断日志到指定文件；所有失败静默吞掉，绝不影响主流程。
pub fn append_log(log_path: &Path, fields: &[(&str, String)]) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let line = format_log_line(fields);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(f, "{line}");
    }
}
