//! 对话查看器自定义协议与 URL 约定（原生后端与 WASM 前端共用）。

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

pub const CONVO_SCHEME: &str = "convo";
pub const FILE_VIEW_HOST: &str = "open-file";
pub const THEME_MESSAGE: &str = "chatark-theme";
pub const OPEN_FILE_MESSAGE: &str = "chatark-open-file";

/// 与 JS `encodeURIComponent` 精确一致的字符集：保留 A-Z a-z 0-9 - _ . ! ~ * ' ( )
const URI_COMPONENT_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub fn encode_uri_component(input: &str) -> String {
    utf8_percent_encode(input, URI_COMPONENT_SET).to_string()
}

/// 32 位 FNV-1a（按 UTF-16 码元逐个迭代，与原 JS `str.charCodeAt(i)` 逐位一致）。
pub fn fnv1a_utf16(input: &str, seed: u32) -> u32 {
    let mut h = seed;
    for unit in input.encode_utf16() {
        h ^= u32::from(unit);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// 把记录 id 映射为 16 位小写十六进制主机名（双种子 FNV-1a，第二种子保留 `\0cc` 字节）。
pub fn viewer_host(id: &str) -> String {
    let a = fnv1a_utf16(id, 0x811c_9dc5);
    let b = fnv1a_utf16(&format!("{id}\0cc"), 0x7a3c_59b1);
    format!("{a:08x}{b:08x}")
}

/// 按运行平台构造对话内某文件的 URL。
/// - macOS / Linux：`convo://<host>/<encoded_file>`（天然多源隔离）
/// - Windows WebView2：`http://convo.localhost/c/<host>/<encoded_file>`
pub fn viewer_url_for_platform(id: &str, file: &str, platform: &str) -> String {
    let host = viewer_host(id);
    let enc = encode_uri_component(file);
    if platform == "win32" {
        format!("http://{CONVO_SCHEME}.localhost/c/{host}/{enc}")
    } else {
        format!("{CONVO_SCHEME}://{host}/{enc}")
    }
}

/// 默认 Unix/macOS 对话 URL。
pub fn viewer_url(id: &str, file: &str) -> String {
    viewer_url_for_platform(id, file, "darwin")
}

/// 按运行平台构造任意文件预览 URL。
pub fn file_viewer_url_for_platform(abs_path: &str, platform: &str) -> String {
    let enc = encode_uri_component(abs_path);
    if platform == "win32" {
        format!("http://{CONVO_SCHEME}.localhost/{FILE_VIEW_HOST}/{enc}")
    } else {
        format!("{CONVO_SCHEME}://{FILE_VIEW_HOST}/{enc}")
    }
}

/// 默认 Unix/macOS 文件预览 URL。
pub fn file_viewer_url(abs_path: &str) -> String {
    file_viewer_url_for_platform(abs_path, "darwin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_host_matches_js_fnv1a_for_ascii_and_cjk() {
        // 与原 Node/JS src/shared/viewer.ts (UTF-16 码元 + \0cc) 实测结果逐字节比对
        assert_eq!(viewer_host("abc-123"), "0e2d0ee6efce0874");
        assert_eq!(
            viewer_host("dir:编程开发/20261218_120000_测试_a1b2c3d4"),
            "2d59724547cb0fe9"
        );
        // 含代理对 Emoji（UTF-16 拆为高低代理码元）亦逐位一致
        assert_eq!(viewer_host("🧵 emoji-会话-🔥"), "a591f0090b450785");

        let h_cn1 = viewer_host("dir:编程开发/20261218_120000_测试_a1b2c3d4");
        let h_cn2 = viewer_host("dir:专利/20261218_120000_测试_a1b2c3d4");
        assert_ne!(h_cn1, h_cn2);
        assert_eq!(h_cn1.len(), 16);
    }

    #[test]
    fn builds_platform_specific_urls() {
        let host = viewer_host("sid-1");
        assert_eq!(
            viewer_url_for_platform("sid-1", "对话.html", "darwin"),
            format!("convo://{host}/%E5%AF%B9%E8%AF%9D.html")
        );
        assert_eq!(
            viewer_url_for_platform("sid-1", "对话.html", "win32"),
            format!("http://convo.localhost/c/{host}/%E5%AF%B9%E8%AF%9D.html")
        );
        assert_eq!(
            file_viewer_url_for_platform("/tmp/a b.md", "darwin"),
            "convo://open-file/%2Ftmp%2Fa%20b.md"
        );
        assert_eq!(
            file_viewer_url_for_platform("C:\\tmp\\a.md", "win32"),
            "http://convo.localhost/open-file/C%3A%5Ctmp%5Ca.md"
        );
    }
}
