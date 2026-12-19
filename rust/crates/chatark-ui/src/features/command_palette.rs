//! 命令面板 CommandPalette（⌘K / ⌘O：三端全文检索 + 最近会话 + 六方案切换 + 明暗外观切换）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_search, icon_x};
use crate::state::AppStore;
use crate::tauri_bridge;
use chatark_shared::{SearchHit, ThemeMode, UiScheme, UI_SCHEMES};
use leptos::prelude::*;

#[derive(Clone, PartialEq, Eq)]
enum PaletteAction {
    OpenConv { id: String, title: String },
    TogglePin,
    ToggleFav,
    RenameActive,
    RevealActive,
    OpenExternalActive,
    Rescan,
    OpenSettings,
    OpenBackfill,
    SetTheme(ThemeMode),
    SwitchScheme(UiScheme),
}

#[derive(Clone, PartialEq, Eq)]
struct PaletteItem {
    group: &'static str,
    label: String,
    hint: String,
    action: PaletteAction,
}

#[component]
pub fn CommandPalette(store: AppStore) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let hits = RwSignal::new(Vec::<SearchHit>::new());
    let selected_idx = RwSignal::new(0usize);
    let req_seq = RwSignal::new(0u64);
    let input_ref = NodeRef::<leptos::html::Input>::new();

    Effect::new(move |_| {
        if store.command_open.get() {
            query.set(String::new());
            hits.set(Vec::new());
            selected_idx.set(0);
            if let Some(el) = input_ref.get() {
                let _ = el.focus();
            }
        }
    });

    let items = Memo::new(move |_| {
        let q = query.get();
        let trimmed = q.trim();
        let mut out = Vec::<PaletteItem>::new();

        if !trimmed.is_empty() {
            for h in hits.get() {
                out.push(PaletteItem {
                    group: "全文检索命中",
                    label: h.title.clone(),
                    hint: format!("{} · {}", h.source.short_code(), h.category),
                    action: PaletteAction::OpenConv {
                        id: h.id,
                        title: h.title,
                    },
                });
            }
            return out;
        }

        let all = store.summaries.get();
        for rid in store.recent_ids.get().iter().take(6) {
            if let Some(c) = all.iter().find(|x| &x.id == rid) {
                out.push(PaletteItem {
                    group: "最近会话",
                    label: c.title.clone(),
                    hint: format!("{} · {}", c.source.short_code(), c.category),
                    action: PaletteAction::OpenConv {
                        id: c.id.clone(),
                        title: c.title.clone(),
                    },
                });
            }
        }

        if let Some(aid) = store.active_id.get() {
            if let Some(active) = all.iter().find(|c| c.id == aid) {
                out.push(PaletteItem {
                    group: "当前会话",
                    label: "切换置顶状态".into(),
                    hint: "置顶".into(),
                    action: PaletteAction::TogglePin,
                });
                out.push(PaletteItem {
                    group: "当前会话",
                    label: "切换收藏状态".into(),
                    hint: "收藏".into(),
                    action: PaletteAction::ToggleFav,
                });
                if !active.readonly {
                    out.push(PaletteItem {
                        group: "当前会话",
                        label: "重命名当前对话".into(),
                        hint: "标题".into(),
                        action: PaletteAction::RenameActive,
                    });
                }
                out.push(PaletteItem {
                    group: "当前会话",
                    label: "在访达中定位原目录".into(),
                    hint: "定位".into(),
                    action: PaletteAction::RevealActive,
                });
                out.push(PaletteItem {
                    group: "当前会话",
                    label: "用外部程序打开 Markdown / JSONL".into(),
                    hint: "外开".into(),
                    action: PaletteAction::OpenExternalActive,
                });
            }
        }

        for sp in UI_SCHEMES {
            out.push(PaletteItem {
                group: "界面方案（六套）",
                label: format!("切换至 {}", sp.name),
                hint: sp.code.into(),
                action: PaletteAction::SwitchScheme(sp.id),
            });
        }

        out.push(PaletteItem {
            group: "明暗主题",
            label: "切换为浅色主题".into(),
            hint: "浅色".into(),
            action: PaletteAction::SetTheme(ThemeMode::Light),
        });
        out.push(PaletteItem {
            group: "明暗主题",
            label: "切换为深色主题".into(),
            hint: "深色".into(),
            action: PaletteAction::SetTheme(ThemeMode::Dark),
        });
        out.push(PaletteItem {
            group: "明暗主题",
            label: "跟随系统明暗外观".into(),
            hint: "自动".into(),
            action: PaletteAction::SetTheme(ThemeMode::System),
        });

        out.push(PaletteItem {
            group: "系统命令",
            label: "重新扫描三端对话库".into(),
            hint: "刷新".into(),
            action: PaletteAction::Rescan,
        });
        out.push(PaletteItem {
            group: "系统命令",
            label: "打开历史补录与导入".into(),
            hint: "补录".into(),
            action: PaletteAction::OpenBackfill,
        });
        out.push(PaletteItem {
            group: "系统命令",
            label: "打开偏好设置".into(),
            hint: "⌘,".into(),
            action: PaletteAction::OpenSettings,
        });

        out
    });

    let execute_action = move |action: PaletteAction| {
        store.command_open.set(false);
        let active_conv = store.active_id.get_untracked().and_then(|aid| {
            store
                .summaries
                .get_untracked()
                .into_iter()
                .find(|c| c.id == aid)
        });
        match action {
            PaletteAction::OpenConv { id, title } => store.open_conversation(id, title),
            PaletteAction::TogglePin => {
                if let Some(c) = active_conv {
                    store.toggle_org_flag(&c, "pinned");
                }
            }
            PaletteAction::ToggleFav => {
                if let Some(c) = active_conv {
                    store.toggle_org_flag(&c, "favorite");
                }
            }
            PaletteAction::RenameActive => {
                if let Some(c) = active_conv {
                    store.rename_target.set(Some(c));
                }
            }
            PaletteAction::RevealActive => {
                if let Some(c) = active_conv {
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = tauri_bridge::conv_reveal(c.id).await;
                    });
                }
            }
            PaletteAction::OpenExternalActive => {
                if let Some(c) = active_conv {
                    wasm_bindgen_futures::spawn_local(async move {
                        let _ = tauri_bridge::conv_open_external(c.id).await;
                    });
                }
            }
            PaletteAction::Rescan => {
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(res) = tauri_bridge::conv_rescan().await {
                        store.reload_library();
                        store.push_toast(
                            format!("已刷新，共 {} 条对话", res.total),
                            false,
                            None,
                            2400,
                        );
                    }
                });
            }
            PaletteAction::OpenSettings => store.settings_open.set(true),
            PaletteAction::OpenBackfill => {
                store.settings_section.set("backfill".into());
                store.settings_open.set(true);
            }
            PaletteAction::SetTheme(mode) => store.set_theme_mode(mode),
            PaletteAction::SwitchScheme(s) => store.set_scheme(s),
        }
    };

    view! {
        <Show when=move || store.command_open.get()>
            <div
                class="modal-backdrop"
                on:click=move |_| store.command_open.set(false)
            >
                <div
                    class="modal-card palette"
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    <div class="cmd-input-bar">
                        {icon_search(15)}
                        <input
                            node_ref=input_ref
                            class="cmd-input"
                            type="text"
                            placeholder="全文检索 Claude / Codex / AGY 对话，或切换六套方案与明暗主题..."
                            prop:value=move || query.get()
                            on:input=move |ev| {
                                let v = event_target_value(&ev);
                                query.set(v.clone());
                                selected_idx.set(0);
                                let trimmed = v.trim().to_string();
                                if trimmed.is_empty() {
                                    hits.set(Vec::new());
                                    return;
                                }
                                let seq = req_seq.get_untracked() + 1;
                                req_seq.set(seq);
                                wasm_bindgen_futures::spawn_local(async move {
                                    if let Ok(res) = tauri_bridge::search_query(trimmed, Some(30)).await {
                                        if req_seq.get_untracked() == seq {
                                            hits.set(res);
                                        }
                                    }
                                });
                            }
                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                let list = items.get_untracked();
                                match ev.key().as_str() {
                                    "Escape" => store.command_open.set(false),
                                    "ArrowDown" => {
                                        ev.prevent_default();
                                        if !list.is_empty() {
                                            selected_idx.update(|i| *i = (*i + 1) % list.len());
                                        }
                                    }
                                    "ArrowUp" => {
                                        ev.prevent_default();
                                        if !list.is_empty() {
                                            selected_idx.update(|i| {
                                                *i = if *i == 0 { list.len() - 1 } else { *i - 1 };
                                            });
                                        }
                                    }
                                    "Enter" => {
                                        ev.prevent_default();
                                        if let Some(it) = list.get(selected_idx.get_untracked()) {
                                            execute_action(it.action.clone());
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        />
                        <button class="icon-btn" on:click=move |_| store.command_open.set(false)>
                            {icon_x(15)}
                        </button>
                    </div>

                    <div class="cmd-list">
                        {move || {
                            let list = items.get();
                            if list.is_empty() {
                                return view! {
                                    <div class="muted" style="padding:22px;text-align:center;font-size:13px;">
                                        "未找到匹配会话或命令"
                                    </div>
                                }
                                .into_any();
                            }
                            let mut last_group = "";
                            let mut rows = Vec::new();
                            for (idx, item) in list.into_iter().enumerate() {
                                if item.group != last_group {
                                    last_group = item.group;
                                    rows.push(
                                        view! { <div class="cmd-group-title">{item.group}</div> }
                                            .into_any(),
                                    );
                                }
                                let action = item.action.clone();
                                rows.push(
                                    view! {
                                        <button
                                            class=move || {
                                                if selected_idx.get() == idx {
                                                    "cmd-row selected"
                                                } else {
                                                    "cmd-row"
                                                }
                                            }
                                            on:mouseenter=move |_| selected_idx.set(idx)
                                            on:click=move |_| execute_action(action.clone())
                                        >
                                            <span class="truncate">{item.label.clone()}</span>
                                            <span class="muted mono" style="font-size:11.5px;flex-shrink:0;">
                                                {item.hint.clone()}
                                            </span>
                                        </button>
                                    }
                                    .into_any(),
                                );
                            }
                            rows.collect_view().into_any()
                        }}
                    </div>
                </div>
            </div>
        </Show>
    }
}
