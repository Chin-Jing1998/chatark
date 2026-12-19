//! 导出引擎编排（build_from_records / text_artifacts / meta_dict）。

use crate::exporter::types::{BuildOptions, Conversation, RawRecord, TextArtifacts};
use crate::exporter::{classifier, model, render_html, render_js, render_md, timeutil, titler};
use chatark_shared::{MetaJson, ParseStats};
use serde_json::json;

pub fn build_from_records(
    records: &[RawRecord],
    stats: Option<ParseStats>,
    source_path: &str,
) -> Conversation {
    let opts = BuildOptions {
        source_path: Some(source_path.to_string()),
        data_limit: None,
        stats: stats.clone(),
    };
    let mut conv = model::build_conversation(records, &opts);
    conv.category = classifier::classify(&conv);
    conv.title = titler::make_title(&conv, 30);
    let st = stats.unwrap_or(ParseStats {
        total_lines: records.len(),
        bad_lines: 0,
        good_lines: records.len(),
    });
    conv.warnings.clear();
    if st.bad_lines > 0 {
        conv.warnings.push(format!("跳过 {} 坏行", st.bad_lines));
    }
    conv.parse_stats = st;
    conv
}

pub fn text_artifacts(conv: &Conversation, live: bool) -> TextArtifacts {
    TextArtifacts {
        md: render_md::render(conv),
        html: render_html::render(conv, live),
        data_js: render_js::render(conv, live),
    }
}

pub fn meta_dict(conv: &Conversation) -> MetaJson {
    let truncated_events = conv
        .events
        .iter()
        .filter(|e| e.truncated)
        .map(|e| {
            json!({
                "seq": e.seq,
                "type": e.etype.as_str(),
                "tool": e.tool_name,
                "originalBytes": e.original_bytes
            })
        })
        .collect();

    MetaJson {
        schema_version: Some(1),
        session_id: Some(conv.session_id.clone()),
        title: Some(if conv.title.is_empty() {
            "未命名会话".into()
        } else {
            conv.title.clone()
        }),
        title_source: None,
        category: Some(if conv.category.is_empty() {
            "其他".into()
        } else {
            conv.category.clone()
        }),
        model: conv.model.clone(),
        cwd: Some(conv.cwd.clone()),
        git_branch: Some(conv.git_branch.clone()),
        started_at: conv.started_at.clone(),
        ended_at: conv.ended_at.clone(),
        message_count: Some(conv.message_count),
        user_prompt_count: Some(conv.user_prompt_count),
        assistant_count: Some(conv.assistant_count),
        any_truncated: Some(conv.any_truncated),
        truncated_events: Some(truncated_events),
        source_path: Some(conv.source_path.clone()),
        exported_at: Some(timeutil::now_iso()),
        warnings: Some(conv.warnings.clone()),
        parse_stats: Some(conv.parse_stats.clone()),
        light: None,
        source_client: None,
        extra: serde_json::Map::new(),
    }
}
