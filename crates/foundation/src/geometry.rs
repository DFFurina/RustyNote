//! 基础几何类型：点、矩形、尺寸、变换矩阵。
//!
//! 坐标约定：世界坐标系与屏幕坐标系均为 **Y 轴向下**，单位是设备无关像素（DIP）。
//! 页面的世界原点固定在页面左上角，页面尺寸默认 1600x900（16:9）。

use serde::{Deserialize, Serialize};

/// 二维点 / 向量。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const ZERO: Point = Point { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[allow(clippy::should_implement_trait)] // 语义上是「向量加法」而非运算符重载，保持显式方法名
    pub fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }

    pub fn scale(self, k: f32) -> Self {
        Self::new(self.x * k, self.y * k)
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub fn cross(self, other: Self) -> f32 {
        self.x * other.y - self.y * other.x
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn length_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    pub fn distance(self, other: Self) -> f32 {
        self.sub(other).length()
    }

    pub fn normalized(self) -> Self {
        let l = self.length();
        if l <= f32::EPSILON {
            Self::ZERO
        } else {
            self.scale(1.0 / l)
        }
    }

    /// 逆时针旋转 90 度（屏幕坐标系下视觉上为顺时针）。
    pub fn perp(self) -> Self {
        Self::new(-self.y, self.x)
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self::new(
            self.x + (other.x - self.x) * t,
            self.y + (other.y - self.y) * t,
        )
    }

    pub fn to_array(self) -> [f32; 2] {
        [self.x, self.y]
    }
}

/// 尺寸。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    pub fn area(self) -> f32 {
        self.width * self.height
    }

    pub fn aspect(self) -> f32 {
        if self.height.abs() <= f32::EPSILON {
            1.0
        } else {
            self.width / self.height
        }
    }
}

/// 轴对齐矩形。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub const ZERO: Rect = Rect {
        min: Point::ZERO,
        max: Point::ZERO,
    };

    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            min: Point::new(x, y),
            max: Point::new(x + width, y + height),
        }
    }

    pub fn from_points(a: Point, b: Point) -> Self {
        Self {
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }

    pub fn from_center(c: Point, size: Size) -> Self {
        let h = size.width * 0.5;
        let v = size.height * 0.5;
        Self {
            min: Point::new(c.x - h, c.y - v),
            max: Point::new(c.x + h, c.y + v),
        }
    }

    /// 空矩形：用于增量扩张包围盒。
    pub fn empty() -> Self {
        Self {
            min: Point::new(f32::INFINITY, f32::INFINITY),
            max: Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y
    }

    pub fn width(&self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    pub fn size(&self) -> Size {
        Size::new(self.width(), self.height())
    }

    pub fn center(&self) -> Point {
        Point::new(
            (self.min.x + self.max.x) * 0.5,
            (self.min.y + self.max.y) * 0.5,
        )
    }

    pub fn left(&self) -> f32 {
        self.min.x
    }

    pub fn top(&self) -> f32 {
        self.min.y
    }

    pub fn right(&self) -> f32 {
        self.max.x
    }

    pub fn bottom(&self) -> f32 {
        self.max.y
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        !(other.min.x > self.max.x
            || other.max.x < self.min.x
            || other.min.y > self.max.y
            || other.max.y < self.min.y)
    }

    pub fn union(&self, other: &Rect) -> Rect {
        Rect {
            min: Point::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
            max: Point::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
        }
    }

    /// 原地扩张包含一点。
    pub fn expand_to_point(&mut self, p: Point) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    /// 向四周扩张 `d`。
    pub fn inflate(&self, d: f32) -> Rect {
        Rect {
            min: Point::new(self.min.x - d, self.min.y - d),
            max: Point::new(self.max.x + d, self.max.y + d),
        }
    }

    pub fn translate(&self, d: Point) -> Rect {
        Rect {
            min: self.min.add(d),
            max: self.max.add(d),
        }
    }

    /// 归一化到 [0,1] 的局部坐标。
    pub fn normalize_point(&self, p: Point) -> Point {
        let w = self.width();
        let h = self.height();
        Point::new(
            if w.abs() <= f32::EPSILON {
                0.0
            } else {
                (p.x - self.min.x) / w
            },
            if h.abs() <= f32::EPSILON {
                0.0
            } else {
                (p.y - self.min.y) / h
            },
        )
    }
}

/// 2D 仿射变换（仅平移 + 缩放 + 旋转，无错切）。
///
/// 计算方式：`screen = (world - origin) * scale`，旋转在屏幕侧叠加。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewTransform {
    /// 世界坐标中可见区域左上角。
    pub origin: Point,
    /// 缩放倍率（1.0 == 100%）。
    pub scale: f32,
    /// 额外旋转（弧度），仅用于预览，不参与常规视图。
    pub rotation: f32,
}

impl Default for ViewTransform {
    fn default() -> Self {
        Self {
            origin: Point::ZERO,
            scale: 1.0,
            rotation: 0.0,
        }
    }
}

impl ViewTransform {
    pub fn new(origin: Point, scale: f32) -> Self {
        Self {
            origin,
            scale: scale.max(0.01),
            rotation: 0.0,
        }
    }

    pub fn world_to_screen(&self, p: Point, viewport_center: Point) -> Point {
        let v = p.sub(self.origin).scale(self.scale);
        if self.rotation.abs() <= f32::EPSILON {
            return v;
        }
        let (s, c) = self.rotation.sin_cos();
        let d = v.sub(viewport_center);
        Point::new(
            viewport_center.x + d.x * c - d.y * s,
            viewport_center.y + d.x * s + d.y * c,
        )
    }

    pub fn screen_to_world(&self, p: Point, viewport_center: Point) -> Point {
        let mut d = p.sub(viewport_center);
        if self.rotation.abs() > f32::EPSILON {
            let (s, c) = (-self.rotation).sin_cos();
            d = Point::new(d.x * c - d.y * s, d.x * s + d.y * c);
        }
        d.add(viewport_center)
            .scale(1.0 / self.scale)
            .add(self.origin)
    }

    /// 当前视口在世界坐标下覆盖的矩形。
    pub fn visible_world_rect(&self, viewport: Size) -> Rect {
        Rect::new(
            self.origin.x,
            self.origin.y,
            viewport.width / self.scale,
            viewport.height / self.scale,
        )
    }

    /// 以 `anchor_screen` 为不动点缩放。
    pub fn zoom_at(
        &mut self,
        anchor_screen: Point,
        factor: f32,
        viewport_center: Point,
        limits: (f32, f32),
    ) {
        let world_before = self.screen_to_world(anchor_screen, viewport_center);
        self.scale = (self.scale * factor).clamp(limits.0, limits.1);
        let world_after = self.screen_to_world(anchor_screen, viewport_center);
        self.origin = self.origin.add(world_before.sub(world_after));
    }

    /// 平移视图（屏幕像素增量）。
    pub fn pan_by_screen(&mut self, delta_screen: Point) {
        self.origin = self.origin.sub(delta_screen.scale(1.0 / self.scale));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_union_and_inflate() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(20.0, 5.0, 5.0, 5.0);
        let u = a.union(&b);
        assert_eq!(u.min, Point::new(0.0, 0.0));
        assert_eq!(u.max, Point::new(25.0, 10.0));
        let i = a.inflate(2.0);
        assert_eq!(i.min, Point::new(-2.0, -2.0));
        assert_eq!(i.max, Point::new(12.0, 12.0));
    }

    #[test]
    fn empty_rect_expand() {
        let mut r = Rect::empty();
        assert!(r.is_empty());
        r.expand_to_point(Point::new(3.0, 4.0));
        r.expand_to_point(Point::new(-1.0, 9.0));
        assert_eq!(r.min, Point::new(-1.0, 4.0));
        assert_eq!(r.max, Point::new(3.0, 9.0));
    }

    #[test]
    fn view_roundtrip() {
        let v = ViewTransform::new(Point::new(10.0, 20.0), 2.0);
        let c = Point::new(400.0, 300.0);
        let w = Point::new(123.0, 456.0);
        let s = v.world_to_screen(w, c);
        let back = v.screen_to_world(s, c);
        assert!((back.x - w.x).abs() < 1e-3);
        assert!((back.y - w.y).abs() < 1e-3);
    }

    #[test]
    fn point_helpers() {
        let a = Point::new(3.0, 4.0);
        assert!((a.length() - 5.0).abs() < 1e-6);
        assert_eq!(a.perp(), Point::new(-4.0, 3.0));
        assert!((a.normalized().length() - 1.0).abs() < 1e-6);
    }
}
