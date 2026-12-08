//! RustyNote 基础类型库。
//!
//! 本 crate 是整个工作区的**冻结接口层**：所有上层模块（渲染、投屏、UI、平台）
//! 只依赖这里定义的类型，避免交叉依赖。

pub mod cast_proto;
pub mod color;
pub mod element;
pub mod geometry;
pub mod id;
pub mod tool;

pub use cast_proto::*;
pub use color::*;
pub use element::*;
pub use geometry::*;
pub use id::*;
pub use tool::*;

/// 进程级常量。
pub mod limits {
    /// 单页默认尺寸（16:9，对应 1080p 演示）。
    pub const DEFAULT_PAGE_WIDTH: f32 = 1600.0;
    pub const DEFAULT_PAGE_HEIGHT: f32 = 900.0;

    /// 缩放范围。
    pub const MIN_ZOOM: f32 = 0.10;
    pub const MAX_ZOOM: f32 = 12.0;

    /// 一次手势最多保留的点数（防止长笔迹爆内存）。
    pub const MAX_STROKE_POINTS: usize = 20_000;

    /// 笔画简化容差（世界坐标像素）。
    pub const STROKE_SIMPLIFY_TOLERANCE: f32 = 0.35;
}

/// 语义化版本，供 UI 与投屏握手使用。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 协议版本：投屏握手时与对端比对，不匹配则降级为最低公共能力。
pub const PROTOCOL_VERSION: u32 = 1;
