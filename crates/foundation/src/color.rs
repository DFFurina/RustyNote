//! 颜色模型与调色板。
//!
//! 调色板按希沃白板（EasiNote）的默认布局组织：常用色一排 + 自定义色盘。
//! 颜色以线性无关的 sRGB 分量保存（0..1），渲染层负责转换到目标色彩空间。

use serde::{Deserialize, Serialize};

/// sRGB 颜色（0..1）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
    pub const BLACK: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };
    pub const WHITE: Rgba = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// 从 0xRRGGBB 构造。
    pub const fn from_hex(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as f32 / 255.0,
            g: ((hex >> 8) & 0xFF) as f32 / 255.0,
            b: (hex & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn from_hex_alpha(hex: u32, a: f32) -> Self {
        let mut c = Self::from_hex(hex);
        c.a = a;
        c
    }

    pub fn to_hex(self) -> u32 {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        (q(self.r) << 16) | (q(self.g) << 8) | q(self.b)
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    /// 转 8bit RGBA（用于位图导出）。
    pub fn to_rgba8(self) -> [u8; 4] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.r), q(self.g), q(self.b), q(self.a)]
    }

    /// 转 8bit BGRA（用于 wgpu / Windows 位图）。
    pub fn to_bgra8(self) -> [u8; 4] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.b), q(self.g), q(self.r), q(self.a)]
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// 线性插值。
    pub fn lerp(self, other: Rgba, t: f32) -> Self {
        Self::new(
            self.r + (other.r - self.r) * t,
            self.g + (other.g - self.g) * t,
            self.b + (other.b - self.b) * t,
            self.a + (other.a - self.a) * t,
        )
    }

    /// 感知亮度（用于自动选择对比色）。
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    /// 与白色/黑色中对比更强的那个。
    pub fn contrasting(self) -> Rgba {
        if self.luminance() > 0.55 {
            Rgba::BLACK
        } else {
            Rgba::WHITE
        }
    }

    /// 变暗 / 变亮。
    pub fn shade(self, k: f32) -> Rgba {
        if k >= 0.0 {
            self.lerp(Rgba::WHITE, k)
        } else {
            self.lerp(Rgba::BLACK, -k)
        }
    }
}

/// 笔 / 说明笔的调色板。
pub struct Palette;

impl Palette {
    /// 主色板：白板笔默认 16 色。
    pub const PEN: [Rgba; 16] = [
        Rgba::from_hex(0x000000), // 黑
        Rgba::from_hex(0x4A4A4A), // 深灰
        Rgba::from_hex(0x9B9B9B), // 灰
        Rgba::from_hex(0xFFFFFF), // 白
        Rgba::from_hex(0xE02020), // 红
        Rgba::from_hex(0xF5A623), // 橙
        Rgba::from_hex(0xF8E71C), // 黄
        Rgba::from_hex(0x7ED321), // 亮绿
        Rgba::from_hex(0x1FA84D), // 绿
        Rgba::from_hex(0x27C4C4), // 青
        Rgba::from_hex(0x1E7BE0), // 蓝
        Rgba::from_hex(0x3B2FD1), // 靛
        Rgba::from_hex(0x8B36D1), // 紫
        Rgba::from_hex(0xD13A9B), // 品红
        Rgba::from_hex(0x8B5E3C), // 棕
        Rgba::from_hex(0x2B4A6F), // 深蓝
    ];

    /// 荧光笔色（半透明黄/绿/粉）。
    pub const HIGHLIGHTER: [Rgba; 5] = [
        Rgba::new(1.0, 0.90, 0.20, 0.40),
        Rgba::new(0.45, 0.95, 0.35, 0.40),
        Rgba::new(0.35, 0.75, 1.0, 0.40),
        Rgba::new(1.0, 0.45, 0.65, 0.40),
        Rgba::new(0.70, 0.55, 1.0, 0.40),
    ];

    /// 画布底色预设。
    pub const BOARD_BG: [(&'static str, u32); 8] = [
        ("white", 0xFFFFFF),
        ("paper", 0xFAF7F0),
        ("cream", 0xFFF6D8),
        ("green", 0x2E5B3A),
        ("dark", 0x1E1E22),
        ("blueprint", 0x12335C),
        ("grid", 0xFFFFFF),
        ("dots", 0xFFFFFF),
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let c = Rgba::from_hex(0x1E7BE0);
        assert_eq!(c.to_hex(), 0x1E7BE0);
        assert!((c.a - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn bgra_order() {
        let c = Rgba::rgb(1.0, 0.5, 0.25);
        let b = c.to_bgra8();
        assert_eq!(b[0], 64); // B
        assert_eq!(b[1], 128); // G
        assert_eq!(b[2], 255); // R
    }

    #[test]
    fn contrast_pick() {
        assert_eq!(Rgba::WHITE.contrasting(), Rgba::BLACK);
        assert_eq!(Rgba::BLACK.contrasting(), Rgba::WHITE);
    }

    #[test]
    fn palette_sizes() {
        assert_eq!(Palette::PEN.len(), 16);
        assert_eq!(Palette::HIGHLIGHTER.len(), 5);
    }
}
