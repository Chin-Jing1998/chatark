//! 协议层主题状态管理（供 convo:// 首屏零闪烁样式注入）。

use chatark_shared::ThemeMode;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::RwLock;

static TOKEN_KEY_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^--[A-Za-z0-9-]+$").expect("valid token key re"));
static CLOSE_STYLE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)</style>").expect("valid close style re"));

const EMBED_FIX_CSS: &str = concat!(
    "html.embed aside.left{top:12px;max-height:calc(100vh - 24px)}",
    "html.embed aside{border-radius:var(--aside-radius,14px)!important;box-shadow:var(--msg-shadow,var(--shadow))}",
    "html.embed .msg{border-radius:var(--msg-radius,14px)!important;border-left-width:var(--msg-left-w,3px)!important;padding:var(--msg-pad,13px 16px)!important;box-shadow:var(--msg-shadow,var(--shadow))!important}",
    "html.embed .msg.user_prompt{background:var(--user-card,var(--card))!important}",
    "html.embed .msg.tool_call,html.embed .msg.tool_result{background:var(--tool-card,var(--card))!important}",
    "html.embed pre.code,html.embed .prose pre code{border-radius:var(--code-radius,10px)!important}",
    "html.embed .prog-bar>i{transition:none!important}",
    "html.embed #live{display:none!important}",
    "@media (min-width:640px) and (max-width:1000px){",
    "html.embed .layout{grid-template-columns:var(--lw,208px) var(--lr,10px) minmax(0,1fr) var(--rr,10px) var(--rw,236px)!important}",
    "html.embed .resizer{display:block!important}",
    "html.embed aside.left{display:block!important;grid-column:1!important}",
    "html.embed .feed{grid-column:3!important}",
    "html.embed aside.right{display:block!important;position:sticky!important;grid-column:5!important;top:12px;max-height:calc(100vh - 24px)}",
    "}"
);

#[derive(Debug, Default)]
struct Inner {
    mode: ThemeMode,
    system_dark: bool,
    tokens: Option<BTreeMap<String, String>>,
}

/// 线程安全主题状态容器。
#[derive(Debug, Default)]
pub struct ThemeState {
    inner: RwLock<Inner>,
}

impl ThemeState {
    pub fn new(system_dark: bool) -> Self {
        Self {
            inner: RwLock::new(Inner {
                mode: ThemeMode::System,
                system_dark,
                tokens: None,
            }),
        }
    }

    pub fn set_mode(&self, mode: ThemeMode) -> bool {
        if let Ok(mut g) = self.inner.write() {
            g.mode = mode;
            return Self::effective_dark(&g);
        }
        false
    }

    pub fn set_system_dark(&self, dark: bool) -> (ThemeMode, bool) {
        if let Ok(mut g) = self.inner.write() {
            if g.mode == ThemeMode::System {
                g.system_dark = dark;
            }
            return (g.mode, Self::effective_dark(&g));
        }
        (ThemeMode::System, dark)
    }

    pub fn update_system_dark_unconditional(&self, dark: bool) {
        if let Ok(mut g) = self.inner.write() {
            g.system_dark = dark;
        }
    }

    pub fn set_tokens(&self, tokens: Option<BTreeMap<String, String>>) {
        if let Ok(mut g) = self.inner.write() {
            g.tokens = tokens.filter(|m| !m.is_empty());
        }
    }

    pub fn inject_theme(&self) -> &'static str {
        self.inner
            .read()
            .map(|g| g.mode.inject_attr())
            .unwrap_or("auto")
    }

    pub fn is_dark(&self) -> bool {
        self.inner
            .read()
            .map(|g| Self::effective_dark(&g))
            .unwrap_or(false)
    }

    fn effective_dark(g: &Inner) -> bool {
        match g.mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => g.system_dark,
        }
    }

    pub fn current_tokens_css(&self) -> String {
        let Ok(g) = self.inner.read() else {
            return String::new();
        };
        let Some(ref map) = g.tokens else {
            return String::new();
        };
        let decls: Vec<String> = map
            .iter()
            .filter(|(k, _)| TOKEN_KEY_RE.is_match(k))
            .map(|(k, v)| {
                let safe_v = CLOSE_STYLE_RE.replace_all(v, r"<\/style>");
                format!("{k}:{safe_v}")
            })
            .collect();
        if decls.is_empty() {
            String::new()
        } else {
            format!("html[data-theme]{{{}}}", decls.join(";"))
        }
    }

    pub fn build_injected_css(&self) -> String {
        let fallback_bg = if self.is_dark() { "#0d1117" } else { "#f4f5f7" };
        format!(
            "{EMBED_FIX_CSS}html,body{{background:var(--bg,{fallback_bg})}}{}",
            self.current_tokens_css()
        )
    }
}
