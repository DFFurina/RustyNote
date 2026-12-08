//! 数据 / 缓存 / 配置目录。

use directories::BaseDirs;
use std::path::{Path, PathBuf};

/// 应用目录名：Windows / macOS 用 RustyNote，Linux 遵循小写惯例。
#[cfg(target_os = "linux")]
const APP_DIR: &str = "rustynote";
#[cfg(not(target_os = "linux"))]
const APP_DIR: &str = "RustyNote";

#[derive(Clone, Copy)]
enum Slot {
    Data,
    Cache,
    Config,
}

fn sub(slot: Slot) -> PathBuf {
    if let Some(b) = BaseDirs::new() {
        let base = match slot {
            Slot::Data => b.data_dir(),
            Slot::Cache => b.cache_dir(),
            Slot::Config => b.config_dir(),
        };
        return base.join(APP_DIR);
    }
    // 没有 HOME / APPDATA 时退到临时目录，保证可写
    log::warn!("base dirs unavailable, falling back to temp dir");
    std::env::temp_dir().join(APP_DIR)
}

/// 数据目录（可写）：Windows `%APPDATA%\RustyNote`、
/// macOS `~/Library/Application Support/RustyNote`、Linux `$XDG_DATA_HOME/rustynote`。
pub fn data_dir() -> PathBuf {
    sub(Slot::Data)
}

/// 缓存目录。
pub fn cache_dir() -> PathBuf {
    sub(Slot::Cache)
}

/// 配置目录。
pub fn config_dir() -> PathBuf {
    sub(Slot::Config)
}

/// 建目录，已存在则直接成功。
pub fn ensure_dir(p: &Path) -> std::io::Result<()> {
    if p.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(p)
}

/// 应用配置文件：`config_dir()/config.json`。
pub fn app_config_file() -> PathBuf {
    config_dir().join("config.json")
}

/// 最近文件列表：`config_dir()/recent.json`。
pub fn recent_files_file() -> PathBuf {
    config_dir().join("recent.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_end_with_app_dir() {
        for p in [data_dir(), cache_dir(), config_dir()] {
            assert!(p.ends_with(APP_DIR), "应以应用目录结尾: {}", p.display());
            assert!(
                p.is_absolute() || p.starts_with("."),
                "应是绝对路径: {}",
                p.display()
            );
        }
    }

    #[test]
    fn config_files_live_under_config_dir() {
        assert_eq!(app_config_file(), config_dir().join("config.json"));
        assert_eq!(recent_files_file(), config_dir().join("recent.json"));
    }

    #[test]
    fn ensure_dir_is_idempotent() {
        let d = std::env::temp_dir()
            .join("rustynote-platform-ensure")
            .join("a")
            .join("b");
        let _ = std::fs::remove_dir_all(&d);
        ensure_dir(&d).unwrap();
        ensure_dir(&d).unwrap();
        assert!(d.is_dir());
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("rustynote-platform-ensure"));
    }
}
