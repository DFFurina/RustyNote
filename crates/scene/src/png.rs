//! 软渲染（CPU）与位图导出。
//!
//! 用途：导出 PNG / 生成 PDF / 页面缩略图——这些场景不适合依赖 GPU 上下文，
//! 所以这里用一份独立的 CPU 光栅化实现，尽量与屏幕效果一致。

use crate::assets::Bitmap;
use crate::error::{Result, SceneError};
use rustynote_foundation::{
    BackgroundStyle, Element, ElementBody, Page, Rect, Rgba, ShapeKind, Stroke,
};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect as SkRect, Transform};

/// 把 `Rgba` 转成 tiny-skia 颜色。
pub fn sk_color(c: Rgba) -> Color {
    Color::from_rgba(
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
        c.a.clamp(0.0, 1.0),
    )
    .unwrap_or(Color::BLACK)
}

/// 导出选项。
#[derive(Debug, Clone, PartialEq)]
pub struct ExportOptions {
    /// 缩放倍率（1.0 = 页面原始尺寸）。
    pub scale: f32,
    /// 只导出内容包围盒（带边距），而不是整页。
    pub crop_content: bool,
    /// 裁剪边距（页面单位）。
    pub padding: f32,
    /// 是否画背景样式（格子 / 线）。
    pub background: bool,
    /// 背景是否透明。
    pub transparent_bg: bool,
    /// 锁定元素是否跳过。
    pub respect_locked: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            scale: 2.0,
            crop_content: false,
            padding: 24.0,
            background: true,
            transparent_bg: false,
            respect_locked: false,
        }
    }
}

/// 软渲染一页到 RGBA 位图。
pub fn render_page_cpu<F>(page: &Page, opts: &ExportOptions, mut asset: F) -> Result<Bitmap>
where
    F: FnMut(&str) -> Option<Bitmap>,
{
    let area = if opts.crop_content {
        let b = page.content_bounds();
        let p = opts.padding.max(0.0);
        Rect {
            min: rustynote_foundation::Point::new(b.min.x - p, b.min.y - p),
            max: rustynote_foundation::Point::new(b.max.x + p, b.max.y + p),
        }
    } else {
        Rect::new(0.0, 0.0, page.size.width, page.size.height)
    };
    let scale = if opts.scale.is_finite() && opts.scale > 0.01 {
        opts.scale
    } else {
        1.0
    };
    // 用 round 而不是 ceil：避免 1600 * 0.075000003 = 120.00001 被放大成 121
    let w = ((area.width() * scale).round() as u32).clamp(1, 16384);
    let h = ((area.height() * scale).round() as u32).clamp(1, 16384);

    let mut pm = Pixmap::new(w, h)
        .ok_or_else(|| SceneError::Image(format!("pixmap {w}x{h} allocation failed")))?;

    if !opts.transparent_bg {
        pm.fill(sk_color(page.background));
    }
    if opts.background {
        draw_background(&mut pm, page, area, scale);
    }

    let t = Transform::from_translate(-area.min.x * scale, -area.min.y * scale)
        .post_scale(scale, scale);

    for i in page.sorted_indices() {
        let e = &page.elements[i];
        if opts.respect_locked && e.meta.locked {
            continue;
        }
        draw_element(&mut pm, e, t, &mut asset);
    }

    let rgba = unpremultiply(pm.data());
    Bitmap::new(w, h, rgba)
}

/// tiny-skia 内部用预乘 alpha，导出需要反预乘。
pub fn unpremultiply(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    for px in out.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            continue;
        }
        if a == 255 {
            continue;
        }
        let inv = 255.0 / a as f32;
        px[0] = (px[0] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        px[1] = (px[1] as f32 * inv).round().clamp(0.0, 255.0) as u8;
        px[2] = (px[2] as f32 * inv).round().clamp(0.0, 255.0) as u8;
    }
    out
}

fn draw_background(pm: &mut Pixmap, page: &Page, area: Rect, scale: f32) {
    let style = page.background_style;
    if style == BackgroundStyle::Plain {
        return;
    }
    let fg = page.background.contrasting().with_alpha(0.18);
    let mut pb = PathBuilder::new();
    let step = 40.0f32;
    let cell = 100.0f32;
    match style {
        BackgroundStyle::Plain => {}
        BackgroundStyle::Grid => {
            let mut x = (area.min.x / step).floor() * step;
            while x <= area.max.x {
                pb.move_to(x, area.min.y);
                pb.line_to(x, area.max.y);
                x += step;
            }
            let mut y = (area.min.y / step).floor() * step;
            while y <= area.max.y {
                pb.move_to(area.min.x, y);
                pb.line_to(area.max.x, y);
                y += step;
            }
            stroke_path(pm, pb, fg, 1.0 / scale);
        }
        BackgroundStyle::Dots => {
            let mut y = (area.min.y / step).floor() * step;
            while y <= area.max.y {
                let mut x = (area.min.x / step).floor() * step;
                while x <= area.max.x {
                    pb.push_circle(x, y, 1.6 / scale);
                    x += step;
                }
                y += step;
            }
            fill_path(pm, pb, fg);
        }
        BackgroundStyle::SquareGrid
        | BackgroundStyle::PinyinFourLine
        | BackgroundStyle::EnglishFourLine => {
            let mut x = (area.min.x / cell).floor() * cell;
            while x <= area.max.x {
                pb.move_to(x, area.min.y);
                pb.line_to(x, area.max.y);
                x += cell;
            }
            let mut y = (area.min.y / cell).floor() * cell;
            while y <= area.max.y {
                pb.move_to(area.min.x, y);
                pb.line_to(area.max.x, y);
                for k in 1..4 {
                    let yy = y + cell * (k as f32 / 4.0);
                    pb.move_to(area.min.x, yy);
                    pb.line_to(area.max.x, yy);
                }
                y += cell;
            }
            stroke_path(pm, pb, fg.with_alpha(0.12), 1.0 / scale);
        }
        BackgroundStyle::Ruled => {
            let mut y = (area.min.y / step).floor() * step;
            while y <= area.max.y {
                pb.move_to(area.min.x, y);
                pb.line_to(area.max.x, y);
                y += step;
            }
            stroke_path(pm, pb, fg, 1.0 / scale);
        }
        BackgroundStyle::MusicStaff => {
            let group = 5;
            let line_gap = 12.0f32;
            let group_h = line_gap * (group as f32 - 1.0);
            let mut base = (area.min.y / (group_h * 2.6)).floor() * (group_h * 2.6);
            while base <= area.max.y {
                for k in 0..group {
                    let y = base + line_gap * k as f32;
                    pb.move_to(area.min.x, y);
                    pb.line_to(area.max.x, y);
                }
                base += group_h * 2.6;
            }
            stroke_path(pm, pb, fg.with_alpha(0.35), 1.0 / scale);
        }
    }
}

fn stroke_path(pm: &mut Pixmap, pb: PathBuilder, color: Rgba, width: f32) {
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color(sk_color(color));
    paint.anti_alias = true;
    let mut stroke = tiny_skia::Stroke::default();
    stroke.width = width.max(0.05);
    stroke.line_cap = tiny_skia::LineCap::Round;
    stroke.line_join = tiny_skia::LineJoin::Round;
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn fill_path(pm: &mut Pixmap, pb: PathBuilder, color: Rgba) {
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color(sk_color(color));
    paint.anti_alias = true;
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn draw_element<F>(pm: &mut Pixmap, e: &Element, t: Transform, asset: &mut F)
where
    F: FnMut(&str) -> Option<Bitmap>,
{
    let opacity = e.meta.opacity.clamp(0.0, 1.0);
    match &e.body {
        ElementBody::Stroke(s) => draw_stroke(pm, s, opacity, t),
        ElementBody::Shape(sh) => draw_shape(pm, sh, opacity, t),
        ElementBody::Text(tx) => draw_text(pm, tx, opacity),
        ElementBody::Image(img) => {
            let Some(bmp) = asset(&img.asset) else {
                log::warn!("export: missing asset {}", img.asset);
                return;
            };
            let Some(mut pix) = Pixmap::new(bmp.width, bmp.height) else {
                return;
            };
            for (i, px) in bmp.rgba.chunks_exact(4).enumerate() {
                let a = px[3] as f32 / 255.0;
                let o = i * 4;
                pix.data_mut()[o] = (px[0] as f32 * a) as u8;
                pix.data_mut()[o + 1] = (px[1] as f32 * a) as u8;
                pix.data_mut()[o + 2] = (px[2] as f32 * a) as u8;
                pix.data_mut()[o + 3] = px[3];
            }
            let sx = img.rect.width().max(0.001) / bmp.width as f32;
            let sy = img.rect.height().max(0.001) / bmp.height as f32;
            let mut pat = tiny_skia::PixmapPaint::default();
            pat.opacity = opacity;
            pat.quality = tiny_skia::FilterQuality::Bilinear;
            let tr = t
                .pre_concat(Transform::from_translate(img.rect.min.x, img.rect.min.y))
                .pre_concat(Transform::from_scale(sx, sy));
            pm.draw_pixmap(0, 0, pix.as_ref(), &pat, tr, None);
        }
        ElementBody::Media(m) => {
            let mut pb = PathBuilder::new();
            if let Some(r) = SkRect::from_xywh(
                m.rect.min.x,
                m.rect.min.y,
                m.rect.width().max(1.0),
                m.rect.height().max(1.0),
            ) {
                pb.push_rect(r);
            }
            stroke_path(pm, pb, Rgba::from_hex(0x888888).with_alpha(opacity), 1.5);
        }
        ElementBody::Group(g) => {
            for c in &g.children {
                draw_element(pm, c, t, asset);
            }
        }
    }
}

fn draw_stroke(pm: &mut Pixmap, s: &Stroke, opacity: f32, t: Transform) {
    if s.points.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(s.points[0].p.x, s.points[0].p.y);
    for w in s.points.windows(2) {
        let p0 = w[0].p;
        let p1 = w[1].p;
        let mx = (p0.x + p1.x) * 0.5;
        let my = (p0.y + p1.y) * 0.5;
        pb.quad_to(p0.x, p0.y, mx, my);
    }
    let last = s.points[s.points.len() - 1].p;
    pb.line_to(last.x, last.y);
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color(sk_color(s.color.with_alpha(s.color.a * opacity)));
    paint.anti_alias = true;
    let mut stroke = tiny_skia::Stroke::default();
    let scale = t.sx.max(0.001);
    stroke.width = (s.width * scale).max(0.3);
    stroke.line_cap = tiny_skia::LineCap::Round;
    stroke.line_join = tiny_skia::LineJoin::Round;
    pm.stroke_path(&path, &paint, &stroke, t, None);
}

fn draw_shape(
    pm: &mut Pixmap,
    sh: &rustynote_foundation::ShapeElement,
    opacity: f32,
    t: Transform,
) {
    let Some(pb) = shape_path(sh) else { return };
    let Some(path) = pb.finish() else { return };
    if let Some(fill) = sh.fill {
        let mut p = Paint::default();
        p.set_color(sk_color(fill.with_alpha(fill.a * opacity)));
        p.anti_alias = true;
        pm.fill_path(&path, &p, FillRule::Winding, t, None);
    }
    if sh.stroke_width > 0.0 {
        let mut p = Paint::default();
        p.set_color(sk_color(
            sh.stroke_color.with_alpha(sh.stroke_color.a * opacity),
        ));
        p.anti_alias = true;
        let mut st = tiny_skia::Stroke::default();
        let scale = t.sx.max(0.001);
        st.width = (sh.stroke_width * scale).max(0.3);
        st.line_cap = tiny_skia::LineCap::Round;
        st.line_join = tiny_skia::LineJoin::Round;
        pm.stroke_path(&path, &p, &st, t, None);
    }
}

/// 由 `ShapeElement` 生成路径。
pub fn shape_path(sh: &rustynote_foundation::ShapeElement) -> Option<PathBuilder> {
    let mut pb = PathBuilder::new();
    let r = sh.rect;
    let (x, y, w, h) = (r.min.x, r.min.y, r.width().max(0.01), r.height().max(0.01));
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    match sh.kind {
        ShapeKind::Rect => {
            if let Some(sr) = SkRect::from_xywh(x, y, w, h) {
                pb.push_rect(sr);
            }
        }
        ShapeKind::RoundRect => {
            let rad = if sh.corner_radius > 0.0 {
                sh.corner_radius
            } else {
                (h.min(w) * 0.15).max(4.0)
            };
            push_round_rect(&mut pb, x, y, w, h, rad);
        }
        ShapeKind::Ellipse => push_ellipse(&mut pb, cx, cy, w * 0.5, h * 0.5),
        ShapeKind::Triangle => {
            pb.move_to(cx, y);
            pb.line_to(x + w, y + h);
            pb.line_to(x, y + h);
            pb.close();
        }
        ShapeKind::RightTriangle => {
            pb.move_to(x, y);
            pb.line_to(x, y + h);
            pb.line_to(x + w, y + h);
            pb.close();
        }
        ShapeKind::Rhombus => {
            pb.move_to(cx, y);
            pb.line_to(x + w, cy);
            pb.line_to(cx, y + h);
            pb.line_to(x, cy);
            pb.close();
        }
        ShapeKind::Pentagon => push_regular_poly(&mut pb, cx, cy, w * 0.5, h * 0.5, 5),
        ShapeKind::Hexagon => push_regular_poly(&mut pb, cx, cy, w * 0.5, h * 0.5, 6),
        ShapeKind::Star => push_star(&mut pb, cx, cy, w * 0.5, h * 0.5, 5),
        ShapeKind::Heart => push_heart(&mut pb, r),
        ShapeKind::Arrow => push_arrow(&mut pb, r, false),
        ShapeKind::DoubleArrow => push_arrow(&mut pb, r, true),
        ShapeKind::Bracket => push_bracket(&mut pb, r),
        ShapeKind::Cylinder => push_cylinder(&mut pb, r),
        ShapeKind::Parallelogram => {
            let k = w * 0.22;
            pb.move_to(x + k, y);
            pb.line_to(x + w, y);
            pb.line_to(x + w - k, y + h);
            pb.line_to(x, y + h);
            pb.close();
        }
        ShapeKind::Trapezoid => {
            let k = w * 0.22;
            pb.move_to(x + k, y);
            pb.line_to(x + w - k, y);
            pb.line_to(x + w, y + h);
            pb.line_to(x, y + h);
            pb.close();
        }
        ShapeKind::Cross => {
            let t = w.min(h) * 0.3;
            let (a, b) = (cx - t * 0.5, cx + t * 0.5);
            let (c, d) = (cy - t * 0.5, cy + t * 0.5);
            pb.move_to(a, y);
            pb.line_to(b, y);
            pb.line_to(b, c);
            pb.line_to(x + w, c);
            pb.line_to(x + w, d);
            pb.line_to(b, d);
            pb.line_to(b, y + h);
            pb.line_to(a, y + h);
            pb.line_to(a, d);
            pb.line_to(x, d);
            pb.line_to(x, c);
            pb.line_to(a, c);
            pb.close();
        }
        ShapeKind::Check => {
            let t = w.min(h) * 0.18;
            pb.move_to(x, cy);
            pb.line_to(x + w * 0.36, y + h);
            pb.line_to(x + w, y);
            pb.line_to(x + w - t, y);
            pb.line_to(x + w * 0.36, y + h - t * 1.4);
            pb.line_to(x + t, cy);
            pb.close();
        }
        ShapeKind::Cloud => push_cloud(&mut pb, r),
    }
    if sh.rotation.abs() > 1e-4 {
        let path = pb.finish()?;
        let tr = Transform::from_rotate_at(sh.rotation.to_degrees(), cx, cy);
        let rotated = path.transform(tr)?;
        let mut np = PathBuilder::new();
        np.push_path(&rotated);
        Some(np)
    } else {
        Some(pb)
    }
}

fn push_round_rect(pb: &mut PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.01 {
        if let Some(sr) = SkRect::from_xywh(x, y, w, h) {
            pb.push_rect(sr);
        }
        return;
    }
    let k = 0.5522847 * r;
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
}

fn push_ellipse(pb: &mut PathBuilder, cx: f32, cy: f32, rx: f32, ry: f32) {
    let k = 0.5522847;
    pb.move_to(cx, cy - ry);
    pb.cubic_to(cx + rx * k, cy - ry, cx + rx, cy - ry * k, cx + rx, cy);
    pb.cubic_to(cx + rx, cy + ry * k, cx + rx * k, cy + ry, cx, cy + ry);
    pb.cubic_to(cx - rx * k, cy + ry, cx - rx, cy + ry * k, cx - rx, cy);
    pb.cubic_to(cx - rx, cy - ry * k, cx - rx * k, cy - ry, cx, cy - ry);
    pb.close();
}

fn push_regular_poly(pb: &mut PathBuilder, cx: f32, cy: f32, rx: f32, ry: f32, n: u32) {
    let phase = -std::f32::consts::FRAC_PI_2;
    for i in 0..n {
        let a = phase + std::f32::consts::TAU * i as f32 / n as f32;
        let x = cx + rx * a.cos();
        let y = cy + ry * a.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
}

fn push_star(pb: &mut PathBuilder, cx: f32, cy: f32, rx: f32, ry: f32, points: u32) {
    let n = points * 2;
    for i in 0..n {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * i as f32 / n as f32;
        let k = if i % 2 == 0 { 1.0 } else { 0.42 };
        let x = cx + rx * k * a.cos();
        let y = cy + ry * k * a.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
}

fn push_heart(pb: &mut PathBuilder, r: Rect) {
    let (x, y, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    pb.move_to(x + w * 0.5, y + h);
    pb.cubic_to(
        x - w * 0.12,
        y + h * 0.55,
        x + w * 0.02,
        y - h * 0.06,
        x + w * 0.5,
        y + h * 0.26,
    );
    pb.cubic_to(
        x + w * 0.98,
        y - h * 0.06,
        x + w * 1.12,
        y + h * 0.55,
        x + w * 0.5,
        y + h,
    );
    pb.close();
}

fn push_arrow(pb: &mut PathBuilder, r: Rect, both: bool) {
    let (x, y, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    let cy = y + h * 0.5;
    let head = (w * 0.28).min(h * 0.5);
    let shaft = h * 0.22;
    let tip_l = if both { x + head } else { x };
    pb.move_to(tip_l, cy - shaft);
    pb.line_to(x + w - head, cy - shaft);
    pb.line_to(x + w - head, y);
    pb.line_to(x + w, cy);
    pb.line_to(x + w - head, y + h);
    pb.line_to(x + w - head, cy + shaft);
    pb.line_to(tip_l, cy + shaft);
    if both {
        pb.line_to(x + head, cy + shaft);
        pb.line_to(x + head, y + h);
        pb.line_to(x, cy);
        pb.line_to(x + head, y);
        pb.line_to(x + head, cy - shaft);
    }
    pb.close();
}

fn push_bracket(pb: &mut PathBuilder, r: Rect) {
    let (x, y, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    let t = (w * 0.12).min(h * 0.2).max(1.0);
    for x0 in [x, x + w - t] {
        pb.move_to(x0, y);
        pb.line_to(x0 + t, y);
        pb.line_to(x0 + t, y + h);
        pb.line_to(x0, y + h);
        pb.line_to(x0, y + h - t);
        pb.line_to(x0 + t, y + h - t);
        pb.line_to(x0 + t, y + t);
        pb.line_to(x0, y + t);
        pb.close();
    }
}

fn push_cylinder(pb: &mut PathBuilder, r: Rect) {
    let (x, y, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    let ry = (h * 0.14).min(w * 0.4);
    let k = 0.5522847 * ry;
    pb.move_to(x, y + ry);
    pb.cubic_to(x, y + ry - k, x + w * 0.5 - k * 0.6, y, x + w * 0.5, y);
    pb.cubic_to(x + w * 0.5 + k * 0.6, y, x + w, y + ry - k, x + w, y + ry);
    pb.line_to(x + w, y + h - ry);
    pb.cubic_to(
        x + w,
        y + h - ry + k,
        x + w * 0.5 + k * 0.6,
        y + h,
        x + w * 0.5,
        y + h,
    );
    pb.cubic_to(
        x + w * 0.5 - k * 0.6,
        y + h,
        x,
        y + h - ry + k,
        x,
        y + h - ry,
    );
    pb.close();
}

fn push_cloud(pb: &mut PathBuilder, r: Rect) {
    let (x, y, w, h) = (r.min.x, r.min.y, r.width(), r.height());
    for (cx, cy, rad) in [
        (x + w * 0.28, y + h * 0.62, h * 0.26),
        (x + w * 0.44, y + h * 0.40, h * 0.32),
        (x + w * 0.64, y + h * 0.50, h * 0.28),
        (x + w * 0.76, y + h * 0.68, h * 0.22),
    ] {
        push_ellipse(pb, cx, cy, rad, rad * 0.92);
    }
    if let Some(sr) = SkRect::from_xywh(x + w * 0.18, y + h * 0.62, w * 0.62, h * 0.26) {
        pb.push_rect(sr);
    }
}

/// CPU 导出时的文字：不做字形光栅化（代价过高），按行铺出占位块，
/// 保证位置与行高正确；矢量文字导出由渲染层的 GPU 路径承担。
fn draw_text(pm: &mut Pixmap, tx: &rustynote_foundation::TextElement, opacity: f32) {
    let lines: Vec<&str> = if tx.wrap_width > 0.0 {
        tx.text.lines().collect()
    } else {
        vec![tx.text.as_str()]
    };
    let lh = tx.style.size * tx.style.line_spacing.max(1.0);
    let mut pb = PathBuilder::new();
    let mut y = tx.origin.y;
    for line in lines {
        let mut w = (line.chars().count() as f32) * tx.style.size * 0.58;
        if tx.wrap_width > 0.0 {
            w = w.min(tx.wrap_width);
        }
        if let Some(sr) = SkRect::from_xywh(tx.origin.x, y, w.max(1.0), tx.style.size * 0.92) {
            pb.push_rect(sr);
        }
        y += lh;
    }
    fill_path(
        pm,
        pb,
        tx.style.color.with_alpha(tx.style.color.a * opacity * 0.85),
    );
}

/// 生成页面缩略图。
pub fn page_thumbnail<F>(page: &Page, max_edge: u32, asset: F) -> Result<Bitmap>
where
    F: FnMut(&str) -> Option<Bitmap>,
{
    let long = page.size.width.max(page.size.height).max(1.0);
    // 直接按目标长边反推缩放，避免浮点误差把长边推出 max_edge
    let scale = (max_edge as f32 / long).clamp(0.001, 4.0);
    let opts = ExportOptions {
        scale,
        crop_content: false,
        padding: 0.0,
        background: true,
        transparent_bg: false,
        respect_locked: false,
    };
    let mut b = render_page_cpu(page, &opts, asset)?;
    if b.width > max_edge || b.height > max_edge {
        let k = max_edge as f32 / b.width.max(b.height) as f32;
        b = b.scale_to(
            ((b.width as f32 * k).round() as u32).max(1),
            ((b.height as f32 * k).round() as u32).max(1),
        );
    }
    Ok(b)
}

/// 把多页纵向拼成一张长图。
pub fn render_all_pages_cpu<F>(pages: &[Page], opts: &ExportOptions, mut asset: F) -> Result<Bitmap>
where
    F: FnMut(&str) -> Option<Bitmap>,
{
    if pages.is_empty() {
        return Err(SceneError::BadFile("no pages".into()));
    }
    let mut imgs = Vec::with_capacity(pages.len());
    for p in pages {
        imgs.push(render_page_cpu(p, opts, &mut asset)?);
    }
    let w = imgs.iter().map(|i| i.width).max().unwrap_or(1);
    let h: u32 = imgs.iter().map(|i| i.height).sum();
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut oy = 0u32;
    for im in &imgs {
        for y in 0..im.height {
            let dst = ((oy + y) as usize * w as usize) * 4;
            let src = (y as usize * im.width as usize) * 4;
            let n = (im.width as usize) * 4;
            out[dst..dst + n].copy_from_slice(&im.rgba[src..src + n]);
        }
        oy += im.height;
    }
    Bitmap::new(w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::{Element, ElementBody, Page, Point, ShapeElement, StrokePt};

    fn page_with_stroke() -> Page {
        let mut p = Page::new("t").with_size(200.0, 100.0);
        p.elements.push(Element::new(
            ElementBody::Stroke(Stroke {
                points: vec![
                    StrokePt::new(Point::new(10.0, 10.0), 0.5),
                    StrokePt::new(Point::new(190.0, 90.0), 0.5),
                ],
                width: 6.0,
                color: Rgba::from_hex(0xE02020),
                highlighter: false,
            }),
            1,
        ));
        p
    }

    #[test]
    fn render_page_sizes() {
        let p = page_with_stroke();
        let b = render_page_cpu(
            &p,
            &ExportOptions {
                scale: 1.0,
                ..Default::default()
            },
            |_| None,
        )
        .unwrap();
        assert_eq!((b.width, b.height), (200, 100));
        let b2 = render_page_cpu(
            &p,
            &ExportOptions {
                scale: 2.0,
                ..Default::default()
            },
            |_| None,
        )
        .unwrap();
        assert_eq!((b2.width, b2.height), (400, 200));
    }

    #[test]
    fn render_marks_pixels() {
        let p = page_with_stroke();
        let b = render_page_cpu(
            &p,
            &ExportOptions {
                scale: 1.0,
                ..Default::default()
            },
            |_| None,
        )
        .unwrap();
        let reddish = b
            .rgba
            .chunks_exact(4)
            .filter(|px| px[0] > 120 && px[1] < 200)
            .count();
        assert!(reddish > 50, "reddish={reddish}");
    }

    #[test]
    fn transparent_bg_zero_alpha_corners() {
        let p = Page::new("t").with_size(50.0, 50.0);
        let opts = ExportOptions {
            scale: 1.0,
            transparent_bg: true,
            background: false,
            ..Default::default()
        };
        let b = render_page_cpu(&p, &opts, |_| None).unwrap();
        assert_eq!(b.rgba[3], 0);
    }

    #[test]
    fn crop_content_shrinks_output() {
        let mut p = Page::new("t").with_size(1000.0, 1000.0);
        p.elements.push(Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Rect,
                rect: Rect::new(100.0, 100.0, 50.0, 50.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 2.0,
                fill: None,
                rotation: 0.0,
                corner_radius: 0.0,
            }),
            1,
        ));
        let opts = ExportOptions {
            scale: 1.0,
            crop_content: true,
            padding: 10.0,
            ..Default::default()
        };
        let b = render_page_cpu(&p, &opts, |_| None).unwrap();
        assert_eq!((b.width, b.height), (70, 70));
    }

    #[test]
    fn all_shape_kinds_render_without_panic() {
        for k in ShapeKind::ALL {
            let mut p = Page::new("s").with_size(60.0, 60.0);
            p.elements.push(Element::new(
                ElementBody::Shape(ShapeElement {
                    kind: k,
                    rect: Rect::new(5.0, 5.0, 50.0, 50.0),
                    stroke_color: Rgba::BLACK,
                    stroke_width: 2.0,
                    fill: Some(Rgba::from_hex(0x1E7BE0)),
                    rotation: 0.3,
                    corner_radius: 6.0,
                }),
                1,
            ));
            let r = render_page_cpu(
                &p,
                &ExportOptions {
                    scale: 1.0,
                    ..Default::default()
                },
                |_| None,
            );
            assert!(r.is_ok(), "shape {k:?} failed: {:?}", r.err());
        }
    }

    #[test]
    fn all_background_styles_render() {
        for style in BackgroundStyle::ALL {
            let mut p = Page::new("b").with_size(160.0, 120.0);
            p.background_style = style;
            let r = render_page_cpu(
                &p,
                &ExportOptions {
                    scale: 1.0,
                    background: true,
                    ..Default::default()
                },
                |_| None,
            );
            assert!(r.is_ok(), "bg {style:?} failed");
        }
    }

    #[test]
    fn thumbnail_respects_max_edge() {
        let p = page_with_stroke();
        let t = page_thumbnail(&p, 64, |_| None).unwrap();
        assert!(t.width <= 64 && t.height <= 64);
        assert_eq!((t.width, t.height), (64, 32));
    }

    #[test]
    fn all_pages_stacked() {
        let a = page_with_stroke();
        let b = page_with_stroke();
        let out = render_all_pages_cpu(
            &[a, b],
            &ExportOptions {
                scale: 1.0,
                ..Default::default()
            },
            |_| None,
        )
        .unwrap();
        assert_eq!(out.height, 200);
        assert_eq!(out.width, 200);
    }

    #[test]
    fn missing_asset_is_skipped_not_panic() {
        let mut p = Page::new("i").with_size(80.0, 80.0);
        p.elements.push(Element::new(
            ElementBody::Image(rustynote_foundation::ImageElement {
                asset: "nothere.png".into(),
                rect: Rect::new(0.0, 0.0, 80.0, 80.0),
                flip_h: false,
                flip_v: false,
                corner_radius: 0.0,
                pixel_size: rustynote_foundation::Size::new(10.0, 10.0),
            }),
            1,
        ));
        assert!(render_page_cpu(
            &p,
            &ExportOptions {
                scale: 1.0,
                ..Default::default()
            },
            |_| None
        )
        .is_ok());
    }

    #[test]
    fn image_asset_is_drawn() {
        let mut p = Page::new("i").with_size(20.0, 20.0);
        p.elements.push(Element::new(
            ElementBody::Image(rustynote_foundation::ImageElement {
                asset: "a.png".into(),
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                flip_h: false,
                flip_v: false,
                corner_radius: 0.0,
                pixel_size: rustynote_foundation::Size::new(2.0, 2.0),
            }),
            1,
        ));
        let img = Bitmap {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
            ],
        };
        let b = render_page_cpu(
            &p,
            &ExportOptions {
                scale: 1.0,
                ..Default::default()
            },
            |k| {
                if k == "a.png" {
                    Some(img.clone())
                } else {
                    None
                }
            },
        )
        .unwrap();
        assert!(b.rgba.chunks_exact(4).any(|px| px[0] > 200 && px[1] < 50));
    }

    #[test]
    fn unpremultiply_correct() {
        let data = vec![128u8, 0, 0, 128];
        let out = unpremultiply(&data);
        assert_eq!(out[0], 255);
        assert_eq!(out[3], 128);
    }

    #[test]
    fn locked_elements_skipped_when_requested() {
        let mut p = Page::new("l").with_size(40.0, 40.0);
        let mut e = Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Rect,
                rect: Rect::new(0.0, 0.0, 40.0, 40.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 2.0,
                fill: Some(Rgba::from_hex(0x0000FF)),
                rotation: 0.0,
                corner_radius: 0.0,
            }),
            1,
        );
        e.meta.locked = true;
        p.elements.push(e);
        let with = render_page_cpu(
            &p,
            &ExportOptions {
                scale: 1.0,
                respect_locked: false,
                ..Default::default()
            },
            |_| None,
        )
        .unwrap();
        let without = render_page_cpu(
            &p,
            &ExportOptions {
                scale: 1.0,
                respect_locked: true,
                ..Default::default()
            },
            |_| None,
        )
        .unwrap();
        let blue_count = |b: &Bitmap| {
            b.rgba
                .chunks_exact(4)
                .filter(|px| px[2] > 200 && px[0] < 50)
                .count()
        };
        assert!(blue_count(&with) > 0);
        assert_eq!(blue_count(&without), 0);
    }
}
