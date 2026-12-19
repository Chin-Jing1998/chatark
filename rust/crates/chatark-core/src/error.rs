//! 核心业务错误定义与 OpResult 统一映射。

use chatark_shared::{ErrorCode, OpResult};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("未找到目标: {0}")]
    NotFound(String),
    #[error("名称冲突: {0}")]
    NameCollision(String),
    #[error("解析失败: {0}")]
    Parse(String),
    #[error("文件系统操作失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("回收站不可用: {0}")]
    NoTrash(String),
    #[error("参数无效: {0}")]
    InvalidInput(String),
    #[error("磁盘空间不足: {0}")]
    NoSpace(String),
    #[error("权限不足: {0}")]
    Permission(String),
    #[error("状态冲突: {0}")]
    Conflict(String),
    #[error("{0}")]
    Other(String),
}

impl CoreError {
    pub fn code(&self) -> ErrorCode {
        match self {
            CoreError::NotFound(_) => ErrorCode::NotFound,
            CoreError::NameCollision(_) => ErrorCode::NameCollision,
            CoreError::Parse(_) => ErrorCode::ParseError,
            CoreError::Io(e) => match e.kind() {
                std::io::ErrorKind::NotFound => ErrorCode::NotFound,
                std::io::ErrorKind::PermissionDenied => ErrorCode::Permission,
                std::io::ErrorKind::AlreadyExists => ErrorCode::NameCollision,
                _ => ErrorCode::IoError,
            },
            CoreError::NoTrash(_) => ErrorCode::NoTrash,
            CoreError::InvalidInput(_) => ErrorCode::InvalidInput,
            CoreError::NoSpace(_) => ErrorCode::NoSpace,
            CoreError::Permission(_) => ErrorCode::Permission,
            CoreError::Conflict(_) => ErrorCode::Conflict,
            CoreError::Other(_) => ErrorCode::Unknown,
        }
    }

    pub fn recoverable(&self) -> bool {
        matches!(self, CoreError::NoTrash(_) | CoreError::Conflict(_))
    }

    pub fn into_op_result<T>(self) -> OpResult<T> {
        OpResult::fail(self.code(), self.to_string(), self.recoverable())
    }
}

pub type CoreResult<T> = Result<T, CoreError>;
