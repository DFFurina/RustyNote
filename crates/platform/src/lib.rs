//! RustyNote 平台抽象层。
//!
//! 窗口系统相关的部分（显示器、光标、休眠抑制、自启动、字体目录、网卡枚举）在
//! `sys` 下按 Windows / macOS / Linux 分别实现，本层只暴露统一 API。

pub mod bitmap;
pub mod capture;
pub mod clipboard;
pub mod dialogs;
pub mod display;
pub mod fonts;
pub mod identity;
pub mod parse;
pub mod paths;
pub mod shell;
mod sys;

pub use bitmap::Bitmap;
pub use capture::capture_display;
pub use clipboard::{
    clipboard_get_image, clipboard_get_text, clipboard_set_image, clipboard_set_text,
    ClipboardError,
};
pub use dialogs::{open_file, open_files, save_file, FileFilter};
pub use display::{cursor_position, displays, primary_display, DisplayInfo};
pub use fonts::{cjk_font_candidates, default_ui_font, system_font_dirs};
pub use identity::{
    arch, cpu_count, default_route_ip, hostname, local_ipv4_list, machine_id, os_name,
    total_memory_mb,
};
pub use paths::{app_config_file, cache_dir, config_dir, data_dir, ensure_dir, recent_files_file};
pub use shell::{
    autostart_enabled, open_in_file_manager, open_url, prevent_sleep, set_autostart,
    set_window_drag_hint,
};

/// 语义化版本，取自 Cargo.toml。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_crate() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
        assert!(!VERSION.is_empty());
    }
}
