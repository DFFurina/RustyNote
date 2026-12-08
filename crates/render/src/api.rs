//! 渲染层公开数据结构：位图、绘制选项、叠加层、缓存统计、资源提供者。

use rustynote_foundation::{LaserTrace, Point, Rect, Rgba, ShapeKind, Stroke};
use std::sync::Arc;

/// 直通 alpha 的 RGBA8 位图。`pixels.len() == width*height*4`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RGBAImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RGBAImage {
    /// 新建全透明位图。
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
        }
    }

    /// 用给定像素构造；长度不符时返回 None。
    pub fn from_pixels(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        if pixels.len() == width as usize * height as usize * 4 {
            Some(Self {
                width,
                height,
                pixels,
            })
        } else {
            None
        }
    }

    /// 单像素读取（越界返回透明）。
    pub fn pixel(&self, x: u32, y: u32) -> Rgba {
        if x >= self.width || y >= self.height {
            return Rgba::TRANSPARENT;
        }
        let o = ((y as usize) * self.width as usize + x as usize) * 4;
        Rgba::new(
            self.pixels[o] as f32 / 255.0,
            self.pixels[o + 1] as f32 / 255.0,
            self.pixels[o + 2] as f32 / 255.0,
            self.pixels[o + 3] as f32 / 255.0,
        )
    }

    /// 单像素写入（越界忽略）。
    pub fn set_pixel(&mut self, x: u32, y: u32, c: Rgba) {
        if x >= self.width || y >= self.height {
            return;
        }
        let o = ((y as usize) * self.width as usize + x as usize) * 4;
        let b = c.to_rgba8();
        self.pixels[o..o + 4].copy_from_slice(&b);
    }

    /// 用纯色填充整张位图。
    pub fn filled(width: u32, height: u32, c: Rgba) -> Self {
        let mut img = Self::new(width, height);
        let b = c.to_rgba8();
        for px in img.pixels.chunks_exact_mut(4) {
            px.copy_from_slice(&b);
        }
        img
    }

    pub fn bytes(&self) -> u64 {
        self.pixels.len() as u64
    }
}

/// 图片资源提供者。app 层用 `scene::AssetStore` 适配：`rgba(key)` 取位图，
/// 键名沿用 `scene::AssetStore::texture_key(key)`，渲染层只按字符串查表。
pub trait AssetProvider {
    fn image(&self, key: &str) -> Option<Arc<RGBAImage>>;
}

/// 空资源：离屏导出 / 单测用。
pub struct NoAssets;

impl AssetProvider for NoAssets {
    fn image(&self, _key: &str) -> Option<Arc<RGBAImage>> {
        None
    }
}

/// 页面绘制选项。
#[derive(Debug, Clone, PartialEq)]
pub struct RenderOptions {
    /// 画布底色（页面之外、画布区域之内的部分）。
    pub background: Rgba,
    /// 是否画页面内的 100 世界单位网格。
    pub show_grid: bool,
    /// 是否画页面四周的虚线框（元素级选中框见 `OverlayData::selection`）。
    pub show_selection: bool,
    /// 是否画笔尖光标环（跟随激光笔轨迹末端）。
    pub show_cursor: bool,
    /// 会话共享的激光笔轨迹（实时，不落盘）。
    pub laser_traces: Vec<LaserTrace>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            background: Rgba::from_hex(0xE8EAED),
            show_grid: false,
            show_selection: true,
            show_cursor: false,
            laser_traces: Vec::new(),
        }
    }
}

/// 叠加层数据：进行中的笔迹与图形、选中框、框选、激光笔、吸附提示、文字插入符。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OverlayData {
    pub live_stroke: Option<Stroke>,
    /// 进行中的图形预览（种类 + 世界坐标矩形）。
    pub live_shape: Option<(ShapeKind, Rect)>,
    /// 选中元素包围盒（世界坐标）。
    pub selection: Vec<Rect>,
    /// 框选虚线框（世界坐标）。
    pub marquee: Option<Rect>,
    pub laser: Vec<LaserTrace>,
    /// 吸附参考线提示框（世界坐标）。
    pub snapping: Option<Rect>,
    /// 文字插入符（世界坐标的细长矩形）。
    pub caret: Option<Rect>,
}

/// 文本排版结果。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextMeasure {
    pub width: f32,
    pub height: f32,
    pub lines: u32,
    /// 首行基线上的横向推进量，用于光标定位。
    pub advance_x: f32,
}

/// 字体描述（测量 / 字形缓存用）。
#[derive(Debug, Clone, PartialEq)]
pub struct FontDesc {
    /// 字体族名；空串 = 内置字体栈（系统中文字体 → 无衬线）。
    pub family: String,
    /// 字号（世界 / 屏幕像素，1:1）。
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

impl Default for FontDesc {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 32.0,
            bold: false,
            italic: false,
        }
    }
}

/// 缓存统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheStats {
    /// 字形位图缓存条目数。
    pub glyphs: usize,
    /// 图片纹理条目数。
    pub textures: usize,
    /// 缓存占用字节估算（字形位图 + 上传纹理 + GPU 顶点缓冲）。
    pub bytes: u64,
    /// 字形缓存命中次数。
    pub hit: u64,
    /// 字形缓存未命中次数。
    pub miss: u64,
}

/// 世界坐标点绕 `c` 旋转。
pub(crate) fn rot_pt(p: Point, c: Point, sin: f32, cos: f32) -> Point {
    let d = p.sub(c);
    Point::new(c.x + d.x * cos - d.y * sin, c.y + d.x * sin + d.y * cos)
}
