//! ChatArk 纯 Rust (Leptos 0.8 CSR WASM) 前端入口。
//! 六套正式界面方案（01 编年刊印默认）× 12 套明暗主题 + 零 HTML/iframe 原生阅读 + 三端会话（Claude Code / Codex / AGY）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

mod components;
mod features;
mod state;
mod tauri_bridge;

use crate::features::command_palette::CommandPalette;
use crate::features::context_menu::ContextMenu;
use crate::features::dialogs::{AboutDialog, RenameDialog, ToastStack};
use crate::features::schemes::shared_views::{ArchiveDrawer, FilePreviewModal};
use crate::features::schemes::SchemeWorkspace;
use crate::features::settings_dialog::SettingsDialog;
use crate::features::topbar::TopBar;
use crate::state::AppStore;
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

fn install_window_listeners(store: AppStore) {
    let Some(win) = web_sys::window() else {
        return;
    };

    // 全局快捷键：Cmd/Ctrl+K/O 命令面板，Cmd/Ctrl+, 设置，Escape 关闭顶层弹层
    let on_key =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |ev: web_sys::KeyboardEvent| {
            if ev.key() == "Escape" {
                if store.ctx_menu.get_untracked().is_some() {
                    store.ctx_menu.set(None);
                } else if store.file_preview.get_untracked().is_some() {
                    store.file_preview.set(None);
                } else if store.command_open.get_untracked() {
                    store.command_open.set(false);
                } else if store.rename_target.get_untracked().is_some() {
                    store.rename_target.set(None);
                } else if store.settings_open.get_untracked() {
                    store.settings_open.set(false);
                } else if store.about_open.get_untracked() {
                    store.about_open.set(false);
                } else if store.drawer_open.get_untracked() {
                    store.drawer_open.set(false);
                }
                return;
            }
            if (ev.meta_key() || ev.ctrl_key()) && !ev.shift_key() {
                match ev.key().to_lowercase().as_str() {
                    "k" | "o" => {
                        ev.prevent_default();
                        store.command_open.update(|v| *v = !*v);
                    }
                    "," => {
                        ev.prevent_default();
                        store.settings_open.update(|v| *v = !*v);
                    }
                    _ => {}
                }
            }
        });
    let _ = win.add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
    on_key.forget();

    let on_click = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(move |_| {
        if store.ctx_menu.get_untracked().is_some() {
            store.ctx_menu.set(None);
        }
    });
    let _ = win.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
    on_click.forget();
}

#[component]
fn App() -> impl IntoView {
    let store = AppStore::new();
    store.bootstrap();
    install_window_listeners(store);

    view! {
        <div class="app-shell">
            <TopBar store=store />
            <SchemeWorkspace store=store />

            <ArchiveDrawer store=store />
            <FilePreviewModal store=store />
            <ContextMenu store=store />
            <CommandPalette store=store />
            <SettingsDialog store=store />
            <RenameDialog store=store />
            <AboutDialog store=store />
            <ToastStack store=store />
        </div>
    }
}

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}
