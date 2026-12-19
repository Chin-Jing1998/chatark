//! 对话 HTML 首屏注入与安全转换（完整复刻 5 步管线与严格 CSP）。

use chatark_shared::{OPEN_FILE_MESSAGE, THEME_MESSAGE};
use once_cell::sync::Lazy;
use percent_encoding::percent_decode_str;
use regex::{Captures, Regex};

pub const CONVO_CSP: &str = "default-src 'none'; img-src 'self' data:; media-src 'self' data:; \
style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src 'self' data:; \
connect-src 'self'; base-uri 'none'; form-action 'none'; frame-src 'none'; worker-src 'none'";

const LIVE_OFF_SCRIPT: &str = r#"<script id="chatark-live-off">;(function(){try{localStorage.setItem('cc-live','0')}catch(e){}})();</script>"#;

static HTML_TAG_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)<html\b[^>]*>").expect("valid html tag re"));
static DATA_THEME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bdata-theme\s*=\s*"[^"]*""#).expect("valid data-theme re"));
static CLASS_ATTR_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?i)\bclass\s*=\s*"([^"]*)""#).expect("valid class attr re"));
static HTML_OPEN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)<html\b").expect("valid html open re"));
static HEAD_OPEN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)<head\b[^>]*>").expect("valid head open re"));
static HEAD_CLOSE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)</head>").expect("valid head close re"));
static FILE_ATTR_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)\b(href|src)\s*=\s*"(file:[^"]*)""#).expect("valid file attr re")
});

fn bootstrap_script() -> String {
    format!(
        r#";(function(){{
  var applied = [];
  function apply(t, tokens){{
    var el = document.documentElement;
    if(t){{ el.setAttribute('data-theme', t); }}
    if(tokens !== undefined){{
      var next = {{}};
      if(tokens instanceof Map){{ tokens.forEach(function(v, k){{ next[k] = v; }}); }}
      else if(tokens && typeof tokens === 'object'){{ next = tokens; }}
      for(var i=0;i<applied.length;i++){{ if(!(applied[i] in next)) el.style.removeProperty(applied[i]); }}
      applied = [];
      for(var k in next){{ el.style.setProperty(k, next[k]); applied.push(k); }}
    }}
  }}
  window.addEventListener('message', function(e){{
    var d = e && e.data;
    if (d && d.type === "{THEME_MESSAGE}") apply(d.theme, d.tokens);
  }});
  document.addEventListener('click', function(e){{
    var t = e.target;
    if (!t || !t.closest) return;
    var jump = t.closest('a[data-target]');
    if (jump && !t.closest('.exp')){{
      var id = jump.getAttribute('data-target');
      var target = id && document.getElementById(id);
      if (target){{
        e.preventDefault(); e.stopPropagation();
        var max = document.documentElement.scrollHeight - window.innerHeight;
        var top = target.getBoundingClientRect().top + window.scrollY - 60;
        window.scrollTo({{ top: Math.max(0, Math.min(top, max)), behavior: 'auto' }});
        return;
      }}
    }}
    var openEl = t.closest('[data-open-file]');
    var a = t.closest('a[href]');
    var fileHref = a && /^file:/i.test(a.getAttribute('href') || '') ? a.getAttribute('href') : '';
    if (openEl || fileHref){{
      e.preventDefault(); e.stopPropagation();
      var p = '';
      if (openEl){{ p = openEl.getAttribute('data-open-file') || ''; }}
      else {{ var raw = fileHref.replace(/^file:\/\//i, ''); try {{ p = decodeURIComponent(raw); }} catch(_){{ p = raw; }} }}
      if (p){{ try {{ window.parent.postMessage({{ type: "{OPEN_FILE_MESSAGE}", path: p }}, '*'); }} catch(_){{}} }}
      return;
    }}
    var dead = t.closest('[data-deadlink]');
    if (dead){{ e.preventDefault(); e.stopPropagation(); }}
  }}, true);
}})();"#
    )
}

fn rewrite_html_tag(html: &str, theme: &str) -> String {
    HTML_TAG_RE
        .replace(html, |caps: &Captures<'_>| {
            let tag = caps.get(0).map(|m| m.as_str()).unwrap_or("<html>");
            let next = if DATA_THEME_RE.is_match(tag) {
                DATA_THEME_RE
                    .replace(tag, format!("data-theme=\"{theme}\""))
                    .into_owned()
            } else {
                HTML_OPEN_RE
                    .replace(tag, format!("<html data-theme=\"{theme}\""))
                    .into_owned()
            };
            if CLASS_ATTR_RE.is_match(&next) {
                CLASS_ATTR_RE
                    .replace(&next, |c: &Captures<'_>| {
                        let cls = c.get(1).map(|m| m.as_str()).unwrap_or("");
                        format!("class=\"{cls} embed\"")
                    })
                    .into_owned()
            } else {
                HTML_OPEN_RE
                    .replace(&next, "<html class=\"embed\"")
                    .into_owned()
            }
        })
        .into_owned()
}

fn file_url_to_path(url: &str) -> String {
    let stripped = if url.len() >= 7 && url[..7].eq_ignore_ascii_case("file://") {
        &url[7..]
    } else if url.len() >= 5 && url[..5].eq_ignore_ascii_case("file:") {
        &url[5..]
    } else {
        url
    };
    percent_decode_str(stripped)
        .decode_utf8()
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| stripped.to_string())
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn activate_file_links(html: &str) -> String {
    FILE_ATTR_RE
        .replace_all(html, |caps: &Captures<'_>| {
            let attr = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let url = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if attr.eq_ignore_ascii_case("href") {
                format!(
                    "href=\"#\" data-open-file=\"{}\"",
                    escape_attr(&file_url_to_path(url))
                )
            } else {
                "data-deadlink=\"1\"".to_string()
            }
        })
        .into_owned()
}

fn inject_head_script(html: &str, script: &str) -> String {
    if HEAD_OPEN_RE.is_match(html) {
        HEAD_OPEN_RE
            .replace(html, |c: &Captures<'_>| {
                format!("{}{script}", c.get(0).map(|m| m.as_str()).unwrap_or(""))
            })
            .into_owned()
    } else {
        HTML_TAG_RE
            .replace(html, |c: &Captures<'_>| {
                format!("{}{script}", c.get(0).map(|m| m.as_str()).unwrap_or(""))
            })
            .into_owned()
    }
}

fn inject_head_style(html: &str, injected_css: &str) -> String {
    if injected_css.is_empty() {
        return html.to_string();
    }
    let style = format!("<style id=\"chatark-inject\">{injected_css}</style>");
    if HEAD_CLOSE_RE.is_match(html) {
        HEAD_CLOSE_RE
            .replace(html, format!("{style}</head>"))
            .into_owned()
    } else {
        HTML_TAG_RE
            .replace(html, |c: &Captures<'_>| {
                format!("{}{style}", c.get(0).map(|m| m.as_str()).unwrap_or(""))
            })
            .into_owned()
    }
}

fn inject_bootstrap(html: &str) -> String {
    let script = format!("<script>{}</script>", bootstrap_script());
    if let Some(pos) = html.find("</body>") {
        let mut out = String::with_capacity(html.len() + script.len());
        out.push_str(&html[..pos]);
        out.push_str(&script);
        out.push_str(&html[pos..]);
        out
    } else {
        format!("{html}{script}")
    }
}

/// 5 步对话 HTML 注入管线。
pub fn transform_conversation_html(html: &str, theme: &str, injected_css: &str) -> String {
    let s1 = rewrite_html_tag(html, theme);
    let s2 = inject_head_script(&s1, LIVE_OFF_SCRIPT);
    let s3 = inject_head_style(&s2, injected_css);
    let s4 = activate_file_links(&s3);
    inject_bootstrap(&s4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_html_in_five_passes() {
        let raw = r#"<!doctype html><html data-theme="light"><head><title>t</title></head><body><a href="file:///tmp/%E6%B5%8B%E8%AF%95.md">open</a><img src="file:///a.png"></body></html>"#;
        let out = transform_conversation_html(raw, "dark", "body{color:red}");
        assert!(out.contains(r#"data-theme="dark""#));
        assert!(out.contains(r#"class="embed""#));
        assert!(out.contains(r#"id="chatark-live-off""#));
        assert!(out.contains(r#"id="chatark-inject""#));
        assert!(out.contains(r#"data-open-file="/tmp/测试.md""#));
        assert!(out.contains(r#"data-deadlink="1""#));
        assert!(out.contains(THEME_MESSAGE));
        assert!(out.contains(OPEN_FILE_MESSAGE));
    }
}
