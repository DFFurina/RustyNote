//! 系统剪贴板（文本 / RGBA 图像）。

use std::borrow::Cow;

/// 单次剪贴板图像负载上限（字节）。
const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;

/// 剪贴板错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardError {
    /// 剪贴板不可用，或当前内容不是请求的格式。
    Unavailable(String),
    /// 负载超过上限。
    TooLarge,
    /// 其它错误。
    Other(String),
}

impl std::fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClipboardError::Unavailable(s) => write!(f, "clipboard unavailable: {s}"),
            ClipboardError::TooLarge => f.write_str("clipboard payload too large"),
            ClipboardError::Other(s) => write!(f, "clipboard error: {s}"),
        }
    }
}

impl std::error::Error for ClipboardError {}

fn map_err(e: arboard::Error) -> ClipboardError {
    match e {
        arboard::Error::ContentNotAvailable => {
            ClipboardError::Unavailable("content not available".to_string())
        }
        arboard::Error::ClipboardNotSupported => {
            ClipboardError::Unavailable("clipboard not supported".to_string())
        }
        other => ClipboardError::Other(other.to_string()),
    }
}

/// 写入文本。
pub fn clipboard_set_text(s: &str) -> Result<(), ClipboardError> {
    let mut cb = arboard::Clipboard::new().map_err(map_err)?;
    cb.set_text(s.to_string()).map_err(map_err)
}

/// 读取文本。
pub fn clipboard_get_text() -> Result<String, ClipboardError> {
    let mut cb = arboard::Clipboard::new().map_err(map_err)?;
    cb.get_text().map_err(map_err)
}

/// 写入 RGBA8 图像。
pub fn clipboard_set_image(w: u32, h: u32, rgba: &[u8]) -> Result<(), ClipboardError> {
    if w == 0 || h == 0 {
        return Err(ClipboardError::Other(
            "image size must be non-zero".to_string(),
        ));
    }
    let want = w as u64 * h as u64 * 4;
    if rgba.len() as u64 != want {
        return Err(ClipboardError::Other(format!(
            "rgba length {} != {w}x{h}x4",
            rgba.len()
        )));
    }
    if want > MAX_IMAGE_BYTES {
        return Err(ClipboardError::TooLarge);
    }
    let img = arboard::ImageData {
        width: w as usize,
        height: h as usize,
        bytes: Cow::Borrowed(rgba),
    };
    let mut cb = arboard::Clipboard::new().map_err(map_err)?;
    cb.set_image(img).map_err(map_err)
}

/// 读取 RGBA8 图像，无图像返回 `Ok(None)`。
pub fn clipboard_get_image() -> Result<Option<(u32, u32, Vec<u8>)>, ClipboardError> {
    let mut cb = arboard::Clipboard::new().map_err(map_err)?;
    match cb.get_image() {
        Ok(img) => {
            let w = u32::try_from(img.width).map_err(|_| ClipboardError::TooLarge)?;
            let h = u32::try_from(img.height).map_err(|_| ClipboardError::TooLarge)?;
            if w == 0 || h == 0 {
                return Err(ClipboardError::Other(
                    "image size must be non-zero".to_string(),
                ));
            }
            Ok(Some((w, h, img.bytes.into_owned())))
        }
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(e) => Err(map_err(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_image_validates_payload() {
        assert!(matches!(
            clipboard_set_image(0, 2, &[]),
            Err(ClipboardError::Other(_))
        ));
        assert!(matches!(
            clipboard_set_image(2, 2, &[0u8; 3]),
            Err(ClipboardError::Other(_))
        ));
    }

    #[test]
    fn error_display_is_english() {
        let e = ClipboardError::TooLarge;
        assert!(e.to_string().contains("too large"));
        let e = ClipboardError::Unavailable("empty".to_string());
        assert!(e.to_string().starts_with("clipboard unavailable"));
    }
}
