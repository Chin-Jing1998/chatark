//! 03 · 瓷白资产台：按项目分组左侧目录 + 顶部产物货架 + 轮次账本（含水平工具管线）+ 右侧上下文与工具频次栏。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_alert, icon_check, icon_file, icon_package};
use crate::components::markdown::NativeMarkdown;
use crate::components::{
    format_bytes, format_duration, short_cwd, source_css_class, summarize_text,
};
use crate::features::schemes::shared_views::{
    ConversationListPanel, DetailStateBox, JsonlEventView, RawMarkdownView, ViewModeSwitch,
};
use crate::state::{AppStore, ReaderViewMode};
use chatark_shared::{ConversationDetail, NativeEvent, NativeEventKind};
use leptos::prelude::*;

struct TurnEntry {
    index: usize,
    prompt: Option<NativeEvent>,
    tools: Vec<(NativeEvent, Option<NativeEvent>)>,
    thinking: Vec<NativeEvent>,
    answers: Vec<NativeEvent>,
}

fn build_turns(events: &[NativeEvent]) -> Vec<TurnEntry> {
    let mut turns: Vec<TurnEntry> = Vec::new();
    let ensure_turn = |turns: &mut Vec<TurnEntry>| -> usize {
        if turns.is_empty() {
            turns.push(TurnEntry {
                index: 1,
                prompt: None,
                tools: Vec::new(),
                thinking: Vec::new(),
                answers: Vec::new(),
            });
        }
        turns.len() - 1
    };

    let mut i = 0;
    while i < events.len() {
        let ev = &events[i];
        match ev.kind {
            NativeEventKind::UserPrompt => {
                let idx = turns.len() + 1;
                turns.push(TurnEntry {
                    index: idx,
                    prompt: Some(ev.clone()),
                    tools: Vec::new(),
                    thinking: Vec::new(),
                    answers: Vec::new(),
                });
            }
            NativeEventKind::Thinking => {
                let ti = ensure_turn(&mut turns);
                turns[ti].thinking.push(ev.clone());
            }
            NativeEventKind::ToolCall => {
                let ti = ensure_turn(&mut turns);
                let result = events
                    .get(i + 1)
                    .filter(|n| n.kind == NativeEventKind::ToolResult)
                    .cloned();
                if result.is_some() {
                    i += 1;
                }
                turns[ti].tools.push((ev.clone(), result));
            }
            NativeEventKind::ToolResult => {
                let ti = ensure_turn(&mut turns);
                if let Some((_, res_slot)) = turns[ti].tools.iter_mut().find(|(_, r)| r.is_none()) {
                    *res_slot = Some(ev.clone());
                } else {
                    turns[ti].tools.push((ev.clone(), None));
                }
            }
            NativeEventKind::Answer => {
                let ti = ensure_turn(&mut turns);
                turns[ti].answers.push(ev.clone());
            }
        }
        i += 1;
    }
    turns
}

#[component]
fn LedgerTurnCard(turn: TurnEntry) -> impl IntoView {
    const DEFAULT_VISIBLE_TOOLS: usize = 8;
    let expanded_tool = RwSignal::new(Option::<usize>::None);
    let show_all_tools = RwSignal::new(false);
    let tool_pairs = turn.tools;
    let total_tools = tool_pairs.len();
    let tool_pairs_list = tool_pairs.clone();
    let tool_pairs_detail = tool_pairs.clone();

    view! {
        <section class="lg-turn">
            <div class="lg-turn-hd mono">
                <span class="lg-turn-num">{format!("轮次 {:02}", turn.index)}</span>
                {turn.prompt.as_ref().map(|p| view! { <span class="muted">{p.time.clone()}</span> })}
                <span class="spacer" />
                <span class="muted">
                    {format!("{} 思考 · {} 工具 · {} 答复", turn.thinking.len(), total_tools, turn.answers.len())}
                </span>
            </div>

            {turn.prompt.map(|p| {
                view! {
                    <div class="lg-prompt">
                        <div class="lg-block-label mono">"指令"</div>
                        <NativeMarkdown text=p.text />
                    </div>
                }
            })}

            {if total_tools > 0 {
                Some(view! {
                    <div class="lg-pipeline">
                        <div class="lg-block-label mono">
                            {format!("工具管线 · 共 {total_tools} 步（点击查看输入/返回）")}
                        </div>
                        <div class="lg-pipe-row">
                            {move || {
                                let limit = if show_all_tools.get() {
                                    total_tools
                                } else {
                                    DEFAULT_VISIBLE_TOOLS.min(total_tools)
                                };
                                tool_pairs_list
                                    .iter()
                                    .take(limit)
                                    .enumerate()
                                    .map(|(idx, (call, res))| {
                                        let name = call
                                            .tool_name
                                            .clone()
                                            .unwrap_or_else(|| call.kind.label().to_string());
                                        let is_err = call.is_error || res.as_ref().is_some_and(|r| r.is_error);
                                        view! {
                                            <button
                                                class=move || {
                                                    let active = expanded_tool.get() == Some(idx);
                                                    match (active, is_err) {
                                                        (true, true) => "lg-pipe-chip active err mono",
                                                        (true, false) => "lg-pipe-chip active mono",
                                                        (false, true) => "lg-pipe-chip err mono",
                                                        (false, false) => "lg-pipe-chip mono",
                                                    }
                                                }
                                                on:click=move |_| {
                                                    expanded_tool.update(|cur| {
                                                        if *cur == Some(idx) {
                                                            *cur = None;
                                                        } else {
                                                            *cur = Some(idx);
                                                        }
                                                    });
                                                }
                                            >
                                                <span>{format!("{:02}", idx + 1)}</span>
                                                <span>{name}</span>
                                                {if is_err {
                                                    icon_alert(11).into_any()
                                                } else {
                                                    icon_check(11).into_any()
                                                }}
                                            </button>
                                        }
                                    })
                                    .collect_view()
                            }}

                            {if total_tools > DEFAULT_VISIBLE_TOOLS {
                                let hidden = total_tools - DEFAULT_VISIBLE_TOOLS;
                                Some(view! {
                                    <button
                                        class="lg-pipe-more mono"
                                        on:click=move |_| show_all_tools.update(|v| *v = !*v)
                                    >
                                        {move || {
                                            if show_all_tools.get() {
                                                "收起工具列表".to_string()
                                            } else {
                                                format!("展开其余 {hidden} 步")
                                            }
                                        }}
                                    </button>
                                })
                            } else {
                                None
                            }}
                        </div>

                        {move || {
                            let idx = expanded_tool.get()?;
                            let (call, res) = tool_pairs_detail.get(idx)?.clone();
                            let input_txt = call
                                .tool_input
                                .as_ref()
                                .and_then(|v| serde_json::to_string_pretty(v).ok())
                                .unwrap_or_else(|| call.text.clone());
                            Some(view! {
                                <div class="lg-pipe-detail">
                                    {if !input_txt.trim().is_empty() {
                                        Some(view! {
                                            <pre class="insp-pre mono"><code>{summarize_text(&input_txt, 1400)}</code></pre>
                                        })
                                    } else {
                                        None
                                    }}
                                    {res.map(|r| {
                                        view! {
                                            <pre class="insp-pre mono" style="margin-top:6px;">
                                                <code>{summarize_text(&r.text, 1400)}</code>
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

            {turn
                .answers
                .into_iter()
                .map(|ans| {
                    view! {
                        <div class="lg-answer">
                            <div class="lg-block-label mono">"结论与输出"</div>
                            <NativeMarkdown text=ans.text />
                        </div>
                    }
                })
                .collect_view()}
        </section>
    }
}

#[component]
fn LedgerWorkspace(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let detail_vm = detail.clone();
    let src_cls = source_css_class(detail.source);
    let src_label = detail.source.label();
    let max_tool_cnt = detail
        .tool_stats
        .first()
        .map(|t| t.count)
        .unwrap_or(1)
        .max(1);

    view! {
        <div class="lg-main-wrap">
            <main class="lg-center">
                <header class="lg-header">
                    <div class="row-between">
                        <div class="row-gap" style="min-width:0;">
                            <span class=src_cls>{src_label}</span>
                            <h1 class="lg-title truncate">{detail.title.clone()}</h1>
                        </div>
                        <ViewModeSwitch store=store primary_label="轮次账本" />
                    </div>
                    <div class="lg-sub mono muted">
                        <span>{detail.started_at_local.clone()}</span>
                        <span>"·"</span>
                        <span>{detail.model.clone()}</span>
                        <span>"·"</span>
                        <span>{format_duration(detail.duration_secs)}</span>
                        <span>"·"</span>
                        <span class="truncate">{detail.cwd.clone()}</span>
                    </div>
                </header>

                {if !detail.artifacts.is_empty() {
                    Some(view! {
                        <section class="lg-shelf">
                            <div class="lg-shelf-hd mono">
                                <span class="row-gap">
                                    {icon_package(13)}
                                    <span>"交付产物与涉及文件货架"</span>
                                </span>
                                <span class="muted">{format!("{} 项", detail.artifacts.len())}</span>
                            </div>
                            <div class="lg-shelf-grid">
                                {detail
                                    .artifacts
                                    .iter()
                                    .take(8)
                                    .cloned()
                                    .map(|a| {
                                        let path = a.path.clone();
                                        let clickable = path.starts_with('/');
                                        let role_lbl = if a.role == "deliverable" { "交付" } else { "读写" };
                                        view! {
                                            <button
                                                class="lg-art-card"
                                                disabled=!clickable
                                                title=a.path
                                                on:click=move |_| {
                                                    if clickable {
                                                        store.open_file(path.clone());
                                                    }
                                                }
                                            >
                                                <div class="row-between">
                                                    <span class="lg-art-name truncate">{a.name}</span>
                                                    <span class="lg-art-role mono">{role_lbl}</span>
                                                </div>
                                                <div class="mono muted truncate" style="font-size:11px;margin-top:4px;">
                                                    {if clickable { "点击原生预览" } else { "正文提及文件" }}
                                                </div>
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        </section>
                    })
                } else {
                    None
                }}

                {move || match store.view_mode.get() {
                    ReaderViewMode::Markdown => view! { <RawMarkdownView detail=detail_vm.clone() /> }.into_any(),
                    ReaderViewMode::Jsonl => view! { <JsonlEventView detail=detail_vm.clone() /> }.into_any(),
                    ReaderViewMode::Structured => {
                        let turns = build_turns(&detail_vm.events);
                        view! {
                            <div class="lg-turns">
                                {turns
                                    .into_iter()
                                    .map(|t| view! { <LedgerTurnCard turn=t /> })
                                    .collect_view()}
                            </div>
                        }
                        .into_any()
                    }
                }}
            </main>

            <aside class="lg-right-rail">
                <section class="lg-rail-sec">
                    <div class="lg-rail-title mono">"会话上下文"</div>
                    <dl class="lg-kv">
                        <div><dt>"来源客户端"</dt><dd>{src_label}</dd></div>
                        <div><dt>"分类归属"</dt><dd>{detail.category.clone()}</dd></div>
                        <div><dt>"使用模型"</dt><dd class="mono">{detail.model.clone()}</dd></div>
                        <div><dt>"工作目录"</dt><dd class="mono">{short_cwd(&detail.cwd)}</dd></div>
                        <div><dt>"总耗时"</dt><dd class="mono">{format_duration(detail.duration_secs)}</dd></div>
                        <div><dt>"事件统计"</dt><dd class="mono">{format!("{} 条 / {} 异常", detail.events.len(), detail.error_count)}</dd></div>
                    </dl>
                </section>

                <section class="lg-rail-sec">
                    <div class="lg-rail-title mono">"工具调用频次"</div>
                    {if detail.tool_stats.is_empty() {
                        view! { <div class="muted" style="font-size:12.5px;">"本会话无工具调用记录"</div> }.into_any()
                    } else {
                        view! {
                            <div class="lg-freq-list">
                                {detail
                                    .tool_stats
                                    .iter()
                                    .take(10)
                                    .cloned()
                                    .map(|st| {
                                        let pct = (st.count as f64 / max_tool_cnt as f64) * 100.0;
                                        view! {
                                            <div class="lg-freq-row">
                                                <div class="row-between mono" style="font-size:12px;">
                                                    <span class="truncate">{st.name}</span>
                                                    <span>{st.count}</span>
                                                </div>
                                                <div class="lg-freq-bar">
                                                    <div class="lg-freq-fill" style=format!("width:{pct:.0}%;") />
                                                </div>
                                            </div>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        }
                        .into_any()
                    }}
                </section>

                <section class="lg-rail-sec">
                    <div class="lg-rail-title mono">"结构化源文件（无 HTML）"</div>
                    <div class="lg-sf-stack">
                        {detail
                            .source_files
                            .into_iter()
                            .map(|f| {
                                let p = f.abs_path.clone();
                                view! {
                                    <button
                                        class="lg-sf-item mono"
                                        title=f.abs_path
                                        on:click=move |_| store.open_file(p.clone())
                                    >
                                        <span class="lg-sf-name">
                                            {icon_file(12)}
                                            <span class="truncate">{f.name}</span>
                                        </span>
                                        <span class="lg-sf-size muted">{format_bytes(f.size_bytes)}</span>
                                    </button>
                                }
                            })
                            .collect_view()}
                    </div>
                </section>
            </aside>
        </div>
    }
}

#[component]
pub fn LedgerScheme(store: AppStore) -> impl IntoView {
    view! {
        <div class="scheme-ledger">
            <aside class="lg-left-rail">
                <ConversationListPanel store=store group_by_project=true />
            </aside>
            {move || match store.active_detail.get() {
                Some(detail) if !store.detail_loading.get() => {
                    view! { <LedgerWorkspace store=store detail=detail /> }.into_any()
                }
                _ => view! { <DetailStateBox store=store /> }.into_any(),
            }}
        </div>
    }
}
