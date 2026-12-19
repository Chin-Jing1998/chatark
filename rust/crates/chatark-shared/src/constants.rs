//! 导出包标准文件名、目录命名规则与平台常量（单一来源）。

/// 已知分类（用于排序与图标）；category 本身开放为任意字符串。
pub const KNOWN_CATEGORIES: &[&str] = &["专利", "编程开发", "文档处理", "检索调研", "学术", "其他"];

/// 导出包标准文件名（含中文名）。
pub const FILE_HTML: &str = "对话.html";
pub const FILE_JSONL: &str = "transcript.jsonl";
pub const FILE_DATA_JS: &str = "data.js";
pub const FILE_MD: &str = "对话.md";
pub const FILE_META: &str = "meta.json";

/// 平台组织元数据 sidecar 文件名。
pub const ORG_SIDECAR: &str = "chatark.json";

/// 虚拟分类名：库根第一层的游离对话目录归入此组，不是磁盘物理目录名。
pub const UNCATEGORIZED: &str = "未归类";

/// 默认历史库根相对用户主目录的路径段。
pub const DEFAULT_LIBRARY_REL: &[&str] = &["claude code 编程项目研究", "claude code历史对话记录"];

/// 应用标识与 userData 目录名。
pub const APP_NAME: &str = "ChatArk";
pub const APP_DIR_NAME: &str = "chatark";

/// 解析后的对话目录名组成：`YYYYMMDD_HHMMSS_<标题>_<8位小写十六进制>`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDirName<'a> {
    pub date: &'a str,
    pub time: &'a str,
    pub title: &'a str,
    pub hash8: &'a str,
}

/// 不依赖 regex 精确解析 `^(\d{8})_(\d{6})_(.+)_([0-9a-f]{8})$`。
/// 供原生端与 WASM 端共同调用。
pub fn parse_dir_name(name: &str) -> Option<ParsedDirName<'_>> {
    let bytes = name.as_bytes();
    // 最短长度：8 + 1 + 6 + 1 + 1 + 1 + 8 = 26
    if bytes.len() < 26 {
        return None;
    }
    if bytes[8] != b'_' || bytes[15] != b'_' {
        return None;
    }
    if !bytes[0..8].iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !bytes[9..15].iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sep_last = bytes.len() - 9;
    if sep_last <= 16 || bytes[sep_last] != b'_' {
        return None;
    }
    let hash_bytes = &bytes[sep_last + 1..];
    if hash_bytes.len() != 8
        || !hash_bytes
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
    {
        return None;
    }
    let title = &name[16..sep_last];
    if title.is_empty() {
        return None;
    }
    Some(ParsedDirName {
        date: &name[0..8],
        time: &name[9..15],
        title,
        hash8: &name[sep_last + 1..],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_conversation_dir_name() {
        let p = parse_dir_name("20261218_234403_使用Rust重写项目_a1b2c3d4").unwrap();
        assert_eq!(p.date, "20261218");
        assert_eq!(p.time, "234403");
        assert_eq!(p.title, "使用Rust重写项目");
        assert_eq!(p.hash8, "a1b2c3d4");
    }

    #[test]
    fn parses_title_containing_underscores() {
        let p = parse_dir_name("20260101_000000_foo_bar_baz_01234567").unwrap();
        assert_eq!(p.title, "foo_bar_baz");
        assert_eq!(p.hash8, "01234567");
    }

    #[test]
    fn rejects_invalid_dir_names() {
        assert!(parse_dir_name("20260101_000000__01234567").is_none());
        assert!(parse_dir_name("20260101_000000_title_0123456G").is_none());
        assert!(parse_dir_name("20260101_000000_title_0123456A").is_none());
        assert!(parse_dir_name("short").is_none());
    }
}
