//! 场景层错误类型。

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum SceneError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("archive error: {0}")]
    Zip(String),

    #[error("image error: {0}")]
    Image(String),

    #[error("{0}")]
    Other(String),

    #[error("asset not found: {0}")]
    AssetMissing(String),

    #[error("page index {index} out of range (pages={pages})")]
    PageOutOfRange { index: usize, pages: usize },

    #[error("bad file: {0}")]
    BadFile(String),

    #[error("pdf unsupported: {0}")]
    PdfUnsupported(String),

    #[error("path is not a file: {0}")]
    NotAFile(PathBuf),
}

pub type Result<T> = std::result::Result<T, SceneError>;

impl From<String> for SceneError {
    fn from(s: String) -> Self {
        SceneError::Other(s)
    }
}

impl From<&str> for SceneError {
    fn from(s: &str) -> Self {
        SceneError::Other(s.to_string())
    }
}
