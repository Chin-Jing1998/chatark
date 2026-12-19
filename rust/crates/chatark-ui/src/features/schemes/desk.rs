//! 05 · 双联书桌：最左 68px 三端来源竖轨（全部/CC/CDX/AGY）+ 中央 48/52 左右对开对照（左指令与推理 ↔ 右结论与工具核验表）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_alert, icon_check, icon_file, icon_menu};
use crate::components::markdown::NativeMarkdown;
use crate::components::{format_duration, short_cwd, source_css_class, summarize_text};
use crate::features::schemes::shared_views::{
    DetailStateBox, JsonlEventView, RawMarkdownView, SourceFilesBar, ViewModeSwitch,
};
use crate::state::{AppStore, ReaderViewMode};
use chatark_shared::{ConversationDetail, NativeEvent, NativeEventKind, SourceClient};
use leptos::prelude::*;

#[component]
fn DeskSpread(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let expanded_verify = RwSignal::new(Option::<usize>::None);
    let src_cls = source_css_class(detail.source);
    let src_label = detail.source.label();
    let detail_vm = detail.clone();

    view! {
        <div class="desk-main">
            <header class="desk-header">
                <div class="row-gap" style="min-width:0;">
                    <span class=src_cls>{src_label}</span>
                    <h1 class="desk-title truncate">{detail.title.clone()}</h1>
                    <span class="mono muted" style="font-size:12px;flex-shrink:0;">
                        {format!("{} · {}", detail.model, format_duration(detail.duration_secs))}
                    </span>
                </div>
                <div class="row-gap" style="flex-shrink:0;">
                    <span class="mono muted truncate" style="font-size:12px;max-width:210px;">{short_cwd(&detail.cwd)}</span>
                    <ViewModeSwitch store=store primary_label="双联对开" />
                </div>
            </header>

            {move || match store.view_mode.get() {
                ReaderViewMode::Markdown => view! {
                    <div class="desk-alt-scroll"><RawMarkdownView detail=detail_vm.clone() /></div>
                }
                .into_any(),
                ReaderViewMode::Jsonl => view! {
                    <div class="desk-alt-scroll"><JsonlEventView detail=detail_vm.clone() /></div>
                }
                .into_any(),
                ReaderViewMode::Structured => {
                    let prompts: Vec<NativeEvent> = detail_vm
                        .events
                        .iter()
                        .filter(|e| e.kind == NativeEventKind::UserPrompt)
                        .cloned()
                        .collect();
                    let thoughts: Vec<NativeEvent> = detail_vm
                        .events
                        .iter()
                        .filter(|e| e.kind == NativeEventKind::Thinking)
                        .cloned()
                        .collect();
                    let answers: Vec<NativeEvent> = detail_vm
                        .events
                        .iter()
                        .filter(|e| e.kind == NativeEventKind::Answer)
                        .cloned()
                        .collect();
                    let mut verify_rows: Vec<(NativeEvent, Option<NativeEvent>)> = Vec::new();
                    let mut i = 0;
                    while i < detail_vm.events.len() {
                        if detail_vm.events[i].kind == NativeEventKind::ToolCall {
                            let res = detail_vm
                                .events
                                .get(i + 1)
                                .filter(|n| n.kind == NativeEventKind::ToolResult)
                                .cloned();
                            verify_rows.push((detail_vm.events[i].clone(), res.clone()));
                            if res.is_some() {
                                i += 1;
                            }
                        }
                        i += 1;
                    }
                    view! {
                    <div class="desk-spread">
                        <section class="desk-folio left">
                            <div class="folio-hd mono">
                                <span>"左页 · 用户指令与推理节点"</span>
                                <span class="muted">{format!("{} 提问 · {} 推理", prompts.len(), thoughts.len())}</span>
                            </div>
                            <div class="folio-scroll">
                                {prompts
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, p)| {
                                        view! {
                                            <div class="desk-prompt-block">
                                                <div class="desk-kicker mono">
                                                    <span>{format!("指令 {:02}", idx + 1)}</span>
                                                    <span class="muted">{p.time}</span>
                                                </div>
                                                <NativeMarkdown text=p.text />
                                            </div>
                                        }
                                    })
                                    .collect_view()}

                                {if !thoughts.is_empty() {
                                    Some(view! {
                                        <div class="desk-think-sec">
                                            <div class="desk-kicker mono">"推理决策链"</div>
                                            {thoughts
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, th)| {
                                                    view! {
                                                        <div class="desk-think-node">
                                                            <div class="mono muted" style="font-size:11.5px;margin-bottom:4px;">
                                                                {format!("节点 #{:02} · {}", idx + 1, th.time)}
                                                            </div>
                                                            <p class="desk-think-text">{summarize_text(&th.text, 520)}</p>
                                                        </div>
                                                    }
                                                })
                                                .collect_view()}
                                        </div>
                                    })
                                } else {
                                    None
                                }}
                            </div>
                        </section>

                        <section class="desk-folio right">
                            <div class="folio-hd mono">
                                <span>"右页 · 最终结论与工具核验表"</span>
                                <span class="muted">{format!("{} 答复 · {} 核验项", answers.len(), verify_rows.len())}</span>
                            </div>
                            <div class="folio-scroll">
                                {answers
                                    .into_iter()
                                    .enumerate()
                                    .map(|(idx, a)| {
                                        view! {
                                            <div class="desk-answer-block">
                                                <div class="desk-kicker mono">
                                                    <span>{format!("结论 {:02}", idx + 1)}</span>
                                                    <span class="muted">{a.time}</span>
                                                </div>
                                                <NativeMarkdown text=a.text />
                                            </div>
                                        }
                                    })
                                    .collect_view()}

                                {if !verify_rows.is_empty() {
                                    let rows_detail = verify_rows.clone();
                                    Some(view! {
                                        <div class="desk-verify-sec">
                                            <div class="desk-kicker mono">"工具执行核验表（点击展开载荷）"</div>
                                            <div class="desk-verify-table">
                                                {verify_rows
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(idx, (call, res))| {
                                                        let name = call.tool_name.clone().unwrap_or_else(|| "tool".into());
                                                        let arg = call
                                                            .tool_input
                                                            .as_ref()
                                                            .map(|v| summarize_text(&v.to_string(), 58))
                                                            .unwrap_or_else(|| summarize_text(&call.text, 58));
                                                        let is_err = call.is_error || res.as_ref().is_some_and(|r| r.is_error);
                                                        view! {
                                                            <button
                                                                class=move || {
                                                                    if expanded_verify.get() == Some(idx) {
                                                                        "dv-row active mono"
                                                                    } else {
                                                                        "dv-row mono"
                                                                    }
                                                                }
                                                                on:click=move |_| {
                                                                    expanded_verify.update(|cur| {
                                                                        *cur = if *cur == Some(idx) { None } else { Some(idx) };
                                                                    });
                                                                }
                                                            >
                                                                <span class="dv-tool">{name}</span>
                                                                <span class="dv-arg truncate">{arg}</span>
                                                                <span class=if is_err { "dv-st err" } else { "dv-st ok" }>
                                                                    {if is_err { icon_alert(12).into_any() } else { icon_check(12).into_any() }}
                                                                </span>
                                                            </button>
                                                        }
                                                    })
                                                    .collect_view()}
                                            </div>
                                            {move || {
                                                let idx = expanded_verify.get()?;
                                                let (call, res) = rows_detail.get(idx)?.clone();
                                                let inp = call
                                                    .tool_input
                                                    .as_ref()
                                                    .and_then(|v| serde_json::to_string_pretty(v).ok())
                                                    .unwrap_or_else(|| call.text.clone());
                                                Some(view! {
                                                    <div class="desk-verify-detail">
                                                        <pre class="insp-pre mono"><code>{summarize_text(&inp, 1200)}</code></pre>
                                                        {res.map(|r| {
                                                            view! {
                                                                <pre class="insp-pre mono" style="margin-top:6px;">
                                                                    <code>{summarize_text(&r.text, 1200)}</code>
                                                                </pre>
                                                            }
                                                        })}
                                                    </div>
                                                })
                                            }}
                                        </div>
                                    })
                                } else {
                                    None
                                }}

                                {if !detail_vm.artifacts.is_empty() {
                                    Some(view! {
                                        <div class="desk-art-sec">
                                            <div class="desk-kicker mono">"相关文件"</div>
                                            <div class="artifact-chip-list">
                                                {detail_vm
                                                    .artifacts
                                                    .iter()
                                                    .take(8)
                                                    .cloned()
                                                    .map(|a| {
                                                        let path = a.path.clone();
                                                        let clickable = path.starts_with('/');
                                                        view! {
                                                            <button
                                                                class="art-chip mono"
                                                                disabled=!clickable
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
                        </section>
                    </div>
                }
                .into_any()
                }
            }}

            <SourceFilesBar store=store detail=detail />
        </div>
    }
}

#[component]
pub fn DeskScheme(store: AppStore) -> impl IntoView {
    let total_all = move || store.summaries.get().len();
    let count_for = move |src: SourceClient| {
        store
            .by_source
            .get()
            .get(src.as_str())
            .copied()
            .unwrap_or(0)
    };

    view! {
        <div class="scheme-desk">
            <aside class="desk-rail">
                <button
                    class=move || {
                        if store.source_filter.get().is_none() {
                            "desk-rail-btn active"
                        } else {
                            "desk-rail-btn"
                        }
                    }
                    on:click=move |_| {
                        store.source_filter.set(None);
                        store.drawer_open.set(true);
                    }
                >
                    <span class="dr-code">"全部"</span>
                    <span class="dr-cnt mono">{total_all}</span>
                </button>
                {SourceClient::ALL
                    .into_iter()
                    .map(|src| {
                        view! {
                            <button
                                class=move || {
                                    if store.source_filter.get() == Some(src) {
                                        format!("desk-rail-btn active {}", src.as_str())
                                    } else {
                                        format!("desk-rail-btn {}", src.as_str())
                                    }
                                }
                                title=format!("筛选 {} 会话并展开目录", src.label())
                                on:click=move |_| {
                                    store.source_filter.set(Some(src));
                                    store.drawer_open.set(true);
                                }
                            >
                                <span class=format!("src-dot {}", src.as_str()) />
                                <span class="dr-code mono">{src.short_code()}</span>
                                <span class="dr-cnt mono">{move || count_for(src)}</span>
                            </button>
                        }
                    })
                    .collect_view()}

                <div class="spacer" />
                <button
                    class="desk-rail-btn"
                    title="打开三端目录"
                    on:click=move |_| store.drawer_open.update(|v| *v = !*v)
                >
                    {icon_menu(15)}
                    <span class="dr-cnt">"目录"</span>
                </button>
            </aside>

            {move || match store.active_detail.get() {
                Some(detail) if !store.detail_loading.get() => {
                    view! { <DeskSpread store=store detail=detail /> }.into_any()
                }
                _ => view! { <DetailStateBox store=store /> }.into_any(),
            }}
        </div>
    }
}
