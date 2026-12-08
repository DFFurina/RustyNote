//! 外壳集成：休眠抑制、资源管理器 / 浏览器打开、开机自启。

use std::path::Path;

/// 无边框窗口拖拽：winit 侧由 app 处理，此处只做占位。
pub fn set_window_drag_hint() {
    log::debug!("frameless drag handled by the app layer");
}

/// 阻止 / 恢复系统休眠与息屏。
pub fn prevent_sleep(prevent: bool) -> Result<(), String> {
    crate::sys::prevent_sleep(prevent)
}

/// 在系统文件管理器中显示该路径（目录直接打开，文件则定位选中）。
pub fn open_in_file_manager(p: &Path) -> Result<(), String> {
    crate::sys::open_in_file_manager(p)
}

/// 用系统默认程序打开 URL。
pub fn open_url(u: &str) -> Result<(), String> {
    crate::sys::open_url(u)
}

/// 是否已设置开机自启。
pub fn autostart_enabled() -> bool {
    crate::sys::autostart_enabled()
}

/// 设置开机自启。
pub fn set_autostart(on: bool) -> Result<(), String> {
    crate::sys::set_autostart(on)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_hint_does_not_panic() {
        set_window_drag_hint();
    }

    #[test]
    fn autostart_flag_is_readable() {
        // 只读检查，不改系统状态
        let _ = autostart_enabled();
    }
}
