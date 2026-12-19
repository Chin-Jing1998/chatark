//! ChatArk 主二进制入口：无头 CLI 参数早拦截（零 Cocoa/GUI 初始化开销），其余启动桌面窗口。
//! 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chatark_cli::{parse_headless_args, run_headless_cli};
use std::path::PathBuf;

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    if let Some(cmd) = parse_headless_args(&argv) {
        let self_exec = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("chatark"));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("创建无头 Tokio 运行时失败");
        let code = rt.block_on(run_headless_cli(cmd, &self_exec));
        std::process::exit(code);
    }

    chatark_desktop::run();
}
