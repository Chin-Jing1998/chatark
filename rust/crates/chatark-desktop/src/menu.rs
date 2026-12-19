//! 原生应用菜单与全局加速键（确保对话 iframe 聚焦时 CmdOrCtrl+O/K/R 依然生效）。

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};

pub const MENU_OPEN_COMMAND_O: &str = "open-command-o";
pub const MENU_OPEN_COMMAND_K: &str = "open-command-k";
pub const MENU_OPEN_COMMAND_R: &str = "open-command-r";
pub const MENU_RELOAD: &str = "view-reload";

pub fn build_app_menu(app: &AppHandle<Wry>) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;

    #[cfg(target_os = "macos")]
    {
        let app_sub = Submenu::with_items(
            app,
            "ChatArk",
            true,
            &[
                &PredefinedMenuItem::about(app, Some("关于 ChatArk"), None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::services(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::hide(app, None)?,
                &PredefinedMenuItem::hide_others(app, None)?,
                &PredefinedMenuItem::show_all(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::quit(app, None)?,
            ],
        )?;
        menu.append(&app_sub)?;
    }

    let file_sub = Submenu::with_items(
        app,
        "文件",
        true,
        &[&PredefinedMenuItem::close_window(app, None)?],
    )?;
    menu.append(&file_sub)?;

    let edit_sub = Submenu::with_items(
        app,
        "编辑",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    menu.append(&edit_sub)?;

    let cmd_o = MenuItem::with_id(
        app,
        MENU_OPEN_COMMAND_O,
        "快速切换对话",
        true,
        Some("CmdOrCtrl+O"),
    )?;
    let cmd_k = MenuItem::with_id(
        app,
        MENU_OPEN_COMMAND_K,
        "打开命令面板",
        true,
        Some("CmdOrCtrl+K"),
    )?;
    let cmd_r = MenuItem::with_id(
        app,
        MENU_OPEN_COMMAND_R,
        "快速检索",
        true,
        Some("CmdOrCtrl+R"),
    )?;
    let conv_sub = Submenu::with_items(app, "对话", true, &[&cmd_o, &cmd_k, &cmd_r])?;
    menu.append(&conv_sub)?;

    let reload_item = MenuItem::with_id(
        app,
        MENU_RELOAD,
        "重新加载界面",
        true,
        Some("CmdOrCtrl+Shift+R"),
    )?;
    let view_sub = Submenu::with_items(
        app,
        "视图",
        true,
        &[
            &reload_item,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;
    menu.append(&view_sub)?;

    let window_sub = Submenu::with_items(
        app,
        "窗口",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
        ],
    )?;
    menu.append(&window_sub)?;

    Ok(menu)
}

pub fn handle_menu_event(app: &AppHandle<Wry>, id: &str) {
    match id {
        MENU_OPEN_COMMAND_O | MENU_OPEN_COMMAND_K | MENU_OPEN_COMMAND_R => {
            let _ = app.emit("evt:open-command", ());
        }
        MENU_RELOAD => {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.eval("window.location.reload()");
            }
        }
        _ => {}
    }
}
