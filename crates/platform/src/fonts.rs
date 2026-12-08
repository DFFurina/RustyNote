//! 系统字体目录与中文字体查找。

use std::path::{Path, PathBuf};

/// 系统字体目录；候选目录都不存在时原样返回候选表。
pub fn system_font_dirs() -> Vec<PathBuf> {
    let all = crate::sys::font_dirs();
    let live: Vec<PathBuf> = all.iter().filter(|p| p.is_dir()).cloned().collect();
    if live.is_empty() {
        all
    } else {
        live
    }
}

/// 常见中文字体文件；存在任意一个时只返回存在的那些。
pub fn cjk_font_candidates() -> Vec<PathBuf> {
    let all = crate::sys::cjk_font_files();
    let live: Vec<PathBuf> = all.iter().filter(|p| p.is_file()).cloned().collect();
    if live.is_empty() {
        all
    } else {
        live
    }
}

/// 首选界面字体：返回 (字体名, 字体文件字节)。
pub fn default_ui_font() -> Option<(String, Vec<u8>)> {
    for p in cjk_font_candidates() {
        match std::fs::read(&p) {
            Ok(b) if !b.is_empty() => return Some((font_name(&p), b)),
            Ok(_) => log::warn!("font file empty: {}", p.display()),
            Err(e) => log::debug!("font read failed {}: {e}", p.display()),
        }
    }
    log::warn!("no usable system font found");
    None
}

/// 由文件名推断字体显示名，未知时用文件主干名。
fn font_name(p: &Path) -> String {
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let known = [
        ("msyh", "微软雅黑"),
        ("msjh", "微软正黑"),
        ("simhei", "黑体"),
        ("simsun", "宋体"),
        ("simkai", "楷体"),
        ("simfang", "仿宋"),
        ("deng", "等线"),
        ("pingfang", "PingFang SC"),
        ("hiragino", "Hiragino Sans GB"),
        ("stheiti", "STHeiti"),
        ("notosanscjk", "Noto Sans CJK SC"),
        ("notoserifcjk", "Noto Serif CJK SC"),
        ("wqy-zenhei", "文泉驿正黑"),
        ("wqy-microhei", "文泉驿微米黑"),
        ("uming", "AR PL UMing"),
        ("ukai", "AR PL UKai"),
    ];
    for (key, name) in known {
        if stem.contains(key) {
            return name.to_string();
        }
    }
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_dirs_are_not_empty() {
        let dirs = system_font_dirs();
        assert!(!dirs.is_empty(), "至少要给出一个字体目录候选");
        for d in &dirs {
            assert!(d.is_absolute(), "字体目录应为绝对路径: {}", d.display());
        }
    }

    #[test]
    fn cjk_candidates_are_not_empty_and_are_fonts() {
        let c = cjk_font_candidates();
        assert!(!c.is_empty());
        for p in &c {
            assert!(p.is_absolute(), "{}", p.display());
        }
    }

    #[test]
    fn default_ui_font_shape() {
        if let Some((name, bytes)) = default_ui_font() {
            assert!(!name.trim().is_empty());
            assert!(!bytes.is_empty());
        }
    }

    #[test]
    fn font_name_mapping() {
        assert_eq!(font_name(Path::new("/x/msyh.ttc")), "微软雅黑");
        assert_eq!(font_name(Path::new("/x/simhei.ttf")), "黑体");
        assert_eq!(
            font_name(Path::new("/x/NotoSansCJK-Regular.ttc")),
            "Noto Sans CJK SC"
        );
        assert_eq!(font_name(Path::new("/x/wqy-zenhei.ttc")), "文泉驿正黑");
        assert_eq!(font_name(Path::new("/x/MyFont.otf")), "MyFont");
    }
}
