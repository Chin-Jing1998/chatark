//! 标题推导：custom-title 优先 -> 首条有效提问 -> 兜底「未命名会话」。

use crate::exporter::textutil;
use crate::exporter::types::{Conversation, EventType};

const DEFAULT_TITLE: &str = "未命名会话";

pub fn make_title(conv: &Conversation, max_len: usize) -> String {
    if !conv.title.trim().is_empty() {
        let t = textutil::clean_inline(&conv.title);
        if !t.is_empty() {
            return textutil::slice_codepoints(&t, max_len);
        }
    }
    for e in &conv.events {
        if e.etype == EventType::UserPrompt && !e.text.trim().is_empty() {
            let t = textutil::clean_inline(&e.text);
            if !t.is_empty() {
                return textutil::slice_codepoints(&t, max_len);
            }
        }
    }
    DEFAULT_TITLE.to_string()
}
