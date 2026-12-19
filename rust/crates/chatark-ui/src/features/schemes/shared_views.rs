//! 六套方案共享的非 HTML 原生组件（三端筛选栏、会话列表、三态阅读切换、Markdown/JSONL 视图、目录抽屉、原生文件预览）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{
    icon_external, icon_file, icon_folder, icon_pin, icon_search, icon_star, icon_x,
};
use crate::components::markdown::NativeMarkdown;
use crate::components::{format_bytes, format_duration, short_cwd, short_time, source_css_class};
use crate::state::{AppStore, ContextMenuState, ReaderViewMode};
use crate::tauri_bridge;
use chatark_shared::{
    ConversationDetail, ConversationSummary, FilePreviewKind, NativeEventKind, SourceClient,
};
use leptos::prelude::*;
use std::collections::BTreeMap;

/// 三端来源筛选条（全部 / Claude Code / Codex / AGY）。
#[component]
pub fn SourceFilterBar(store: AppStore, #[prop(default = false)] compact: bool) -> impl IntoView {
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
        <div class=if compact { "source-bar compact" } else { "source-bar" }>
            <button
                class=move || {
                    if store.source_filter.get().is_none() {
                        "source-tab active"
                    } else {
                        "source-tab"
                    }
                }
                on:click=move |_| store.source_filter.set(None)
            >
                <span class="src-tab-lbl">
                    <span>"全部"</span>
                </span>
                <span class="mono src-tab-cnt">{total_all}</span>
            </button>
            {SourceClient::ALL
                .into_iter()
                .map(|src| {
                    let lbl = if compact {
                        match src {
                            SourceClient::Claude => "Claude",
                            SourceClient::Codex => "Codex",
                            SourceClient::Agy => "AGY",
                        }
                    } else {
                        src.label()
                    };
                    view! {
                        <button
                            class=move || {
                                if store.source_filter.get() == Some(src) {
                                    format!("source-tab active {}", src.as_str())
                                } else {
                                    format!("source-tab {}", src.as_str())
                                }
                            }
                            on:click=move |_| store.source_filter.set(Some(src))
                        >
                            <span class="src-tab-lbl">
                                <span class=format!("src-dot {}", src.as_str()) />
                                <span>{lbl}</span>
                            </span>
                            <span class="mono src-tab-cnt">{move || count_for(src)}</span>
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// 视图形态切换（结构化视图 / Markdown 原文 / JSONL 事件流）。
#[component]
pub fn ViewModeSwitch(
    store: AppStore,
    #[prop(default = "结构化")] primary_label: &'static str,
) -> impl IntoView {
    let modes = [
        (ReaderViewMode::Structured, primary_label),
        (ReaderViewMode::Markdown, "Markdown"),
        (ReaderViewMode::Jsonl, "JSONL"),
    ];
    view! {
        <div class="view-mode-switch" role="tablist">
            {modes
                .into_iter()
                .map(|(m, lbl)| {
                    view! {
                        <button
                            role="tab"
                            aria-selected=move || if store.view_mode.get() == m { "true" } else { "false" }
                            class=move || {
                                if store.view_mode.get() == m {
                                    "vm-btn active"
                                } else {
                                    "vm-btn"
                                }
                            }
                            on:click=move |_| store.view_mode.set(m)
                        >
                            {lbl}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// 通用会话目录列表（支持搜索框、分类筛选、收藏过滤、按项目分组、右键菜单）。
#[component]
pub fn ConversationListPanel(
    store: AppStore,
    #[prop(default = false)] group_by_project: bool,
    #[prop(default = true)] show_source_bar: bool,
) -> impl IntoView {
    let categories = Memo::new(move |_| {
        let mut cats: Vec<(String, usize)> = store.by_category.get().into_iter().collect();
        cats.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        cats
    });

    let filtered = Memo::new(move |_| store.filtered_summaries());

    let render_row = move |conv: ConversationSummary| {
        let cid = conv.id.clone();
        let cid_click = conv.id.clone();
        let title_click = conv.title.clone();
        let conv_ctx = conv.clone();
        let src_cls = source_css_class(conv.source);
        let src_code = conv.source.short_code();
        let time_str = short_time(&conv.started_at);
        let pinned = conv.org.pinned;
        let fav = conv.org.favorite;
        let cat = conv.category.clone();
        let msgs = conv.message_count;

        view! {
            <button
                class=move || {
                    if store.active_id.get().as_deref() == Some(cid.as_str()) {
                        "conv-row active"
                    } else {
                        "conv-row"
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
                <div class="conv-row-top">
                    <span class=src_cls>{src_code}</span>
                    <span class="conv-row-title">{conv.title.clone()}</span>
                </div>
                <div class="conv-row-meta mono">
                    <span>{cat}</span>
                    <span>"·"</span>
                    <span>{format!("{msgs}步")}</span>
                    <span class="spacer" />
                    {if pinned {
                        Some(view! { <span class="meta-icon" title="已置顶">{icon_pin(11)}</span> })
                    } else {
                        None
                    }}
                    {if fav {
                        Some(view! { <span class="meta-icon" title="已收藏">{icon_star(11)}</span> })
                    } else {
                        None
                    }}
                    <span>{time_str}</span>
                </div>
            </button>
        }
    };

    view! {
        <div class="conv-list-panel">
            <div class="conv-list-controls">
                <Show when=move || show_source_bar>
                    <SourceFilterBar store=store compact=true />
                </Show>

                <div class="list-search-row">
                    {icon_search(13)}
                    <input
                        class="list-search-input"
                        type="text"
                        placeholder="筛选标题、项目或模型..."
                        prop:value=move || store.filter_query.get()
                        on:input=move |ev| store.filter_query.set(event_target_value(&ev))
                    />
                    <button
                        class=move || {
                            if store.only_starred.get() {
                                "mini-toggle active"
                            } else {
                                "mini-toggle"
                            }
                        }
                        title="仅看置顶与收藏"
                        on:click=move |_| store.only_starred.update(|v| *v = !*v)
                    >
                        {icon_star(12)}
                    </button>
                </div>

                <div class="cat-chip-row">
                    <button
                        class=move || {
                            if store.category_filter.get().is_none() {
                                "cat-chip active"
                            } else {
                                "cat-chip"
                            }
                        }
                        on:click=move |_| store.category_filter.set(None)
                    >
                        "全部分类"
                    </button>
                    <For
                        each=move || categories.get()
                        key=|(c, _)| c.clone()
                        children=move |(cat, cnt)| {
                            let c_check = cat.clone();
                            let c_click = cat.clone();
                            view! {
                                <button
                                    class=move || {
                                        if store.category_filter.get().as_deref() == Some(c_check.as_str()) {
                                            "cat-chip active"
                                        } else {
                                            "cat-chip"
                                        }
                                    }
                                    on:click=move |_| store.category_filter.set(Some(c_click.clone()))
                                >
                                    <span>{cat}</span>
                                    <span class="mono">{cnt}</span>
                                </button>
                            }
                        }
                    />
                </div>
            </div>

            <div class="conv-list-scroll">
                {move || {
                    let list = filtered.get();
                    if list.is_empty() {
                        return view! {
                            <div class="list-empty">
                                <p>"当前筛选条件下暂无匹配会话"</p>
                            </div>
                        }
                        .into_any();
                    }
                    if group_by_project {
                        let mut groups: BTreeMap<String, Vec<ConversationSummary>> = BTreeMap::new();
                        for c in list {
                            let proj = short_cwd(&c.cwd);
                            groups.entry(proj).or_default().push(c);
                        }
                        let mut ordered: Vec<(String, Vec<ConversationSummary>)> =
                            groups.into_iter().collect();
                        ordered.sort_by(|a, b| {
                            let a_pin = a.1.iter().any(|c| c.org.pinned);
                            let b_pin = b.1.iter().any(|c| c.org.pinned);
                            let a_ts = a
                                .1
                                .iter()
                                .map(|c| c.started_at.as_str())
                                .max()
                                .unwrap_or("");
                            let b_ts = b
                                .1
                                .iter()
                                .map(|c| c.started_at.as_str())
                                .max()
                                .unwrap_or("");
                            b_pin
                                .cmp(&a_pin)
                                .then_with(|| b_ts.cmp(a_ts))
                                .then_with(|| a.0.cmp(&b.0))
                        });
                        ordered
                            .into_iter()
                            .map(|(proj, items)| {
                                let cnt = items.len();
                                view! {
                                    <div class="proj-group">
                                        <div class="proj-group-hd">
                                            {icon_folder(12)}
                                            <span class="truncate">{proj}</span>
                                            <span class="spacer" />
                                            <span class="mono muted">{cnt}</span>
                                        </div>
                                        <div class="proj-group-items">
                                            {items.into_iter().map(render_row).collect_view()}
                                        </div>
                                    </div>
                                }
                            })
                            .collect_view()
                            .into_any()
                    } else {
                        list.into_iter().map(render_row).collect_view().into_any()
                    }
                }}
            </div>
        </div>
    }
}

/// 滑出式归档目录抽屉（供 02 轨迹检视台、04 单焦墨页、05 双联书桌按需调出）。
#[component]
pub fn ArchiveDrawer(store: AppStore) -> impl IntoView {
    view! {
        <Show when=move || store.drawer_open.get()>
            <div
                class="drawer-backdrop"
                on:click=move |_| store.drawer_open.set(false)
            >
                <aside
                    class="archive-drawer"
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    <div class="drawer-hd">
                        <div>
                            <div class="drawer-title">"三端历史会话目录"</div>
                            <div class="drawer-sub mono">
                                {move || format!("共 {} 条记录（Claude / Codex / AGY）", store.summaries.get().len())}
                            </div>
                        </div>
                        <button class="icon-btn" on:click=move |_| store.drawer_open.set(false)>
                            {icon_x(15)}
                        </button>
                    </div>
                    <ConversationListPanel store=store />
                </aside>
            </div>
        </Show>
    }
}

/// 原生 Markdown 视图（用于任意方案中一键切至全文 Markdown 阅读）。
#[component]
pub fn RawMarkdownView(detail: ConversationDetail) -> impl IntoView {
    view! {
        <div class="raw-md-sheet">
            <div class="raw-sheet-meta mono">
                <span>"原生 Markdown 视图（无 HTML 嵌入）"</span>
                <span>{format!("{} 字符 · {} 条事件", detail.raw_markdown.chars().count(), detail.events.len())}</span>
            </div>
            <NativeMarkdown text=detail.raw_markdown />
        </div>
    }
}

/// 原生 JSONL 原始事件流视图。
#[component]
pub fn JsonlEventView(detail: ConversationDetail) -> impl IntoView {
    let total = detail.total_jsonl_lines;
    let shown = detail.jsonl_lines.len();
    view! {
        <div class="jsonl-sheet">
            <div class="raw-sheet-meta mono">
                <span>"原始 JSONL 事件流（只读直出）"</span>
                <span>{format!("展示前 {shown} / 共 {total} 行")}</span>
            </div>
            {if detail.jsonl_lines.is_empty() {
                view! { <div class="empty-inline">"当前会话目录未包含 transcript.jsonl 文件"</div> }.into_any()
            } else {
                view! {
                    <div class="jsonl-lines mono">
                        {detail
                            .jsonl_lines
                            .into_iter()
                            .enumerate()
                            .map(|(idx, line)| {
                                view! {
                                    <div class="jsonl-line">
                                        <span class="jsonl-ln">{format!("{:03}", idx + 1)}</span>
                                        <code class="jsonl-code">{line}</code>
                                    </div>
                                }
                            })
                            .collect_view()}
                    </div>
                }
                .into_any()
            }}
        </div>
    }
}

/// 比例执行时间轴标尺（自动合并连续同类事件，呈现清晰平滑的执行阶段分布）。
#[component]
pub fn ExecutionRuler(detail: ConversationDetail) -> impl IntoView {
    struct RulerRun {
        cls: &'static str,
        label: &'static str,
        weight: f64,
        count: usize,
        start_seq: usize,
        end_seq: usize,
        offset_secs: f64,
    }

    let total_dur = detail.duration_secs.max(1.0);
    let total_events = detail.events.len().max(1) as f64;
    let mut runs: Vec<RulerRun> = Vec::new();

    for ev in &detail.events {
        let (cls, label) = match ev.kind {
            NativeEventKind::UserPrompt => ("seg-user", "提问"),
            NativeEventKind::Thinking => ("seg-think", "推理"),
            NativeEventKind::ToolCall | NativeEventKind::ToolResult => {
                if ev.is_error {
                    ("seg-err", "工具异常")
                } else {
                    ("seg-tool", "工具")
                }
            }
            NativeEventKind::Answer => ("seg-answer", "答复"),
        };
        let w = if ev.duration_secs > 0.05 {
            (ev.duration_secs / total_dur * 100.0).clamp(0.8, 36.0)
        } else {
            (100.0 / total_events).clamp(0.6, 8.0)
        };
        if let Some(last) = runs.last_mut().filter(|r| r.cls == cls) {
            last.weight += w;
            last.count += 1;
            last.end_seq = ev.seq;
        } else {
            runs.push(RulerRun {
                cls,
                label,
                weight: w,
                count: 1,
                start_seq: ev.seq,
                end_seq: ev.seq,
                offset_secs: ev.offset_secs,
            });
        }
    }

    // 超长会话下将碎片运行段归并至不超过 48 段，避免标尺碎成细点
    const MAX_RUNS: usize = 48;
    if runs.len() > MAX_RUNS {
        let chunk = runs.len().div_ceil(MAX_RUNS);
        let mut merged = Vec::with_capacity(MAX_RUNS);
        for slice in runs.chunks(chunk) {
            let dominant = slice
                .iter()
                .max_by(|a, b| a.weight.total_cmp(&b.weight))
                .unwrap_or(&slice[0]);
            let weight: f64 = slice.iter().map(|r| r.weight).sum();
            let count: usize = slice.iter().map(|r| r.count).sum();
            merged.push(RulerRun {
                cls: dominant.cls,
                label: dominant.label,
                weight,
                count,
                start_seq: slice.first().map(|r| r.start_seq).unwrap_or(1),
                end_seq: slice.last().map(|r| r.end_seq).unwrap_or(1),
                offset_secs: slice.first().map(|r| r.offset_secs).unwrap_or(0.0),
            });
        }
        runs = merged;
    }

    let segs: Vec<(&'static str, f64, String)> = runs
        .into_iter()
        .map(|r| {
            let tip = if r.count == 1 {
                format!("#{} {} (+{:.1}s)", r.start_seq, r.label, r.offset_secs)
            } else {
                format!(
                    "#{}..#{} {} ×{} (+{:.1}s)",
                    r.start_seq, r.end_seq, r.label, r.count, r.offset_secs
                )
            };
            (r.cls, r.weight.max(0.8), tip)
        })
        .collect();

    view! {
        <div class="exec-ruler">
            <div class="exec-ruler-hd mono">
                <span>{format!("执行轨迹比例尺 · 总时长 {}", format_duration(detail.duration_secs))}</span>
                <div class="ruler-legend">
                    <span class="lg-item"><i class="lg-dot seg-user" />"提问"</span>
                    <span class="lg-item"><i class="lg-dot seg-think" />"推理"</span>
                    <span class="lg-item"><i class="lg-dot seg-tool" />"工具"</span>
                    <span class="lg-item"><i class="lg-dot seg-answer" />"答复"</span>
                </div>
            </div>
            <div class="exec-ruler-track">
                {segs
                    .into_iter()
                    .map(|(cls, w, tip)| {
                        view! {
                            <span
                                class=format!("ruler-seg {cls}")
                                style=format!("flex-grow:{w:.2};")
                                title=tip
                            />
                        }
                    })
                    .collect_view()}
            </div>
        </div>
    }
}

/// 源文件快速打开条（仅列非 HTML 的 data.js / 对话.md / meta.json / transcript.jsonl）。
#[component]
pub fn SourceFilesBar(store: AppStore, detail: ConversationDetail) -> impl IntoView {
    let conv_id_reveal = detail.id.clone();
    let conv_id_ext = detail.id.clone();
    view! {
        <div class="source-files-bar">
            <div class="sf-list">
                {detail
                    .source_files
                    .into_iter()
                    .map(|f| {
                        let p = f.abs_path.clone();
                        view! {
                            <button
                                class="sf-chip mono"
                                title=format!("原生预览 {}", f.abs_path)
                                on:click=move |_| store.open_file(p.clone())
                            >
                                {icon_file(12)}
                                <span>{f.name}</span>
                                <span class="muted">{format_bytes(f.size_bytes)}</span>
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            <div class="sf-actions">
                <button
                    class="sf-chip"
                    title="在访达中定位"
                    on:click=move |_| {
                        let id = conv_id_reveal.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let _ = tauri_bridge::conv_reveal(id).await;
                        });
                    }
                >
                    {icon_folder(12)}
                    <span>"访达定位"</span>
                </button>
                <button
                    class="sf-chip"
                    title="使用默认编辑器打开 Markdown 或 JSONL"
                    on:click=move |_| {
                        let id = conv_id_ext.clone();
                        wasm_bindgen_futures::spawn_local(async move {
                            let _ = tauri_bridge::conv_open_external(id).await;
                        });
                    }
                >
                    {icon_external(12)}
                    <span>"外部打开"</span>
                </button>
            </div>
        </div>
    }
}

/// 原生零 iframe 文件预览弹窗。
#[component]
pub fn FilePreviewModal(store: AppStore) -> impl IntoView {
    view! {
        <Show when=move || store.file_preview.get().is_some() || store.file_preview_loading.get()>
            <div
                class="modal-backdrop"
                on:click=move |_| store.file_preview.set(None)
            >
                <div
                    class="modal-card preview-modal"
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    {move || {
                        if store.file_preview_loading.get() {
                            return view! {
                                <div class="modal-body" style="padding:40px;text-align:center;">
                                    <span class="muted">"正在读取文件内容..."</span>
                                </div>
                            }
                            .into_any();
                        }
                        let Some(p) = store.file_preview.get() else {
                            return view! { <div /> }.into_any();
                        };
                        let abs_for_reveal = p.abs_path.clone();
                        view! {
                            <>
                                <div class="modal-header">
                                    <div style="min-width:0;">
                                        <h2 class="modal-title truncate">{p.name.clone()}</h2>
                                        <div class="mono muted truncate" style="font-size:11.5px;margin-top:2px;">
                                            {format!("{} · {}", format_bytes(p.size_bytes), p.abs_path)}
                                        </div>
                                    </div>
                                    <div class="row-gap">
                                        <button
                                            class="pill-btn"
                                            on:click=move |_| {
                                                let path = abs_for_reveal.clone();
                                                wasm_bindgen_futures::spawn_local(async move {
                                                    let _ = tauri_bridge::file_reveal(path).await;
                                                });
                                            }
                                        >
                                            "在访达中定位"
                                        </button>
                                        <button
                                            class="icon-btn"
                                            on:click=move |_| store.file_preview.set(None)
                                        >
                                            {icon_x(16)}
                                        </button>
                                    </div>
                                </div>
                                <div class="preview-body">
                                    {match p.kind {
                                        FilePreviewKind::Markdown => view! {
                                            <NativeMarkdown text=p.content />
                                        }
                                        .into_any(),
                                        FilePreviewKind::Image => view! {
                                            <div class="preview-img-wrap">
                                                <img src=p.content alt=p.name />
                                            </div>
                                        }
                                        .into_any(),
                                        FilePreviewKind::Code | FilePreviewKind::Text => view! {
                                            <pre class="preview-code mono"><code>{p.content}</code></pre>
                                        }
                                        .into_any(),
                                        FilePreviewKind::Binary
                                        | FilePreviewKind::TooLarge
                                        | FilePreviewKind::Error => view! {
                                            <div class="preview-notice">{p.content}</div>
                                        }
                                        .into_any(),
                                    }}
                                </div>
                            </>
                        }
                        .into_any()
                    }}
                </div>
            </div>
        </Show>
    }
}

/// 会话加载/错误/空态统一渲染包装。
#[component]
pub fn DetailStateBox(store: AppStore) -> impl IntoView {
    view! {
        <div class="detail-empty-box">
            {move || {
                if store.detail_loading.get() {
                    view! { <div class="muted">"正在解析结构化会话记录..."</div> }.into_any()
                } else if let Some(err) = store.detail_error.get() {
                    view! { <div class="err-text">{format!("读取失败：{err}")}</div> }.into_any()
                } else {
                    view! { <div class="muted">"请从列表中选择一条 Claude Code、Codex 或 AGY 会话"</div> }
                        .into_any()
                }
            }}
        </div>
    }
}
