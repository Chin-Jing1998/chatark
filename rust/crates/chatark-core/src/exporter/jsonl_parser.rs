//! 流式 JSONL 解析器（逐行容错、坏行计数不中断，自动适配 Codex 与 AGY 转录）。

use crate::error::CoreResult;
use crate::exporter::agy_export::{is_agy_transcript, normalize_agy_records, AgyNormalizeOptions};
use crate::exporter::codex::{is_codex_transcript, normalize_codex_records, CodexNormalizeOptions};
use crate::exporter::types::{ParseResult, RawRecord};
use chatark_shared::{ParseStats, SourceClient};
use serde_json::Value;
use std::path::Path;
use tokio::fs::File;
use tokio::io::{AsyncBufReadExt, BufReader};

fn feed_line(line: &str, records: &mut Vec<RawRecord>, stats: &mut ParseStats) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    stats.total_lines += 1;
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Object(obj)) => {
            records.push(obj);
            stats.good_lines += 1;
        }
        _ => {
            stats.bad_lines += 1;
        }
    }
}

fn finalize(records: Vec<RawRecord>, stats: ParseStats, source_path: Option<&str>) -> ParseResult {
    if is_codex_transcript(&records) {
        let normalized = normalize_codex_records(
            &records,
            CodexNormalizeOptions {
                source_path,
                ..Default::default()
            },
        );
        ParseResult {
            records: normalized,
            stats,
            source_client: SourceClient::Codex,
        }
    } else if is_agy_transcript(&records) {
        let normalized = normalize_agy_records(
            &records,
            AgyNormalizeOptions {
                source_path,
                ..Default::default()
            },
        );
        ParseResult {
            records: normalized,
            stats,
            source_client: SourceClient::Agy,
        }
    } else {
        ParseResult {
            records,
            stats,
            source_client: SourceClient::Claude,
        }
    }
}

/// 异步流式逐行读取任意体积 JSONL 文件（规避整文件字符串上限）。
pub async fn read_all(path: &Path) -> CoreResult<ParseResult> {
    let file = File::open(path).await?;
    let mut reader = BufReader::new(file);
    let mut records = Vec::new();
    let mut stats = ParseStats::default();
    let mut buf = String::new();
    loop {
        buf.clear();
        let n = reader.read_line(&mut buf).await?;
        if n == 0 {
            break;
        }
        feed_line(&buf, &mut records, &mut stats);
    }
    let src = path.to_string_lossy();
    Ok(finalize(records, stats, Some(src.as_ref())))
}

/// 从内存字符串解析 JSONL。
pub fn parse_text(text: &str, source_path: Option<&str>) -> ParseResult {
    let mut records = Vec::new();
    let mut stats = ParseStats::default();
    for line in text.split('\n') {
        feed_line(line.trim_end_matches('\r'), &mut records, &mut stats);
    }
    finalize(records, stats, source_path)
}
