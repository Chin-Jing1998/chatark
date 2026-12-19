//! 会话自动分类（cwd 路径规则优先 -> 提问关键词 -> 兜底「其他」）。

use crate::exporter::types::{Conversation, EventType};
use once_cell::sync::Lazy;
use regex::Regex;

struct CategoryRule {
    category: &'static str,
    cwd_pats: Vec<Regex>,
    kw_pats: Vec<Regex>,
}

fn compile_ci(patterns: &[&str]) -> Vec<Regex> {
    patterns
        .iter()
        .map(|p| Regex::new(&format!("(?i){p}")).expect("valid category regex"))
        .collect()
}

static RULES: Lazy<Vec<CategoryRule>> = Lazy::new(|| {
    vec![
        CategoryRule {
            category: "专利",
            cwd_pats: compile_ci(&[r"CN\d+", "patent", "专利"]),
            kw_pats: compile_ci(&[
                "权利要求",
                "专利",
                r"\bOA\b",
                "无效",
                "侵权",
                "交底书",
                "复审",
            ]),
        },
        CategoryRule {
            category: "学术",
            cwd_pats: compile_ci(&["academic", "paper", "论文", "thesis", "sciverse"]),
            kw_pats: compile_ci(&["论文", "文献", "综述", "引用", "期刊", "投稿"]),
        },
        CategoryRule {
            category: "编程开发",
            cwd_pats: compile_ci(&[
                r"\.git(/|$)",
                "/src/",
                "/code/",
                r"\brepos?\b",
                "claude.?code",
                "项目研究",
            ]),
            kw_pats: compile_ci(&[
                "代码", "函数", r"\bbug\b", "重构", "报错", "脚本", "调试", "编译",
            ]),
        },
        CategoryRule {
            category: "文档处理",
            cwd_pats: compile_ci(&["docx", "pandoc", "文档", r"\bword\b", "templates"]),
            kw_pats: compile_ci(&["转换", "排版", "导出", "格式", r"\bword\b", "pdf"]),
        },
        CategoryRule {
            category: "检索调研",
            cwd_pats: compile_ci(&["web-archive", "research", "调研"]),
            kw_pats: compile_ci(&["检索", "调研", "查证", "市场", "新闻", "事实核查"]),
        },
    ]
});

/// 按目录路径与摘要文本快速分类（供 AGY 实时扫描与通用规则复用）。
pub fn classify_by_hints(cwd: &str, text: &str) -> String {
    let cwd_l = cwd.to_lowercase();
    if !cwd_l.is_empty() {
        for rule in RULES.iter() {
            if rule.cwd_pats.iter().any(|re| re.is_match(&cwd_l)) {
                return rule.category.to_string();
            }
        }
    }
    let sample_l = text.to_lowercase();
    if !sample_l.is_empty() {
        for rule in RULES.iter() {
            if rule.kw_pats.iter().any(|re| re.is_match(&sample_l)) {
                return rule.category.to_string();
            }
        }
    }
    "其他".to_string()
}

pub fn classify(conv: &Conversation) -> String {
    let sample: String = conv
        .events
        .iter()
        .filter(|e| e.etype == EventType::UserPrompt)
        .map(|e| e.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(4000)
        .collect::<String>();

    classify_by_hints(&conv.cwd, &sample)
}
