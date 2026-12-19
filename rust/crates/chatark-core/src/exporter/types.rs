//! 导出器内部数据结构（对应原 src/main/services/exporter/types.ts）。

use chatark_shared::{ParseStats, SourceClient};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub type RawRecord = Map<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    UserPrompt,
    Thinking,
    Answer,
    ToolCall,
    ToolResult,
}

impl EventType {
    pub fn as_str(self) -> &'static str {
        match self {
            EventType::UserPrompt => "user_prompt",
            EventType::Thinking => "thinking",
            EventType::Answer => "answer",
            EventType::ToolCall => "tool_call",
            EventType::ToolResult => "tool_result",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Attachment {
    pub kind: String,
    pub media_type: String,
    pub bytes: usize,
    pub data: String,
    pub placeholder: String,
}

#[derive(Debug, Clone)]
pub struct EventData {
    pub seq: usize,
    pub etype: EventType,
    pub role: String,
    pub timestamp: Option<String>,
    pub text: String,
    pub tool_name: Option<String>,
    pub tool_use_id: Option<String>,
    pub tool_input: Option<Value>,
    pub is_error: bool,
    pub truncated: bool,
    pub original_bytes: usize,
    pub shown_bytes: usize,
    pub paired: bool,
    pub attachments: Vec<Attachment>,
}

impl EventData {
    pub fn new(
        seq: usize,
        etype: EventType,
        role: impl Into<String>,
        timestamp: Option<String>,
    ) -> Self {
        Self {
            seq,
            etype,
            role: role.into(),
            timestamp,
            text: String::new(),
            tool_name: None,
            tool_use_id: None,
            tool_input: None,
            is_error: false,
            truncated: false,
            original_bytes: 0,
            shown_bytes: 0,
            paired: true,
            attachments: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Conversation {
    pub session_id: String,
    pub title: String,
    pub category: String,
    pub model: Option<String>,
    pub cwd: String,
    pub git_branch: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub message_count: usize,
    pub user_prompt_count: usize,
    pub assistant_count: usize,
    pub any_truncated: bool,
    pub source_path: String,
    pub warnings: Vec<String>,
    pub parse_stats: ParseStats,
    pub events: Vec<EventData>,
}

impl Conversation {
    pub fn new(source_path: impl Into<String>) -> Self {
        Self {
            source_path: source_path.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParseResult {
    pub records: Vec<RawRecord>,
    pub stats: ParseStats,
    pub source_client: SourceClient,
}

#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    pub source_path: Option<String>,
    pub data_limit: Option<usize>,
    pub stats: Option<ParseStats>,
}

#[derive(Debug, Clone)]
pub struct TextArtifacts {
    pub md: String,
    pub html: String,
    pub data_js: String,
}
