//! 未专门支持的系统的兜底实现：一律降级为空结果 / 无操作，不 panic。

use crate::display::DisplayInfo;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

pub(crate) fn displays() -> Vec<DisplayInfo> {
    log::warn!(
        "display enumeration unsupported on {}",
        std::env::consts::OS
    );
    Vec::new()
}

pub(crate) fn cursor_position() -> Option<(f64, f64)> {
    None
}

pub(crate) fn prevent_sleep(_prevent: bool) -> Result<(), String> {
    log::warn!("sleep inhibition unsupported on {}", std::env::consts::OS);
    Ok(())
}

pub(crate) fn open_in_file_manager(_p: &Path) -> Result<(), String> {
    Err(format!("unsupported platform: {}", std::env::consts::OS))
}

pub(crate) fn open_url(_u: &str) -> Result<(), String> {
    Err(format!("unsupported platform: {}", std::env::consts::OS))
}

pub(crate) fn autostart_enabled() -> bool {
    false
}

pub(crate) fn set_autostart(_on: bool) -> Result<(), String> {
    Err(format!("unsupported platform: {}", std::env::consts::OS))
}

pub(crate) fn font_dirs() -> Vec<PathBuf> {
    Vec::new()
}

pub(crate) fn cjk_font_files() -> Vec<PathBuf> {
    Vec::new()
}

pub(crate) fn local_ipv4_list() -> Vec<Ipv4Addr> {
    Vec::new()
}
