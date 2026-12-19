//! 桌面端共享应用状态（库服务、主题状态、文件监控器生命周期）。

use chatark_core::agy::agy_root;
use chatark_core::app_paths::resolve_user_data_dir;
use chatark_core::fs::watch::LibraryWatcher;
use chatark_core::library::LibraryService;
use chatark_core::protocol::theme_state::ThemeState;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

pub struct AppState {
    pub library: LibraryService,
    pub theme: Arc<ThemeState>,
    pub watcher: Mutex<Option<LibraryWatcher>>,
    pub exec_path: PathBuf,
    pub is_packaged: bool,
}

impl AppState {
    pub fn new(system_dark: bool) -> Self {
        let user_data = resolve_user_data_dir();
        let exec_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("chatark"));
        // 判定打包态：非 debug 且在 macOS 位于 .app 包内或发布二进制
        let is_packaged =
            !cfg!(debug_assertions) || exec_path.to_string_lossy().contains(".app/Contents/MacOS/");
        Self {
            library: LibraryService::new_with_agy(user_data, Some(agy_root())),
            theme: Arc::new(ThemeState::new(system_dark)),
            watcher: Mutex::new(None),
            exec_path,
            is_packaged,
        }
    }

    pub fn broadcast_library_changed(app: &AppHandle) {
        let _ = app.emit("evt:library", ());
    }

    pub async fn restart_watcher(&self, app: AppHandle) {
        let mut guard = self.watcher.lock().await;
        if let Some(old) = guard.take() {
            old.close().await;
        }
        let root = self.library.get_root();
        let lib = self.library.clone();
        let watcher = LibraryWatcher::start(
            root,
            Arc::new(move || {
                let lib2 = lib.clone();
                tauri::async_runtime::spawn(async move {
                    lib2.notify_external_change().await;
                });
            }),
        );
        *guard = Some(watcher);
        let app_c = app.clone();
        self.library
            .set_on_change(Arc::new(move || {
                Self::broadcast_library_changed(&app_c);
            }))
            .await;
    }

    pub async fn close_watcher(&self) {
        let mut guard = self.watcher.lock().await;
        if let Some(old) = guard.take() {
            old.close().await;
        }
    }
}
