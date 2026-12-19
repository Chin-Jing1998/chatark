//! 导出器常量与本机 Claude Code / Codex 会话目录定位。

use crate::app_paths::home_dir;
use std::path::PathBuf;

pub const TRUNCATE_LIMIT_DATA: usize = 200 * 1024;
pub const TRUNCATE_LIMIT_DOC: usize = 50 * 1024;
pub const MIN_ASSISTANT: usize = 1;
pub const MIN_SUBSTANTIVE: usize = 2;
pub const MARKDOWN_TOOLS: &[&str] = &["ExitPlanMode", "Agent", "Skill", "Task"];

pub fn claude_projects_root() -> PathBuf {
    home_dir().join(".claude").join("projects")
}

pub fn claude_sessions_root() -> PathBuf {
    home_dir().join(".claude").join("sessions")
}

pub fn codex_sessions_root() -> PathBuf {
    home_dir().join(".codex").join("sessions")
}

pub fn codex_archived_root() -> PathBuf {
    home_dir().join(".codex").join("archived_sessions")
}

pub fn codex_session_index_path() -> PathBuf {
    home_dir().join(".codex").join("session_index.jsonl")
}
