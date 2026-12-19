//! 高层两段式会话导出：先本地规则标题原子落盘五件套，后按需抢全局锁调 LLM 起名改目录。

use crate::app_paths::resolve_user_data_dir;
use crate::exporter::types::{Conversation, EventType};
use crate::exporter::{engine, gate, jsonl_parser, title_lock, titlegen, writer};
use crate::fs::rename::rename_conversation;
use chatark_shared::{MetaJson, TitleSourceKind};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleMode {
    Existing,
    Llm,
}

pub type LogFn<'a> = dyn Fn(&[(&str, String)]) + Send + Sync + 'a;

pub struct ExportArgs<'a> {
    pub source_jsonl: PathBuf,
    pub history_root: PathBuf,
    pub user_data: Option<PathBuf>,
    pub title_mode: TitleMode,
    pub use_title_lock: bool,
    pub on_log: Option<&'a LogFn<'a>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutcome {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<MetaJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unchanged: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_source: Option<TitleSourceKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub titled: Option<bool>,
}

/// gate 之外的入库判定：跳过 haiku 主导会话及 titlegen 等自动注入 prompt 派生会话。
pub fn skip_reason(conv: &Conversation) -> Option<&'static str> {
    if conv
        .model
        .as_deref()
        .is_some_and(|m| m.to_lowercase().contains("haiku"))
    {
        return Some("haiku 模型主导的查询/摘要会话，跳过导出");
    }
    if let Some(first_prompt) = conv
        .events
        .iter()
        .find(|e| e.etype == EventType::UserPrompt)
    {
        if titlegen::is_polluted_prompt(&first_prompt.text) {
            return Some("自动注入 prompt 派生的会话（如标题生成），跳过导出");
        }
    }
    None
}

fn decide_title(
    existing_meta: Option<&MetaJson>,
    src: &titlegen::TitleSource,
) -> (String, TitleSourceKind) {
    let Some(meta) = existing_meta else {
        return (titlegen::fallback_title(src), TitleSourceKind::Local);
    };
    let prev = meta.title.as_deref().unwrap_or("");
    if titlegen::is_fallback_allowed(Some(prev)) {
        let mut s = src.clone();
        s.existing_title = Some(prev.to_string());
        return (titlegen::fallback_title(&s), TitleSourceKind::Local);
    }
    (
        prev.to_string(),
        meta.title_source.unwrap_or(TitleSourceKind::Llm),
    )
}

fn needs_llm_title(meta: Option<&MetaJson>) -> bool {
    let Some(m) = meta else {
        return false;
    };
    m.title_source == Some(TitleSourceKind::Local)
        || titlegen::is_fallback_allowed(m.title.as_deref())
}

struct TitleStepOut {
    dir: PathBuf,
    meta: Option<MetaJson>,
    title_source: TitleSourceKind,
    titled: bool,
}

async fn apply_llm_title(
    args: &ExportArgs<'_>,
    user_data: &Path,
    mut cur: TitleStepOut,
    src: &titlegen::TitleSource,
) -> TitleStepOut {
    let emit = |fields: &[(&str, String)]| {
        if let Some(cb) = args.on_log {
            cb(fields);
        }
    };

    let locked = if args.use_title_lock {
        title_lock::acquire_title_lock(user_data).await
    } else {
        true
    };
    if !locked {
        emit(&[
            ("result", "title-locked".into()),
            ("dir", cur.dir.to_string_lossy().into_owned()),
        ]);
        return cur;
    }

    let generated = titlegen::generate_title(src, user_data).await;
    if args.use_title_lock {
        title_lock::release_title_lock(user_data);
    }

    let Some(title) = generated else {
        emit(&[
            ("result", "title-failed".into()),
            ("dir", cur.dir.to_string_lossy().into_owned()),
        ]);
        return cur;
    };

    match rename_conversation(&cur.dir, &title, TitleSourceKind::Llm) {
        Ok(new_path) => {
            cur.dir = new_path;
            cur.title_source = TitleSourceKind::Llm;
            cur.titled = true;
            if let Some(ref mut m) = cur.meta {
                m.title = Some(title.clone());
                m.title_source = Some(TitleSourceKind::Llm);
            }
            emit(&[
                ("result", "titled".into()),
                ("dir", cur.dir.to_string_lossy().into_owned()),
                ("title", title),
            ]);
            cur
        }
        Err(e) => {
            emit(&[
                ("result", "title-failed".into()),
                ("dir", cur.dir.to_string_lossy().into_owned()),
                ("reason", e.to_string()),
            ]);
            cur
        }
    }
}

/// 执行完整两段式会话导出。
pub async fn export_session(args: ExportArgs<'_>) -> ExportOutcome {
    let user_data = args.user_data.clone().unwrap_or_else(resolve_user_data_dir);
    let emit = |fields: &[(&str, String)]| {
        if let Some(cb) = args.on_log {
            cb(fields);
        }
    };

    let parsed = match jsonl_parser::read_all(&args.source_jsonl).await {
        Ok(p) => p,
        Err(e) => {
            let reason = format!("读取或解析转录失败：{e}");
            emit(&[("result", "read-failed".into()), ("reason", reason.clone())]);
            return ExportOutcome {
                ok: false,
                dir: None,
                meta: None,
                reason: Some(reason),
                skipped: None,
                unchanged: None,
                title_source: None,
                titled: None,
            };
        }
    };

    if !gate::should_export(&parsed) {
        let reason = "未达导出门槛（助手回合或实质消息不足）".to_string();
        emit(&[("result", "gate".into()), ("reason", reason.clone())]);
        return ExportOutcome {
            ok: false,
            dir: None,
            meta: None,
            reason: Some(reason),
            skipped: None,
            unchanged: None,
            title_source: None,
            titled: None,
        };
    }

    let src_str = args.source_jsonl.to_string_lossy().into_owned();
    let mut conv = engine::build_from_records(&parsed.records, Some(parsed.stats), &src_str);

    if let Some(skip) = skip_reason(&conv) {
        emit(&[("result", "skip".into()), ("reason", skip.into())]);
        return ExportOutcome {
            ok: false,
            dir: None,
            meta: None,
            reason: Some(skip.into()),
            skipped: Some(true),
            unchanged: None,
            title_source: None,
            titled: None,
        };
    }

    let existing = writer::find_existing(&args.history_root, &conv.session_id).await;
    let title_src = titlegen::TitleSource {
        cwd: conv.cwd.clone(),
        text: titlegen::sample_event_text(&conv.events, titlegen::SINGLE_BUDGET),
        existing_title: Some(conv.title.clone()),
    };

    if let Some(ref existing_dir) = existing {
        if writer::transcript_unchanged(existing_dir, &args.source_jsonl).await {
            let meta = writer::read_existing_meta(existing_dir).await;
            emit(&[
                ("result", "unchanged".into()),
                ("dir", existing_dir.to_string_lossy().into_owned()),
            ]);
            let retitle = args.title_mode == TitleMode::Llm
                && needs_llm_title(meta.as_ref())
                && !titlegen::is_cooling_down_at(&user_data);
            if !retitle {
                let ts = meta.as_ref().and_then(|m| m.title_source);
                return ExportOutcome {
                    ok: true,
                    dir: Some(existing_dir.to_string_lossy().into_owned()),
                    meta,
                    reason: None,
                    skipped: None,
                    unchanged: Some(true),
                    title_source: ts,
                    titled: None,
                };
            }
            let mut src_for_retitle = title_src.clone();
            if let Some(t) = meta.as_ref().and_then(|m| m.title.clone()) {
                src_for_retitle.existing_title = Some(t);
            }
            let init_ts = meta
                .as_ref()
                .and_then(|m| m.title_source)
                .unwrap_or(TitleSourceKind::Local);
            let step = apply_llm_title(
                &args,
                &user_data,
                TitleStepOut {
                    dir: existing_dir.clone(),
                    meta,
                    title_source: init_ts,
                    titled: false,
                },
                &src_for_retitle,
            )
            .await;
            return ExportOutcome {
                ok: true,
                dir: Some(step.dir.to_string_lossy().into_owned()),
                meta: step.meta,
                reason: None,
                skipped: None,
                unchanged: Some(true),
                title_source: Some(step.title_source),
                titled: Some(step.titled),
            };
        }
    }

    let existing_meta = match existing {
        Some(ref dir) => writer::read_existing_meta(dir).await,
        None => None,
    };
    let (decided_title, decided_source) = decide_title(existing_meta.as_ref(), &title_src);
    if !decided_title.is_empty() {
        conv.title = decided_title;
    }

    let arts = engine::text_artifacts(&conv, false);
    let category = if conv.category.is_empty() {
        "其他"
    } else {
        &conv.category
    };
    let target_dir = existing.clone().unwrap_or_else(|| {
        args.history_root
            .join(category)
            .join(writer::folder_name(&conv))
    });

    let write_res = match writer::write_export(
        &conv,
        &arts,
        &target_dir,
        Some(&args.source_jsonl),
        false,
        decided_source,
    ) {
        Ok(r) => r,
        Err(e) => {
            let reason = format!("落盘失败：{e}");
            emit(&[
                ("result", "write-failed".into()),
                ("reason", reason.clone()),
            ]);
            return ExportOutcome {
                ok: false,
                dir: None,
                meta: None,
                reason: Some(reason),
                skipped: None,
                unchanged: None,
                title_source: None,
                titled: None,
            };
        }
    };

    emit(&[
        ("result", "written".into()),
        ("dir", write_res.dir.to_string_lossy().into_owned()),
        ("title", conv.title.clone()),
        (
            "titleSource",
            serde_json::to_value(decided_source)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "local".into()),
        ),
    ]);

    let needs_llm = args.title_mode == TitleMode::Llm
        && (existing.is_none()
            || decided_source == TitleSourceKind::Local
            || titlegen::is_fallback_allowed(
                existing_meta.as_ref().and_then(|m| m.title.as_deref()),
            ));

    if !needs_llm {
        return ExportOutcome {
            ok: true,
            dir: Some(write_res.dir.to_string_lossy().into_owned()),
            meta: Some(write_res.meta),
            reason: None,
            skipped: None,
            unchanged: None,
            title_source: Some(decided_source),
            titled: None,
        };
    }

    let mut final_src = title_src;
    final_src.existing_title = Some(conv.title);
    let step = apply_llm_title(
        &args,
        &user_data,
        TitleStepOut {
            dir: write_res.dir,
            meta: Some(write_res.meta),
            title_source: decided_source,
            titled: false,
        },
        &final_src,
    )
    .await;

    ExportOutcome {
        ok: true,
        dir: Some(step.dir.to_string_lossy().into_owned()),
        meta: step.meta,
        reason: None,
        skipped: None,
        unchanged: None,
        title_source: Some(step.title_source),
        titled: Some(step.titled),
    }
}
