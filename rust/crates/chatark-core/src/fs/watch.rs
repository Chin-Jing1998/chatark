//! 库根目录监听（基于 notify，400ms 去抖，相对路径点前缀忽略，异常 5s 重建）。

use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::warn;

const DEBOUNCE_MS: u64 = 400;
const RETRY_MS: u64 = 5000;

/// 判断相对库根的路径段中是否含点前缀（忽略 `.DS_Store`、`.trash-*` 等，同时允许库根本身位于隐藏目录下）。
pub fn is_ignored_relative(root: &Path, target: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(root) else {
        return false;
    };
    rel.components()
        .any(|c| c.as_os_str().to_str().is_some_and(|s| s.starts_with('.')))
}

/// 持有后台监控任务句柄，Drop 或 close 时停止监听。
pub struct LibraryWatcher {
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl LibraryWatcher {
    pub fn start(root: PathBuf, on_change: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            loop {
                let (ev_tx, mut ev_rx) = mpsc::unbounded_channel::<notify::Result<Event>>();
                let watcher_res = RecommendedWatcher::new(
                    move |res| {
                        let _ = ev_tx.send(res);
                    },
                    Config::default(),
                );

                let mut watcher = match watcher_res {
                    Ok(w) => w,
                    Err(e) => {
                        warn!("创建目录监听器失败: {e}，5秒后重试");
                        tokio::select! {
                            _ = &mut stop_rx => break,
                            _ = tokio::time::sleep(Duration::from_millis(RETRY_MS)) => continue,
                        }
                    }
                };

                if let Err(e) = watcher.watch(&root, RecursiveMode::Recursive) {
                    warn!("监听库目录 {} 失败: {e}，5秒后重试", root.display());
                    tokio::select! {
                        _ = &mut stop_rx => break,
                        _ = tokio::time::sleep(Duration::from_millis(RETRY_MS)) => continue,
                    }
                }

                let mut pending = false;
                let sleep = tokio::time::sleep(Duration::from_secs(3600));
                tokio::pin!(sleep);

                loop {
                    tokio::select! {
                        _ = &mut stop_rx => return,
                        maybe_ev = ev_rx.recv() => {
                            match maybe_ev {
                                Some(Ok(ev)) => {
                                    let relevant = ev.paths.is_empty()
                                        || ev.paths.iter().any(|p| !is_ignored_relative(&root, p));
                                    if relevant {
                                        pending = true;
                                        sleep.as_mut().reset(tokio::time::Instant::now() + Duration::from_millis(DEBOUNCE_MS));
                                    }
                                }
                                Some(Err(e)) => {
                                    warn!("目录监听事件异常: {e}，准备重建");
                                    break;
                                }
                                None => {
                                    break;
                                }
                            }
                        }
                        () = &mut sleep, if pending => {
                            pending = false;
                            on_change();
                        }
                    }
                }

                drop(watcher);
                tokio::select! {
                    _ = &mut stop_rx => break,
                    _ = tokio::time::sleep(Duration::from_millis(RETRY_MS)) => {
                        on_change();
                    }
                }
            }
        });

        Self {
            stop_tx: Some(stop_tx),
            task: Some(task),
        }
    }

    pub async fn close(mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for LibraryWatcher {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
