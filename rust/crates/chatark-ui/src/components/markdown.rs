//! 纯 Rust 原生 Markdown 渲染器（Leptos DOM 节点直出，零 HTML 注入、零 iframe）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use leptos::prelude::*;

#[derive(Debug, Clone)]
enum MdBlock {
    Heading(u8, String),
    Paragraph(String),
    CodeBlock {
        lang: String,
        code: String,
    },
    Quote(Vec<String>),
    BulletList(Vec<String>),
    OrderedList(Vec<String>),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
}

#[derive(Debug, Clone)]
enum InlineSpan {
    Text(String),
    Code(String),
    Bold(String),
}

fn parse_inline(src: &str) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut buf = String::new();

    let flush_text = |buf: &mut String, out: &mut Vec<InlineSpan>| {
        if !buf.is_empty() {
            out.push(InlineSpan::Text(std::mem::take(buf)));
        }
    };

    while i < chars.len() {
        // 行内代码 `...`
        if chars[i] == '`' {
            if let Some(end) = (i + 1..chars.len()).find(|&j| chars[j] == '`') {
                flush_text(&mut buf, &mut out);
                let code: String = chars[i + 1..end].iter().collect();
                out.push(InlineSpan::Code(code));
                i = end + 1;
                continue;
            }
        }
        // 加粗 **...**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if let Some(end) = (i + 2..chars.len().saturating_sub(1))
                .find(|&j| chars[j] == '*' && chars[j + 1] == '*')
            {
                flush_text(&mut buf, &mut out);
                let bold: String = chars[i + 2..end].iter().collect();
                out.push(InlineSpan::Bold(bold));
                i = end + 2;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    flush_text(&mut buf, &mut out);
    out
}

fn render_inline(src: &str) -> impl IntoView {
    let spans = parse_inline(src);
    spans
        .into_iter()
        .map(|sp| match sp {
            InlineSpan::Text(t) => view! { <span>{t}</span> }.into_any(),
            InlineSpan::Code(c) => view! { <code class="md-inline-code">{c}</code> }.into_any(),
            InlineSpan::Bold(b) => view! { <strong>{b}</strong> }.into_any(),
        })
        .collect_view()
}

fn is_table_sep(line: &str) -> bool {
    let t = line.trim();
    t.contains('|')
        && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
        && t.contains('-')
}

fn split_table_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_matches('|');
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn parse_blocks(md: &str) -> Vec<MdBlock> {
    let lines: Vec<&str> = md.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 围栏代码块
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim().to_string();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                lang,
                code: code_lines.join("\n"),
            });
            continue;
        }

        // 分隔线
        if (trimmed.len() >= 3)
            && (trimmed.chars().all(|c| c == '-' || c == ' ') && trimmed.contains("---"))
        {
            blocks.push(MdBlock::Rule);
            i += 1;
            continue;
        }

        // 标题
        if trimmed.starts_with('#') {
            let hashes = trimmed.chars().take_while(|&c| c == '#').count();
            if (1..=4).contains(&hashes) {
                let title = trimmed[hashes..].trim().to_string();
                if !title.is_empty() {
                    blocks.push(MdBlock::Heading(hashes as u8, title));
                    i += 1;
                    continue;
                }
            }
        }

        // 表格
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1]) {
            let headers = split_table_cells(trimmed);
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() && lines[i].trim().contains('|') && !lines[i].trim().is_empty() {
                rows.push(split_table_cells(lines[i]));
                i += 1;
            }
            blocks.push(MdBlock::Table { headers, rows });
            continue;
        }

        // 引用块
        if trimmed.starts_with('>') {
            let mut q = Vec::new();
            while i < lines.len() && lines[i].trim().starts_with('>') {
                q.push(lines[i].trim().trim_start_matches('>').trim().to_string());
                i += 1;
            }
            blocks.push(MdBlock::Quote(q));
            continue;
        }

        // 无序列表
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            let mut items = Vec::new();
            while i < lines.len() {
                let lt = lines[i].trim();
                if let Some(rest) = lt.strip_prefix("- ").or_else(|| lt.strip_prefix("* ")) {
                    items.push(rest.trim().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::BulletList(items));
            continue;
        }

        // 有序列表
        let is_ordered = |s: &str| -> Option<String> {
            let digits = s.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 && s[digits..].starts_with(". ") {
                Some(s[digits + 2..].trim().to_string())
            } else {
                None
            }
        };
        if is_ordered(trimmed).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some(item) = is_ordered(lines[i].trim()) {
                    items.push(item);
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::OrderedList(items));
            continue;
        }

        // 普通段落
        let mut p_lines = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let nt = lines[i].trim();
            if nt.is_empty()
                || nt.starts_with('#')
                || nt.starts_with("```")
                || nt.starts_with('>')
                || nt.starts_with("- ")
                || nt.starts_with("* ")
                || is_ordered(nt).is_some()
                || (nt.contains('|') && i + 1 < lines.len() && is_table_sep(lines[i + 1]))
            {
                break;
            }
            p_lines.push(nt);
            i += 1;
        }
        blocks.push(MdBlock::Paragraph(p_lines.join("\n")));
    }

    blocks
}

#[component]
pub fn NativeMarkdown(text: String) -> impl IntoView {
    let blocks = parse_blocks(&text);
    view! {
        <div class="native-md">
            {blocks
                .into_iter()
                .map(|blk| match blk {
                    MdBlock::Heading(1, t) => view! { <h2 class="md-h1">{render_inline(&t)}</h2> }.into_any(),
                    MdBlock::Heading(2, t) => view! { <h3 class="md-h2">{render_inline(&t)}</h3> }.into_any(),
                    MdBlock::Heading(_, t) => view! { <h4 class="md-h3">{render_inline(&t)}</h4> }.into_any(),
                    MdBlock::Paragraph(p) => view! { <p class="md-p">{render_inline(&p)}</p> }.into_any(),
                    MdBlock::CodeBlock { lang, code } => view! {
                        <div class="md-code-wrap">
                            {if !lang.is_empty() {
                                Some(view! { <div class="md-code-lang mono">{lang}</div> })
                            } else {
                                None
                            }}
                            <pre class="md-pre mono"><code>{code}</code></pre>
                        </div>
                    }
                    .into_any(),
                    MdBlock::Quote(lines) => view! {
                        <blockquote class="md-quote">
                            {lines
                                .into_iter()
                                .map(|l| view! { <p>{render_inline(&l)}</p> })
                                .collect_view()}
                        </blockquote>
                    }
                    .into_any(),
                    MdBlock::BulletList(items) => view! {
                        <ul class="md-ul">
                            {items
                                .into_iter()
                                .map(|it| view! { <li>{render_inline(&it)}</li> })
                                .collect_view()}
                        </ul>
                    }
                    .into_any(),
                    MdBlock::OrderedList(items) => view! {
                        <ol class="md-ol">
                            {items
                                .into_iter()
                                .map(|it| view! { <li>{render_inline(&it)}</li> })
                                .collect_view()}
                        </ol>
                    }
                    .into_any(),
                    MdBlock::Table { headers, rows } => view! {
                        <div class="md-table-wrap">
                            <table class="md-table">
                                <thead>
                                    <tr>
                                        {headers
                                            .into_iter()
                                            .map(|h| view! { <th>{render_inline(&h)}</th> })
                                            .collect_view()}
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows
                                        .into_iter()
                                        .map(|r| {
                                            view! {
                                                <tr>
                                                    {r.into_iter()
                                                        .map(|c| view! { <td>{render_inline(&c)}</td> })
                                                        .collect_view()}
                                                </tr>
                                            }
                                        })
                                        .collect_view()}
                                </tbody>
                            </table>
                        </div>
                    }
                    .into_any(),
                    MdBlock::Rule => view! { <hr class="md-hr" /> }.into_any(),
                })
                .collect_view()}
        </div>
    }
}
