//! 02 · 轨迹检视台：零常驻左栏全宽执行审计工作台（默认亮色、暗色沿用松岩黑翡翠）。
//! 多轨执行比例尺 + 指令/结论对照 + 左右分屏实时步骤表与 JSON 检视器。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_alert, icon_check, icon_file};
use crate::components::markdown::NativeMarkdown;
use crate::components::{format_duration, short_cwd, source_css_class, summarize_text};
use crate::features::schemes::shared_views::{
    DetailStateBox, ExecutionRuler, JsonlEventView, RawMarkdownView, SourceFilesBar, ViewModeSwitch,
};
use crate::state::{AppStore, ReaderViewMode};
use chatark_shared::{ConversationDetail, NativeEventKind};
use leptos::prelude::*;

#[component]
fn TraceDeck(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let selected_seq = RwSignal::new(
        detail
            .events
            .iter()
            .find(|e| e.kind == NativeEventKind::ToolCall)
            .or_else(|| detail.events.first())
            .map(|e| e.seq)
            .unwrap_or(1),
    );
    let kind_filter = RwSignal::new("all");

    let first_prompt = detail
        .events
        .iter()
        .find(|e| e.kind == NativeEventKind::UserPrompt)
        .map(|e| e.text.clone())
        .unwrap_or_default();
    let final_answer = detail
        .events
        .iter()
        .rev()
        .find(|e| e.kind == NativeEventKind::Answer)
        .map(|e| e.text.clone())
        .unwrap_or_default();

    let src_cls = source_css_class(detail.source);
    let src_label = detail.source.label();
    let detail_vm = detail.clone();

    view! {
        <div class="trace-deck">
            <div class="trace-subbar">
                <div class="row-gap" style="min-width:0;">
                    <span class=src_cls>{src_label}</span>
                    <h1 class="trace-title truncate">{detail.title.clone()}</h1>
                </div>
                <div class="row-gap mono" style="flex-shrink:0;">
                    <span class="trace-metric">{format_duration(detail.duration_secs)}</span>
                    <span class="trace-metric">{format!("{} 步", detail.events.len())}</span>
                    <span class="trace-metric">{format!("{} 工具", detail.tool_call_count)}</span>
                    {if detail.error_count > 0 {
                        Some(view! { <span class="trace-metric err">{format!("{} 异常", detail.error_count)}</span> })
                    } else {
                        None
                    }}
                    <ViewModeSwitch store=store primary_label="轨迹检视" />
                </div>
            </div>

            {move || match store.view_mode.get() {
                ReaderViewMode::Markdown => view! {
                    <div class="trace-alt-scroll">
                        <RawMarkdownView detail=detail_vm.clone() />
                    </div>
                }
                .into_any(),
                ReaderViewMode::Jsonl => view! {
                    <div class="trace-alt-scroll">
                        <JsonlEventView detail=detail_vm.clone() />
                    </div>
                }
                .into_any(),
                ReaderViewMode::Structured => {
                    let events_for_table = detail_vm.events.clone();
                    let events_for_inspector = detail_vm.events.clone();
                    let artifacts_for_inspector = detail_vm.artifacts.clone();
                    let first_prompt_c = first_prompt.clone();
                    let final_answer_c = final_answer.clone();
                    view! {
                    <div class="trace-body">
                        <div class="trace-top-strip">
                            <ExecutionRuler detail=detail_vm.clone() />
                            <div class="trace-pair-grid">
                                <div class="trace-brief-box">
                                    <div class="trace-box-label mono">
                                        <span>"初始指令 · PROMPT"</span>
                                        <span class="muted">{short_cwd(&detail_vm.cwd)}</span>
                                    </div>
                                    <div class="trace-brief-text">
                                        {if first_prompt_c.is_empty() {
                                            "未提取到显式用户指令".to_string()
                                        } else {
                                            summarize_text(&first_prompt_c, 240)
                                        }}
                                    </div>
                                </div>
                                <div class="trace-brief-box">
                                    <div class="trace-box-label mono">
                                        <span>"最终交付结论 · DELIVERABLE"</span>
                                        <span class="muted">{detail_vm.model.clone()}</span>
                                    </div>
                                    <div class="trace-brief-text">
                                        {if final_answer_c.is_empty() {
                                            "未提取到最终答复段落".to_string()
                                        } else {
                                            summarize_text(&final_answer_c, 240)
                                        }}
                                    </div>
                                </div>
                            </div>
                        </div>

                        <div class="trace-split">
                            <section class="trace-table-pane">
                                <div class="trace-pane-hd">
                                    <span class="mono" style="font-size:12px;font-weight:600;">"执行步骤时间轴"</span>
                                    <div class="trace-filters">
                                        {[
                                            ("all", "全部"),
                                            ("tool", "工具"),
                                            ("think", "推理"),
                                            ("io", "问答"),
                                        ]
                                        .into_iter()
                                        .map(|(k, lbl)| {
                                            view! {
                                                <button
                                                    class=move || {
                                                        if kind_filter.get() == k {
                                                            "tf-btn active"
                                                        } else {
                                                            "tf-btn"
                                                        }
                                                    }
                                                    on:click=move |_| kind_filter.set(k)
                                                >
                                                    {lbl}
                                                </button>
                                            }
                                        })
                                        .collect_view()}
                                    </div>
                                </div>

                                <div class="trace-rows">
                                    {move || {
                                        let flt = kind_filter.get();
                                        events_for_table
                                            .iter()
                                            .filter(|e| match flt {
                                                "tool" => matches!(e.kind, NativeEventKind::ToolCall | NativeEventKind::ToolResult),
                                                "think" => e.kind == NativeEventKind::Thinking,
                                                "io" => matches!(e.kind, NativeEventKind::UserPrompt | NativeEventKind::Answer),
                                                _ => true,
                                            })
                                            .map(|ev| {
                                                let seq = ev.seq;
                                                let kind_tag = match ev.kind {
                                                    NativeEventKind::UserPrompt => "PROMPT",
                                                    NativeEventKind::Thinking => "THINK",
                                                    NativeEventKind::ToolCall => "CALL",
                                                    NativeEventKind::ToolResult => "RESULT",
                                                    NativeEventKind::Answer => "ANSWER",
                                                };
                                                let badge_cls = match ev.kind {
                                                    NativeEventKind::UserPrompt => "tk-badge user",
                                                    NativeEventKind::Thinking => "tk-badge think",
                                                    NativeEventKind::ToolCall | NativeEventKind::ToolResult => {
                                                        if ev.is_error {
                                                            "tk-badge err"
                                                        } else {
                                                            "tk-badge tool"
                                                        }
                                                    }
                                                    NativeEventKind::Answer => "tk-badge answer",
                                                };
                                                let title = ev
                                                    .tool_name
                                                    .clone()
                                                    .unwrap_or_else(|| summarize_text(&ev.text, 64));
                                                let sub = if ev.tool_name.is_some() {
                                                    ev.tool_input
                                                        .as_ref()
                                                        .map(|v| summarize_text(&v.to_string(), 68))
                                                        .unwrap_or_else(|| summarize_text(&ev.text, 68))
                                                } else {
                                                    String::new()
                                                };
                                                view! {
                                                    <button
                                                        class=move || {
                                                            if selected_seq.get() == seq {
                                                                "trace-row active"
                                                            } else {
                                                                "trace-row"
                                                            }
                                                        }
                                                        on:click=move |_| selected_seq.set(seq)
                                                    >
                                                        <span class="tr-seq mono">{format!("#{:02}", seq)}</span>
                                                        <span class="tr-off mono">{format!("+{:.1}s", ev.offset_secs)}</span>
                                                        <span class=badge_cls>{kind_tag}</span>
                                                        <span class="tr-main">
                                                            <span class="tr-name">{title}</span>
                                                            {if !sub.is_empty() {
                                                                Some(view! { <span class="tr-sub mono">{sub}</span> })
                                                            } else {
                                                                None
                                                            }}
                                                        </span>
                                                        <span class="tr-status">
                                                            {if ev.is_error {
                                                                view! { <span class="st-err">{icon_alert(12)}</span> }.into_any()
                                                            } else {
                                                                view! { <span class="st-ok">{icon_check(12)}</span> }.into_any()
                                                            }}
                                                        </span>
                                                    </button>
                                                }
                                            })
                                            .collect_view()
                                    }}
                                </div>
                            </section>

                            <section class="trace-inspector-pane">
                                {move || {
                                    let seq = selected_seq.get();
                                    let idx = events_for_inspector
                                        .iter()
                                        .position(|e| e.seq == seq)
                                        .unwrap_or(0);
                                    let Some(ev) = events_for_inspector.get(idx).cloned() else {
                                        return view! { <div class="empty-inline">"无选中事件"</div> }.into_any();
                                    };
                                    let pretty_json = ev
                                        .tool_input
                                        .as_ref()
                                        .and_then(|v| serde_json::to_string_pretty(v).ok());
                                    let paired_result = if ev.kind == NativeEventKind::ToolCall {
                                        events_for_inspector
                                            .get(idx + 1)
                                            .filter(|n| n.kind == NativeEventKind::ToolResult)
                                            .cloned()
                                    } else {
                                        None
                                    };
                                    // ToolCall 已通过 tool_input 完整展示 JSON 参数时，不再重复渲染同一份 ev.text
                                    let show_own_text = !ev.text.trim().is_empty()
                                        && !(ev.kind == NativeEventKind::ToolCall && pretty_json.is_some());

                                    view! {
                                        <div class="inspector-inner">
                                            <div class="trace-pane-hd mono">
                                                <span class="truncate">
                                                    {format!(
                                                        "检视器 · #{:02} {}",
                                                        ev.seq,
                                                        ev.tool_name.as_deref().unwrap_or(ev.kind.label())
                                                    )}
                                                </span>
                                                <span class="muted" style="flex-shrink:0;">
                                                    {format!("{} (+{:.1}s)", ev.time, ev.offset_secs)}
                                                </span>
                                            </div>
                                            <div class="inspector-scroll">
                                                {pretty_json.map(|js| {
                                                    view! {
                                                        <div class="insp-block">
                                                            <div class="insp-label mono">"工具输入参数 · JSON"</div>
                                                            <pre class="insp-pre mono"><code>{js}</code></pre>
                                                        </div>
                                                    }
                                                })}

                                                {paired_result.filter(|r| !r.text.trim().is_empty()).map(|res| {
                                                    view! {
                                                        <div class="insp-block">
                                                            <div class="insp-label mono">
                                                                {if res.is_error {
                                                                    "关联返回输出 · 异常"
                                                                } else {
                                                                    "关联返回输出 · RESULT"
                                                                }}
                                                            </div>
                                                            <pre class="insp-pre mono"><code>{summarize_text(&res.text, 2400)}</code></pre>
                                                        </div>
                                                    }
                                                })}

                                                {if show_own_text {
                                                    Some(view! {
                                                        <div class="insp-block">
                                                            <div class="insp-label mono">
                                                                {if matches!(ev.kind, NativeEventKind::Answer | NativeEventKind::UserPrompt) {
                                                                    "正文内容"
                                                                } else {
                                                                    "载荷 / 输出内容"
                                                                }}
                                                            </div>
                                                            {if matches!(ev.kind, NativeEventKind::Answer | NativeEventKind::UserPrompt) {
                                                                view! { <NativeMarkdown text=ev.text.clone() /> }.into_any()
                                                            } else {
                                                                view! { <pre class="insp-pre mono"><code>{summarize_text(&ev.text, 2400)}</code></pre> }.into_any()
                                                            }}
                                                        </div>
                                                    })
                                                } else {
                                                    None
                                                }}

                                                {if !artifacts_for_inspector.is_empty() {
                                                    Some(view! {
                                                        <div class="insp-block">
                                                            <div class="insp-label mono">"涉及产物与文件（点击原生预览）"</div>
                                                            <div class="artifact-chip-list">
                                                                {artifacts_for_inspector
                                                                    .iter()
                                                                    .cloned()
                                                                    .map(|a| {
                                                                        let path = a.path.clone();
                                                                        let clickable = path.starts_with('/');
                                                                        view! {
                                                                            <button
                                                                                class="art-chip mono"
                                                                                disabled=!clickable
                                                                                title=a.path
                                                                                on:click=move |_| {
                                                                                    if clickable {
                                                                                        store.open_file(path.clone());
                                                                                    }
                                                                                }
                                                                            >
                                                                                {icon_file(12)}
                                                                                <span>{a.name}</span>
                                                                            </button>
                                                                        }
                                                                    })
                                                                    .collect_view()}
                                                            </div>
                                                        </div>
                                                    })
                                                } else {
                                                    None
                                                }}
                                            </div>
                                        </div>
                                    }
                                    .into_any()
                                }}
                            </section>
                        </div>

                        <SourceFilesBar store=store detail=detail_vm.clone() />
                    </div>
                }
                .into_any()
                }
            }}
        </div>
    }
}

#[component]
pub fn TraceScheme(store: AppStore) -> impl IntoView {
    view! {
        <div class="scheme-trace">
            {move || match store.active_detail.get() {
                Some(detail) if !store.detail_loading.get() => {
                    view! { <TraceDeck store=store detail=detail /> }.into_any()
                }
                _ => view! { <DetailStateBox store=store /> }.into_any(),
            }}
        </div>
    }
}
