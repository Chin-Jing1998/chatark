//! 重命名对话框、关于对话框与 Toast 通知堆栈。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::icon_x;
use crate::state::AppStore;
use crate::tauri_bridge;
use chatark_shared::OpResult;
use leptos::prelude::*;

#[component]
pub fn RenameDialog(store: AppStore) -> impl IntoView {
    let title_input = RwSignal::new(String::new());
    let busy = RwSignal::new(false);

    Effect::new(move |_| {
        if let Some(target) = store.rename_target.get() {
            title_input.set(target.title);
            busy.set(false);
        }
    });

    let submit = move || {
        let Some(target) = store.rename_target.get_untracked() else {
            return;
        };
        let new_title = title_input.get_untracked().trim().to_string();
        if new_title.is_empty() || busy.get_untracked() {
            return;
        }
        busy.set(true);
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::conv_rename(target.id.clone(), new_title).await {
                Ok(OpResult::Ok(ok)) => {
                    store.update_summary_in_place(&target.id, ok.data);
                    store.rename_target.set(None);
                    store.push_toast("标题已更新", false, None, 2500);
                }
                Ok(OpResult::Err(err)) => {
                    store.push_toast(err.message, true, None, 4000);
                }
                Err(e) => {
                    store.push_toast(e, true, None, 4000);
                }
            }
            busy.set(false);
        });
    };

    view! {
        <Show when=move || store.rename_target.get().is_some()>
            <div
                class="modal-backdrop"
                on:click=move |_| store.rename_target.set(None)
            >
                <div
                    class="modal-card narrow"
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    <div class="modal-header">
                        <h2 class="modal-title">"重命名对话"</h2>
                        <button class="icon-btn" on:click=move |_| store.rename_target.set(None)>
                            {icon_x(16)}
                        </button>
                    </div>
                    <div class="modal-body">
                        <p class="settings-desc">
                            "修改后将同步更新 meta.json 并自动规范目录名称。"
                        </p>
                        <input
                            class="text-input"
                            type="text"
                            placeholder="输入新标题"
                            prop:value=move || title_input.get()
                            on:input=move |ev| title_input.set(event_target_value(&ev))
                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                if ev.key() == "Enter" {
                                    submit();
                                } else if ev.key() == "Escape" {
                                    store.rename_target.set(None);
                                }
                            }
                        />
                    </div>
                    <div class="modal-footer">
                        <button
                            class="pill-btn"
                            on:click=move |_| store.rename_target.set(None)
                        >
                            "取消"
                        </button>
                        <button
                            class="pill-btn primary"
                            disabled=move || busy.get() || title_input.get().trim().is_empty()
                            on:click=move |_| submit()
                        >
                            {move || if busy.get() { "保存中..." } else { "确定" }}
                        </button>
                    </div>
                </div>
            </div>
        </Show>
    }
}

#[component]
pub fn AboutDialog(store: AppStore) -> impl IntoView {
    view! {
        <Show when=move || store.about_open.get()>
            <div
                class="modal-backdrop"
                on:click=move |_| store.about_open.set(false)
            >
                <div
                    class="modal-card narrow"
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    <div class="modal-header">
                        <h2 class="modal-title">"关于 ChatArk"</h2>
                        <button class="icon-btn" on:click=move |_| store.about_open.set(false)>
                            {icon_x(16)}
                        </button>
                    </div>
                    <div class="modal-body">
                        <div style="display:flex;flex-direction:column;gap:8px;line-height:1.6;">
                            <div style="font-size:18px;font-weight:700;">"ChatArk v0.5.0"</div>
                            <div class="muted">
                                "Claude Code、Codex 与 Antigravity (AGY) 三端历史对话管理平台（纯 Rust 原生非 HTML 阅读版）"
                            </div>
                            <div class="mono" style="font-size:12px;">
                                "界面体系：6 套正式方案 × 12 套明暗主题（默认 01 编年刊印）"
                            </div>
                            <div class="mono" style="font-size:12px;">
                                "运行内核：Tauri 2 + Rust + Leptos 0.8 (WASM CSR)"
                            </div>
                            <div class="mono" style="font-size:12px;">
                                "署名作者：Chin_Jing1998"
                            </div>
                        </div>
                    </div>
                    <div class="modal-footer">
                        <button
                            class="pill-btn primary"
                            on:click=move |_| store.about_open.set(false)
                        >
                            "关闭"
                        </button>
                    </div>
                </div>
            </div>
        </Show>
    }
}

#[component]
pub fn ToastStack(store: AppStore) -> impl IntoView {
    view! {
        <div class="toast-stack">
            <For
                each=move || store.toasts.get()
                key=|t| t.id
                children=move |toast| {
                    let tid = toast.id;
                    let is_err = toast.is_error;
                    let action_label = toast.action_label.clone();
                    let action_section = toast.action_section.clone();
                    view! {
                        <div class=if is_err { "toast-item error" } else { "toast-item" }>
                            <span>{toast.message.clone()}</span>
                            <div class="row-gap">
                                {action_label.map(|lbl| {
                                    let sec = action_section.clone().unwrap_or_else(|| "auto-export".into());
                                    view! {
                                        <button
                                            class="pill-btn primary"
                                            on:click=move |_| {
                                                store.settings_section.set(sec.clone());
                                                store.settings_open.set(true);
                                                store.toasts.update(|list| list.retain(|x| x.id != tid));
                                            }
                                        >
                                            {lbl}
                                        </button>
                                    }
                                })}
                                <button
                                    class="icon-btn"
                                    on:click=move |_| {
                                        store.toasts.update(|list| list.retain(|x| x.id != tid));
                                    }
                                >
                                    {icon_x(13)}
                                </button>
                            </div>
                        </div>
                    }
                }
            />
        </div>
    }
}
