//! 屏幕抓取（xcap 后端，三平台通用）。

use crate::bitmap::Bitmap;

/// 抓取 `displays()` 中 `id` 对应的显示器整屏。
///
/// 先按虚拟桌面坐标匹配 xcap 的显示器列表，匹配不到时退回同序号。
pub fn capture_display(id: u32) -> Result<Bitmap, String> {
    let monitors = xcap::Monitor::all().map_err(|e| format!("enumerate monitors: {e}"))?;
    if monitors.is_empty() {
        return Err("no monitor available".to_string());
    }
    let want = crate::display::displays().into_iter().find(|d| d.id == id);
    let picked = match want {
        Some(d) => monitors
            .iter()
            .find(|m| m.x().unwrap_or(i32::MIN) == d.x && m.y().unwrap_or(i32::MIN) == d.y)
            .or_else(|| monitors.get(d.id as usize)),
        None => None,
    }
    .ok_or_else(|| format!("monitor {id} not found"))?;
    let img = picked
        .capture_image()
        .map_err(|e| format!("capture: {e}"))?;
    Bitmap::new(img.width(), img.height(), img.into_raw())
}
