//! 工具与画笔样式。
//!
//! 工具集合对标希沃白板的底部工具栏，并精简为「白板 / 演示 / 投屏」三条主流程所需。

use crate::color::Rgba;
use serde::{Deserialize, Serialize};

/// 当前激活的工具。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// 选择 / 移动元素。
    Select,
    /// 手写笔。
    Pen,
    /// 荧光笔（半透明粗笔）。
    Highlighter,
    /// 智能笔：自动识别为图形。
    SmartPen,
    /// 橡皮擦（按对象擦除）。
    EraserObject,
    /// 橡皮擦（按轨迹擦除）。
    EraserStroke,
    /// 文字输入。
    Text,
    /// 图形（由 `ShapeKind` 决定具体形状）。
    Shape,
    /// 直线 / 箭头。
    Line,
    /// 插入图片。
    Image,
    /// 插入 PDF / 课件页。
    Document,
    /// 屏幕截图到页面。
    Screenshot,
    /// 激光笔（临时高亮，不落盘）。
    Laser,
    /// 手（拖动页面）。
    Hand,
    /// 放大镜。
    Magnifier,
}

impl Tool {
    pub const ALL: [Tool; 15] = [
        Tool::Select,
        Tool::Pen,
        Tool::Highlighter,
        Tool::SmartPen,
        Tool::EraserObject,
        Tool::EraserStroke,
        Tool::Text,
        Tool::Shape,
        Tool::Line,
        Tool::Image,
        Tool::Document,
        Tool::Screenshot,
        Tool::Laser,
        Tool::Hand,
        Tool::Magnifier,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Tool::Select => "select",
            Tool::Pen => "pen",
            Tool::Highlighter => "highlighter",
            Tool::SmartPen => "smart_pen",
            Tool::EraserObject => "eraser_object",
            Tool::EraserStroke => "eraser_stroke",
            Tool::Text => "text",
            Tool::Shape => "shape",
            Tool::Line => "line",
            Tool::Image => "image",
            Tool::Document => "document",
            Tool::Screenshot => "screenshot",
            Tool::Laser => "laser",
            Tool::Hand => "hand",
            Tool::Magnifier => "magnifier",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Tool::Select => "选择",
            Tool::Pen => "笔",
            Tool::Highlighter => "荧光笔",
            Tool::SmartPen => "智能笔",
            Tool::EraserObject => "对象擦除",
            Tool::EraserStroke => "笔画擦除",
            Tool::Text => "文字",
            Tool::Shape => "图形",
            Tool::Line => "直线",
            Tool::Image => "图片",
            Tool::Document => "文档",
            Tool::Screenshot => "截图",
            Tool::Laser => "激光笔",
            Tool::Hand => "移动",
            Tool::Magnifier => "放大镜",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Pen => "Pen",
            Tool::Highlighter => "Highlighter",
            Tool::SmartPen => "Smart pen",
            Tool::EraserObject => "Erase object",
            Tool::EraserStroke => "Erase stroke",
            Tool::Text => "Text",
            Tool::Shape => "Shape",
            Tool::Line => "Line",
            Tool::Image => "Image",
            Tool::Document => "Document",
            Tool::Screenshot => "Screenshot",
            Tool::Laser => "Laser",
            Tool::Hand => "Pan",
            Tool::Magnifier => "Magnifier",
        }
    }

    /// 是否为「落笔即画」类工具（决定指针样式与事件路由）。
    pub fn is_ink(self) -> bool {
        matches!(
            self,
            Tool::Pen | Tool::Highlighter | Tool::SmartPen | Tool::Laser | Tool::EraserStroke
        )
    }

    pub fn is_eraser(self) -> bool {
        matches!(self, Tool::EraserObject | Tool::EraserStroke)
    }
}

/// 图形种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Rect,
    RoundRect,
    Ellipse,
    Triangle,
    RightTriangle,
    Rhombus,
    Pentagon,
    Hexagon,
    Star,
    Heart,
    Arrow,
    DoubleArrow,
    Bracket,
    Cylinder,
    Parallelogram,
    Trapezoid,
    Cross,
    Check,
    Cloud,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 19] = [
        ShapeKind::Rect,
        ShapeKind::RoundRect,
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::RightTriangle,
        ShapeKind::Rhombus,
        ShapeKind::Pentagon,
        ShapeKind::Hexagon,
        ShapeKind::Star,
        ShapeKind::Heart,
        ShapeKind::Arrow,
        ShapeKind::DoubleArrow,
        ShapeKind::Bracket,
        ShapeKind::Cylinder,
        ShapeKind::Parallelogram,
        ShapeKind::Trapezoid,
        ShapeKind::Cross,
        ShapeKind::Check,
        ShapeKind::Cloud,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            ShapeKind::Rect => "矩形",
            ShapeKind::RoundRect => "圆角矩形",
            ShapeKind::Ellipse => "椭圆",
            ShapeKind::Triangle => "三角形",
            ShapeKind::RightTriangle => "直角三角形",
            ShapeKind::Rhombus => "菱形",
            ShapeKind::Pentagon => "五边形",
            ShapeKind::Hexagon => "六边形",
            ShapeKind::Star => "五角星",
            ShapeKind::Heart => "心形",
            ShapeKind::Arrow => "箭头",
            ShapeKind::DoubleArrow => "双向箭头",
            ShapeKind::Bracket => "括号",
            ShapeKind::Cylinder => "圆柱",
            ShapeKind::Parallelogram => "平行四边形",
            ShapeKind::Trapezoid => "梯形",
            ShapeKind::Cross => "十字",
            ShapeKind::Check => "对勾",
            ShapeKind::Cloud => "云朵",
        }
    }
}

/// 笔参数。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PenStyle {
    pub color: Rgba,
    /// 线宽（世界坐标像素）。
    pub width: f32,
    /// 压感强度 0..1：0 = 不使用压感，1 = 完全按压力缩放。
    pub pressure: f32,
    /// 是否开启笔锋（速度驱动的粗细变化）。
    pub taper: bool,
}

impl Default for PenStyle {
    fn default() -> Self {
        Self {
            color: Rgba::from_hex(0x000000),
            width: 3.0,
            pressure: 0.8,
            taper: true,
        }
    }
}

impl PenStyle {
    /// 常用线宽档位。
    pub const WIDTHS: [f32; 6] = [1.5, 3.0, 5.0, 8.0, 12.0, 18.0];

    pub fn highlighter() -> Self {
        Self {
            color: crate::color::Palette::HIGHLIGHTER[0],
            width: 22.0,
            pressure: 0.0,
            taper: false,
        }
    }
}

/// 文字样式。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub color: Rgba,
    /// 字号（世界坐标像素）。
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// 对齐方式。
    pub align: TextAlign,
    /// 字体族名；空串表示使用内置默认字体栈。
    pub family: String,
    /// 行距倍数。
    pub line_spacing: f32,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            color: Rgba::BLACK,
            size: 32.0,
            bold: false,
            italic: false,
            underline: false,
            align: TextAlign::Left,
            family: String::new(),
            line_spacing: 1.25,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_ids_unique() {
        let mut ids: Vec<&str> = Tool::ALL.iter().map(|t| t.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), Tool::ALL.len());
    }

    #[test]
    fn shape_labels_exist() {
        for s in ShapeKind::ALL {
            assert!(!s.label_zh().is_empty());
        }
    }

    #[test]
    fn ink_classification() {
        assert!(Tool::Pen.is_ink());
        assert!(!Tool::Select.is_ink());
        assert!(Tool::EraserStroke.is_eraser());
    }
}
