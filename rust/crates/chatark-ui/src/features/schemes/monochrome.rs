//! 04 · 单焦墨页：极端纯黑白零侧栏沉浸式原生 Markdown 舱 + 居中悬浮命令胶囊 + 单行细线工具表。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::markdown::NativeMarkdown;
use crate::components::{format_duration, short_cwd, summarize_text};
use crate::features::schemes::shared_views::{
    DetailStateBox, JsonlEventView, RawMarkdownView, SourceFilesBar, ViewModeSwitch,
};
use crate::state::{AppStore, ReaderViewMode};
use chatark_shared::{ConversationDetail, NativeEvent, NativeEventKind};
use leptos::prelude::*;

#[component]
fn MonoToolRow(call: NativeEvent, result: Option<NativeEvent>) -> impl IntoView {
    let open = RwSignal::new(false);
    let tool_name = call
        .tool_name
        .clone()
        .unwrap_or_else(|| call.kind.label().to_string());
    let summary = call
        .tool_input
        .as_ref()
        .map(|v| summarize_text(&v.to_string(), 64))
        .unwrap_or_else(|| summarize_text(&call.text, 64));
    let status = if call.is_error || result.as_ref().is_some_and(|r| r.is_error) {
        "ERR"
    } else {
        "OK"
    };
    let input_pretty = call
        .tool_input
        .as_ref()
        .and_then(|v| serde_json::to_string_pretty(v).ok())
        .unwrap_or_else(|| call.text.clone());

    view! {
        <div class="mono-tool-item">
            <button
                class="mono-tool-line mono"
                on:click=move |_| open.update(|v| *v = !*v)
            >
                <span class="mt-seq">{format!("{:02}", call.seq)}</span>
                <span class="mt-name">{tool_name}</span>
                <span class="mt-arg truncate">{summary}</span>
                <span class="mt-time muted">{call.time}</span>
                <span class="mt-st">{status}</span>
            </button>
            <Show when=move || open.get()>
                <div class="mono-tool-expand">
                    {if !input_pretty.trim().is_empty() {
                        Some(view! { <pre class="insp-pre mono"><code>{summarize_text(&input_pretty, 1400)}</code></pre> })
                    } else {
                        None
                    }}
                    {result.as_ref().map(|r| {
                        view! {
                            <pre class="insp-pre mono" style="margin-top:6px;">
                                <code>{summarize_text(&r.text, 1400)}</code>
                            </pre>
                        }
                    })}
                </div>
            </Show>
        </div>
    }
}

#[component]
fn MonochromeSheet(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let tool_count = detail
        .events
        .iter()
        .filter(|e| e.kind == NativeEventKind::ToolCall)
        .count();
    let detail_vm = detail.clone();

    view! {
        <div class="mono-scroll">
            <div class="mono-capsule">
                <div class="mono-cap-meta mono">
                    <strong>{detail.source.short_code()}</strong>
                    <span class="muted">"·"</span>
                    <span>{format_duration(detail.duration_secs)}</span>
                    <span class="muted">"·"</span>
                    <span>{format!("{tool_count} 步工具")}</span>
                </div>
                <span class="mono-cap-sep" />
                <ViewModeSwitch store=store primary_label="墨页" />
            </div>

            <article class="mono-sheet">
                <header class="mono-hd">
                    <div class="mono-kicker mono">
                        <span>{detail.source.label()}</span>
                        <span>"/"</span>
                        <span>{detail.category.clone()}</span>
                        <span>"/"</span>
                        <span>{detail.started_at_local.clone()}</span>
                        <span>"/"</span>
                        <span>{format_duration(detail.duration_secs)}</span>
                    </div>
                    <h1 class="mono-title">{detail.title.clone()}</h1>
                    <div class="mono-sub mono muted">
                        <span>{detail.model.clone()}</span>
                        <span>"·"</span>
                        <span>{short_cwd(&detail.cwd)}</span>
                    </div>
                </header>

                {move || match store.view_mode.get() {
                    ReaderViewMode::Markdown => view! { <RawMarkdownView detail=detail_vm.clone() /> }.into_any(),
                    ReaderViewMode::Jsonl => view! { <JsonlEventView detail=detail_vm.clone() /> }.into_any(),
                    ReaderViewMode::Structured => {
                        let mut tool_rows: Vec<(NativeEvent, Option<NativeEvent>)> = Vec::new();
                        let mut i = 0;
                        while i < detail_vm.events.len() {
                            if detail_vm.events[i].kind == NativeEventKind::ToolCall {
                                let res = detail_vm
                                    .events
                                    .get(i + 1)
                                    .filter(|n| n.kind == NativeEventKind::ToolResult)
                                    .cloned();
                                tool_rows.push((detail_vm.events[i].clone(), res.clone()));
                                if res.is_some() {
                                    i += 1;
                                }
                            }
                            i += 1;
                        }
                        let io_events: Vec<NativeEvent> = detail_vm
                            .events
                            .iter()
                            .filter(|e| {
                                matches!(
                                    e.kind,
                                    NativeEventKind::UserPrompt | NativeEventKind::Answer
                                )
                            })
                            .cloned()
                            .collect();
                        view! {
                            <>
                                <div class="mono-dialogue">
                                    {io_events
                                        .into_iter()
                                        .map(|ev| {
                                            let is_user = ev.kind == NativeEventKind::UserPrompt;
                                            view! {
                                                <section class=if is_user { "mono-turn user" } else { "mono-turn answer" }>
                                                    <div class="mono-turn-hd mono">
                                                        <span>{if is_user { "PROMPT" } else { "RESPONSE" }}</span>
                                                        <span class="muted">{ev.time}</span>
                                                    </div>
                                                    <NativeMarkdown text=ev.text />
                                                </section>
                                            }
                                        })
                                        .collect_view()}
                                </div>

                                {if !tool_rows.is_empty() {
                                    Some(view! {
                                        <section class="mono-tool-ledger">
                                            <div class="mono-ledger-hd mono">
                                                <span>"工具调用细线表（点击单行展开）"</span>
                                                <span>{format!("{} 次调用", tool_rows.len())}</span>
                                            </div>
                                            <div class="mono-tool-table">
                                                {tool_rows
                                                    .into_iter()
                                                    .map(|(call, res)| view! { <MonoToolRow call=call result=res /> })
                                                    .collect_view()}
                                            </div>
                                        </section>
                                    })
                                } else {
                                    None
                                }}
                            </>
                        }
                        .into_any()
                    }
                }}

                <SourceFilesBar store=store detail=detail />
            </article>
        </div>
    }
}

#[component]
pub fn MonochromeScheme(store: AppStore) -> impl IntoView {
    view! {
        <div class="scheme-monochrome">
            {move || match store.active_detail.get() {
                Some(detail) if !store.detail_loading.get() => {
                    view! { <MonochromeSheet store=store detail=detail /> }.into_any()
                }
                _ => view! { <DetailStateBox store=store /> }.into_any(),
            }}
        </div>
    }
}
