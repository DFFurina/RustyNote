//! 视口控制：平移、缩放、适配页面、区域居中。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use rustynote_foundation::{limits, Page, Point, Rect, Size, ViewTransform};

/// 视口状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// 世界→屏幕变换。
    pub t: ViewTransform,
    /// 画布区域尺寸（逻辑像素）。
    pub viewport: Size,
    /// 画布区域在窗口中的位置与尺寸（x, y, w, h，逻辑像素）。
    pub area: (f32, f32, f32, f32),
    /// 触控板平滑缩放累积量。
    zoom_accum: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            t: ViewTransform::default(),
            viewport: Size::new(1024.0, 640.0),
            area: (0.0, 0.0, 1024.0, 640.0),
            zoom_accum: 0.0,
        }
    }
}

impl View {
    /// 画布中心（屏幕逻辑坐标的局部坐标，原点在画布左上角）。
    pub fn center(&self) -> Point {
        Point::new(self.viewport.width * 0.5, self.viewport.height * 0.5)
    }

    /// 屏幕局部坐标 → 世界坐标。
    pub fn to_world(&self, local: Point) -> Point {
        self.t.screen_to_world(local, self.center())
    }

    /// 世界坐标 → 屏幕局部坐标。
    pub fn to_screen(&self, world: Point) -> Point {
        self.t.world_to_screen(world, self.center())
    }

    /// 窗口坐标 → 画布局部坐标（考虑画布偏移）。
    pub fn window_to_local(&self, win: Point) -> Point {
        Point::new(win.x - self.area.0, win.y - self.area.1)
    }

    /// 画布局部坐标 → 窗口坐标。
    pub fn local_to_window(&self, local: Point) -> Point {
        Point::new(local.x + self.area.0, local.y + self.area.1)
    }

    /// 窗口坐标 → 世界坐标。
    pub fn window_to_world(&self, win: Point) -> Point {
        self.to_world(self.window_to_local(win))
    }

    pub fn set_area(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.area = (x, y, w.max(1.0), h.max(1.0));
        self.viewport = Size::new(w.max(1.0), h.max(1.0));
    }

    /// 可见世界矩形。
    pub fn visible_world(&self) -> Rect {
        self.t.visible_world_rect(self.viewport)
    }

    /// 放大 / 缩小（以画布中心为锚点）。
    pub fn zoom_step(&mut self, in_: bool, factor_per_step: f32) {
        let f = if in_ {
            factor_per_step
        } else {
            1.0 / factor_per_step
        };
        self.zoom_at_local(self.center(), f);
    }

    /// 以画布局部坐标点为不动点缩放。
    pub fn zoom_at_local(&mut self, local: Point, factor: f32) {
        let c = self.center();
        self.t
            .zoom_at(local, factor, c, (limits::MIN_ZOOM, limits::MAX_ZOOM));
    }

    /// 以窗口坐标点为不动点缩放（给滚轮缩放用）。
    pub fn zoom_at_window(&mut self, win: Point, factor: f32) {
        let local = self.window_to_local(win);
        self.zoom_at_local(local, factor);
    }

    /// 累积式平滑缩放（触控板捏合 / 滚轮 Ctrl）。
    pub fn zoom_smooth(&mut self, win: Point, dy: f32) {
        self.zoom_accum += -dy * 0.0022;
        // 每帧最多按 1.5 倍步进，避免突变
        let step = self.zoom_accum.clamp(-1.5, 1.5);
        if step.abs() < 0.01 {
            return;
        }
        self.zoom_at_window(win, (step).exp());
        self.zoom_accum = 0.0;
    }

    /// 平移（窗口像素增量）。
    pub fn pan_screen(&mut self, delta: Point) {
        self.t.pan_by_screen(delta);
    }

    /// 直接设置缩放。
    pub fn set_zoom(&mut self, z: f32) {
        self.t.scale = z.clamp(limits::MIN_ZOOM, limits::MAX_ZOOM);
    }

    /// 让整个页面适配画布（带边距）。
    pub fn fit_page(&mut self, page: &Page, margin: f32) {
        let m = margin.max(0.0);
        let vw = (self.viewport.width - m * 2.0).max(32.0);
        let vh = (self.viewport.height - m * 2.0).max(32.0);
        let sx = vw / page.size.width.max(1.0);
        let sy = vh / page.size.height.max(1.0);
        let s = sx.min(sy).clamp(limits::MIN_ZOOM, limits::MAX_ZOOM);
        self.t.scale = s;
        let cw = page.size.width * s;
        let ch = page.size.height * s;
        // 让页面中心落在画布中心
        self.t.origin = Point::new(
            page.size.width * 0.5 - self.viewport.width * 0.5 / s,
            page.size.height * 0.5 - self.viewport.height * 0.5 / s,
        );
        let _ = (cw, ch);
    }

    /// 让一个世界矩形居中且可见（不改变缩放，超过画布才缩小）。
    pub fn center_on(&mut self, r: Rect, margin: f32) {
        if r.is_empty() {
            return;
        }
        let need_w = r.width() + margin * 2.0;
        let need_h = r.height() + margin * 2.0;
        let sx = self.viewport.width / need_w.max(1.0);
        let sy = self.viewport.height / need_h.max(1.0);
        if sx < 1.0 || sy < 1.0 {
            self.t.scale = (self.t.scale * sx.min(sy)).clamp(limits::MIN_ZOOM, limits::MAX_ZOOM);
        }
        self.t.origin = Point::new(
            r.center().x - self.viewport.width * 0.5 / self.t.scale,
            r.center().y - self.viewport.height * 0.5 / self.t.scale,
        );
    }

    /// 以页面中心为基准，返回当前缩放百分比（UI 显示用）。
    pub fn zoom_percent(&self) -> f32 {
        self.t.scale * 100.0
    }

    /// 屏幕上 1 像素对应多少世界单位。
    pub fn px_to_world(&self, px: f32) -> f32 {
        px / self.t.scale.max(0.001)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::Rect;

    fn page() -> Page {
        Page::new("p").with_size(1600.0, 900.0)
    }

    #[test]
    fn window_to_world_roundtrip() {
        let mut v = View::default();
        v.set_area(100.0, 50.0, 800.0, 600.0);
        let w = v.window_to_world(Point::new(500.0, 300.0));
        let s = v.to_screen(w);
        let back = v.local_to_window(s);
        assert!((back.x - 500.0).abs() < 0.01);
        assert!((back.y - 300.0).abs() < 0.01);
    }

    #[test]
    fn fit_page_centers() {
        let mut v = View::default();
        v.set_area(0.0, 0.0, 1000.0, 700.0);
        let p = page();
        v.fit_page(&p, 20.0);
        // 页面中心应落在画布中心
        let c = v.to_screen(Point::new(800.0, 450.0));
        assert!((c.x - 500.0).abs() < 1.0, "cx={}", c.x);
        assert!((c.y - 350.0).abs() < 1.0, "cy={}", c.y);
        // 页面整体可见
        let tl = v.to_screen(Point::ZERO);
        let br = v.to_screen(Point::new(1600.0, 900.0));
        assert!(tl.x >= -1.0 && tl.y >= -1.0);
        assert!(br.x <= 1001.0 && br.y <= 701.0);
    }

    #[test]
    fn zoom_anchor_stays_fixed() {
        let mut v = View::default();
        v.set_area(0.0, 0.0, 800.0, 600.0);
        let anchor_local = Point::new(200.0, 150.0);
        let before = v.to_world(anchor_local);
        v.zoom_at_local(anchor_local, 2.0);
        let after = v.to_world(anchor_local);
        assert!((after.x - before.x).abs() < 0.01);
        assert!((after.y - before.y).abs() < 0.01);
    }

    #[test]
    fn zoom_clamped() {
        let mut v = View::default();
        for _ in 0..80 {
            v.zoom_step(true, 1.2);
        }
        assert!(v.t.scale <= limits::MAX_ZOOM + 1e-3);
        for _ in 0..160 {
            v.zoom_step(false, 1.2);
        }
        assert!(v.t.scale >= limits::MIN_ZOOM - 1e-3);
    }

    #[test]
    fn pan_moves_origin() {
        let mut v = View::default();
        v.set_zoom(2.0);
        let before = v.t.origin;
        v.pan_screen(Point::new(100.0, -40.0));
        // 屏幕向右拖 → 视图向左移
        assert!((before.x - v.t.origin.x - 50.0).abs() < 0.01);
        assert!((v.t.origin.y - before.y - 20.0).abs() < 0.01);
    }

    #[test]
    fn center_on_rect_shrinks_when_needed() {
        let mut v = View::default();
        v.set_area(0.0, 0.0, 400.0, 300.0);
        v.set_zoom(1.0);
        let r = Rect::new(0.0, 0.0, 2000.0, 1500.0);
        v.center_on(r, 10.0);
        assert!(v.t.scale < 1.0);
        let c = v.to_screen(r.center());
        assert!((c.x - 200.0).abs() < 2.0);
        assert!((c.y - 150.0).abs() < 2.0);
    }

    #[test]
    fn visible_world_matches_zoom() {
        let mut v = View::default();
        v.set_area(0.0, 0.0, 1000.0, 500.0);
        v.set_zoom(2.0);
        let r = v.visible_world();
        assert!((r.width() - 500.0).abs() < 0.5);
        assert!((r.height() - 250.0).abs() < 0.5);
    }

    #[test]
    fn smooth_zoom_accumulates() {
        let mut v = View::default();
        let z0 = v.t.scale;
        v.zoom_smooth(Point::new(400.0, 300.0), -30.0);
        assert!(v.t.scale > z0);
        v.zoom_smooth(Point::new(400.0, 300.0), 30.0);
        assert!((v.t.scale - z0).abs() < 1e-3);
    }

    #[test]
    fn px_to_world_scales() {
        let mut v = View::default();
        v.set_zoom(2.0);
        assert!((v.px_to_world(10.0) - 5.0).abs() < 0.01);
    }

    #[test]
    fn zoom_percent_reports() {
        let mut v = View::default();
        v.set_zoom(1.0);
        assert!((v.zoom_percent() - 100.0).abs() < 0.01);
    }
}
