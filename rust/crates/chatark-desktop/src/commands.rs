//! Tauri 2 全量 IPC Commands（一对一映射原 26 个桌面通道）。

use crate::state::AppState;
use chatark_core::app_paths::current_platform;
use chatark_core::backfill::{find_unexported, import_package_dir, reexport_sessions};
use chatark_core::fs::sensitive_roots::is_dangerous_root;
use chatark_core::hook::{get_hook_status_all, install_hooks, uninstall_hooks, HookPaths};
use chatark_shared::{
    ConfirmOptions, ConversationDetail, ConversationRecord, ConversationSummary, ErrorCode,
    FileKind, HookStatus, HookTarget, ImportResult, ListQuery, ListResult, MigrationOutcome,
    NativeFilePreview, OpResult, OrgMetaPatch, ReexportResult, RelocateResult, RescanSummary,
    SearchHit, ThemeChangedPayload, ThemeMode, UnexportedSession,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter, Manager, State, Theme, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_opener::OpenerExt;

#[tauri::command]
pub fn get_platform() -> &'static str {
    current_platform()
}

#[tauri::command]
pub fn theme_set(mode: ThemeMode, app: AppHandle<Wry>, state: State<'_, AppState>) -> bool {
    state.theme.set_mode(mode);
    let tauri_theme = match mode {
        ThemeMode::Light => Some(Theme::Light),
        ThemeMode::Dark => Some(Theme::Dark),
        ThemeMode::System => None,
    };
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_theme(tauri_theme);
        if mode == ThemeMode::System {
            if let Ok(sys_theme) = win.theme() {
                state
                    .theme
                    .update_system_dark_unconditional(matches!(sys_theme, Theme::Dark));
            }
        }
    }
    let dark = state.theme.is_dark();
    let _ = app.emit("theme:changed", ThemeChangedPayload { source: mode, dark });
    dark
}

#[tauri::command]
pub fn theme_set_tokens(tokens: Option<BTreeMap<String, String>>, state: State<'_, AppState>) {
    state.theme.set_tokens(tokens);
}

#[tauri::command]
pub async fn conv_list(
    query: Option<ListQuery>,
    state: State<'_, AppState>,
) -> Result<ListResult, String> {
    Ok(state.library.list(query).await)
}

#[tauri::command]
pub async fn conv_get(
    id: String,
    state: State<'_, AppState>,
) -> Result<Option<ConversationRecord>, String> {
    Ok(state.library.get(&id).await)
}

#[tauri::command]
pub async fn conv_get_detail(
    id: String,
    state: State<'_, AppState>,
) -> Result<OpResult<ConversationDetail>, String> {
    Ok(match state.library.get_detail(&id).await {
        Ok(detail) => OpResult::ok(detail),
        Err(e) => e.into_op_result(),
    })
}

#[tauri::command]
pub async fn file_read_preview(
    abs_path: String,
    state: State<'_, AppState>,
) -> Result<NativeFilePreview, String> {
    Ok(state.library.read_file_preview(Path::new(&abs_path)).await)
}

#[tauri::command]
pub async fn conv_rescan(state: State<'_, AppState>) -> Result<RescanSummary, String> {
    Ok(state.library.rescan_summary().await)
}

#[tauri::command]
pub async fn conv_move(
    id: String,
    to_category: String,
    state: State<'_, AppState>,
) -> Result<OpResult<ConversationSummary>, String> {
    Ok(
        match state.library.move_conversation(&id, &to_category).await {
            Ok(s) => OpResult::ok(s),
            Err(e) => e.into_op_result(),
        },
    )
}

#[tauri::command]
pub async fn conv_trash(id: String, state: State<'_, AppState>) -> Result<OpResult<()>, String> {
    Ok(match state.library.trash_conversation(&id).await {
        Ok(()) => OpResult::ok(()),
        Err(e) => e.into_op_result(),
    })
}

#[tauri::command]
pub async fn conv_rename(
    id: String,
    new_title: String,
    state: State<'_, AppState>,
) -> Result<OpResult<ConversationSummary>, String> {
    Ok(
        match state
            .library
            .rename_conversation_by_id(&id, &new_title)
            .await
        {
            Ok(s) => OpResult::ok(s),
            Err(e) => e.into_op_result(),
        },
    )
}

#[tauri::command]
pub async fn conv_set_org(
    id: String,
    partial: OrgMetaPatch,
    state: State<'_, AppState>,
) -> Result<OpResult<ConversationSummary>, String> {
    Ok(match state.library.set_org(&id, &partial).await {
        Ok(s) => OpResult::ok(s),
        Err(e) => e.into_op_result(),
    })
}

#[tauri::command]
pub async fn conv_reveal(
    id: String,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<OpResult<()>, String> {
    let Some(rec) = state.library.get(&id).await else {
        return Ok(OpResult::fail(ErrorCode::NotFound, "未找到对话", false));
    };
    match app.opener().reveal_item_in_dir(Path::new(&rec.abs_path)) {
        Ok(()) => Ok(OpResult::ok(())),
        Err(e) => Ok(OpResult::fail(ErrorCode::IoError, e.to_string(), false)),
    }
}

#[tauri::command]
pub async fn conv_open_external(
    id: String,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<OpResult<()>, String> {
    let Some(rec) = state.library.get(&id).await else {
        return Ok(OpResult::fail(ErrorCode::NotFound, "未找到对话", false));
    };
    let dir = PathBuf::from(&rec.abs_path);
    let md_path = dir.join(FileKind::Md.file_name());
    let agy_jsonl = dir
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    let jsonl_path = dir.join(FileKind::Jsonl.file_name());
    let target = if md_path.is_file() {
        md_path
    } else if agy_jsonl.is_file() {
        agy_jsonl
    } else if jsonl_path.is_file() {
        jsonl_path
    } else {
        dir
    };
    match app
        .opener()
        .open_path(target.to_string_lossy().into_owned(), None::<&str>)
    {
        Ok(()) => Ok(OpResult::ok(())),
        Err(e) => Ok(OpResult::fail(ErrorCode::IoError, e.to_string(), false)),
    }
}

#[tauri::command]
pub async fn conv_relocate_uncategorized(
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<OpResult<RelocateResult>, String> {
    let res = state.library.relocate_uncategorized().await;
    AppState::broadcast_library_changed(&app);
    Ok(match res {
        Ok(r) => OpResult::ok(r),
        Err(e) => e.into_op_result(),
    })
}

#[tauri::command]
pub fn file_reveal(abs_path: String, app: AppHandle<Wry>) {
    let p = Path::new(&abs_path);
    if p.is_absolute() {
        let _ = app.opener().reveal_item_in_dir(p);
    }
}

#[tauri::command]
pub async fn search_query(
    q: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> Result<Vec<SearchHit>, String> {
    Ok(state.library.search(&q, limit.unwrap_or(50)).await)
}

#[tauri::command]
pub fn library_get_root(state: State<'_, AppState>) -> String {
    state.library.get_root().to_string_lossy().into_owned()
}

#[tauri::command]
pub async fn library_pick_root(
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let default_dir = state.library.get_root();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app
        .dialog()
        .file()
        .set_title("选择新的保存路径")
        .set_can_create_directories(true);
    if default_dir.is_dir() {
        builder = builder.set_directory(default_dir);
    }
    builder.pick_folder(move |picked| {
        let out = picked
            .and_then(|fp| fp.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned());
        let _ = tx.send(out);
    });
    Ok(rx.await.unwrap_or(None))
}

#[tauri::command]
pub async fn library_set_root(
    new_root: String,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<OpResult<MigrationOutcome>, String> {
    let target = PathBuf::from(new_root.trim());
    if new_root.trim().is_empty() || !target.is_absolute() {
        return Ok(OpResult::fail(
            ErrorCode::InvalidInput,
            "新保存路径必须为绝对路径",
            false,
        ));
    }
    if is_dangerous_root(&target) {
        return Ok(OpResult::fail(
            ErrorCode::InvalidInput,
            "不能将主目录、桌面、文稿或系统根目录设为保存路径",
            false,
        ));
    }

    let current = state.library.get_root();
    if target != current && target.is_dir() {
        let non_empty = std::fs::read_dir(&target)
            .ok()
            .and_then(|mut rd| rd.next())
            .is_some();
        if non_empty {
            let confirmed = ask_native_confirm(
                &app,
                ConfirmOptions {
                    message: "所选目录非空，确认将现有历史库合并迁移到此目录？".into(),
                    detail: Some(format!(
                        "目标路径：{}\n若迁移失败，仅会回滚本次新写入的文件。",
                        target.display()
                    )),
                    confirm_label: Some("继续迁移".into()),
                    danger: true,
                },
            )
            .await;
            if !confirmed {
                return Ok(OpResult::fail(ErrorCode::Conflict, "用户已取消迁移", true));
            }
        }
    }

    let app_prog = app.clone();
    let res = state
        .library
        .set_root(&target, move |p| {
            let _ = app_prog.emit("evt:migration", p);
        })
        .await;

    match res {
        Ok(outcome) => {
            state.restart_watcher(app.clone()).await;
            AppState::broadcast_library_changed(&app);
            Ok(OpResult::ok(outcome))
        }
        Err(e) => Ok(e.into_op_result()),
    }
}

#[tauri::command]
pub async fn backfill_scan_raw(
    state: State<'_, AppState>,
) -> Result<Vec<UnexportedSession>, String> {
    Ok(find_unexported(&state.library).await)
}

#[tauri::command]
pub async fn backfill_reexport(
    session_ids: Vec<String>,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<ReexportResult, String> {
    let app_prog = app.clone();
    let res = reexport_sessions(&state.library, &session_ids, move |p| {
        let _ = app_prog.emit("evt:backfill", p);
    })
    .await;
    AppState::broadcast_library_changed(&app);
    Ok(res)
}

#[tauri::command]
pub async fn backfill_pick_import(
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let default_dir = state.library.get_root();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file().set_title("选择要导入的对话文件夹");
    if default_dir.is_dir() {
        builder = builder.set_directory(default_dir);
    }
    builder.pick_folders(move |picked| {
        let out = picked
            .unwrap_or_default()
            .into_iter()
            .filter_map(|fp| fp.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let _ = tx.send(out);
    });
    Ok(rx.await.unwrap_or_default())
}

#[tauri::command]
pub async fn backfill_import(
    dirs: Vec<String>,
    app: AppHandle<Wry>,
    state: State<'_, AppState>,
) -> Result<Vec<OpResult<ImportResult>>, String> {
    let mut results = Vec::with_capacity(dirs.len());
    for d in dirs {
        match import_package_dir(&state.library, Path::new(&d)).await {
            Ok(r) => results.push(OpResult::ok(r)),
            Err(e) => results.push(e.into_op_result()),
        }
    }
    AppState::broadcast_library_changed(&app);
    Ok(results)
}

#[tauri::command]
pub fn hook_status(state: State<'_, AppState>) -> HookStatus {
    let paths = HookPaths::default_paths();
    get_hook_status_all(
        &paths,
        &state.exec_path,
        state.library.user_data(),
        state.is_packaged,
    )
}

#[tauri::command]
pub async fn hook_install(
    replace_python: bool,
    target: Option<HookTarget>,
    state: State<'_, AppState>,
) -> Result<OpResult<HookStatus>, String> {
    let paths = HookPaths::default_paths();
    Ok(
        match install_hooks(
            &paths,
            target.unwrap_or(HookTarget::All),
            &state.exec_path,
            state.library.user_data(),
            state.is_packaged,
            replace_python,
        )
        .await
        {
            Ok(st) => OpResult::ok(st),
            Err(e) => e.into_op_result(),
        },
    )
}

#[tauri::command]
pub async fn hook_uninstall(
    target: Option<HookTarget>,
    state: State<'_, AppState>,
) -> Result<OpResult<HookStatus>, String> {
    let paths = HookPaths::default_paths();
    Ok(
        match uninstall_hooks(
            &paths,
            target.unwrap_or(HookTarget::All),
            &state.exec_path,
            state.library.user_data(),
            state.is_packaged,
        )
        .await
        {
            Ok(st) => OpResult::ok(st),
            Err(e) => e.into_op_result(),
        },
    )
}

async fn ask_native_confirm(app: &AppHandle<Wry>, opts: ConfirmOptions) -> bool {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let kind = if opts.danger {
        MessageDialogKind::Warning
    } else {
        MessageDialogKind::Info
    };
    let ok_label = opts.confirm_label.unwrap_or_else(|| "确定".into());
    let body = match opts.detail {
        Some(d) if !d.is_empty() => format!("{}\n\n{d}", opts.message),
        _ => opts.message,
    };
    app.dialog()
        .message(body)
        .title("ChatArk")
        .kind(kind)
        .buttons(MessageDialogButtons::OkCancelCustom(
            ok_label,
            "取消".into(),
        ))
        .show(move |confirmed| {
            let _ = tx.send(confirmed);
        });
    rx.await.unwrap_or(false)
}

#[tauri::command]
pub async fn ui_confirm(opts: ConfirmOptions, app: AppHandle<Wry>) -> Result<bool, String> {
    Ok(ask_native_confirm(&app, opts).await)
}
