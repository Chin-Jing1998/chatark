//! 会话上下文右键菜单（区分可写本地归档与只读 AGY 实时索引）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::state::AppStore;
use crate::tauri_bridge;
use chatark_shared::{ConfirmOptions, OpResult, KNOWN_CATEGORIES, UNCATEGORIZED};
use leptos::prelude::*;
use std::collections::BTreeSet;

#[component]
pub fn ContextMenu(store: AppStore) -> impl IntoView {
    view! {
        {move || {
            let state = store.ctx_menu.get()?;
            let conv = state.conv;

            let (win_w, win_h) = web_sys::window()
                .map(|w| {
                    (
                        w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1200.0) as i32,
                        w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(800.0) as i32,
                    )
                })
                .unwrap_or((1200, 800));
            let left = state.x.min((win_w - 224).max(8));
            let top = state.y.min((win_h - 360).max(8));

            let mut target_cats: BTreeSet<String> = KNOWN_CATEGORIES
                .iter()
                .map(|s| (*s).to_string())
                .collect();
            for cat in store.by_category.get_untracked().keys() {
                if cat != UNCATEGORIZED {
                    target_cats.insert(cat.clone());
                }
            }
            target_cats.remove(&conv.category);

            let readonly = conv.readonly;
            let conv_open = conv.clone();
            let conv_pin = conv.clone();
            let conv_fav = conv.clone();
            let conv_arc = conv.clone();
            let conv_ren = conv.clone();
            let id_reveal = conv.id.clone();
            let id_ext = conv.id.clone();
            let id_trash = conv.id.clone();
            let title_trash = conv.title.clone();
            let id_move = conv.id.clone();

            Some(view! {
                <div
                    class="ctx-menu"
                    style=format!("left:{left}px;top:{top}px;")
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    <button
                        class="ctx-item"
                        on:click=move |_| {
                            store.open_conversation(conv_open.id.clone(), conv_open.title.clone());
                            store.ctx_menu.set(None);
                        }
                    >
                        "打开对话"
                    </button>

                    <div class="ctx-sep" />

                    <button
                        class="ctx-item"
                        on:click=move |_| {
                            store.toggle_org_flag(&conv_pin, "pinned");
                            store.ctx_menu.set(None);
                        }
                    >
                        {if conv.org.pinned { "取消置顶" } else { "置顶" }}
                    </button>
                    <button
                        class="ctx-item"
                        on:click=move |_| {
                            store.toggle_org_flag(&conv_fav, "favorite");
                            store.ctx_menu.set(None);
                        }
                    >
                        {if conv.org.favorite { "取消收藏" } else { "收藏" }}
                    </button>
                    <button
                        class="ctx-item"
                        on:click=move |_| {
                            store.toggle_org_flag(&conv_arc, "archived");
                            store.ctx_menu.set(None);
                        }
                    >
                        {if conv.org.archived { "取消归档" } else { "归档" }}
                    </button>

                    <div class="ctx-sep" />

                    <button
                        class="ctx-item"
                        on:click=move |_| {
                            let id = id_reveal.clone();
                            store.ctx_menu.set(None);
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = tauri_bridge::conv_reveal(id).await;
                            });
                        }
                    >
                        "在访达中定位"
                    </button>
                    <button
                        class="ctx-item"
                        on:click=move |_| {
                            let id = id_ext.clone();
                            store.ctx_menu.set(None);
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = tauri_bridge::conv_open_external(id).await;
                            });
                        }
                    >
                        "用外部程序打开源文件"
                    </button>

                    {if readonly {
                        view! {
                            <>
                                <div class="ctx-sep" />
                                <div class="ctx-sub-label">"AGY 实时只读索引（原目录受保护）"</div>
                            </>
                        }
                        .into_any()
                    } else {
                        view! {
                            <>
                                <button
                                    class="ctx-item"
                                    on:click=move |_| {
                                        store.rename_target.set(Some(conv_ren.clone()));
                                        store.ctx_menu.set(None);
                                    }
                                >
                                    "重命名..."
                                </button>

                                <div class="ctx-sep" />
                                <div class="ctx-sub-label">"移动至分类"</div>
                                <div style="max-height:132px;overflow-y:auto;">
                                    {target_cats
                                        .into_iter()
                                        .map(|cat| {
                                            let cid = id_move.clone();
                                            let to_cat = cat.clone();
                                            view! {
                                                <button
                                                    class="ctx-item"
                                                    on:click=move |_| {
                                                        let cid_c = cid.clone();
                                                        let cat_c = to_cat.clone();
                                                        store.ctx_menu.set(None);
                                                        wasm_bindgen_futures::spawn_local(async move {
                                                            match tauri_bridge::conv_move(cid_c.clone(), cat_c.clone()).await {
                                                                Ok(OpResult::Ok(ok)) => {
                                                                    store.update_summary_in_place(&cid_c, ok.data);
                                                                    store.push_toast(
                                                                        format!("已移动至「{cat_c}」"),
                                                                        false,
                                                                        None,
                                                                        2500,
                                                                    );
                                                                }
                                                                Ok(OpResult::Err(err)) => {
                                                                    store.push_toast(err.message, true, None, 4000);
                                                                }
                                                                Err(e) => store.push_toast(e, true, None, 4000),
                                                            }
                                                        });
                                                    }
                                                >
                                                    <span>{cat}</span>
                                                </button>
                                            }
                                        })
                                        .collect_view()}
                                </div>

                                <div class="ctx-sep" />
                                <button
                                    class="ctx-item danger"
                                    on:click=move |_| {
                                        let cid = id_trash.clone();
                                        let t = title_trash.clone();
                                        store.ctx_menu.set(None);
                                        wasm_bindgen_futures::spawn_local(async move {
                                            let ok = tauri_bridge::ui_confirm(ConfirmOptions {
                                                message: format!("确定将对话「{t}」移到废纸篓？"),
                                                detail: Some("删除后的目录可在系统废纸篓中恢复。".into()),
                                                confirm_label: Some("移到废纸篓".into()),
                                                danger: true,
                                            })
                                            .await
                                            .unwrap_or(false);
                                            if !ok {
                                                return;
                                            }
                                            match tauri_bridge::conv_trash(cid.clone()).await {
                                                Ok(OpResult::Ok(_)) => {
                                                    store.reload_library();
                                                    store.push_toast("已移至废纸篓", false, None, 2600);
                                                }
                                                Ok(OpResult::Err(err)) => {
                                                    store.push_toast(err.message, true, None, 4000);
                                                }
                                                Err(e) => store.push_toast(e, true, None, 4000),
                                            }
                                        });
                                    }
                                >
                                    "移到废纸篓"
                                </button>
                            </>
                        }
                        .into_any()
                    }}
                </div>
            })
        }}
    }
}
