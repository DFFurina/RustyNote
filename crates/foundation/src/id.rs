//! 标识符类型。
//!
//! 元素 / 页面 / 会话统一使用 UUID v4 字符串，便于跨设备同步和持久化。

use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

/// 任意实体的唯一标识。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id(String);

impl Id {
    /// 生成新的随机 ID。
    pub fn new() -> Self {
        Self(Uuid::new_v4().simple().to_string())
    }

    /// 使用给定字符串（空则随机）。
    pub fn from_str_or_new(s: &str) -> Self {
        if s.is_empty() {
            Self::new()
        } else {
            Self(s.to_string())
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 取前 8 位做人类可读短路标签。
    pub fn short(&self) -> &str {
        let n = self.0.len().min(8);
        &self.0[..n]
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for Id {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl From<&str> for Id {
    fn from(s: &str) -> Self {
        Self(s.to_string())
    }
}

/// 设备（教师端 / 学生端）身份。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceId(pub String);

impl DeviceId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().simple().to_string())
    }
}

impl Default for DeviceId {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_ids() {
        let a = Id::new();
        let b = Id::new();
        assert_ne!(a, b);
        assert_eq!(a.short().len(), 8);
    }

    #[test]
    fn from_empty_generates() {
        let a = Id::from_str_or_new("");
        assert!(!a.as_str().is_empty());
        let b = Id::from_str_or_new("fixed");
        assert_eq!(b.as_str(), "fixed");
    }
}
