//! 渲染 对话.html（字节复用 template.html，严格按 __DATA__ 单次切分注入）。

use crate::exporter::render_js;
use crate::exporter::theme::{GLASS_CSS, TOKENS_CSS};
use crate::exporter::types::Conversation;

const TEMPLATE_HTML: &str = include_str!("template.html");

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

pub fn render(conv: &Conversation, live: bool) -> String {
    let raw_title = if conv.title.is_empty() {
        "对话记录"
    } else {
        &conv.title
    };
    let title = escape_html(raw_title);
    let data = render_js::serialize(conv, live);
    let (head_tpl, tail_tpl) = match TEMPLATE_HTML.split_once("__DATA__") {
        Some((h, t)) => (h, t),
        None => (TEMPLATE_HTML, ""),
    };
    let head = head_tpl
        .replace("__TITLE__", &title)
        .replace("__TOKENS__", TOKENS_CSS)
        .replace("__GLASS__", GLASS_CSS);
    format!("{head}{data}{tail_tpl}")
}
