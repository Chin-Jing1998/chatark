//! ChatArk 核心业务库（文件系统、搜索、迁移、补录、钩子、三端导出与原生阅读、项目归档与协议处理）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

pub mod agy;
pub mod app_paths;
pub mod backfill;
pub mod detail;
pub mod error;
pub mod export_log;
pub mod exporter;
pub mod fs;
pub mod hook;
pub mod library;
pub mod library_maintain;
pub mod migration;
pub mod org;
pub mod project_export;
pub mod protocol;
pub mod search;
pub mod settings;
