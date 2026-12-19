//! 六套正式界面方案与 12 套明暗主题令牌（每套方案均内置独立亮色与暗色主题，01 编年刊印为默认）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 界面与原生阅读器共用的语义调色板（每套方案独立配置亮色与暗色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Palette {
    pub bg: &'static str,
    pub panel: &'static str,
    pub card: &'static str,
    pub line: &'static str,
    pub fg: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub user: &'static str,
    pub tool: &'static str,
    pub answer: &'static str,
    pub err: &'static str,
    pub code_bg: &'static str,
    pub code_fg: &'static str,
    pub code_line: &'static str,
    pub hover: &'static str,
    pub th: &'static str,
    pub quote: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrandHsl {
    pub light: &'static str,
    pub dark: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub brand: BrandHsl,
    pub flow: [&'static str; 4],
    pub light: Palette,
    pub dark: Palette,
}

/// 六套正式保留的界面方案（已移除旧版基线及 A/B/C 方案，01 编年刊印为默认）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiScheme {
    #[default]
    Editorial,
    Trace,
    Ledger,
    Monochrome,
    Desk,
    Filmstrip,
}

impl UiScheme {
    pub const ALL: [UiScheme; 6] = [
        UiScheme::Editorial,
        UiScheme::Trace,
        UiScheme::Ledger,
        UiScheme::Monochrome,
        UiScheme::Desk,
        UiScheme::Filmstrip,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            UiScheme::Editorial => "editorial",
            UiScheme::Trace => "trace",
            UiScheme::Ledger => "ledger",
            UiScheme::Monochrome => "monochrome",
            UiScheme::Desk => "desk",
            UiScheme::Filmstrip => "filmstrip",
        }
    }

    /// 兼容旧版缓存：遗留的 classic/m3e/archive/glass 统一回退到默认 01 编年刊印。
    pub fn normalize(v: Option<&str>) -> Self {
        match v {
            Some("editorial") => UiScheme::Editorial,
            Some("trace") => UiScheme::Trace,
            Some("ledger") => UiScheme::Ledger,
            Some("monochrome") => UiScheme::Monochrome,
            Some("desk") => UiScheme::Desk,
            Some("filmstrip") => UiScheme::Filmstrip,
            _ => DEFAULT_UI_SCHEME,
        }
    }

    pub fn next(self) -> Self {
        match self {
            UiScheme::Editorial => UiScheme::Trace,
            UiScheme::Trace => UiScheme::Ledger,
            UiScheme::Ledger => UiScheme::Monochrome,
            UiScheme::Monochrome => UiScheme::Desk,
            UiScheme::Desk => UiScheme::Filmstrip,
            UiScheme::Filmstrip => UiScheme::Editorial,
        }
    }

    pub fn spec(self) -> &'static UiSchemeSpec {
        UI_SCHEMES
            .iter()
            .find(|s| s.id == self)
            .unwrap_or(&UI_SCHEMES[0])
    }

    pub fn preset(self) -> &'static ThemePreset {
        get_preset(self.spec().default_preset_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiSchemeSpec {
    pub id: UiScheme,
    pub code: &'static str,
    pub name: &'static str,
    pub short_name: &'static str,
    pub desc: &'static str,
    pub default_preset_id: &'static str,
    pub swatches_light: [&'static str; 3],
    pub swatches_dark: [&'static str; 3],
}

pub const DEFAULT_UI_SCHEME: UiScheme = UiScheme::Editorial;
pub const DEFAULT_PRESET_ID: &str = "editorial";

pub const UI_SCHEMES: &[UiSchemeSpec] = &[
    UiSchemeSpec {
        id: UiScheme::Editorial,
        code: "01",
        name: "01 · 编年刊印",
        short_name: "01 · 编年刊印",
        desc: "瑞士排印技术纪要，左侧目录与左边注阅读页，中间推理与工具事件收束为时间比例尺流水带",
        default_preset_id: "editorial",
        swatches_light: ["#F7F5F0", "#1A1D1F", "#B83B2A"],
        swatches_dark: ["#161412", "#EEE9DF", "#E36B58"],
    },
    UiSchemeSpec {
        id: UiScheme::Trace,
        code: "02",
        name: "02 · 轨迹检视台",
        short_name: "02 · 轨迹检视",
        desc: "无常驻左栏的全宽执行审计台，顶置多轨时间刻度尺、指令结论对照与右侧实时 JSON 检视器",
        default_preset_id: "trace",
        swatches_light: ["#F2F5F4", "#121C19", "#0D8A65"],
        swatches_dark: ["#111615", "#E6EFEA", "#2DD4A0"],
    },
    UiSchemeSpec {
        id: UiScheme::Ledger,
        code: "03",
        name: "03 · 瓷白资产台",
        short_name: "03 · 瓷白资产",
        desc: "按项目目录分组，顶部自动提取交付产物货架，支持轮次账本、Markdown 与 JSONL 三态秒切",
        default_preset_id: "ledger",
        swatches_light: ["#EDF0F5", "#111827", "#1E56D9"],
        swatches_dark: ["#0F141D", "#EDF2FA", "#6094FF"],
    },
    UiSchemeSpec {
        id: UiScheme::Monochrome,
        code: "04",
        name: "04 · 单焦墨页",
        short_name: "04 · 单焦墨页",
        desc: "高对比度纯黑白沉浸式原生 Markdown 舱，零常驻侧栏与悬浮命令胶囊，工具记录收束为单行细线表",
        default_preset_id: "monochrome",
        swatches_light: ["#FAFAFA", "#0B0B0C", "#52525B"],
        swatches_dark: ["#0B0B0C", "#F5F5F7", "#A1A1AA"],
    },
    UiSchemeSpec {
        id: UiScheme::Desk,
        code: "05",
        name: "05 · 双联书桌",
        short_name: "05 · 双联书桌",
        desc: "最左 64px 竖轨直切 Claude / Codex / AGY 三端来源，中央左右对开对照提问推理与结论核验表",
        default_preset_id: "desk",
        swatches_light: ["#F3F4EF", "#18211B", "#256445"],
        swatches_dark: ["#121714", "#EAF0EC", "#5AC48F"],
    },
    UiSchemeSpec {
        id: UiScheme::Filmstrip,
        code: "06",
        name: "06 · 暗室胶片台",
        short_name: "06 · 暗室胶片",
        desc: "顶部横向跨端胶片带速览 Claude / AGY / Codex 近期会话，下方展开宋体读本与右侧工具参数速查台",
        default_preset_id: "filmstrip",
        swatches_light: ["#F6F2EC", "#1F1A16", "#AD5C18"],
        swatches_dark: ["#151311", "#F3EDE4", "#E39246"],
    },
];

pub fn hex_to_rgb(hex: &str) -> (u8, u8, u8) {
    let h = hex.trim_start_matches('#');
    let expanded: String;
    let src = if h.len() == 3 {
        expanded = h.chars().flat_map(|c| [c, c]).collect();
        expanded.as_str()
    } else {
        h
    };
    let v = u32::from_str_radix(src, 16).unwrap_or(0);
    (
        ((v >> 16) & 255) as u8,
        ((v >> 8) & 255) as u8,
        (v & 255) as u8,
    )
}

pub fn rgba(hex: &str, alpha: f64) -> String {
    let (r, g, b) = hex_to_rgb(hex);
    format!("rgba({r},{g},{b},{alpha})")
}

/// hex -> CSS HSL 三元组字符串（"H S% L%"）。
pub fn hex_to_hsl(hex: &str) -> String {
    let (r0, g0, b0) = hex_to_rgb(hex);
    let r = f64::from(r0) / 255.0;
    let g = f64::from(g0) / 255.0;
    let b = f64::from(b0) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let (mut h, mut s) = (0.0, 0.0);
    if (max - min).abs() > f64::EPSILON {
        let d = max - min;
        s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        if (max - r).abs() <= f64::EPSILON {
            h = (g - b) / d + if g < b { 6.0 } else { 0.0 };
        } else if (max - g).abs() <= f64::EPSILON {
            h = (b - r) / d + 2.0;
        } else {
            h = (r - g) / d + 4.0;
        }
        h /= 6.0;
    }
    format!(
        "{} {}% {}%",
        (h * 360.0).round() as i32,
        (s * 100.0).round() as i32,
        (l * 100.0).round() as i32
    )
}

/// 调色板 -> 全局 CSS 语义变量映射（同时服务外壳与原生阅读器）。
pub fn palette_to_tokens(p: &Palette, dark: bool, _scheme: UiScheme) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("--bg".into(), p.bg.into());
    m.insert("--panel".into(), p.panel.into());
    m.insert("--card".into(), p.card.into());
    m.insert("--line".into(), p.line.into());
    m.insert("--fg".into(), p.fg.into());
    m.insert("--muted".into(), p.muted.into());
    m.insert("--accent".into(), p.accent.into());
    m.insert(
        "--accent-soft".into(),
        rgba(p.accent, if dark { 0.16 } else { 0.10 }),
    );
    m.insert("--user".into(), p.user.into());
    m.insert("--tool".into(), p.tool.into());
    m.insert("--answer".into(), p.answer.into());
    m.insert("--err".into(), p.err.into());
    m.insert("--code-bg".into(), p.code_bg.into());
    m.insert("--code-fg".into(), p.code_fg.into());
    m.insert("--code-line".into(), p.code_line.into());
    m.insert("--hover".into(), p.hover.into());
    m.insert("--th".into(), p.th.into());
    m.insert("--quote".into(), p.quote.into());
    m
}

pub fn preset_conversation_tokens(
    preset: &ThemePreset,
    dark: bool,
    scheme: UiScheme,
) -> BTreeMap<String, String> {
    palette_to_tokens(
        if dark { &preset.dark } else { &preset.light },
        dark,
        scheme,
    )
}

/// 调色板 -> 外壳 HSL 令牌映射。
pub fn palette_to_chrome_vars(p: &Palette) -> BTreeMap<String, String> {
    let bg = hex_to_hsl(p.bg);
    let fg = hex_to_hsl(p.fg);
    let panel = hex_to_hsl(p.panel);
    let hover = hex_to_hsl(p.hover);
    let muted = hex_to_hsl(p.muted);
    let line = hex_to_hsl(p.line);
    let err = hex_to_hsl(p.err);

    let mut m = BTreeMap::new();
    m.insert("--background".into(), bg.clone());
    m.insert("--foreground".into(), fg.clone());
    m.insert("--card-hsl".into(), hex_to_hsl(p.card));
    m.insert("--popover".into(), panel.clone());
    m.insert("--popover-foreground".into(), fg.clone());
    m.insert("--primary".into(), fg.clone());
    m.insert("--primary-foreground".into(), bg.clone());
    m.insert("--secondary".into(), hover.clone());
    m.insert("--secondary-foreground".into(), fg.clone());
    m.insert("--muted-hsl".into(), hover.clone());
    m.insert("--muted-foreground".into(), muted);
    m.insert("--accent-hsl".into(), hex_to_hsl(p.accent));
    m.insert("--destructive".into(), err);
    m.insert("--border".into(), line.clone());
    m.insert("--input".into(), line);
    m.insert("--sidebar".into(), panel);
    m.insert("--sidebar-foreground".into(), fg);
    m.insert("--rail".into(), bg);
    m
}

/// 6 套方案各自的专属明暗主题（共 12 套精调调色板）。
pub const PRESETS: &[ThemePreset] = &[
    // 01 · 编年刊印（暖印纸朱砂红 / 暖炭墨印）
    ThemePreset {
        id: "editorial",
        name: "01 · 编年刊印",
        brand: BrandHsl {
            light: "7 63% 44%",
            dark: "9 71% 62%",
        },
        flow: ["#B83B2A", "#1E555C", "#2D6A4F", "#8A6D3B"],
        light: Palette {
            bg: "#F7F5F0",
            panel: "#EFECE4",
            card: "#FBF9F5",
            line: "#DDD8CC",
            fg: "#1A1D1F",
            muted: "#575B5F",
            accent: "#B83B2A",
            user: "#B83B2A",
            tool: "#1E555C",
            answer: "#2D6A4F",
            err: "#B83B2A",
            code_bg: "#EFECE4",
            code_fg: "#1A1D1F",
            code_line: "#D7D1C4",
            hover: "#E6E2D8",
            th: "#EAE6DC",
            quote: "#B8B0A0",
        },
        dark: Palette {
            bg: "#161412",
            panel: "#1E1B18",
            card: "#24201C",
            line: "#35302A",
            fg: "#EEE9DF",
            muted: "#A8A095",
            accent: "#E36B58",
            user: "#E36B58",
            tool: "#5EB5BE",
            answer: "#6BC497",
            err: "#F07664",
            code_bg: "#110F0D",
            code_fg: "#E6E0D5",
            code_line: "#332E28",
            hover: "#2C2722",
            th: "#26221E",
            quote: "#5B5349",
        },
    },
    // 02 · 轨迹检视台（默认亮色：浅松霜灰碧玉；暗色：原定松岩黑翡翠）
    ThemePreset {
        id: "trace",
        name: "02 · 轨迹检视台",
        brand: BrandHsl {
            light: "162 83% 30%",
            dark: "161 66% 50%",
        },
        flow: ["#0D8A65", "#1E66C4", "#9A6700", "#C93B3B"],
        light: Palette {
            bg: "#F2F5F4",
            panel: "#E7ECEA",
            card: "#FFFFFF",
            line: "#CFD9D5",
            fg: "#121C19",
            muted: "#4A5C56",
            accent: "#0D8A65",
            user: "#1E66C4",
            tool: "#9A6700",
            answer: "#0D8A65",
            err: "#C93B3B",
            code_bg: "#EAF0EE",
            code_fg: "#121C19",
            code_line: "#C8D4CF",
            hover: "#DCE4E1",
            th: "#E4EBE8",
            quote: "#97AAA3",
        },
        dark: Palette {
            bg: "#111615",
            panel: "#161D1B",
            card: "#1B2422",
            line: "#273330",
            fg: "#E6EFEA",
            muted: "#8FA49C",
            accent: "#2DD4A0",
            user: "#60A5FA",
            tool: "#E5A93B",
            answer: "#2DD4A0",
            err: "#F87171",
            code_bg: "#0C1110",
            code_fg: "#D9E7E0",
            code_line: "#25312E",
            hover: "#222E2B",
            th: "#1A2320",
            quote: "#465B54",
        },
    },
    // 03 · 瓷白资产台（冷雾瓷白钴蓝 / 建筑深岩钴蓝）
    ThemePreset {
        id: "ledger",
        name: "03 · 瓷白资产台",
        brand: BrandHsl {
            light: "222 76% 48%",
            dark: "220 100% 69%",
        },
        flow: ["#1E56D9", "#157A3F", "#0E7490", "#64748B"],
        light: Palette {
            bg: "#EDF0F5",
            panel: "#F6F8FB",
            card: "#FFFFFF",
            line: "#D7DFEA",
            fg: "#111827",
            muted: "#4B5563",
            accent: "#1E56D9",
            user: "#1E56D9",
            tool: "#0E7490",
            answer: "#157A3F",
            err: "#C81E1E",
            code_bg: "#F1F4F9",
            code_fg: "#111827",
            code_line: "#D3DCE8",
            hover: "#E2E8F2",
            th: "#EAF0F7",
            quote: "#9AA8BE",
        },
        dark: Palette {
            bg: "#0F141D",
            panel: "#151C28",
            card: "#1B2433",
            line: "#2B374B",
            fg: "#EDF2FA",
            muted: "#95A4BC",
            accent: "#6094FF",
            user: "#6094FF",
            tool: "#38BDF8",
            answer: "#34D399",
            err: "#F87171",
            code_bg: "#0B1018",
            code_fg: "#E2EAF6",
            code_line: "#293549",
            hover: "#222D40",
            th: "#1A2332",
            quote: "#4B5E7B",
        },
    },
    // 04 · 单焦墨页（极简纯白墨黑 / 纯黑素白）
    ThemePreset {
        id: "monochrome",
        name: "04 · 单焦墨页",
        brand: BrandHsl {
            light: "240 4% 5%",
            dark: "240 10% 96%",
        },
        flow: ["#0B0B0C", "#3F3F46", "#71717A", "#A1A1AA"],
        light: Palette {
            bg: "#FAFAFA",
            panel: "#F4F4F5",
            card: "#FFFFFF",
            line: "#E2E2E6",
            fg: "#0B0B0C",
            muted: "#52525B",
            accent: "#0B0B0C",
            user: "#18181B",
            tool: "#3F3F46",
            answer: "#18181B",
            err: "#991B1B",
            code_bg: "#F3F3F5",
            code_fg: "#0B0B0C",
            code_line: "#DDDDE2",
            hover: "#EAEAEF",
            th: "#F0F0F3",
            quote: "#A1A1AA",
        },
        dark: Palette {
            bg: "#0B0B0C",
            panel: "#131316",
            card: "#18181C",
            line: "#2A2A30",
            fg: "#F5F5F7",
            muted: "#A1A1AA",
            accent: "#F5F5F7",
            user: "#E4E4E7",
            tool: "#A1A1AA",
            answer: "#E4E4E7",
            err: "#F87171",
            code_bg: "#111114",
            code_fg: "#F4F4F6",
            code_line: "#2A2A30",
            hover: "#232329",
            th: "#1B1B20",
            quote: "#52525B",
        },
    },
    // 05 · 双联书桌（浅桦木松针绿 / 深林夜书桌）
    ThemePreset {
        id: "desk",
        name: "05 · 双联书桌",
        brand: BrandHsl {
            light: "150 46% 27%",
            dark: "150 47% 56%",
        },
        flow: ["#256445", "#2B5B84", "#6B7C59", "#B9382C"],
        light: Palette {
            bg: "#F3F4EF",
            panel: "#EAEDE5",
            card: "#FCFDFB",
            line: "#D5DBD0",
            fg: "#18211B",
            muted: "#4C5C52",
            accent: "#256445",
            user: "#256445",
            tool: "#2B5B84",
            answer: "#1D6B44",
            err: "#B9382C",
            code_bg: "#EDF0E9",
            code_fg: "#18211B",
            code_line: "#CFD7C9",
            hover: "#E2E7DC",
            th: "#E7ECE1",
            quote: "#97A69B",
        },
        dark: Palette {
            bg: "#121714",
            panel: "#19201C",
            card: "#1F2823",
            line: "#2E3B33",
            fg: "#EAF0EC",
            muted: "#95A89C",
            accent: "#5AC48F",
            user: "#5AC48F",
            tool: "#74B0E3",
            answer: "#5AC48F",
            err: "#F07A6E",
            code_bg: "#0E1310",
            code_fg: "#E2EBE5",
            code_line: "#2C3931",
            hover: "#26322B",
            th: "#1C2520",
            quote: "#4D6055",
        },
    },
    // 06 · 暗室胶片台（默认亮色：暖相纸锻铜；暗色：原定暖炭暗室琥珀）
    ThemePreset {
        id: "filmstrip",
        name: "06 · 暗室胶片台",
        brand: BrandHsl {
            light: "27 76% 38%",
            dark: "29 74% 58%",
        },
        flow: ["#AD5C18", "#2B628C", "#2D6A4F", "#B83B2A"],
        light: Palette {
            bg: "#F6F2EC",
            panel: "#ECE6DC",
            card: "#FCF9F4",
            line: "#D8CFC2",
            fg: "#1F1A16",
            muted: "#5E544B",
            accent: "#AD5C18",
            user: "#AD5C18",
            tool: "#2B628C",
            answer: "#2D6A4F",
            err: "#B83B2A",
            code_bg: "#EFE9DF",
            code_fg: "#1F1A16",
            code_line: "#D3C8B9",
            hover: "#E4DCCF",
            th: "#EAE2D6",
            quote: "#A6998A",
        },
        dark: Palette {
            bg: "#151311",
            panel: "#1E1B18",
            card: "#25211D",
            line: "#38322C",
            fg: "#F3EDE4",
            muted: "#A69B8E",
            accent: "#E39246",
            user: "#E39246",
            tool: "#83B8DE",
            answer: "#72C493",
            err: "#EC7668",
            code_bg: "#110F0D",
            code_fg: "#EFE8DE",
            code_line: "#352F29",
            hover: "#2E2924",
            th: "#24201C",
            quote: "#60564D",
        },
    },
];

pub fn get_preset(id: &str) -> &'static ThemePreset {
    PRESETS.iter().find(|p| p.id == id).unwrap_or(&PRESETS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_schemes_with_editorial_default_and_twelve_palettes() {
        assert_eq!(UI_SCHEMES.len(), 6);
        assert_eq!(PRESETS.len(), 6);
        assert_eq!(DEFAULT_UI_SCHEME, UiScheme::Editorial);
        assert_eq!(UiScheme::normalize(None), UiScheme::Editorial);
        // 旧版方案自动迁移至 01 默认
        assert_eq!(UiScheme::normalize(Some("classic")), UiScheme::Editorial);
        assert_eq!(UiScheme::normalize(Some("m3e")), UiScheme::Editorial);
        assert_eq!(UiScheme::normalize(Some("archive")), UiScheme::Editorial);
        assert_eq!(UiScheme::normalize(Some("glass")), UiScheme::Editorial);

        for scheme in UiScheme::ALL {
            let preset = scheme.preset();
            assert_ne!(preset.light.bg, preset.dark.bg);
            assert_ne!(preset.light.fg, preset.dark.fg);
            let lt = preset_conversation_tokens(preset, false, scheme);
            let dt = preset_conversation_tokens(preset, true, scheme);
            assert!(lt.contains_key("--accent"));
            assert!(dt.contains_key("--accent"));
        }
        // 验证 02 与 06 的暗色主题保留原定色板，亮色主题为全新浅底
        let trace = UiScheme::Trace.preset();
        assert_eq!(trace.dark.bg, "#111615");
        assert_eq!(trace.dark.accent, "#2DD4A0");
        assert_eq!(trace.light.bg, "#F2F5F4");

        let film = UiScheme::Filmstrip.preset();
        assert_eq!(film.dark.bg, "#151311");
        assert_eq!(film.dark.accent, "#E39246");
        assert_eq!(film.light.bg, "#F6F2EC");
    }
}
