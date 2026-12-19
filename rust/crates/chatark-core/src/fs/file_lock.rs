//! 跨进程原子文件锁（兼容原 src/main/services/fs/file-lock.ts 格式与语义）。
//!
//! 锁文件格式：`{"pid":<u32>,"startedAt":<i64>}`，经 `O_CREAT | O_EXCL` 独占创建。
//! 保留 2000ms 写宽限期（防止刚创建未写完被其他进程误判损坏并删除）。

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const LOCK_WRITE_GRACE_MS: i64 = 2000;
const PLACEHOLDER_PID: u32 = 0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockPayload {
    pub pid: u32,
    pub started_at: i64,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 检查目标 PID 是否仍然存活。
pub fn pid_alive(pid: u32) -> bool {
    if pid == PLACEHOLDER_PID {
        return true;
    }
    #[cfg(unix)]
    {
        // SAFETY: kill(pid, 0) 仅探测进程存在性与权限，不发送实际信号
        let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
        if rc == 0 {
            return true;
        }
        let err = std::io::Error::last_os_error();
        matches!(err.raw_os_error(), Some(code) if code == libc::EPERM)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut exit_code: u32 = 0;
            let ok = GetExitCodeProcess(handle, &mut exit_code);
            CloseHandle(handle);
            ok != 0 && exit_code == STILL_ACTIVE as u32
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        true
    }
}

/// 读取当前有效的锁；若不存在、超时或进程已死则清理并返回 None。
pub fn read_active_lock(lock_path: &Path, stale_ms: i64) -> Option<LockPayload> {
    let raw = match fs::read_to_string(lock_path) {
        Ok(s) => s,
        Err(_) => return None,
    };
    let parsed: Result<LockPayload, _> = serde_json::from_str(&raw);
    match parsed {
        Ok(payload) => {
            let age = now_ms().saturating_sub(payload.started_at);
            if age > stale_ms || !pid_alive(payload.pid) {
                let _ = fs::remove_file(lock_path);
                return None;
            }
            Some(payload)
        }
        Err(_) => {
            // 写宽限期：可能正处于 create_new 与 write 完成之间的微秒窗口
            if let Ok(meta) = fs::metadata(lock_path) {
                if let Ok(mtime) = meta.modified() {
                    let mtime_ms = mtime
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if now_ms().saturating_sub(mtime_ms) <= LOCK_WRITE_GRACE_MS {
                        return Some(LockPayload {
                            pid: PLACEHOLDER_PID,
                            started_at: mtime_ms,
                        });
                    }
                }
            }
            let _ = fs::remove_file(lock_path);
            None
        }
    }
}

/// 尝试非阻塞获取文件锁，成功返回 true。
pub fn acquire_file_lock(lock_path: &Path, stale_ms: i64) -> bool {
    if let Some(parent) = lock_path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    for attempt in 0..2 {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock_path)
        {
            Ok(mut file) => {
                let payload = LockPayload {
                    pid: std::process::id(),
                    started_at: now_ms(),
                };
                if let Ok(json) = serde_json::to_string(&payload) {
                    let _ = file.write_all(json.as_bytes());
                    let _ = file.flush();
                }
                return true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if attempt == 0 && read_active_lock(lock_path, stale_ms).is_none() {
                    // 僵尸或过期锁已清除，重试一次
                    continue;
                }
                return false;
            }
            Err(_) => return false,
        }
    }
    false
}

/// 仅释放归属当前 PID 的锁文件，防止误删其他存活进程的锁。
pub fn release_file_lock(lock_path: &Path) {
    if let Ok(raw) = fs::read_to_string(lock_path) {
        if let Ok(cur) = serde_json::from_str::<LockPayload>(&raw) {
            if cur.pid != std::process::id() {
                return;
            }
        }
    }
    let _ = fs::remove_file(lock_path);
}

/// 异步轮询等待获取文件锁。
pub async fn wait_for_file_lock(
    lock_path: &Path,
    stale_ms: i64,
    max_wait_ms: u64,
    poll_ms: u64,
) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(max_wait_ms);
    loop {
        if acquire_file_lock(lock_path, stale_ms) {
            return true;
        }
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(poll_ms)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquires_and_releases_lock_and_cleans_stale() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("test.lock");

        assert!(acquire_file_lock(&lock, 60_000));
        // 已被当前进程持有，再次申请应失败
        assert!(!acquire_file_lock(&lock, 60_000));
        release_file_lock(&lock);
        assert!(!lock.exists());

        // 写入一个已超时旧锁，应自动清理并抢占成功
        fs::write(&lock, r#"{"pid":999999,"startedAt":1}"#).unwrap();
        assert!(acquire_file_lock(&lock, 1000));
        release_file_lock(&lock);
    }

    #[test]
    fn refuses_releasing_other_pid_lock() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("other.lock");
        let payload = LockPayload {
            pid: std::process::id().wrapping_add(1000),
            started_at: now_ms(),
        };
        fs::write(&lock, serde_json::to_string(&payload).unwrap()).unwrap();
        release_file_lock(&lock);
        assert!(lock.exists());
    }
}
