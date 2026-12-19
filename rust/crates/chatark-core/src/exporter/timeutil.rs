//! ISO 时间戳解析、本地时区格式化与北京时间 ISO 输出。

use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Asia::Shanghai;

/// 解析 ISO8601 时间戳；缺少时区尾缀时按 UTC 解析（与原 timeutil.ts 一致）。
pub fn parse_iso(raw: Option<&str>) -> Option<DateTime<Utc>> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    // 裸时间戳补 'Z' 重试
    let with_z = if s.ends_with('Z') || s.ends_with('z') {
        s.to_string()
    } else {
        format!("{s}Z")
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&with_z) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(Utc.from_utc_datetime(&ndt));
        }
    }
    None
}

/// 格式化为本地时间 `YYYY-MM-DD HH:MM:SS`；缺失或无法解析时返回 `未知` 或原串。
pub fn fmt_full(raw: Option<&str>) -> String {
    match raw {
        None => "未知".to_string(),
        Some(s) if s.trim().is_empty() => "未知".to_string(),
        Some(s) => match parse_iso(Some(s)) {
            Some(dt) => dt
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string(),
            None => s.to_string(),
        },
    }
}

/// 格式化为本地时间 `HH:MM:SS`；无法解析返回空串。
pub fn fmt_time(raw: Option<&str>) -> String {
    match parse_iso(raw) {
        Some(dt) => dt.with_timezone(&Local).format("%H:%M:%S").to_string(),
        None => String::new(),
    }
}

/// 生成目录时间戳 `YYYYMMDD_HHMMSS`；缺失时回退源文件 mtime（秒），再缺返回 `00000000_000000`。
pub fn folder_timestamp(raw: Option<&str>, fallback_mtime_secs: Option<f64>) -> String {
    if let Some(dt) = parse_iso(raw) {
        return dt.with_timezone(&Local).format("%Y%m%d_%H%M%S").to_string();
    }
    if let Some(secs) = fallback_mtime_secs {
        let whole = secs.trunc() as i64;
        let nanos = ((secs.fract().abs()) * 1e9) as u32;
        if let Some(dt) = DateTime::from_timestamp(whole, nanos) {
            return dt.with_timezone(&Local).format("%Y%m%d_%H%M%S").to_string();
        }
    }
    "00000000_000000".to_string()
}

/// 当前本地时间 RFC3339（含毫秒与本地时区偏移）。
pub fn now_iso() -> String {
    Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false)
}

/// 当前北京时间（Asia/Shanghai，+08:00）RFC3339（供 project-export 使用）。
pub fn now_iso_beijing() -> String {
    let dt = Utc::now().with_timezone(&Shanghai);
    let offset = FixedOffset::east_opt(8 * 3600)
        .unwrap_or_else(|| FixedOffset::east_opt(0).expect("offset 0"));
    dt.with_timezone(&offset)
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, false)
}
