//! 显示器枚举与光标位置。

use serde::{Deserialize, Serialize};

/// 一块显示器的几何与缩放信息。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    /// 枚举序号，同一次枚举内稳定，可用作 `capture_display` 的 id。
    pub id: u32,
    pub name: String,
    /// 虚拟桌面绝对坐标（多屏拼接）。
    pub x: i32,
    pub y: i32,
    /// 物理像素。
    pub width: u32,
    pub height: u32,
    /// DPI 缩放：1.0 / 1.25 / 1.5 / 2.0。
    pub scale: f32,
    pub primary: bool,
    pub refresh_hz: Option<u32>,
}

/// 枚举全部显示器；系统查询失败时返回空表。
pub fn displays() -> Vec<DisplayInfo> {
    crate::sys::displays()
}

/// 主显示器，没有标记为主屏时退回第一块。
pub fn primary_display() -> Option<DisplayInfo> {
    let all = displays();
    match all.iter().find(|d| d.primary) {
        Some(d) => Some(d.clone()),
        None => all.into_iter().next(),
    }
}

/// 光标位置（虚拟桌面绝对坐标，单位为物理像素）。
pub fn cursor_position() -> Option<(f64, f64)> {
    crate::sys::cursor_position()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_do_not_panic_and_are_consistent() {
        // 无 GUI 环境下可能为空表，这里只要求不 panic 且自洽
        let all = displays();
        for d in &all {
            assert!(d.scale > 0.0, "scale must be positive: {d:?}");
            assert!(!d.name.is_empty() || d.width == 0);
        }
        if let Some(p) = primary_display() {
            assert_eq!(
                p,
                all.iter()
                    .find(|d| d.primary)
                    .cloned()
                    .unwrap_or_else(|| all[0].clone())
            );
        }
        if all.iter().any(|d| d.primary) {
            assert_eq!(all.iter().filter(|d| d.primary).count(), 1, "只有一块主屏");
        }
    }
}
