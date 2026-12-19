//! 公共组件与纯展示辅助函数。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

pub mod icons;
pub mod markdown;

use chatark_shared::SourceClient;

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn format_duration(secs: f64) -> String {
    if secs <= 0.05 {
        return "<1s".into();
    }
    if secs < 60.0 {
        format!("{secs:.0}s")
    } else if secs < 3600.0 {
        let m = (secs / 60.0).floor() as u64;
        let s = (secs % 60.0).round() as u64;
        format!("{m}m {s:02}s")
    } else {
        let h = (secs / 3600.0).floor() as u64;
        let m = ((secs % 3600.0) / 60.0).floor() as u64;
        format!("{h}h {m:02}m")
    }
}

pub fn short_time(iso: &str) -> String {
    let s = iso.trim();
    if s.len() >= 16 && (s.as_bytes().get(10) == Some(&b'T') || s.as_bytes().get(10) == Some(&b' '))
    {
        format!("{} {}", &s[5..10], &s[11..16])
    } else if s.len() >= 10 {
        s[..10].to_string()
    } else {
        s.to_string()
    }
}

pub fn short_cwd(cwd: &str) -> String {
    let trimmed = cwd.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return "未记录目录".into();
    }
    let parts: Vec<&str> = trimmed
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() >= 2 {
        format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        parts.last().copied().unwrap_or(trimmed).to_string()
    }
}

pub fn source_css_class(src: SourceClient) -> &'static str {
    match src {
        SourceClient::Claude => "src-pill claude",
        SourceClient::Codex => "src-pill codex",
        SourceClient::Agy => "src-pill agy",
    }
}

pub fn summarize_text(s: &str, max_chars: usize) -> String {
    let single = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max_chars {
        single
    } else {
        let head: String = single.chars().take(max_chars).collect();
        format!("{head}…")
    }
}
