//! 纯文本工具函数集（完整移植自 src/main/services/exporter/textutil.ts）。

use crate::exporter::types::Attachment;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

pub const NOISE_PREFIXES: &[&str] = &[
    "<command-name>",
    "<command-message>",
    "<command-args>",
    "<local-command",
    "<system-reminder>",
    "<bash-",
    "<user-memory",
    "<example>",
    "Caveat:",
    "[Request interrupted",
    "Base directory for this skill:",
    "<task-notification>",
    "This session is being continued",
    "<user-prompt-submit-hook",
    "<session-start-hook",
];

const INJECT_TAGS: &[&str] = &[
    "command-name",
    "command-message",
    "command-args",
    "local-command-stdout",
    "system-reminder",
    "user-memory-input",
    "task-notification",
];

static INJECT_OPEN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"<[a-z][a-z0-9-]*(?:\s[^>]*)?>").expect("valid open tag regex"));
static INJECT_BLOCK_RES: Lazy<Vec<Regex>> = Lazy::new(|| {
    INJECT_TAGS
        .iter()
        .map(|tag| {
            Regex::new(&format!(r"(?s)<{tag}[^>]*>.*?</{tag}>")).expect("valid inject block regex")
        })
        .collect()
});

/// 判断一段文本是否为注入式噪声（非用户真实输入）。
pub fn is_noise(text: &str) -> bool {
    let lt = text.trim_start();
    NOISE_PREFIXES.iter().any(|p| lt.starts_with(p))
}

/// 从 message.content 抽出纯文本，兼容字符串与 block 数组。
pub fn extract_text(content: Option<&Value>) -> String {
    let Some(val) = content else {
        return String::new();
    };
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    if let Some(arr) = val.as_array() {
        let mut parts = Vec::new();
        for item in arr {
            if let Some(s) = item.as_str() {
                parts.push(s.to_string());
            } else if let Some(obj) = item.as_object() {
                if obj.get("type").and_then(Value::as_str) == Some("text") {
                    parts.push(
                        obj.get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    );
                }
            }
        }
        return parts.join("\n");
    }
    String::new()
}

/// 折叠所有空白为单空格并去首尾。
pub fn collapse(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut prev_ws = true;
    for ch in t.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim_end().to_string()
}

/// 清洗为适合做标题的单行文本：剥离注入指令块、残留开标签、Markdown 标记、折叠空白。
pub fn clean_inline(t: &str) -> String {
    if t.is_empty() {
        return String::new();
    }
    let mut s = t.to_string();
    for re in INJECT_BLOCK_RES.iter() {
        s = re.replace_all(&s, " ").into_owned();
    }
    s = INJECT_OPEN_RE.replace_all(&s, " ").into_owned();
    let stripped: String = s
        .chars()
        .filter(|c| !matches!(c, '#' | '*' | '`' | '>' | '_' | '~' | '[' | ']'))
        .collect();
    collapse(&stripped)
}

/// 按 Unicode 码点切片到 max_len。
pub fn slice_codepoints(s: &str, max_len: usize) -> String {
    s.chars().take(max_len).collect()
}

/// 把任意字符串净化为合法文件/目录名（与 textutil.ts::sanitizeFilename 完全一致）。
pub fn sanitize_filename(name: &str, max_len: usize, default_name: &str) -> String {
    let filtered: String = name
        .chars()
        .filter(|&c| {
            (c as u32) >= 0x20 && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect();
    let mut unders = String::with_capacity(filtered.len());
    let mut prev_ws = false;
    for ch in filtered.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                unders.push('_');
                prev_ws = true;
            }
        } else {
            unders.push(ch);
            prev_ws = false;
        }
    }
    let mut collapsed = String::with_capacity(unders.len());
    let mut prev_u = false;
    for ch in unders.chars() {
        if ch == '_' {
            if !prev_u {
                collapsed.push('_');
                prev_u = true;
            }
        } else {
            collapsed.push(ch);
            prev_u = false;
        }
    }
    let stripped = collapsed.trim_matches(['_', '.']);
    let cut = slice_codepoints(stripped, max_len);
    let final_s = cut.trim_end_matches(['_', '.']);
    if final_s.is_empty() {
        default_name.to_string()
    } else {
        final_s.to_string()
    }
}

/// 严格对齐 Python `raw[start:end].decode("utf-8", "ignore")` 切口剥离行为。
fn decode_utf8_ignore_slice(buf: &[u8], start: usize, end: usize) -> String {
    let mut s = start;
    while s < end && (buf[s] & 0xc0) == 0x80 {
        s += 1;
    }
    let mut e = end;
    if e > s {
        let mut p = e - 1;
        while p > s && (buf[p] & 0xc0) == 0x80 {
            p -= 1;
        }
        if (buf[p] & 0xc0) != 0x80 {
            let lead = buf[p];
            let expected_len = if lead >= 0xf0 {
                4
            } else if lead >= 0xe0 {
                3
            } else if lead >= 0xc0 {
                2
            } else {
                1
            };
            if p + expected_len > e {
                e = p;
            }
        }
    }
    String::from_utf8_lossy(&buf[s..e]).into_owned()
}

/// 按 UTF-8 字节安全截断（保头 90% + 尾 10%）。
/// 返回 `(输出文本, 是否截断, 原始字节数, 展示字节数)`。
pub fn truncate_bytes(s: &str, limit: usize) -> (String, bool, usize, usize) {
    let raw = s.as_bytes();
    if raw.len() <= limit {
        return (s.to_string(), false, raw.len(), raw.len());
    }
    let head = ((limit as f64) * 0.9).floor() as usize;
    let tail = limit.saturating_sub(head);
    let h = decode_utf8_ignore_slice(raw, 0, head);
    let t = if tail > 0 {
        decode_utf8_ignore_slice(raw, raw.len() - tail, raw.len())
    } else {
        String::new()
    };
    let omitted = raw.len().saturating_sub(h.len() + t.len());
    let marker = format!(
        "\n\n[... 已截断 {omitted} 字节，原始共 {} 字节 ...]\n\n",
        raw.len()
    );
    let out = format!("{h}{marker}{t}");
    let shown = out.len();
    (out, true, raw.len(), shown)
}

/// 把 tool_result.content 归一为 `(纯文本, 附件列表)`。
pub fn normalize_tool_result_content(content: Option<&Value>) -> (String, Vec<Attachment>) {
    let Some(val) = content else {
        return (String::new(), Vec::new());
    };
    if let Some(s) = val.as_str() {
        return (s.to_string(), Vec::new());
    }
    let mut parts: Vec<String> = Vec::new();
    let mut atts: Vec<Attachment> = Vec::new();
    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(s) = item.as_str() {
                parts.push(s.to_string());
                continue;
            }
            let Some(blk) = item.as_object() else {
                continue;
            };
            match blk.get("type").and_then(Value::as_str) {
                Some("text") => {
                    parts.push(
                        blk.get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    );
                }
                Some("image") => {
                    let src = blk.get("source").and_then(Value::as_object);
                    let data = src
                        .and_then(|s| s.get("data"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let media = src
                        .and_then(|s| s.get("media_type"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let placeholder =
                        format!("[图片 {media}, base64 约 {} 字节，已省略]", data.len());
                    parts.push(placeholder.clone());
                    atts.push(Attachment {
                        kind: "image".into(),
                        media_type: media,
                        bytes: data.len(),
                        data,
                        placeholder,
                    });
                }
                Some("tool_reference") => {
                    let label = blk
                        .get("name")
                        .and_then(Value::as_str)
                        .or_else(|| blk.get("id").and_then(Value::as_str))
                        .unwrap_or("");
                    parts.push(format!("[tool_reference: {label}]"));
                }
                _ => {
                    if let Some(txt) = blk
                        .get("text")
                        .or_else(|| blk.get("content"))
                        .and_then(Value::as_str)
                    {
                        parts.push(txt.to_string());
                    }
                }
            }
        }
    }
    (parts.join("\n"), atts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_multibyte_utf8_cleanly() {
        let s = "你好世界".repeat(100); // 1200 bytes
        let (out, trunc, orig, shown) = truncate_bytes(&s, 200);
        assert!(trunc);
        assert_eq!(orig, 1200);
        assert_eq!(shown, out.len());
        assert!(out.contains("已截断"));
        assert!(!out.contains('\u{FFFD}'));
    }

    #[test]
    fn cleans_inline_injection_blocks() {
        let raw = "<system-reminder>secret</system-reminder>  **实现** `Rust` 导出器 ";
        assert_eq!(clean_inline(raw), "实现 Rust 导出器");
    }
}
