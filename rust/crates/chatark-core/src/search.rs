//! 内存全文搜索索引（覆盖 Claude Code / Codex 归档 对话.md 及 AGY 实时 transcript.jsonl）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::agy::extract_agy_searchable_text;
use chatark_shared::{ConversationRecord, SearchHit, SourceClient, FILE_MD};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, Semaphore};

pub const MAX_INDEX_CHARS: usize = 500_000;
pub const MAX_TOTAL_INDEX_CHARS: usize = 200_000_000;
pub const SNIPPET_RADIUS: usize = 36;
const READ_CONCURRENCY: usize = 8;

#[derive(Debug, Clone)]
pub struct SearchSource {
    pub id: String,
    pub title: String,
    pub category: String,
    pub source: SourceClient,
    pub is_agy_live: bool,
    pub md_path: PathBuf,
    pub fingerprint: String,
}

impl SearchSource {
    pub fn from_record(rec: &ConversationRecord) -> Self {
        let is_agy_live = rec.source == SourceClient::Agy && rec.readonly;
        let md_path = if is_agy_live {
            PathBuf::from(&rec.abs_path)
                .join(".system_generated")
                .join("logs")
                .join("transcript.jsonl")
        } else {
            PathBuf::from(&rec.abs_path).join(FILE_MD)
        };
        Self {
            id: rec.id.clone(),
            title: rec.title.clone(),
            category: rec.category.clone(),
            source: rec.source,
            is_agy_live,
            md_path,
            fingerprint: rec.fingerprint.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct IndexedDoc {
    id: String,
    title: String,
    category: String,
    source: SourceClient,
    md_path: PathBuf,
    fingerprint: String,
    text: String,
    char_len: usize,
}

/// 归一化文本：小写化并将连续空白折叠为单空格。
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            in_ws = false;
        }
    }
    out
}

fn slice_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn count_non_overlapping(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0usize;
    let mut rest = haystack;
    while let Some(pos) = rest.find(needle) {
        count += 1;
        rest = &rest[pos + needle.len()..];
    }
    count
}

fn make_snippet(text: &str, match_byte_idx: usize, needle_byte_len: usize) -> String {
    let prefix = &text[..match_byte_idx];
    let match_char_start = prefix.chars().count();
    let needle_chars = text[match_byte_idx..match_byte_idx + needle_byte_len]
        .chars()
        .count();
    let total_chars = text.chars().count();

    let start = match_char_start.saturating_sub(SNIPPET_RADIUS);
    let end = (match_char_start + needle_chars + SNIPPET_RADIUS).min(total_chars);

    let slice: String = text.chars().skip(start).take(end - start).collect();
    let trimmed = slice.trim();
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.push_str(trimmed);
    if end < total_chars {
        out.push('…');
    }
    out
}

struct IndexInner {
    sources: Vec<SearchSource>,
    docs: HashMap<String, IndexedDoc>,
    dirty: bool,
}

#[derive(Clone)]
pub struct SearchService {
    inner: Arc<Mutex<IndexInner>>,
    build_lock: Arc<Mutex<()>>,
}

impl Default for SearchService {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchService {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(IndexInner {
                sources: Vec::new(),
                docs: HashMap::new(),
                dirty: true,
            })),
            build_lock: Arc::new(Mutex::new(())),
        }
    }

    pub async fn set_sources(&self, sources: Vec<SearchSource>) {
        let mut guard = self.inner.lock().await;
        guard.sources = sources;
        guard.dirty = true;
    }

    async fn ensure_built(&self) {
        let _build_guard = self.build_lock.lock().await;
        let (sources, old_docs) = {
            let mut guard = self.inner.lock().await;
            if !guard.dirty {
                return;
            }
            guard.dirty = false;
            (guard.sources.clone(), guard.docs.clone())
        };

        let mut next_docs: HashMap<String, IndexedDoc> = HashMap::with_capacity(sources.len());
        let mut stale: Vec<SearchSource> = Vec::new();
        let mut budget = MAX_TOTAL_INDEX_CHARS;

        for src in sources {
            if let Some(old) = old_docs.get(&src.id) {
                if old.fingerprint == src.fingerprint && old.md_path == src.md_path {
                    budget = budget.saturating_sub(old.char_len);
                    next_docs.insert(
                        src.id.clone(),
                        IndexedDoc {
                            id: src.id,
                            title: src.title,
                            category: src.category,
                            source: src.source,
                            md_path: src.md_path,
                            fingerprint: src.fingerprint,
                            text: old.text.clone(),
                            char_len: old.char_len,
                        },
                    );
                    continue;
                }
            }
            stale.push(src);
        }

        let sem = Arc::new(Semaphore::new(READ_CONCURRENCY));
        let mut handles = Vec::with_capacity(stale.len());
        for src in stale {
            let sem_clone = Arc::clone(&sem);
            handles.push(tokio::spawn(async move {
                let _permit = sem_clone.acquire_owned().await.ok();
                let body = if src.is_agy_live {
                    extract_agy_searchable_text(&src.md_path).await
                } else {
                    tokio::fs::read_to_string(&src.md_path)
                        .await
                        .unwrap_or_default()
                };
                (src, body)
            }));
        }

        for h in handles {
            if let Ok((src, body)) = h.await {
                let title_chars = src.title.chars().count();
                let room = title_chars.max(MAX_INDEX_CHARS.min(budget));
                let combined = format!("{}\n{body}", src.title);
                let text = slice_chars(&normalize(&combined), room);
                let char_len = text.chars().count();
                budget = budget.saturating_sub(char_len);
                next_docs.insert(
                    src.id.clone(),
                    IndexedDoc {
                        id: src.id,
                        title: src.title,
                        category: src.category,
                        source: src.source,
                        md_path: src.md_path,
                        fingerprint: src.fingerprint,
                        text,
                        char_len,
                    },
                );
            }
        }

        let mut guard = self.inner.lock().await;
        guard.docs = next_docs;
    }

    pub async fn query(&self, q: &str, limit: usize) -> Vec<SearchHit> {
        let nq = normalize(q);
        if nq.is_empty() {
            return Vec::new();
        }
        self.ensure_built().await;

        let docs: Vec<IndexedDoc> = {
            let guard = self.inner.lock().await;
            guard.docs.values().cloned().collect()
        };

        let mut hits: Vec<SearchHit> = Vec::new();
        for doc in docs {
            let Some(idx) = doc.text.find(&nq) else {
                continue;
            };
            let title_hit = normalize(&doc.title).contains(&nq);
            let occurrences = count_non_overlapping(&doc.text, &nq);
            let score = occurrences + if title_hit { 50 } else { 0 };
            let snippet = make_snippet(&doc.text, idx, nq.len());
            hits.push(SearchHit {
                id: doc.id,
                title: doc.title,
                category: doc.category,
                score,
                snippet,
                source: doc.source,
            });
        }

        hits.sort_by_key(|a| std::cmp::Reverse(a.score));
        hits.truncate(limit);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ranks_title_hits_higher_and_generates_utf8_snippet() {
        let dir = tempfile::tempdir().unwrap();
        let md1 = dir.path().join("1.md");
        let md2 = dir.path().join("2.md");
        std::fs::write(&md1, "正文包含 Rust 重写 多次：Rust 重写 Rust 重写").unwrap();
        std::fs::write(&md2, "普通正文提到一点 Rust 重写").unwrap();

        let svc = SearchService::new();
        svc.set_sources(vec![
            SearchSource {
                id: "body-only".into(),
                title: "无关标题".into(),
                category: "编程开发".into(),
                source: SourceClient::Claude,
                is_agy_live: false,
                md_path: md1,
                fingerprint: "fp1".into(),
            },
            SearchSource {
                id: "title-hit".into(),
                title: "使用 Rust 重写项目".into(),
                category: "编程开发".into(),
                source: SourceClient::Agy,
                is_agy_live: false,
                md_path: md2,
                fingerprint: "fp2".into(),
            },
        ])
        .await;

        let hits = svc.query("rust 重写", 10).await;
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "title-hit");
        assert_eq!(hits[0].source, SourceClient::Agy);
        assert!(hits[0].score >= 51);
        assert!(!hits[0].snippet.is_empty());
    }
}
