//! ChatArk Tauri 2 桌面运行时装配。
//! 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）。

mod commands;
mod menu;
mod protocol;
mod state;

use chatark_core::hook::{agy_hooks_path, claude_settings_path, codex_hooks_path, prune_stale_tmp};
use chatark_shared::{ThemeChangedPayload, CONVO_SCHEME};
use state::AppState;
use tauri::{Emitter, Manager, RunEvent, Theme, WindowEvent};

pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol(CONVO_SCHEME, protocol::handle_convo_protocol)
        .invoke_handler(tauri::generate_handler![
            commands::get_platform,
            commands::theme_set,
            commands::theme_set_tokens,
            commands::conv_list,
            commands::conv_get,
            commands::conv_get_detail,
            commands::conv_rescan,
            commands::conv_move,
            commands::conv_trash,
            commands::conv_rename,
            commands::conv_set_org,
            commands::conv_reveal,
            commands::conv_open_external,
            commands::conv_relocate_uncategorized,
            commands::file_reveal,
            commands::file_read_preview,
            commands::search_query,
            commands::library_get_root,
            commands::library_pick_root,
            commands::library_set_root,
            commands::backfill_scan_raw,
            commands::backfill_reexport,
            commands::backfill_pick_import,
            commands::backfill_import,
            commands::hook_status,
            commands::hook_install,
            commands::hook_uninstall,
            commands::ui_confirm,
        ])
        .on_page_load(|window, payload| {
            tracing::debug!("page load event: {:?}", payload.event());
            let _ = window.show();
        })
        .setup(|app| {
            let main_win = app
                .get_webview_window("main")
                .ok_or_else(|| anyhow::anyhow!("未找到 main 窗口"))?;

            let system_dark = matches!(main_win.theme(), Ok(Theme::Dark));
            let state = AppState::new(system_dark);
            app.manage(state);

            // 安装原生应用菜单与 CmdOrCtrl+O/K/R 全局加速键
            if let Ok(app_menu) = menu::build_app_menu(app.handle()) {
                let _ = app.set_menu(app_menu);
            }
            app.on_menu_event(|handle, event| {
                menu::handle_menu_event(handle, event.id().as_ref());
            });

            // macOS 液态玻璃原生磨砂（under-window）
            #[cfg(target_os = "macos")]
            {
                use window_vibrancy::{
                    apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState,
                };
                let _ = apply_vibrancy(
                    &main_win,
                    NSVisualEffectMaterial::UnderWindowBackground,
                    Some(NSVisualEffectState::Active),
                    Some(16.0),
                );
            }

            // 窗口聚焦 mtime 探针 + 系统主题变化广播
            let handle_for_win = app.handle().clone();
            main_win.on_window_event(move |event| match event {
                WindowEvent::Focused(true) => {
                    let h = handle_for_win.clone();
                    tauri::async_runtime::spawn(async move {
                        let st = h.state::<AppState>();
                        if st.library.refresh_if_stale().await {
                            AppState::broadcast_library_changed(&h);
                        }
                    });
                }
                WindowEvent::ThemeChanged(theme) => {
                    let st = handle_for_win.state::<AppState>();
                    let (source, dark) = st.theme.set_system_dark(matches!(theme, Theme::Dark));
                    let _ =
                        handle_for_win.emit("theme:changed", ThemeChangedPayload { source, dark });
                }
                _ => {}
            });

            // 启动文件监控器并后台清理残余 settings 临时文件
            let handle_for_watch = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let st = handle_for_watch.state::<AppState>();
                st.restart_watcher(handle_for_watch.clone()).await;
            });
            std::thread::spawn(|| {
                prune_stale_tmp(&claude_settings_path());
                prune_stale_tmp(&codex_hooks_path());
                prune_stale_tmp(&agy_hooks_path());
            });

            let _ = main_win.show();
            let _ = main_win.set_focus();
            Ok(())
        })
        .on_webview_event(|_wv, _ev| {})
        .on_window_event(|_w, _e| {})
        .build(tauri::generate_context!())
        .expect("构建 ChatArk Tauri 应用失败");

    app.run(|handle, event| {
        if let RunEvent::ExitRequested { .. } = event {
            let h = handle.clone();
            tauri::async_runtime::block_on(async move {
                if let Some(st) = h.try_state::<AppState>() {
                    st.close_watcher().await;
                }
            });
        }
    });
}
