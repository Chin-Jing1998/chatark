//! 全局 titlegen 并发锁（<userData>/locks/titlegen.lock，120s 过期，45s 等待，500ms 轮询）。

use crate::app_paths::titlegen_lock_path;
use crate::fs::file_lock::{release_file_lock, wait_for_file_lock};
use std::path::Path;

pub const TITLE_LOCK_STALE_MS: i64 = 120_000;
pub const TITLE_LOCK_WAIT_MS: u64 = 45_000;
pub const TITLE_LOCK_POLL_MS: u64 = 500;

pub async fn acquire_title_lock(user_data: &Path) -> bool {
    let lock = titlegen_lock_path(user_data);
    wait_for_file_lock(
        &lock,
        TITLE_LOCK_STALE_MS,
        TITLE_LOCK_WAIT_MS,
        TITLE_LOCK_POLL_MS,
    )
    .await
}

pub fn release_title_lock(user_data: &Path) {
    let lock = titlegen_lock_path(user_data);
    release_file_lock(&lock);
}
