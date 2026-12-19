//! ChatArk 独立无头命令行入口（chatark-cli）。
//! 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）。

use chatark_cli::{parse_headless_args, run_headless_cli};
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let Some(cmd) = parse_headless_args(&argv) else {
        eprintln!(
            "用法:\n  chatark-cli --export-stdin [--user-data <dir>] [--no-detach]\n  \
             chatark-cli --export-worker <transcript.jsonl> [--user-data <dir>]\n  \
             chatark-cli --export <transcript.jsonl|sessionId> [--user-data <dir>]\n  \
             chatark-cli --library-maintain [--dry-run] [--confirm] [--limit <N>] [--user-data <dir>]"
        );
        return ExitCode::from(2);
    };
    let self_exec =
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("chatark-cli"));
    let code = run_headless_cli(cmd, &self_exec).await;
    ExitCode::from(code as u8)
}
