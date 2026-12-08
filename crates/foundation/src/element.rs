//! 白板元素模型。
//!
//! 一个 `Deck`（课件）包含若干 `Page`，每页包含若干 `Element`。
//! 元素以「不可变快照 + 增量操作」方式修改，便于撤销 / 重做与跨设备同步。

use crate::color::Rgba;
use crate::geometry::{Point, Rect, Size};
use crate::id::Id;
use crate::tool::{ShapeKind, TextStyle};
use serde::{Deserialize, Serialize};

/// 元素通用属性。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ElementMeta {
    pub id: Id,
    /// 显示层级，越大越靠上。
    pub z: i32,
    /// 透明度 0..1（与元素自身 alpha 相乘）。
    #[serde(default = "one")]
    pub opacity: f32,
    /// 是否锁定（不可选中 / 拖动）。
    #[serde(default)]
    pub locked: bool,
    /// 作者设备 ID（多端协作时用于区分笔迹来源）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

fn one() -> f32 {
    1.0
}

impl ElementMeta {
    pub fn new(z: i32) -> Self {
        Self {
            id: Id::new(),
            z,
            opacity: 1.0,
            locked: false,
            author: None,
        }
    }
}

/// 笔迹采样点。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokePt {
    pub p: Point,
    /// 压力 0..1。
    #[serde(default = "half")]
    pub w: f32,
}

fn half() -> f32 {
    0.5
}

impl StrokePt {
    pub fn new(p: Point, w: f32) -> Self {
        Self { p, w }
    }
}

/// 笔迹。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub points: Vec<StrokePt>,
    pub width: f32,
    pub color: Rgba,
    /// 半透明叠加（荧光笔）走独立混合路径。
    #[serde(default)]
    pub highlighter: bool,
}

impl Stroke {
    /// 包围盒（含线宽）。
    pub fn bounds(&self) -> Rect {
        let mut r = Rect::empty();
        for pt in &self.points {
            r.expand_to_point(pt.p);
        }
        if r.is_empty() {
            return r;
        }
        r.inflate(self.width * 0.5 + 1.0)
    }

    /// 点到线段集合的最短距离，用于擦除命中测试。
    pub fn distance_to(&self, p: Point) -> f32 {
        if self.points.is_empty() {
            return f32::INFINITY;
        }
        if self.points.len() == 1 {
            return self.points[0].p.distance(p);
        }
        let mut best = f32::INFINITY;
        for w in self.points.windows(2) {
            let d = point_segment_distance(p, w[0].p, w[1].p);
            if d < best {
                best = d;
            }
        }
        best
    }
}

/// 点到线段距离。
pub fn point_segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let ab = b.sub(a);
    let len_sq = ab.length_sq();
    if len_sq <= f32::EPSILON {
        return p.distance(a);
    }
    let t = (p.sub(a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a.add(ab.scale(t)))
}

/// 图片 / 屏幕截图元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageElement {
    /// 资源键，指向 `AssetStore`。
    pub asset: String,
    /// 世界坐标中的落位矩形。
    pub rect: Rect,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    /// 圆角半径。
    #[serde(default)]
    pub corner_radius: f32,
    /// 原始像素尺寸，用于导出与保持比例。
    pub pixel_size: Size,
}

/// 文字元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextElement {
    pub text: String,
    pub origin: Point,
    /// 排版宽度上限；0 表示不换行。
    pub wrap_width: f32,
    pub style: TextStyle,
    /// 实测外框，渲染后回填（用于选中框）。
    #[serde(default)]
    pub measured: Rect,
}

/// 图形元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapeElement {
    /// 图形种类。JSON 里叫 `shape`，避免与 `ElementBody` 的内部标签 `kind` 撞名。
    #[serde(rename = "shape")]
    pub kind: ShapeKind,
    pub rect: Rect,
    pub stroke_color: Rgba,
    pub stroke_width: f32,
    #[serde(default)]
    pub fill: Option<Rgba>,
    /// 旋转角度（弧度）。
    #[serde(default)]
    pub rotation: f32,
    /// 圆角半径（仅 RoundRect 使用）。
    #[serde(default)]
    pub corner_radius: f32,
}

/// 媒体（音视频）元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaElement {
    pub asset: String,
    pub rect: Rect,
    /// 媒体种类。JSON 里叫 `media`，同样避免与标签 `kind` 撞名。
    #[serde(rename = "media")]
    pub kind: MediaKind,
    #[serde(default)]
    pub loop_play: bool,
    #[serde(default)]
    pub autoplay: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Audio,
    Video,
}

/// 激光笔轨迹（不落盘，仅实时共享）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaserTrace {
    pub points: Vec<Point>,
    pub color: Rgba,
    /// 剩余存活时间（毫秒），由会话层衰减。
    pub ttl_ms: u32,
}

/// 白板元素联合体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElementBody {
    Stroke(Stroke),
    Image(ImageElement),
    Text(TextElement),
    Shape(ShapeElement),
    Media(MediaElement),
    Group(GroupElement),
}

/// 组合（多个元素编组移动）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupElement {
    pub children: Vec<Element>,
    /// 组合外框。
    pub rect: Rect,
}

/// 完整元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    #[serde(flatten)]
    pub meta: ElementMeta,
    #[serde(flatten)]
    pub body: ElementBody,
}

impl Element {
    pub fn new(body: ElementBody, z: i32) -> Self {
        Self {
            meta: ElementMeta::new(z),
            body,
        }
    }

    pub fn id(&self) -> &Id {
        &self.meta.id
    }

    /// 世界坐标包围盒（不含旋转的精确解，旋转图形用外接矩形近似）。
    pub fn bounds(&self) -> Rect {
        match &self.body {
            ElementBody::Stroke(s) => s.bounds(),
            ElementBody::Image(i) => i.rect,
            ElementBody::Text(t) => {
                if t.measured.is_empty() {
                    Rect::new(
                        t.origin.x,
                        t.origin.y,
                        t.wrap_width.max(t.style.size),
                        t.style.size * 1.4,
                    )
                } else {
                    t.measured
                }
            }
            ElementBody::Shape(s) => {
                if s.rotation.abs() <= f32::EPSILON {
                    s.rect
                } else {
                    // 旋转后外接矩形
                    let c = s.rect.center();
                    let (sw, cw) = s.rotation.sin_cos();
                    let hw = s.rect.width() * 0.5;
                    let hh = s.rect.height() * 0.5;
                    let ex = hw * cw.abs() + hh * sw.abs();
                    let ey = hw * sw.abs() + hh * cw.abs();
                    Rect {
                        min: Point::new(c.x - ex, c.y - ey),
                        max: Point::new(c.x + ex, c.y + ey),
                    }
                }
            }
            ElementBody::Media(m) => m.rect,
            ElementBody::Group(g) => g.rect,
        }
    }

    /// 平移元素。
    pub fn translate(&mut self, d: Point) {
        match &mut self.body {
            ElementBody::Stroke(s) => {
                for p in &mut s.points {
                    p.p = p.p.add(d);
                }
            }
            ElementBody::Image(i) => i.rect = i.rect.translate(d),
            ElementBody::Text(t) => {
                t.origin = t.origin.add(d);
                if !t.measured.is_empty() {
                    t.measured = t.measured.translate(d);
                }
            }
            ElementBody::Shape(s) => s.rect = s.rect.translate(d),
            ElementBody::Media(m) => m.rect = m.rect.translate(d),
            ElementBody::Group(g) => {
                g.rect = g.rect.translate(d);
                for c in &mut g.children {
                    c.translate(d);
                }
            }
        }
    }

    /// 是否命中给定点（世界坐标），`tolerance` 为触控容差。
    pub fn hit_test(&self, p: Point, tolerance: f32) -> bool {
        match &self.body {
            ElementBody::Stroke(s) => s.distance_to(p) <= s.width * 0.5 + tolerance,
            _ => self.bounds().inflate(tolerance).contains(p),
        }
    }

    /// 是否与矩形相交（框选）。
    pub fn intersects_rect(&self, r: &Rect) -> bool {
        match &self.body {
            ElementBody::Stroke(s) => {
                if !s.bounds().intersects(r) {
                    return false;
                }
                // 顶点在内或线段穿过
                if s.points.iter().any(|pt| r.contains(pt.p)) {
                    return true;
                }
                let corners = [
                    Point::new(r.min.x, r.min.y),
                    Point::new(r.max.x, r.min.y),
                    Point::new(r.max.x, r.max.y),
                    Point::new(r.min.x, r.max.y),
                ];
                for w in s.points.windows(2) {
                    for k in 0..4 {
                        if segments_intersect(w[0].p, w[1].p, corners[k], corners[(k + 1) % 4]) {
                            return true;
                        }
                    }
                }
                false
            }
            _ => self.bounds().intersects(r),
        }
    }
}

/// 两线段是否相交。
pub fn segments_intersect(a1: Point, a2: Point, b1: Point, b2: Point) -> bool {
    let d1 = a2.sub(a1);
    let d2 = b2.sub(b1);
    let denom = d1.cross(d2);
    if denom.abs() < 1e-9 {
        return false;
    }
    let t = b1.sub(a1).cross(d2) / denom;
    let u = b1.sub(a1).cross(d1) / denom;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

/// 单页。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: Id,
    pub name: String,
    pub size: Size,
    pub background: Rgba,
    /// 背景样式（白板 / 田字格 / 五线谱 等）。
    #[serde(default)]
    pub background_style: BackgroundStyle,
    pub elements: Vec<Element>,
    /// 下一页的转场提示（保留字段，兼容课件语义）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Page {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Id::new(),
            name: name.into(),
            size: Size::new(
                crate::limits::DEFAULT_PAGE_WIDTH,
                crate::limits::DEFAULT_PAGE_HEIGHT,
            ),
            background: Rgba::WHITE,
            background_style: BackgroundStyle::Plain,
            elements: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn with_size(mut self, w: f32, h: f32) -> Self {
        self.size = Size::new(w, h);
        self
    }

    /// 内容包围盒。
    pub fn content_bounds(&self) -> Rect {
        let mut r = Rect::empty();
        for e in &self.elements {
            let b = e.bounds();
            if !b.is_empty() {
                r = r.union(&b);
            }
        }
        if r.is_empty() {
            Rect::new(0.0, 0.0, self.size.width, self.size.height)
        } else {
            r
        }
    }

    /// 下一个可用层级。
    pub fn next_z(&self) -> i32 {
        self.elements.iter().map(|e| e.meta.z).max().unwrap_or(0) + 1
    }

    /// 按 z 排序遍历（渲染顺序）。
    pub fn sorted_indices(&self) -> Vec<usize> {
        let mut idx: Vec<usize> = (0..self.elements.len()).collect();
        idx.sort_by_key(|&i| self.elements[i].meta.z);
        idx
    }
}

/// 背景样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundStyle {
    /// 纯色。
    #[default]
    Plain,
    /// 方格纸。
    Grid,
    /// 点阵。
    Dots,
    /// 田字格（语文）。
    SquareGrid,
    /// 拼音四线格。
    PinyinFourLine,
    /// 英语四线格。
    EnglishFourLine,
    /// 五线谱。
    MusicStaff,
    /// 横线纸。
    Ruled,
}

impl BackgroundStyle {
    pub const ALL: [BackgroundStyle; 8] = [
        BackgroundStyle::Plain,
        BackgroundStyle::Grid,
        BackgroundStyle::Dots,
        BackgroundStyle::SquareGrid,
        BackgroundStyle::PinyinFourLine,
        BackgroundStyle::EnglishFourLine,
        BackgroundStyle::MusicStaff,
        BackgroundStyle::Ruled,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            BackgroundStyle::Plain => "无",
            BackgroundStyle::Grid => "方格",
            BackgroundStyle::Dots => "点阵",
            BackgroundStyle::SquareGrid => "田字格",
            BackgroundStyle::PinyinFourLine => "拼音格",
            BackgroundStyle::EnglishFourLine => "英语四线格",
            BackgroundStyle::MusicStaff => "五线谱",
            BackgroundStyle::Ruled => "横线",
        }
    }
}

/// 一个课件（多页文档）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub id: Id,
    pub title: String,
    pub pages: Vec<Page>,
    #[serde(default)]
    pub author: String,
    /// 创建 / 修改时间（Unix 秒）。
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
    /// 资源清单（asset key → 文件名）。
    #[serde(default)]
    pub assets: Vec<AssetRef>,
}

/// 资源引用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetRef {
    pub key: String,
    pub file: String,
    pub mime: String,
    #[serde(default)]
    pub bytes: u64,
}

impl Deck {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: Id::new(),
            title: title.into(),
            pages: vec![Page::new("第 1 页")],
            author: "DFFurina".to_string(),
            created_at: 0,
            updated_at: 0,
            assets: Vec::new(),
        }
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn page(&self, index: usize) -> Option<&Page> {
        self.pages.get(index)
    }

    pub fn page_mut(&mut self, index: usize) -> Option<&mut Page> {
        self.pages.get_mut(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(points: Vec<Point>) -> Element {
        Element::new(
            ElementBody::Stroke(Stroke {
                points: points.into_iter().map(|p| StrokePt::new(p, 0.5)).collect(),
                width: 4.0,
                color: Rgba::BLACK,
                highlighter: false,
            }),
            1,
        )
    }

    #[test]
    fn stroke_bounds_include_width() {
        let e = seg(vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)]);
        let b = e.bounds();
        assert!(b.min.x <= -2.0);
        assert!(b.max.x >= 12.0);
    }

    #[test]
    fn hit_test_on_stroke() {
        let e = seg(vec![Point::new(0.0, 0.0), Point::new(100.0, 0.0)]);
        assert!(e.hit_test(Point::new(50.0, 1.0), 2.0));
        assert!(!e.hit_test(Point::new(50.0, 40.0), 2.0));
    }

    #[test]
    fn translate_moves_bounds() {
        let mut e = seg(vec![Point::new(0.0, 0.0), Point::new(10.0, 0.0)]);
        let before = e.bounds();
        e.translate(Point::new(5.0, 7.0));
        let after = e.bounds();
        assert!((after.center().x - before.center().x - 5.0).abs() < 1e-4);
        assert!((after.center().y - before.center().y - 7.0).abs() < 1e-4);
    }

    #[test]
    fn rect_select_crossing() {
        let e = seg(vec![Point::new(-50.0, 0.0), Point::new(50.0, 0.0)]);
        let r = Rect::new(-10.0, -10.0, 20.0, 20.0);
        assert!(e.intersects_rect(&r));
        let r2 = Rect::new(200.0, 200.0, 10.0, 10.0);
        assert!(!e.intersects_rect(&r2));
    }

    #[test]
    fn page_sorted_by_z() {
        let mut p = Page::new("p");
        p.elements.push(Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Rect,
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 1.0,
                fill: None,
                rotation: 0.0,
                corner_radius: 0.0,
            }),
            5,
        ));
        p.elements.push(Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Ellipse,
                rect: Rect::new(0.0, 0.0, 10.0, 10.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 1.0,
                fill: None,
                rotation: 0.0,
                corner_radius: 0.0,
            }),
            1,
        ));
        assert_eq!(p.sorted_indices(), vec![1, 0]);
        assert_eq!(p.next_z(), 6);
    }

    #[test]
    fn deck_json_roundtrip() {
        let mut d = Deck::new("测试课件");
        d.pages[0]
            .elements
            .push(seg(vec![Point::new(1.0, 2.0), Point::new(3.0, 4.0)]));
        let js = serde_json::to_string(&d).unwrap();
        let back: Deck = serde_json::from_str(&js).unwrap();
        assert_eq!(back, d);
    }

    /// 每种元素都必须能 JSON 往返。
    ///
    /// 回归背景：`ShapeElement.kind` / `MediaElement.kind` 曾与 `ElementBody` 的
    /// 内部标签 `kind` 同名，导致 `duplicate field 'kind'` 反序列化失败——
    /// 单独的笔迹往返测试不会暴露它，所以这里覆盖全部变体。
    #[test]
    fn every_element_variant_json_roundtrips() {
        let stroke = ElementBody::Stroke(Stroke {
            points: vec![
                StrokePt::new(Point::new(0.0, 0.0), 0.5),
                StrokePt::new(Point::new(5.0, 5.0), 0.5),
            ],
            width: 4.0,
            color: Rgba::from_hex(0x1E7BE0),
            highlighter: true,
        });
        let image = ElementBody::Image(ImageElement {
            asset: "abc.png".into(),
            rect: Rect::new(10.0, 10.0, 100.0, 80.0),
            flip_h: true,
            flip_v: false,
            corner_radius: 8.0,
            pixel_size: Size::new(200.0, 160.0),
        });
        let text = ElementBody::Text(TextElement {
            text: "你好 RustyNote".into(),
            origin: Point::new(20.0, 30.0),
            wrap_width: 400.0,
            style: TextStyle {
                size: 28.0,
                bold: true,
                ..Default::default()
            },
            measured: Rect::new(20.0, 30.0, 180.0, 36.0),
        });
        let shape = ElementBody::Shape(ShapeElement {
            kind: ShapeKind::Star,
            rect: Rect::new(0.0, 0.0, 60.0, 60.0),
            stroke_color: Rgba::BLACK,
            stroke_width: 3.0,
            fill: Some(Rgba::from_hex_alpha(0xF5A623, 0.4)),
            rotation: 0.25,
            corner_radius: 4.0,
        });
        let media = ElementBody::Media(MediaElement {
            asset: "a.mp4".into(),
            rect: Rect::new(0.0, 0.0, 320.0, 180.0),
            kind: MediaKind::Video,
            loop_play: true,
            autoplay: false,
        });
        let group = ElementBody::Group(GroupElement {
            children: vec![
                Element::new(shape.clone(), 1),
                Element::new(image.clone(), 2),
            ],
            rect: Rect::new(0.0, 0.0, 200.0, 200.0),
        });

        let variants = [stroke, image, text, shape, media, group];
        for (i, body) in variants.into_iter().enumerate() {
            let e = Element::new(body, i as i32);
            let js = serde_json::to_string(&e)
                .unwrap_or_else(|err| panic!("序列化第 {i} 个元素失败：{err}"));
            let back: Element = serde_json::from_str(&js)
                .unwrap_or_else(|err| panic!("反序列化第 {i} 个元素失败：{err}\n{js}"));
            assert_eq!(back, e, "第 {i} 个元素往返不一致");
        }
    }

    /// 页面级往返：模拟真实课件存盘，确认 JSON 里不出现重复的 `kind` 键。
    #[test]
    fn page_with_all_variants_roundtrips() {
        let mut p = Page::new("all");
        p.background_style = BackgroundStyle::SquareGrid;
        p.elements.push(Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::RoundRect,
                rect: Rect::new(1.0, 1.0, 10.0, 10.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 1.0,
                fill: None,
                rotation: 0.0,
                corner_radius: 3.0,
            }),
            1,
        ));
        p.elements.push(Element::new(
            ElementBody::Media(MediaElement {
                asset: "x.mp3".into(),
                rect: Rect::new(2.0, 2.0, 20.0, 20.0),
                kind: MediaKind::Audio,
                loop_play: false,
                autoplay: true,
            }),
            2,
        ));
        let js = serde_json::to_string(&p).unwrap();
        // 图形种类在 JSON 里叫 shape、媒体种类叫 media，不应与元素标签 kind 重复
        assert!(js.contains("\"kind\":\"shape\""));
        assert!(js.contains("\"shape\":\"round_rect\""));
        assert!(js.contains("\"kind\":\"media\""));
        assert!(js.contains("\"media\":\"audio\""));
        let back: Page = serde_json::from_str(&js).unwrap();
        assert_eq!(back, p);
    }
}
