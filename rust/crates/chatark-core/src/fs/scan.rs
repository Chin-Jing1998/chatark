//! 历史库目录并发扫描（两层分类目录 + 第一层游离对话归入「未归类」）。

use crate::fs::parse_dir::parse_conversation_dir;
use crate::fs::paths::looks_like_conversation;
use chatark_shared::{ConversationRecord, ScanResult, SkippedItem, UNCATEGORIZED};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;

pub const SCAN_CONCURRENCY: usize = 8;

fn sha1_hex6(s: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(s.as_bytes());
    hex::encode(hasher.finalize())[..6].to_string()
}

/// 标记重复 sessionId，并对第 2 个起附加 `#<sha1(relPath)[..6]>` 去重后缀。
pub fn mark_duplicates(records: &mut [ConversationRecord]) {
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, r) in records.iter().enumerate() {
        if !r.session_id.is_empty() {
            groups.entry(r.session_id.clone()).or_default().push(idx);
        }
    }
    for indices in groups.values() {
        if indices.len() >= 2 {
            for (pos, &idx) in indices.iter().enumerate() {
                records[idx].integrity.duplicate_session_id = true;
                if pos > 0 {
                    let suffix = sha1_hex6(&records[idx].rel_path);
                    records[idx].id = format!("{}#{suffix}", records[idx].session_id);
                }
            }
        }
    }
}

struct DirTask {
    abs_dir: PathBuf,
    category: String,
    rel_path: String,
}

/// 异步并发扫描历史库根。
pub async fn scan_library(root: &Path) -> ScanResult {
    let started = Instant::now();
    let indexed_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    let mut category_tasks: Vec<DirTask> = Vec::new();
    let mut stray_tasks: Vec<DirTask> = Vec::new();
    let mut skipped: Vec<SkippedItem> = Vec::new();
    let mut scanned_dirs: usize = 0;

    let level1 = match fs::read_dir(root) {
        Ok(rd) => rd,
        Err(_) => {
            return ScanResult {
                records: Vec::new(),
                scanned_dirs: 0,
                skipped,
                took_ms: started.elapsed().as_millis() as u64,
            };
        }
    };

    let mut level1_dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in level1.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            level1_dirs.push((name, path));
        }
    }
    level1_dirs.sort_by(|a, b| a.0.cmp(&b.0));

    for (cat_name, cat_path) in level1_dirs {
        scanned_dirs += 1;
        if looks_like_conversation(&cat_path) {
            stray_tasks.push(DirTask {
                abs_dir: cat_path,
                category: UNCATEGORIZED.to_string(),
                rel_path: cat_name,
            });
            continue;
        }

        let level2 = match fs::read_dir(&cat_path) {
            Ok(rd) => rd,
            Err(e) => {
                skipped.push(SkippedItem {
                    path: cat_name,
                    reason: format!("目录不可读: {e}"),
                });
                continue;
            }
        };

        let mut visible_entries = 0usize;
        let mut sub_dirs: Vec<(String, PathBuf)> = Vec::new();
        for entry in level2.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            visible_entries += 1;
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                sub_dirs.push((name, entry.path()));
            }
        }
        sub_dirs.sort_by(|a, b| a.0.cmp(&b.0));

        if sub_dirs.is_empty() {
            if visible_entries > 0 {
                skipped.push(SkippedItem {
                    path: cat_name,
                    reason: "非对话目录且无对话子目录".to_string(),
                });
            }
            continue;
        }

        for (dir_name, dir_path) in sub_dirs {
            scanned_dirs += 1;
            let rel_path = format!("{cat_name}/{dir_name}");
            if !looks_like_conversation(&dir_path) {
                skipped.push(SkippedItem {
                    path: rel_path,
                    reason: "非对话目录".to_string(),
                });
                continue;
            }
            category_tasks.push(DirTask {
                abs_dir: dir_path,
                category: cat_name.clone(),
                rel_path,
            });
        }
    }

    // 保持先分类目录、后游离目录的顺序，与原 markDuplicates 行为一致
    let all_tasks: Vec<DirTask> = category_tasks.into_iter().chain(stray_tasks).collect();

    let sem = Arc::new(Semaphore::new(SCAN_CONCURRENCY));
    let mut handles = Vec::with_capacity(all_tasks.len());

    for task in all_tasks {
        let permit = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            let _guard = permit.acquire_owned().await.ok();
            tokio::task::spawn_blocking(move || {
                parse_conversation_dir(&task.abs_dir, &task.category, &task.rel_path, indexed_at)
            })
            .await
            .ok()
        }));
    }

    let mut records = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(Some(rec)) = h.await {
            records.push(rec);
        }
    }

    mark_duplicates(&mut records);

    ScanResult {
        records,
        scanned_dirs,
        skipped,
        took_ms: started.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn scans_categories_strays_and_marks_duplicates() {
        let root = tempfile::tempdir().unwrap();
        let cat_a = root
            .path()
            .join("编程开发")
            .join("20261218_120000_示例一_a1b2c3d4");
        let cat_b = root
            .path()
            .join("专利")
            .join("20261218_120500_示例重复_a1b2c3d4");
        let stray = root.path().join("20261218_121000_游离对话_deadbeef");
        fs::create_dir_all(&cat_a).unwrap();
        fs::create_dir_all(&cat_b).unwrap();
        fs::create_dir_all(&stray).unwrap();

        fs::write(
            cat_a.join("meta.json"),
            r#"{"sessionId":"dup-1","title":"示例一","category":"编程开发"}"#,
        )
        .unwrap();
        fs::write(
            cat_b.join("meta.json"),
            r#"{"sessionId":"dup-1","title":"示例重复","category":"专利"}"#,
        )
        .unwrap();
        fs::write(
            stray.join("meta.json"),
            r#"{"sessionId":"stray-1","title":"游离对话","category":"编程开发"}"#,
        )
        .unwrap();

        let res = scan_library(root.path()).await;
        assert_eq!(res.records.len(), 3);
        let dups: Vec<_> = res
            .records
            .iter()
            .filter(|r| r.session_id == "dup-1")
            .collect();
        assert_eq!(dups.len(), 2);
        assert!(dups.iter().all(|r| r.integrity.duplicate_session_id));
        assert_ne!(dups[0].id, dups[1].id);
        let stray_rec = res
            .records
            .iter()
            .find(|r| r.session_id == "stray-1")
            .unwrap();
        assert_eq!(stray_rec.category, UNCATEGORIZED);
        assert!(stray_rec.integrity.category_mismatch);
    }
}
