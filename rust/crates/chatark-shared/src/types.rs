//! 跨进程数据契约（覆盖 Claude Code / Codex / AGY 三端与非 HTML 原生阅读数据结构）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 导出包内的 5 个标准文件键。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Html,
    Jsonl,
    DataJs,
    Md,
    Meta,
}

impl FileKind {
    pub const ALL: [FileKind; 5] = [
        FileKind::Html,
        FileKind::Jsonl,
        FileKind::DataJs,
        FileKind::Md,
        FileKind::Meta,
    ];

    pub fn file_name(self) -> &'static str {
        match self {
            FileKind::Html => crate::constants::FILE_HTML,
            FileKind::Jsonl => crate::constants::FILE_JSONL,
            FileKind::DataJs => crate::constants::FILE_DATA_JS,
            FileKind::Md => crate::constants::FILE_MD,
            FileKind::Meta => crate::constants::FILE_META,
        }
    }
}

/// 单文件的存在性与基本属性。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePresence {
    pub exists: bool,
    pub size_bytes: u64,
    pub mtime_ms: f64,
}

/// 对话五件套文件存在性集合。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationFiles {
    pub html: FilePresence,
    pub jsonl: FilePresence,
    pub data_js: FilePresence,
    pub md: FilePresence,
    pub meta: FilePresence,
}

impl ConversationFiles {
    pub fn get(&self, kind: FileKind) -> &FilePresence {
        match kind {
            FileKind::Html => &self.html,
            FileKind::Jsonl => &self.jsonl,
            FileKind::DataJs => &self.data_js,
            FileKind::Md => &self.md,
            FileKind::Meta => &self.meta,
        }
    }

    pub fn total_size_bytes(&self) -> u64 {
        self.html.size_bytes
            + self.jsonl.size_bytes
            + self.data_js.size_bytes
            + self.md.size_bytes
            + self.meta.size_bytes
    }
}

/// 标题来源：llm / local / user。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TitleSourceKind {
    Llm,
    Local,
    User,
}

/// 会话来源客户端（Claude Code / Codex / Antigravity）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceClient {
    #[default]
    Claude,
    Codex,
    Agy,
}

impl SourceClient {
    pub const ALL: [SourceClient; 3] =
        [SourceClient::Claude, SourceClient::Codex, SourceClient::Agy];

    pub fn as_str(self) -> &'static str {
        match self {
            SourceClient::Claude => "claude",
            SourceClient::Codex => "codex",
            SourceClient::Agy => "agy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SourceClient::Claude => "Claude Code",
            SourceClient::Codex => "Codex",
            SourceClient::Agy => "AGY",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            SourceClient::Claude => "CC",
            SourceClient::Codex => "CDX",
            SourceClient::Agy => "AGY",
        }
    }
}

/// JSONL 解析统计（meta.json 中保留 snake_case 键名）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseStats {
    pub total_lines: usize,
    pub bad_lines: usize,
    pub good_lines: usize,
}

/// meta.json 规范结构（schemaVersion = 1）；保留未知扩展字段以兼容项目归档元数据。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaJson {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_source: Option<TitleSourceKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_prompt_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assistant_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated_events: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exported_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warnings: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parse_stats: Option<ParseStats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_client: Option<SourceClient>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// 完整性诊断。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Integrity {
    pub missing_files: Vec<FileKind>,
    pub category_mismatch: bool,
    pub duplicate_session_id: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta_parse_error: Option<String>,
}

/// 组织元数据（置顶 / 收藏 / 归档 / 标签），存对话目录内 chatark.json 或实时覆盖层。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgMeta {
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// 部分更新组织元数据。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgMetaPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favorite: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// 单个对话的内部统一表示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationRecord {
    pub id: String,
    pub session_id: String,
    pub dir_name: String,
    pub abs_path: String,
    pub rel_path: String,
    pub category: String,
    pub title: String,
    pub model: String,
    pub started_at: String,
    pub ended_at: String,
    pub message_count: usize,
    pub user_prompt_count: usize,
    pub assistant_count: usize,
    pub any_truncated: bool,
    pub meta: MetaJson,
    pub files: ConversationFiles,
    pub total_size_bytes: u64,
    pub fingerprint: String,
    pub integrity: Integrity,
    pub org: OrgMeta,
    pub created_at_ms: f64,
    pub indexed_at: i64,
    #[serde(default)]
    pub source: SourceClient,
    #[serde(default)]
    pub readonly: bool,
}

/// 列表视图用的精简子集。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub category: String,
    pub rel_path: String,
    pub model: String,
    pub started_at: String,
    pub ended_at: String,
    pub exported_at: String,
    pub cwd: String,
    pub created_at_ms: f64,
    pub message_count: usize,
    pub total_size_bytes: u64,
    pub org: OrgMeta,
    pub integrity: Integrity,
    #[serde(default)]
    pub source: SourceClient,
    #[serde(default)]
    pub readonly: bool,
}

impl ConversationRecord {
    pub fn to_summary(&self) -> ConversationSummary {
        ConversationSummary {
            id: self.id.clone(),
            session_id: self.session_id.clone(),
            title: self.title.clone(),
            category: self.category.clone(),
            rel_path: self.rel_path.clone(),
            model: self.model.clone(),
            started_at: self.started_at.clone(),
            ended_at: self.ended_at.clone(),
            exported_at: self.meta.exported_at.clone().unwrap_or_default(),
            cwd: self.meta.cwd.clone().unwrap_or_default(),
            created_at_ms: self.created_at_ms,
            message_count: self.message_count,
            total_size_bytes: self.total_size_bytes,
            org: self.org.clone(),
            integrity: self.integrity.clone(),
            source: self.source,
            readonly: self.readonly,
        }
    }
}

/// 原生阅读器事件类别（彻底替代静态对话.html 渲染）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeEventKind {
    UserPrompt,
    Thinking,
    ToolCall,
    ToolResult,
    Answer,
}

impl NativeEventKind {
    pub fn label(self) -> &'static str {
        match self {
            NativeEventKind::UserPrompt => "用户指令",
            NativeEventKind::Thinking => "推理思考",
            NativeEventKind::ToolCall => "工具调用",
            NativeEventKind::ToolResult => "执行返回",
            NativeEventKind::Answer => "结论答复",
        }
    }
}

/// 原生阅读器单条结构化事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeEvent {
    pub seq: usize,
    pub kind: NativeEventKind,
    pub role: String,
    pub time: String,
    pub time_raw: String,
    pub offset_secs: f64,
    pub duration_secs: f64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_input: Option<serde_json::Value>,
    pub is_error: bool,
    pub truncated: bool,
    pub original_bytes: usize,
}

/// 从工具调用与输出中提取的产物/文件资产条目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedArtifact {
    pub name: String,
    pub path: String,
    pub role: String,
    pub ext: String,
    pub ok: bool,
}

/// 工具调用频次统计项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolFrequency {
    pub name: String,
    pub count: usize,
    pub errors: usize,
}

/// 对话原始结构化源文件条目（仅列出非 HTML 的原始数据文件）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceFileMeta {
    pub name: String,
    pub abs_path: String,
    pub size_bytes: u64,
}

/// 原生非 HTML 会话详情负载。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationDetail {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub category: String,
    pub source: SourceClient,
    pub readonly: bool,
    pub model: String,
    pub cwd: String,
    pub git_branch: String,
    pub started_at: String,
    pub ended_at: String,
    pub started_at_local: String,
    pub ended_at_local: String,
    pub duration_secs: f64,
    pub message_count: usize,
    pub user_prompt_count: usize,
    pub tool_call_count: usize,
    pub thinking_count: usize,
    pub error_count: usize,
    pub any_truncated: bool,
    pub abs_path: String,
    pub org: OrgMeta,
    pub events: Vec<NativeEvent>,
    pub artifacts: Vec<ExtractedArtifact>,
    pub tool_stats: Vec<ToolFrequency>,
    pub source_files: Vec<SourceFileMeta>,
    pub raw_markdown: String,
    pub jsonl_lines: Vec<String>,
    pub total_jsonl_lines: usize,
}

/// 原生文件预览类型（无 iframe 直接渲染）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilePreviewKind {
    Markdown,
    Code,
    Text,
    Image,
    Binary,
    TooLarge,
    Error,
}

/// 原生文件预览响应。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeFilePreview {
    pub abs_path: String,
    pub name: String,
    pub ext: String,
    pub size_bytes: u64,
    pub kind: FilePreviewKind,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// 统一错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    NotFound,
    NameCollision,
    ParseError,
    IoError,
    NoTrash,
    InvalidInput,
    NoSpace,
    Permission,
    Conflict,
    Unknown,
}

fn deserialize_true<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v: bool = serde::Deserialize::deserialize(d)?;
    if v {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("expected ok == true"))
    }
}

fn deserialize_false<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v: bool = serde::Deserialize::deserialize(d)?;
    if !v {
        Ok(false)
    } else {
        Err(serde::de::Error::custom("expected ok == false"))
    }
}

/// 统一写操作返回信封，序列化后与 TypeScript OpResult<T> 完全一致。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OpResult<T = ()> {
    Ok(OpOk<T>),
    Err(OpErr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpOk<T> {
    #[serde(deserialize_with = "deserialize_true")]
    pub ok: bool,
    pub data: T,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpErr {
    #[serde(deserialize_with = "deserialize_false")]
    pub ok: bool,
    pub code: ErrorCode,
    pub message: String,
    #[serde(default)]
    pub recoverable: bool,
}

impl<T> OpResult<T> {
    pub fn ok(data: T) -> Self {
        Self::Ok(OpOk { ok: true, data })
    }

    pub fn fail(code: ErrorCode, message: impl Into<String>, recoverable: bool) -> Self {
        Self::Err(OpErr {
            ok: false,
            code,
            message: message.into(),
            recoverable,
        })
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_))
    }
}

/// 扫描中被跳过的目录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedItem {
    pub path: String,
    pub reason: String,
}

/// 扫描结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub records: Vec<ConversationRecord>,
    pub scanned_dirs: usize,
    pub skipped: Vec<SkippedItem>,
    pub took_ms: u64,
}

/// 重扫汇总（前端消费，skippedItems 截断至 50 条）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RescanSummary {
    pub total: usize,
    pub scanned_dirs: usize,
    pub skipped: usize,
    pub skipped_items: Vec<SkippedItem>,
    pub took_ms: u64,
}

/// 未归类归位单条失败信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocateFailure {
    pub title: String,
    pub message: String,
}

/// 全部归位结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocateResult {
    pub moved: usize,
    pub failed: Vec<RelocateFailure>,
}

/// 路径迁移结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationOutcome {
    pub moved_files: usize,
    pub source_kept: Vec<String>,
}

/// 路径迁移阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MigrationPhase {
    Plan,
    Copying,
    Verifying,
    Switching,
    Done,
    Error,
}

/// 路径迁移进度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationProgress {
    pub phase: MigrationPhase,
    pub copied_bytes: u64,
    pub total_bytes: u64,
    pub copied_files: usize,
    pub total_files: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// 未导出的原始会话（补导出候选）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnexportedSession {
    pub session_id: String,
    pub path: String,
    pub title: String,
    pub cwd: String,
    pub turns: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub mtime_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceClient>,
}

/// 补导出结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReexportResult {
    pub exported: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// 导入包状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImportStatus {
    Imported,
    SkippedDuplicate,
    Invalid,
}

/// 导入单个包结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub status: ImportStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// 钩子安装/卸载目标端。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookTarget {
    #[default]
    All,
    Claude,
    Codex,
    Agy,
}

/// 单个 Agent 端的自动导出钩子状态。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHookStatus {
    pub installed: bool,
    pub needs_update: bool,
    pub config_path: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub archive_dir: String,
    #[serde(default)]
    pub requires_trust_hint: bool,
}

/// 自动导出钩子状态（覆盖 Claude Code / Codex / Antigravity 三端）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookStatus {
    pub installed: bool,
    pub python_hook_present: bool,
    pub needs_update: bool,
    pub log_path: String,
    pub log_exists: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_installed: Option<bool>,
    #[serde(default)]
    pub claude: AgentHookStatus,
    #[serde(default)]
    pub codex: AgentHookStatus,
    #[serde(default)]
    pub agy: AgentHookStatus,
}

/// 补录进度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillProgress {
    pub done: usize,
    pub total: usize,
}

/// 搜索命中。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub category: String,
    pub score: usize,
    pub snippet: String,
    #[serde(default)]
    pub source: SourceClient,
}

/// 后端列表排序模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListSort {
    StartedDesc,
    StartedAsc,
    Title,
    SizeDesc,
}

/// 列表查询参数。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceClient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<ListSort>,
}

/// 列表查询返回。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListResult {
    pub items: Vec<ConversationSummary>,
    pub total: usize,
    pub by_category: BTreeMap<String, usize>,
    #[serde(default)]
    pub by_source: BTreeMap<String, usize>,
}

/// 主题模式。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    pub fn inject_attr(self) -> &'static str {
        match self {
            ThemeMode::System => "auto",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        }
    }
}

/// 系统主题变更广播负载。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeChangedPayload {
    pub source: ThemeMode,
    pub dark: bool,
}

/// 原生确认框配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmOptions {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm_label: Option<String>,
    #[serde(default)]
    pub danger: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn op_result_serializes_matching_ts_contract() {
        let ok_val = serde_json::to_value(OpResult::ok(42)).unwrap();
        assert_eq!(ok_val["ok"], true);
        assert_eq!(ok_val["data"], 42);

        let err_val = serde_json::to_value(OpResult::<()>::fail(
            ErrorCode::NoTrash,
            "回收站不可用",
            true,
        ))
        .unwrap();
        assert_eq!(err_val["ok"], false);
        assert_eq!(err_val["code"], "NO_TRASH");
        assert_eq!(err_val["recoverable"], true);

        let rt_ok: OpResult<()> =
            serde_json::from_value(serde_json::json!({"ok": true, "data": null})).unwrap();
        assert!(rt_ok.is_ok());
        let rt_err: OpResult<()> = serde_json::from_value(err_val).unwrap();
        assert!(!rt_err.is_ok());
    }

    #[test]
    fn source_client_covers_three_agents() {
        assert_eq!(SourceClient::ALL.len(), 3);
        assert_eq!(SourceClient::Agy.as_str(), "agy");
        assert_eq!(SourceClient::Agy.label(), "AGY");
    }
}
