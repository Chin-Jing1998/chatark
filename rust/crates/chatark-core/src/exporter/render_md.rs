//! 渲染 对话.md（完整保真对齐 src/main/services/exporter/render-md.ts）。

use crate::exporter::paths::{MARKDOWN_TOOLS, TRUNCATE_LIMIT_DOC};
use crate::exporter::types::{Conversation, EventData, EventType};
use crate::exporter::{textutil, timeutil};
use once_cell::sync::Lazy;
use regex::Regex;

static BACKTICK_RUN_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"`+").expect("valid backtick re"));
static FENCE_LINE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\s*(`{3,}|~{3,})").expect("valid fence line re"));

fn icon(et: EventType) -> &'static str {
    match et {
        EventType::UserPrompt => "🧑 用户提问",
        EventType::Thinking => "💭 Claude Code 思考",
        EventType::Answer => "🤖 Claude Code 回复",
        EventType::ToolCall => "🔧 工具调用",
        EventType::ToolResult => "↩️ 工具返回",
    }
}

fn fence(text: &str) -> String {
    let longest = BACKTICK_RUN_RE
        .find_iter(text)
        .map(|m| m.as_str().len())
        .max()
        .unwrap_or(0);
    let ticks = "`".repeat(3.max(longest + 1));
    format!("{ticks}\n{text}\n{ticks}")
}

fn balance_fences(md: &str) -> String {
    let mut open_mark: Option<String> = None;
    for ln in md.split('\n') {
        let ln = ln.trim_end_matches('\r');
        let Some(cap) = FENCE_LINE_RE.captures(ln) else {
            continue;
        };
        let mark = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        match open_mark {
            None => open_mark = Some(mark.to_string()),
            Some(ref cur)
                if mark.as_bytes().first() == cur.as_bytes().first() && mark.len() >= cur.len() =>
            {
                open_mark = None;
            }
            _ => {}
        }
    }
    if let Some(mark) = open_mark {
        let sep = if md.ends_with('\n') { "" } else { "\n" };
        format!("{md}{sep}{mark}")
    } else {
        md.to_string()
    }
}

fn doc_truncate(ev: &EventData, md_safe: bool) -> String {
    let (mut disp, was_trunc, _, _) = textutil::truncate_bytes(&ev.text, TRUNCATE_LIMIT_DOC);
    if md_safe && (was_trunc || ev.truncated) {
        disp = balance_fences(&disp);
    }
    if ev.truncated || was_trunc {
        format!(
            "{disp}\n\n> 注：完整返回约 {} 字节，已截断展示。原文见 transcript.jsonl。",
            ev.original_bytes
        )
    } else {
        disp
    }
}

pub fn render(conv: &Conversation) -> String {
    let mut out: Vec<String> = Vec::new();
    let title = if conv.title.is_empty() {
        "未命名会话"
    } else {
        &conv.title
    };
    let cat = if conv.category.is_empty() {
        "其他"
    } else {
        &conv.category
    };
    let sid = if conv.session_id.is_empty() {
        "未知"
    } else {
        &conv.session_id
    };
    let mdl = conv
        .model
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("未知");
    let cwd = if conv.cwd.is_empty() {
        "未知"
    } else {
        &conv.cwd
    };

    out.push(format!("# {title}\n"));
    out.push("> 会话元信息".to_string());
    out.push(">".to_string());
    out.push(format!("> - 类别：{cat}"));
    out.push(format!("> - 会话ID：`{sid}`"));
    out.push(format!("> - 模型：{mdl}"));
    out.push(format!("> - 工作目录：`{cwd}`"));
    out.push(format!(
        "> - 开始：{}",
        timeutil::fmt_full(conv.started_at.as_deref())
    ));
    out.push(format!(
        "> - 结束：{}",
        timeutil::fmt_full(conv.ended_at.as_deref())
    ));
    out.push(format!(
        "> - 消息数：{}（提问 {}）",
        conv.message_count, conv.user_prompt_count
    ));
    if conv.any_truncated {
        out.push("> - ⚠️ 含被截断的超大工具返回（完整内容见 transcript.jsonl）".to_string());
    }
    out.push(format!("> - 来源：`{}`", conv.source_path));
    out.push("\n---\n".to_string());

    if conv.events.is_empty() {
        out.push("_（本会话无可导出的主对话内容）_\n".to_string());
        return out.join("\n");
    }

    for ev in &conv.events {
        let t = timeutil::fmt_time(ev.timestamp.as_deref());
        let ts = if t.is_empty() {
            String::new()
        } else {
            format!(" `{t}`")
        };
        match ev.etype {
            EventType::UserPrompt => {
                out.push(format!("## {}{ts}\n", icon(ev.etype)));
                let body = ev.text.trim();
                out.push(if body.is_empty() { "_（空）_" } else { body }.to_string());
                for a in &ev.attachments {
                    let ph = if a.placeholder.is_empty() {
                        "[附件]"
                    } else {
                        &a.placeholder
                    };
                    out.push(format!("\n> {ph}"));
                }
                out.push(String::new());
            }
            EventType::Thinking => {
                out.push(format!("### {}{ts}\n", icon(ev.etype)));
                if ev.text.is_empty() {
                    out.push("> _（空）_".to_string());
                } else {
                    let quoted = ev
                        .text
                        .split('\n')
                        .map(|ln| format!("> {ln}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    out.push(quoted);
                }
                out.push(String::new());
            }
            EventType::Answer => {
                out.push(format!("## {}{ts}\n", icon(ev.etype)));
                let body = ev.text.trim();
                out.push(if body.is_empty() { "_（空）_" } else { body }.to_string());
                out.push(String::new());
            }
            EventType::ToolCall => {
                let tail = if ev.paired {
                    ""
                } else {
                    "  ·（无返回，可能为后台 Agent）"
                };
                let tname = ev
                    .tool_name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("?");
                out.push(format!("### {} · `{tname}`{ts}{tail}\n", icon(ev.etype)));
                let inp = match &ev.tool_input {
                    Some(v) => serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()),
                    None => "null".to_string(),
                };
                out.push("入参：".to_string());
                out.push(fence(&inp));
                out.push(String::new());
            }
            EventType::ToolResult => {
                let flag = if ev.is_error { "（错误）" } else { "" };
                let orphan = if ev.paired { "" } else { "（孤立返回）" };
                let tname = ev.tool_name.as_deref().unwrap_or("");
                let name_seg = if tname.is_empty() {
                    String::new()
                } else {
                    format!(" · `{tname}`")
                };
                if !tname.is_empty()
                    && MARKDOWN_TOOLS.contains(&tname)
                    && !ev.text.trim().is_empty()
                {
                    let head = if tname == "ExitPlanMode" {
                        "📋 计划（已批准）".to_string()
                    } else {
                        format!("🔎 {tname} 结果")
                    };
                    out.push(format!("### {head}{ts}\n"));
                    out.push(doc_truncate(ev, true));
                    out.push(String::new());
                } else {
                    out.push(format!(
                        "#### {}{name_seg}{flag}{orphan}{ts}\n",
                        icon(ev.etype)
                    ));
                    out.push(fence(&doc_truncate(ev, false)));
                    for a in &ev.attachments {
                        let ph = if a.placeholder.is_empty() {
                            "[附件]"
                        } else {
                            &a.placeholder
                        };
                        out.push(format!("\n> {ph}"));
                    }
                    out.push(String::new());
                }
            }
        }
    }

    out.join("\n")
}
