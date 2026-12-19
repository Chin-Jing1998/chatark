//! 任意文件安全预览渲染器（支持图片、HTML、Markdown GFM 与 39 种代码扩展名语法高亮）。

use crate::protocol::theme_state::ThemeState;
use crate::protocol::transform::CONVO_CSP;
use chatark_shared::THEME_MESSAGE;
use once_cell::sync::Lazy;
use pulldown_cmark::{html as cmark_html, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::path::Path;
use syntect::highlighting::ThemeSet;
use syntect::html::highlighted_html_for_string;
use syntect::parsing::SyntaxSet;

pub const MAX_TEXT_BYTES: u64 = 3_000_000;

static SYNTAX_SET: Lazy<SyntaxSet> = Lazy::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: Lazy<ThemeSet> = Lazy::new(ThemeSet::load_defaults);

#[derive(Debug, Clone)]
pub struct ProtocolResponse {
    pub status: u16,
    pub content_type: String,
    pub csp: Option<String>,
    pub body: Vec<u8>,
}

impl ProtocolResponse {
    pub fn text(status: u16, msg: impl Into<String>) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".into(),
            csp: None,
            body: msg.into().into_bytes(),
        }
    }

    pub fn html_csp(html: String) -> Self {
        Self {
            status: 200,
            content_type: "text/html; charset=utf-8".into(),
            csp: Some(CONVO_CSP.into()),
            body: html.into_bytes(),
        }
    }
}

pub fn image_mime(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "bmp" => Some("image/bmp"),
        "avif" => Some("image/avif"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

fn code_ext_token(ext: &str) -> Option<&'static str> {
    match ext {
        "ts" | "tsx" => Some("ts"),
        "js" | "jsx" | "mjs" | "cjs" => Some("js"),
        "json" | "ipynb" => Some("json"),
        "py" => Some("py"),
        "rb" => Some("rb"),
        "go" => Some("go"),
        "rs" => Some("rs"),
        "java" => Some("java"),
        "kt" => Some("kt"),
        "swift" => Some("swift"),
        "c" | "h" => Some("c"),
        "cpp" | "cc" | "hpp" => Some("cpp"),
        "cs" => Some("cs"),
        "php" => Some("php"),
        "sh" | "bash" | "zsh" => Some("sh"),
        "css" => Some("css"),
        "scss" => Some("scss"),
        "less" => Some("less"),
        "xml" | "vue" | "svelte" => Some("xml"),
        "yaml" | "yml" => Some("yaml"),
        "toml" | "ini" => Some("ini"),
        "sql" => Some("sql"),
        "diff" | "patch" => Some("diff"),
        "dockerfile" => Some("dockerfile"),
        _ => None,
    }
}

fn is_plain_text_ext(ext: &str) -> bool {
    matches!(
        ext,
        "md" | "markdown" | "txt" | "text" | "log" | "env" | "gitignore" | "csv" | "tsv"
    )
}

/// 扩展名白名单校验（严格拒绝无扩展名文件如 .ssh/id_rsa、.npmrc）。
pub fn is_previewable(path: &Path) -> bool {
    let Some(ext) = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
    else {
        return false;
    };
    image_mime(&ext).is_some()
        || code_ext_token(&ext).is_some()
        || is_plain_text_ext(&ext)
        || matches!(ext.as_str(), "html" | "htm")
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn looks_binary(bytes: &[u8]) -> bool {
    let check_len = bytes.len().min(8192);
    bytes[..check_len].contains(&0)
}

fn highlight_code(code: &str, token: Option<&str>, dark: bool) -> String {
    let syntax = token
        .and_then(|t| {
            SYNTAX_SET
                .find_syntax_by_token(t)
                .or_else(|| SYNTAX_SET.find_syntax_by_extension(t))
        })
        .unwrap_or_else(|| SYNTAX_SET.find_syntax_plain_text());
    let theme_name = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let theme = THEME_SET
        .themes
        .get(theme_name)
        .or_else(|| THEME_SET.themes.values().next());
    if let Some(th) = theme {
        if let Ok(html) = highlighted_html_for_string(code, &SYNTAX_SET, syntax, th) {
            return html;
        }
    }
    format!(
        "<pre class=\"hljs code\"><code>{}</code></pre>",
        escape_html(code)
    )
}

fn render_markdown(raw: &str, dark: bool) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(raw, opts);
    let mut events: Vec<Event<'_>> = Vec::new();
    let mut in_code_block: Option<String> = None;
    let mut code_buf = String::new();

    for ev in parser {
        match ev {
            // 禁止原始 HTML 直出（对齐 markdown-it html: false）
            Event::Html(h) | Event::InlineHtml(h) => {
                if in_code_block.is_some() {
                    code_buf.push_str(&h);
                } else {
                    events.push(Event::Text(h));
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                in_code_block = Some(lang);
                code_buf.clear();
            }
            Event::End(TagEnd::CodeBlock) => {
                let lang = in_code_block.take().unwrap_or_default();
                let rendered =
                    highlight_code(&code_buf, (!lang.is_empty()).then_some(lang.as_str()), dark);
                events.push(Event::Html(rendered.into()));
                code_buf.clear();
            }
            Event::Text(t) if in_code_block.is_some() => {
                code_buf.push_str(&t);
            }
            other => events.push(other),
        }
    }

    let mut html_out = String::new();
    cmark_html::push_html(&mut html_out, events.into_iter());
    html_out
}

fn placeholder(title: &str, detail: &str) -> String {
    format!(
        r#"<div class="fv-empty"><div class="fv-empty-title">{}</div><div class="fv-empty-detail">{}</div></div>"#,
        escape_html(title),
        escape_html(detail)
    )
}

fn build_shell(inner: &str, theme_state: &ThemeState) -> String {
    let theme = theme_state.inject_theme();
    let token_css = theme_state.current_tokens_css();
    // 每次请求动态计算暗色兜底（修复原 TS 启动时静态快照的缺陷）
    let auto_dark_css = if theme_state.is_dark() {
        "html[data-theme=\"auto\"]{--fv-bg:var(--bg,#0d1117);--fv-fg:var(--fg,#e6edf3);--fv-accent:var(--accent,#a99bff);--fv-panel:var(--panel,#161b22);--fv-line:var(--line,#2a2f37);--fv-muted:var(--muted,#8b949e);--fv-code-bg:var(--code-bg,#161b22);--fv-code-fg:var(--code-fg,#e6edf3);--fv-quote:var(--quote,#8b949e);}"
    } else {
        ""
    };
    format!(
        r#"<!doctype html><html data-theme="{theme}"><head><meta charset="utf-8">
<style>{BASE_CSS}{auto_dark_css}{token_css}</style></head>
<body><main class="fv">{inner}</main>
<script>;(function(){{
  var applied=[];
  function apply(t,tokens){{
    var el=document.documentElement;
    if(t){{el.setAttribute('data-theme',t);}}
    if(tokens!==undefined){{
      var next=tokens||{{}};
      for(var i=0;i<applied.length;i++){{if(!(applied[i] in next))el.style.removeProperty(applied[i]);}}
      applied=[];
      for(var k in next){{el.style.setProperty(k,next[k]);applied.push(k);}}
    }}
  }}
  window.addEventListener('message',function(e){{
    var d=e&&e.data;
    if(d&&d.type==="{THEME_MESSAGE}")apply(d.theme,d.tokens);
  }});
}})();</script></body></html>"#
    )
}

/// 渲染任意已通过安全校验的绝对路径文件。
pub async fn render_file_response(abs_path: &Path, theme_state: &ThemeState) -> ProtocolResponse {
    let name = abs_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let meta = match tokio::fs::metadata(abs_path).await {
        Ok(m) => m,
        Err(_) => {
            return ProtocolResponse::html_csp(build_shell(
                &placeholder("文件不存在", &name),
                theme_state,
            ));
        }
    };
    if !meta.is_file() {
        return ProtocolResponse::html_csp(build_shell(
            &placeholder("不是文件", &name),
            theme_state,
        ));
    }

    let ext = abs_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .unwrap_or_default();

    if let Some(mime) = image_mime(&ext) {
        return match tokio::fs::read(abs_path).await {
            Ok(bytes) => ProtocolResponse {
                status: 200,
                content_type: mime.into(),
                csp: if ext == "svg" {
                    Some(CONVO_CSP.into())
                } else {
                    None
                },
                body: bytes,
            },
            Err(_) => ProtocolResponse::html_csp(build_shell(
                &placeholder("图片读取失败", &name),
                theme_state,
            )),
        };
    }

    if meta.len() > MAX_TEXT_BYTES {
        let mb = format!("{name} · {:.1} MB", (meta.len() as f64) / 1e6);
        return ProtocolResponse::html_csp(build_shell(
            &placeholder("文件过大，暂不预览", &mb),
            theme_state,
        ));
    }

    let bytes = match tokio::fs::read(abs_path).await {
        Ok(b) => b,
        Err(_) => {
            return ProtocolResponse::html_csp(build_shell(
                &placeholder("读取失败", &abs_path.to_string_lossy()),
                theme_state,
            ));
        }
    };

    if matches!(ext.as_str(), "html" | "htm") {
        let raw = String::from_utf8_lossy(&bytes).into_owned();
        return ProtocolResponse::html_csp(raw);
    }

    if looks_binary(&bytes) {
        return ProtocolResponse::html_csp(build_shell(
            &placeholder("二进制文件，无法预览", &name),
            theme_state,
        ));
    }

    let raw = String::from_utf8_lossy(&bytes);
    let dark = theme_state.is_dark();

    if matches!(ext.as_str(), "md" | "markdown") {
        let inner = format!(
            "<article class=\"md\">{}</article>",
            render_markdown(&raw, dark)
        );
        return ProtocolResponse::html_csp(build_shell(&inner, theme_state));
    }

    let inner = if let Some(tok) = code_ext_token(&ext) {
        highlight_code(&raw, Some(tok), dark)
    } else {
        format!(
            "<pre class=\"hljs code\"><code>{}</code></pre>",
            escape_html(&raw)
        )
    };
    ProtocolResponse::html_csp(build_shell(&inner, theme_state))
}

const BASE_CSS: &str = r#"
:root{
  --fv-bg: var(--bg, #f6f7f9);
  --fv-fg: var(--fg, #1f2328);
  --fv-accent: var(--accent, #6b5bd6);
  --fv-panel: var(--panel, #ffffff);
  --fv-line: var(--line, #e2e4e9);
  --fv-muted: var(--muted, #6b7280);
  --fv-code-bg: var(--code-bg, #f0f1f4);
  --fv-code-fg: var(--code-fg, #1f2328);
  --fv-quote: var(--quote, #7a828e);
}
html[data-theme="dark"]{
  --fv-bg: var(--bg, #0d1117);
  --fv-fg: var(--fg, #e6edf3);
  --fv-accent: var(--accent, #a99bff);
  --fv-panel: var(--panel, #161b22);
  --fv-line: var(--line, #2a2f37);
  --fv-muted: var(--muted, #8b949e);
  --fv-code-bg: var(--code-bg, #161b22);
  --fv-code-fg: var(--code-fg, #e6edf3);
  --fv-quote: var(--quote, #8b949e);
}
*{box-sizing:border-box}
html,body{margin:0;background:var(--fv-bg);color:var(--fv-fg)}
body{font:14px/1.7 -apple-system,BlinkMacSystemFont,"Segoe UI","PingFang SC","Microsoft YaHei",sans-serif}
.fv{max-width:900px;margin:0 auto;padding:28px 32px 60px}
.fv-empty{padding:64px 24px;text-align:center;color:var(--fv-muted)}
.fv-empty-title{font-size:15px;font-weight:600;color:var(--fv-fg);margin-bottom:6px}
.fv-empty-detail{font-size:12px;word-break:break-all}
.md h1,.md h2,.md h3,.md h4{line-height:1.3;margin:1.4em 0 .6em;font-weight:600}
.md h1{font-size:1.9em;border-bottom:1px solid var(--fv-line);padding-bottom:.3em}
.md h2{font-size:1.5em;border-bottom:1px solid var(--fv-line);padding-bottom:.25em}
.md h3{font-size:1.25em}.md h4{font-size:1.05em}
.md p{margin:.7em 0}
.md a{color:var(--fv-accent);text-decoration:none}
.md a:hover{text-decoration:underline}
.md ul,.md ol{padding-left:1.6em;margin:.6em 0}
.md li{margin:.25em 0}
.md blockquote{margin:.8em 0;padding:.2em 1em;border-left:3px solid var(--fv-line);color:var(--fv-quote)}
.md img{max-width:100%}
.md table{border-collapse:collapse;margin:.8em 0;display:block;overflow:auto}
.md th,.md td{border:1px solid var(--fv-line);padding:6px 12px}
.md th{background:var(--fv-code-bg)}
.md hr{border:none;border-top:1px solid var(--fv-line);margin:1.6em 0}
.md :not(pre)>code{background:var(--fv-code-bg);padding:.15em .4em;border-radius:4px;font-size:.9em;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}
pre{background:var(--fv-code-bg)!important;padding:14px 16px;border-radius:8px;overflow:auto;border:1px solid var(--fv-line);font:12.5px/1.6 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace}
pre.code{margin:0}
"#;
