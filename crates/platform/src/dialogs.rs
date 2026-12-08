//! 系统文件对话框（rfd 封装，同步接口）。

use std::path::PathBuf;

/// 文件类型过滤器，`exts` 写扩展名、可带前导点号。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub exts: Vec<String>,
}

impl FileFilter {
    /// 便捷构造，例如 `FileFilter::new("课件", ["rnote", "deck"])`。
    pub fn new(name: impl Into<String>, exts: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            name: name.into(),
            exts: exts.into_iter().map(|e| e.into()).collect(),
        }
    }
}

fn dialog(filters: &[FileFilter], title: &str) -> rfd::FileDialog {
    let mut d = rfd::FileDialog::new();
    if !title.is_empty() {
        d = d.set_title(title.to_string());
    }
    for f in filters {
        let exts: Vec<&str> = f
            .exts
            .iter()
            .map(|e| e.trim_start_matches('.'))
            .filter(|e| !e.is_empty())
            .collect();
        if exts.is_empty() {
            continue;
        }
        d = d.add_filter(f.name.clone(), &exts);
    }
    d
}

/// 选择单个已有文件，取消返回 None。
pub fn open_file(filters: &[FileFilter], title: &str) -> Option<PathBuf> {
    dialog(filters, title).pick_file()
}

/// 选择多个已有文件，取消返回空表。
pub fn open_files(filters: &[FileFilter], title: &str) -> Vec<PathBuf> {
    dialog(filters, title).pick_files().unwrap_or_default()
}

/// 选择保存位置，取消返回 None。
pub fn save_file(filters: &[FileFilter], title: &str, default_name: &str) -> Option<PathBuf> {
    let mut d = dialog(filters, title);
    if !default_name.is_empty() {
        d = d.set_file_name(default_name.to_string());
    }
    d.save_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_normalizes_extensions() {
        let f = FileFilter::new("课件", [".rnote", "json", ""]);
        assert_eq!(f.exts, vec![".rnote", "json", ""]);
        assert_eq!(f.name, "课件");
    }
}
