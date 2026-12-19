//! 06 · 暗室胶片台：顶部跨端横向胶片带（Claude / AGY / Codex）+ 下方 62/38 宋体读本与右侧工具参数速查台。
//! 默认亮色为暖相纸锻铜主题，暗色完整保留原定暖炭暗室与琥珀铜色调。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_alert, icon_check, icon_file, icon_terminal};
use crate::components::markdown::NativeMarkdown;
use crate::components::{format_duration, short_cwd, short_time, source_css_class, summarize_text};
use crate::features::schemes::shared_views::{
    DetailStateBox, JsonlEventView, RawMarkdownView, SourceFilesBar, SourceFilterBar,
    ViewModeSwitch,
};
use crate::state::{AppStore, ContextMenuState, ReaderViewMode};
use chatark_shared::{ConversationDetail, NativeEvent, NativeEventKind};
use leptos::prelude::*;

#[component]
fn FilmstripReader(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let selected_tool = RwSignal::new(0usize);
    let src_cls = source_css_class(detail.source);
    let src_label = detail.source.label();
    let detail_vm = detail.clone();

    view! {
        <div class="film-stage">
            {move || match store.view_mode.get() {
                ReaderViewMode::Markdown => view! {
                    <div class="film-alt-scroll">
                        <div class="film-alt-bar">
                            <ViewModeSwitch store=store primary_label="胶片读本" />
                        </div>
                        <RawMarkdownView detail=detail_vm.clone() />
                    </div>
                }
                .into_any(),
                ReaderViewMode::Jsonl => view! {
                    <div class="film-alt-scroll">
                        <div class="film-alt-bar">
                            <ViewModeSwitch store=store primary_label="胶片读本" />
                        </div>
                        <JsonlEventView detail=detail_vm.clone() />
                    </div>
                }
                .into_any(),
                ReaderViewMode::Structured => {
                    let tool_events: Vec<(NativeEvent, Option<NativeEvent>)> = {
                        let mut out = Vec::new();
                        let mut i = 0;
                        while i < detail_vm.events.len() {
                            if detail_vm.events[i].kind == NativeEventKind::ToolCall {
                                let res = detail_vm
                                    .events
                                    .get(i + 1)
                                    .filter(|n| n.kind == NativeEventKind::ToolResult)
                                    .cloned();
                                out.push((detail_vm.events[i].clone(), res.clone()));
                                if res.is_some() {
                                    i += 1;
                                }
                            }
                            i += 1;
                        }
                        out
                    };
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
                    <div class="film-split">
                        <article class="film-reader">
                            <div class="film-reader-inner">
                            <header class="film-reader-hd">
                                <div class="row-between">
                                    <div class="row-gap">
                                        <span class=src_cls>{src_label}</span>
                                        <span class="mono muted" style="font-size:12px;">
                                            {format!("{} · {}", detail_vm.category, detail_vm.started_at_local)}
                                        </span>
                                    </div>
                                    <ViewModeSwitch store=store primary_label="胶片读本" />
                                </div>
                                <h1 class="film-title serif">{detail_vm.title.clone()}</h1>
                                <div class="film-meta mono muted">
                                    <span>{detail_vm.model.clone()}</span>
                                    <span>"·"</span>
                                    <span>{format_duration(detail_vm.duration_secs)}</span>
                                    <span>"·"</span>
                                    <span>{format!("{} 提问 / {} 工具", detail_vm.user_prompt_count, detail_vm.tool_call_count)}</span>
                                    <span>"·"</span>
                                    <span class="truncate">{short_cwd(&detail_vm.cwd)}</span>
                                </div>
                            </header>

                            <div class="film-prose">
                                {io_events
                                    .into_iter()
                                    .map(|ev| {
                                        let is_user = ev.kind == NativeEventKind::UserPrompt;
                                        view! {
                                            <section class=if is_user { "film-block user" } else { "film-block answer" }>
                                                <div class="film-block-hd mono">
                                                    <span>{if is_user { "发问 · QUESTION" } else { "纪要答复 · ANSWER" }}</span>
                                                    <span class="muted">{ev.time}</span>
                                                </div>
                                                <NativeMarkdown text=ev.text />
                                            </section>
                                        }
                                    })
                                    .collect_view()}
                            </div>

                            <SourceFilesBar store=store detail=detail_vm.clone() />
                            </div>
                        </article>

                        <aside class="film-console">
                            <div class="film-console-hd mono">
                                <span class="row-gap">
                                    {icon_terminal(13)}
                                    <span>"工具调用与参数速查台"</span>
                                </span>
                                <span class="muted">{format!("{} 步", tool_events.len())}</span>
                            </div>

                            {if tool_events.is_empty() {
                                view! {
                                    <div class="empty-inline">"当前会话未产生工具调用记录"</div>
                                }
                                .into_any()
                            } else {
                                let detail_ref = tool_events.clone();
                                view! {
                                    <div class="film-console-body">
                                        <div class="film-tool-list">
                                            {tool_events
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, (call, res))| {
                                                    let name = call.tool_name.clone().unwrap_or_else(|| "tool".into());
                                                    let is_err = call.is_error || res.as_ref().is_some_and(|r| r.is_error);
                                                    view! {
                                                        <button
                                                            class=move || {
                                                                if selected_tool.get() == idx {
                                                                    "film-tool-btn active mono"
                                                                } else {
                                                                    "film-tool-btn mono"
                                                                }
                                                            }
                                                            on:click=move |_| selected_tool.set(idx)
                                                        >
                                                            <span>{format!("{:02}", idx + 1)}</span>
                                                            <span class="truncate">{name}</span>
                                                            <span class="spacer" />
                                                            <span class="muted">{call.time}</span>
                                                            <span class=if is_err { "st-err" } else { "st-ok" }>
                                                                {if is_err { icon_alert(11).into_any() } else { icon_check(11).into_any() }}
                                                            </span>
                                                        </button>
                                                    }
                                                })
                                                .collect_view()}
                                        </div>

                                        <div class="film-tool-inspector">
                                            {move || {
                                                let idx = selected_tool.get();
                                                let Some((call, res)) = detail_ref.get(idx).cloned() else {
                                                    return view! { <div class="empty-inline">"选择左侧工具查看参数"</div> }.into_any();
                                                };
                                                let inp = call
                                                    .tool_input
                                                    .as_ref()
                                                    .and_then(|v| serde_json::to_string_pretty(v).ok())
                                                    .unwrap_or_else(|| call.text.clone());
                                                view! {
                                                    <>
                                                        <div class="insp-label mono">
                                                            {format!("参数输入 · {}", call.tool_name.as_deref().unwrap_or("tool"))}
                                                        </div>
                                                        <pre class="insp-pre mono"><code>{summarize_text(&inp, 1600)}</code></pre>
                                                        {res.map(|r| {
                                                            view! {
                                                                <div style="margin-top:10px;">
                                                                    <div class="insp-label mono">"返回输出"</div>
                                                                    <pre class="insp-pre mono"><code>{summarize_text(&r.text, 1600)}</code></pre>
                                                                </div>
                                                            }
                                                        })}
                                                    </>
                                                }
                                                .into_any()
                                            }}
                                        </div>
                                    </div>
                                }
                                .into_any()
                            }}

                            {if !detail_vm.artifacts.is_empty() {
                                Some(view! {
                                    <div class="film-art-foot">
                                        <div class="insp-label mono">"产物索引"</div>
                                        <div class="artifact-chip-list">
                                            {detail_vm
                                                .artifacts
                                                .iter()
                                                .take(6)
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
                                                            {icon_file(11)}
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
                        </aside>
                    </div>
                }
                .into_any()
                }
            }}
        </div>
    }
}

#[component]
pub fn FilmstripScheme(store: AppStore) -> impl IntoView {
    let filtered = Memo::new(move |_| store.filtered_summaries());

    view! {
        <div class="scheme-filmstrip">
            <section class="film-strip-band">
                <div class="film-band-top">
                    <SourceFilterBar store=store />
                    <input
                        class="film-filter-input"
                        type="text"
                        placeholder="按关键词筛选胶片帧..."
                        prop:value=move || store.filter_query.get()
                        on:input=move |ev| store.filter_query.set(event_target_value(&ev))
                    />
                </div>

                <div class="film-cards-track">
                    {move || {
                        let list = filtered.get();
                        if list.is_empty() {
                            return view! {
                                <div class="empty-inline">"当前筛选下暂无会话帧"</div>
                            }
                            .into_any();
                        }
                        list.into_iter()
                            .take(36)
                            .enumerate()
                            .map(|(idx, conv)| {
                                let cid = conv.id.clone();
                                let cid_click = conv.id.clone();
                                let title_click = conv.title.clone();
                                let conv_ctx = conv.clone();
                                let src_cls = source_css_class(conv.source);
                                let src_lbl = conv.source.label();
                                let time_str = short_time(&conv.started_at);
                                let model_short = if conv.model.is_empty() {
                                    conv.category.clone()
                                } else {
                                    conv.model.clone()
                                };
                                view! {
                                    <button
                                        class=move || {
                                            if store.active_id.get().as_deref() == Some(cid.as_str()) {
                                                "film-card active"
                                            } else {
                                                "film-card"
                                            }
                                        }
                                        on:click=move |_| store.open_conversation(cid_click.clone(), title_click.clone())
                                        on:contextmenu=move |ev: web_sys::MouseEvent| {
                                            ev.prevent_default();
                                            store.ctx_menu.set(Some(ContextMenuState {
                                                x: ev.client_x(),
                                                y: ev.client_y(),
                                                conv: conv_ctx.clone(),
                                            }));
                                        }
                                    >
                                        <div class="film-card-hd mono">
                                            <span class=src_cls>{src_lbl}</span>
                                            <span class="muted">{format!("F{:02}", idx + 1)}</span>
                                        </div>
                                        <div class="film-card-title">{conv.title}</div>
                                        <div class="film-card-ft mono muted">
                                            <span class="truncate">{model_short}</span>
                                            <span class="film-card-time">{time_str}</span>
                                        </div>
                                    </button>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </div>
            </section>

            {move || match store.active_detail.get() {
                Some(detail) if !store.detail_loading.get() => {
                    view! { <FilmstripReader store=store detail=detail /> }.into_any()
                }
                _ => view! { <DetailStateBox store=store /> }.into_any(),
            }}
        </div>
    }
}
