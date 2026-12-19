//! 01 · 编年刊印（默认方案）：暖印纸瑞士排印技术纪要，左侧索引栏 + 左边注阅读页 + 比例轨迹折叠带。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_chevron_down, icon_chevron_right, icon_pin, icon_star};
use crate::components::markdown::NativeMarkdown;
use crate::components::{format_duration, short_cwd, source_css_class, summarize_text};
use crate::features::schemes::shared_views::{
    ConversationListPanel, DetailStateBox, ExecutionRuler, JsonlEventView, RawMarkdownView,
    SourceFilesBar, ViewModeSwitch,
};
use crate::state::{AppStore, ReaderViewMode};
use chatark_shared::{ConversationDetail, NativeEvent, NativeEventKind};
use leptos::prelude::*;

/// 将平铺事件序列按用户提问/中间轨迹/最终答复分组为编年条目，中间推理与工具默认收束为可展开轨迹带。
enum EditorialBlock {
    Prompt(NativeEvent),
    TraceBundle(Vec<NativeEvent>),
    Answer(NativeEvent),
}

fn group_editorial_blocks(events: &[NativeEvent]) -> Vec<EditorialBlock> {
    let mut blocks = Vec::new();
    let mut trace_buf: Vec<NativeEvent> = Vec::new();

    let flush_trace = |buf: &mut Vec<NativeEvent>, out: &mut Vec<EditorialBlock>| {
        if !buf.is_empty() {
            out.push(EditorialBlock::TraceBundle(std::mem::take(buf)));
        }
    };

    for ev in events {
        match ev.kind {
            NativeEventKind::UserPrompt => {
                flush_trace(&mut trace_buf, &mut blocks);
                blocks.push(EditorialBlock::Prompt(ev.clone()));
            }
            NativeEventKind::Answer => {
                flush_trace(&mut trace_buf, &mut blocks);
                blocks.push(EditorialBlock::Answer(ev.clone()));
            }
            NativeEventKind::Thinking | NativeEventKind::ToolCall | NativeEventKind::ToolResult => {
                trace_buf.push(ev.clone());
            }
        }
    }
    flush_trace(&mut trace_buf, &mut blocks);
    blocks
}

#[component]
fn TraceBundleRow(events: Vec<NativeEvent>) -> impl IntoView {
    let expanded = RwSignal::new(false);
    let total = events.len();
    let tool_cnt = events
        .iter()
        .filter(|e| e.kind == NativeEventKind::ToolCall)
        .count();
    let think_cnt = events
        .iter()
        .filter(|e| e.kind == NativeEventKind::Thinking)
        .count();
    let err_cnt = events.iter().filter(|e| e.is_error).count();
    let start_time = events.first().map(|a| a.time.clone()).unwrap_or_default();
    let end_time = events
        .last()
        .map(|b| b.time.clone())
        .filter(|t| !t.is_empty() && *t != start_time);
    let tool_names: Vec<String> = {
        let mut names = Vec::new();
        for e in &events {
            if let Some(ref n) = e.tool_name {
                if !names.contains(n) && names.len() < 4 {
                    names.push(n.clone());
                }
            }
        }
        names
    };

    view! {
        <div class="ed-row ed-trace-row">
            <div class="ed-margin mono">
                <span class="ed-tag">"过程"</span>
                <span class="ed-time">{start_time}</span>
                {end_time.map(|et| view! { <span class="ed-time ed-time-end">{et}</span> })}
            </div>
            <div class="ed-col">
                <button
                    class="ed-trace-toggle"
                    on:click=move |_| expanded.update(|v| *v = !*v)
                >
                    <span class="row-gap">
                        {move || {
                            if expanded.get() {
                                icon_chevron_down(14).into_any()
                            } else {
                                icon_chevron_right(14).into_any()
                            }
                        }}
                        <strong>{format!("中间执行轨迹 · {total} 条事件")}</strong>
                        <span class="muted mono" style="font-size:12px;">
                            {format!("{think_cnt} 推理 / {tool_cnt} 工具")}
                            {if err_cnt > 0 { format!(" / {err_cnt} 异常") } else { String::new() }}
                        </span>
                    </span>
                    <span class="ed-tool-pills mono">
                        {tool_names
                            .into_iter()
                            .map(|n| view! { <span class="ed-tool-pill">{n}</span> })
                            .collect_view()}
                    </span>
                </button>

                <Show when=move || expanded.get()>
                    <div class="ed-trace-body">
                        {events
                            .iter()
                            .cloned()
                            .map(|ev| {
                                let label = ev
                                    .tool_name
                                    .clone()
                                    .unwrap_or_else(|| ev.kind.label().to_string());
                                let status_cls = if ev.is_error {
                                    "trace-ev err"
                                } else {
                                    "trace-ev"
                                };
                                let payload = if !ev.text.trim().is_empty() {
                                    ev.text.clone()
                                } else if let Some(ref inp) = ev.tool_input {
                                    serde_json::to_string_pretty(inp).unwrap_or_default()
                                } else {
                                    String::new()
                                };
                                view! {
                                    <div class=status_cls>
                                        <div class="trace-ev-hd mono">
                                            <span>{format!("#{:02}", ev.seq)}</span>
                                            <span class="trace-ev-kind">{ev.kind.label()}</span>
                                            <strong>{label}</strong>
                                            <span class="spacer" />
                                            <span class="muted">{ev.time}</span>
                                        </div>
                                        {if !payload.is_empty() {
                                            Some(view! {
                                                <pre class="trace-ev-pre mono">{summarize_text(&payload, 900)}</pre>
                                            })
                                        } else {
                                            None
                                        }}
                                    </div>
                                }
                            })
                            .collect_view()}
                    </div>
                </Show>
            </div>
        </div>
    }
}

#[component]
fn EditorialMonograph(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let src_cls = source_css_class(detail.source);
    let src_label = detail.source.label();
    let detail_vm = detail.clone();
    let active_summary = store
        .summaries
        .get_untracked()
        .into_iter()
        .find(|c| c.id == detail.id);

    view! {
        <article class="ed-paper">
            <header class="ed-colophon">
                <div class="ed-colophon-top">
                    <div class="row-gap">
                        <span class=src_cls>{src_label}</span>
                        <span class="ed-cat-label">{detail.category.clone()}</span>
                        {if detail.readonly {
                            Some(view! { <span class="ro-badge mono">"实时只读"</span> })
                        } else {
                            None
                        }}
                    </div>
                    <div class="row-gap">
                        <ViewModeSwitch store=store primary_label="刊印纪要" />
                        {active_summary.map(|s| {
                            let s_pin = s.clone();
                            let s_fav = s.clone();
                            view! {
                                <>
                                    <button
                                        class=if s.org.pinned { "icon-btn active" } else { "icon-btn" }
                                        title="置顶"
                                        on:click=move |_| store.toggle_org_flag(&s_pin, "pinned")
                                    >
                                        {icon_pin(14)}
                                    </button>
                                    <button
                                        class=if s.org.favorite { "icon-btn active" } else { "icon-btn" }
                                        title="收藏"
                                        on:click=move |_| store.toggle_org_flag(&s_fav, "favorite")
                                    >
                                        {icon_star(14)}
                                    </button>
                                </>
                            }
                        })}
                    </div>
                </div>

                <h1 class="ed-title serif">{detail.title.clone()}</h1>

                <div class="ed-meta-strip mono">
                    <span>{detail.started_at_local.clone()}</span>
                    <span>"·"</span>
                    <span>{if detail.model.is_empty() { "未记录模型".into() } else { detail.model.clone() }}</span>
                    <span>"·"</span>
                    <span>{format!("耗时 {}", format_duration(detail.duration_secs))}</span>
                    <span>"·"</span>
                    <span>{format!("{} 提问 / {} 工具调用", detail.user_prompt_count, detail.tool_call_count)}</span>
                    <span>"·"</span>
                    <span class="truncate">{short_cwd(&detail.cwd)}</span>
                </div>
            </header>

            {move || match store.view_mode.get() {
                ReaderViewMode::Markdown => view! {
                    <RawMarkdownView detail=detail_vm.clone() />
                }
                .into_any(),
                ReaderViewMode::Jsonl => view! {
                    <JsonlEventView detail=detail_vm.clone() />
                }
                .into_any(),
                ReaderViewMode::Structured => {
                    let blocks = group_editorial_blocks(&detail_vm.events);
                    view! {
                        <>
                            <ExecutionRuler detail=detail_vm.clone() />
                            <div class="ed-stream">
                                {blocks
                                    .into_iter()
                                    .map(|blk| match blk {
                                        EditorialBlock::Prompt(ev) => view! {
                                            <div class="ed-row ed-prompt-row">
                                                <div class="ed-margin mono">
                                                    <span class="ed-tag accent">"提问"</span>
                                                    <span class="ed-time">{ev.time}</span>
                                                </div>
                                                <div class="ed-col ed-prompt-body">
                                                    <NativeMarkdown text=ev.text />
                                                </div>
                                            </div>
                                        }
                                        .into_any(),
                                        EditorialBlock::TraceBundle(evs) => view! {
                                            <TraceBundleRow events=evs />
                                        }
                                        .into_any(),
                                        EditorialBlock::Answer(ev) => view! {
                                            <div class="ed-row ed-answer-row">
                                                <div class="ed-margin mono">
                                                    <span class="ed-tag answer">"答复"</span>
                                                    <span class="ed-time">{ev.time}</span>
                                                </div>
                                                <div class="ed-col ed-answer-body">
                                                    <NativeMarkdown text=ev.text />
                                                </div>
                                            </div>
                                        }
                                        .into_any(),
                                    })
                                    .collect_view()}
                            </div>
                        </>
                    }
                    .into_any()
                }
            }}

            <SourceFilesBar store=store detail=detail />
        </article>
    }
}

#[component]
pub fn EditorialScheme(store: AppStore) -> impl IntoView {
    view! {
        <div class="scheme-editorial">
            <aside class="ed-sidebar">
                <ConversationListPanel store=store />
            </aside>
            <main class="ed-stage">
                {move || match store.active_detail.get() {
                    Some(detail) if !store.detail_loading.get() => {
                        view! { <EditorialMonograph store=store detail=detail /> }.into_any()
                    }
                    _ => view! { <DetailStateBox store=store /> }.into_any(),
                }}
            </main>
        </div>
    }
}
