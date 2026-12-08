//! 渲染层错误类型。

use std::fmt;

/// 渲染失败原因。
#[derive(Debug, Clone)]
pub enum RenderError {
    /// 设备 / 队列不可用（适配器丢失、驱动拒绝）。
    DeviceLost(String),
    /// 纹理尺寸非法（0 或超过设备上限）。
    InvalidSize { width: u32, height: u32 },
    /// MSAA 采样数不支持，只接受 1 或 4。
    InvalidMsaa(u32),
    /// 资源缺失（图片 asset key 未注册）。
    MissingAsset(String),
    /// 位图数据长度与尺寸不符。
    BadImageData { expected: usize, actual: usize },
    /// 离屏渲染参数非法。
    Offscreen(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenderError::DeviceLost(m) => write!(f, "device lost: {m}"),
            RenderError::InvalidSize { width, height } => {
                write!(f, "invalid size: {width}x{height}")
            }
            RenderError::InvalidMsaa(n) => write!(f, "invalid msaa sample count: {n}"),
            RenderError::MissingAsset(k) => write!(f, "missing asset: {k}"),
            RenderError::BadImageData { expected, actual } => {
                write!(f, "bad image data: expected {expected} bytes, got {actual}")
            }
            RenderError::Offscreen(m) => write!(f, "offscreen render failed: {m}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// 值域钳制小工具（多处复用，避免 `clamp` 在 NaN 上行为意外）。
pub(crate) fn clampf(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() {
        lo
    } else {
        v.max(lo).min(hi)
    }
}
