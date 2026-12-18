//! FFI 边界错误类型：把 `pr_core::CoreError` 映射为可跨语言编码的本地类型。

use pr_core::CoreError as PrCoreError;

/// 暴露给 Flutter 的统一错误类型（变体字段均可跨语言编码）。
#[flutter_rust_bridge::frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfiError {
    Protocol(String),
    Io(String),
    Auth(String),
    Unimplemented(String),
}

impl std::fmt::Display for FfiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Protocol(message) => write!(f, "protocol error: {message}"),
            Self::Io(message) => write!(f, "io error: {message}"),
            Self::Auth(message) => write!(f, "authentication failed: {message}"),
            Self::Unimplemented(message) => write!(f, "not implemented: {message}"),
        }
    }
}

impl std::error::Error for FfiError {}

impl From<PrCoreError> for FfiError {
    fn from(err: PrCoreError) -> Self {
        match err {
            PrCoreError::Protocol(message) => Self::Protocol(message),
            PrCoreError::Io(message) => Self::Io(message),
            PrCoreError::Auth(message) => Self::Auth(message),
            PrCoreError::Unimplemented(message) => Self::Unimplemented(message),
        }
    }
}

impl From<std::io::Error> for FfiError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

pub type FfiResult<T> = std::result::Result<T, FfiError>;
