//! 路径净化、防冲突命名与对话目录判定。

use chatark_shared::{parse_dir_name, FILE_META};
use std::path::{Path, PathBuf};

/// 净化对话标题以用于目录名（与原 src/main/services/fs/paths.ts 一致）：
/// 剔除 `<>:"/\|?*` 与 `< 0x20` 控制符，折叠空白为单空格，去首尾空白与末尾 `.`/` `，按 UTF-16 截断 80 单元。
pub fn sanitize_title_for_dir(title: &str) -> String {
    let mut cleaned = String::with_capacity(title.len());
    let mut prev_space = false;
    for ch in title.chars() {
        if (ch as u32) < 0x20 || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(ch);
            prev_space = false;
        }
    }
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    // 对齐 JS `.slice(0, 80)`（UTF-16 单元），且不截断 surrogate pair
    let mut out = String::new();
    let mut u16_len = 0usize;
    for ch in trimmed.chars() {
        let need = ch.len_utf16();
        if u16_len + need > 80 {
            break;
        }
        out.push(ch);
        u16_len += need;
    }
    let final_str = out.trim_end_matches(['.', ' ']);
    if final_str.is_empty() {
        "未命名会话".to_string()
    } else {
        final_str.to_string()
    }
}

/// 判定目录是否像一个对话目录（目录名符合规则或包含 meta.json）。
pub fn looks_like_conversation(dir: &Path) -> bool {
    if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
        if parse_dir_name(name).is_some() {
            return true;
        }
    }
    dir.join(FILE_META).is_file()
}

/// 查找无冲突目标路径：若 `target` 不存在直接返回，否则依次尝试 `-2`、`-3`...
pub fn find_free_target(target: &Path) -> PathBuf {
    if !target.exists() {
        return target.to_path_buf();
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let base = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "conversation".to_string());
    for i in 2..=10_000 {
        let cand = parent.join(format!("{base}-{i}"));
        if !cand.exists() {
            return cand;
        }
    }
    parent.join(format!("{base}-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_dir_titles() {
        assert_eq!(sanitize_title_for_dir("  a/b:c*d?  ... "), "abcd");
        assert_eq!(sanitize_title_for_dir("   "), "未命名会话");
        assert_eq!(sanitize_title_for_dir("foo   bar\tbaz"), "foo barbaz");
        assert_eq!(sanitize_title_for_dir("foo   bar  baz"), "foo bar baz");
    }
}
