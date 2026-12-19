//! 精简 macOS 风格顶部操作栏（主题与方案切换已统一收归偏好设置，仅空白区域承载窗口拖拽）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_menu, icon_refresh, icon_search, icon_settings};
use crate::state::AppStore;
use crate::tauri_bridge;
use chatark_shared::UiScheme;
use leptos::prelude::*;

#[component]
pub fn TopBar(store: AppStore) -> impl IntoView {
    let refreshing = RwSignal::new(false);

    // 仅 02 轨迹检视台与 04 单焦墨页在顶栏展示目录抽屉入口（05 双联书桌已有左侧专属竖轨入口，避免重复）
    let needs_drawer_btn =
        move || matches!(store.scheme.get(), UiScheme::Trace | UiScheme::Monochrome);

    let on_refresh = move |_| {
        if refreshing.get_untracked() {
            return;
        }
        refreshing.set(true);
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::conv_rescan().await {
                Ok(res) => {
                    store.reload_library();
                    store.push_toast(
                        format!("已刷新，共 {} 条会话", res.total),
                        false,
                        None,
                        2200,
                    );
                }
                Err(e) => store.push_toast(e, true, None, 3500),
            }
            refreshing.set(false);
        });
    };

    view! {
        <header class="app-topbar">
            <div class="topbar-left">
                <div class="mac-traffic-spacer" data-tauri-drag-region="true" />
                <button
                    class="brand-mark"
                    title="关于 ChatArk"
                    on:click=move |_| store.about_open.set(true)
                >
                    <span class="brand-dot" />
                    <span class="brand-name">"ChatArk"</span>
                </button>

                <Show when=needs_drawer_btn>
                    <button
                        class=move || {
                            if store.drawer_open.get() {
                                "tb-btn active"
                            } else {
                                "tb-btn"
                            }
                        }
                        title="打开归档目录抽屉"
                        on:click=move |_| store.drawer_open.update(|v| *v = !*v)
                    >
                        {icon_menu(14)}
                        <span>"目录"</span>
                        <span class="tb-count mono">{move || store.summaries.get().len()}</span>
                    </button>
                </Show>
            </div>

            <div class="topbar-drag-spacer" data-tauri-drag-region="true" />

            <div class="topbar-right">
                <button
                    class="tb-search-btn"
                    title="全局检索与命令面板 (⌘K)"
                    on:click=move |_| store.command_open.set(true)
                >
                    {icon_search(13)}
                    <span>"检索"</span>
                    <kbd class="mono">"⌘K"</kbd>
                </button>

                <button
                    class="icon-btn"
                    title="重新扫描对话库"
                    disabled=move || refreshing.get()
                    on:click=on_refresh
                >
                    {icon_refresh(14)}
                </button>

                <button
                    class="tb-settings-btn"
                    title="偏好设置、界面方案与明暗主题 (⌘,)"
                    on:click=move |_| {
                        store.settings_section.set("appearance".into());
                        store.settings_open.set(true);
                    }
                >
                    {icon_settings(14)}
                    <span>"设置"</span>
                </button>
            </div>
        </header>
    }
}
