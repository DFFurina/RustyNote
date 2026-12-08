//! 投屏层错误类型。所有对外接口统一返回 `CastError`。

use std::fmt;

/// 投屏错误。
#[derive(Debug)]
pub enum CastError {
    /// 底层 IO 失败（套接字、文件、进程管道）。
    Io(std::io::Error),
    /// JSON 编解码失败。
    Json(serde_json::Error),
    /// 协议层错误（格式不符、版本不匹配、非法字段）。
    Protocol(String),
    /// 抓屏失败。
    Capture(String),
    /// 编码 / 解码失败。
    Encode(String),
    /// 配对码错误或缺失。
    Pin(String),
    /// 未找到设备或会话。
    NotFound(String),
    /// 对端忙。
    Busy(String),
    /// 超时。
    Timeout(String),
    /// 热点控制失败。
    Hotspot(String),
    /// 当前平台或当前构建不支持该能力。
    Unsupported(String),
    /// 会话已关闭。
    Closed,
}

impl fmt::Display for CastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CastError::Io(e) => write!(f, "IO 错误：{e}"),
            CastError::Json(e) => write!(f, "JSON 错误：{e}"),
            CastError::Protocol(s) => write!(f, "协议错误：{s}"),
            CastError::Capture(s) => write!(f, "抓屏失败：{s}"),
            CastError::Encode(s) => write!(f, "编解码失败：{s}"),
            CastError::Pin(s) => write!(f, "配对码错误：{s}"),
            CastError::NotFound(s) => write!(f, "未找到：{s}"),
            CastError::Busy(s) => write!(f, "对端忙：{s}"),
            CastError::Timeout(s) => write!(f, "超时：{s}"),
            CastError::Hotspot(s) => write!(f, "热点操作失败：{s}"),
            CastError::Unsupported(s) => write!(f, "不支持：{s}"),
            CastError::Closed => write!(f, "会话已关闭"),
        }
    }
}

impl std::error::Error for CastError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            CastError::Io(e) => Some(e),
            CastError::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for CastError {
    fn from(e: std::io::Error) -> Self {
        CastError::Io(e)
    }
}

impl From<serde_json::Error> for CastError {
    fn from(e: serde_json::Error) -> Self {
        CastError::Json(e)
    }
}

impl From<String> for CastError {
    fn from(s: String) -> Self {
        CastError::Protocol(s)
    }
}

impl From<&str> for CastError {
    fn from(s: &str) -> Self {
        CastError::Protocol(s.to_string())
    }
}
