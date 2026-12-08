//! 软渲染回退：用 tiny-skia 在 CPU 上画同一套内容（导出 PNG / PDF 用，不依赖 GPU）。
//!
//! 几何公式与 GPU 路径共用（`mesh` / `shape` / `bg`），保证「导出 == 屏幕」。
//! 文字按最终像素尺寸重新排版与栅格化，因此导出比屏幕更清晰。

use crate::api::{AssetProvider, RGBAImage, RenderOptions};
use crate::err::{clampf, RenderError};
use crate::gpu::Renderer;
use crate::mesh;
use crate::text;
use rustynote_foundation::{Element, ElementBody, Page, Point, Rect, Rgba};
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Shader,
    Stroke as TsStroke, Transform,
};

/// 导出位图的单边最大像素（防爆内存）。
const MAX_SIDE: u32 = 8192;

impl Renderer {
    /// 用内置软渲染器把一页渲染成位图（导出 PNG / PDF 用，不依赖 GPU）。
    ///
    /// `scale` 为世界像素 → 位图像素的倍率；输出的 `opts.background` 不参与合成
    /// （导出的是页面本身，画布底色只用于屏幕显示）。
    pub fn render_page_offscreen(
        page: &Page,
        scale: f32,
        opts: &RenderOptions,
        assets: &dyn AssetProvider,
    ) -> Result<RGBAImage, RenderError> {
        let scale = clampf(scale, 0.05, 16.0);
        let w = (page.size.width * scale).ceil().max(1.0) as u32;
        let h = (page.size.height * scale).ceil().max(1.0) as u32;
        if w > MAX_SIDE || h > MAX_SIDE {
            return Err(RenderError::Offscreen(format!("导出尺寸过大：{w}x{h}")));
        }
        let mut pm = Pixmap::new(w, h)
            .ok_or_else(|| RenderError::Offscreen(format!("分配 {w}x{h} 位图失败")))?;
        pm.fill(color(page.background));
        let pr = Rect::new(0.0, 0.0, page.size.width, page.size.height);
        // 背景样式
        let bg = crate::bg::build(page.background_style, pr, page.background);
        for l in &bg.lines {
            seg(&mut pm, l.a, l.b, (l.w * scale).max(0.6), l.color, scale);
        }
        for d in &bg.dots {
            disc(&mut pm, d.c, (d.r * scale).max(0.6), d.color, scale);
        }
        if opts.show_grid {
            let line = page.background.contrasting().with_alpha(0.10);
            let mut y = 0.0;
            while y <= page.size.height {
                seg(
                    &mut pm,
                    Point::new(0.0, y),
                    Point::new(page.size.width, y),
                    1.0,
                    line,
                    scale,
                );
                y += 100.0;
            }
            let mut x = 0.0;
            while x <= page.size.width {
                seg(
                    &mut pm,
                    Point::new(x, 0.0),
                    Point::new(x, page.size.height),
                    1.0,
                    line,
                    scale,
                );
                x += 100.0;
            }
        }
        // 元素（按 z 排序）
        let mut leaves: Vec<&Element> = Vec::new();
        for e in &page.elements {
            flatten(e, &mut leaves);
        }
        leaves.sort_by_key(|a| a.meta.z);
        let mut fonts = text::lock();
        for e in leaves {
            draw_element(&mut pm, e, scale, assets, &mut fonts);
        }
        Ok(unpremultiply(&pm))
    }
}

/// 摊平元素树。
fn flatten<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    match &e.body {
        ElementBody::Group(g) => {
            for c in &g.children {
                flatten(c, out);
            }
        }
        _ => out.push(e),
    }
}

/// 世界坐标 → 设备坐标。
fn dp(p: Point, scale: f32) -> (f32, f32) {
    (p.x * scale, p.y * scale)
}

fn color(c: Rgba) -> Color {
    Color::from_rgba(c.r, c.g, c.b, c.a).unwrap_or(Color::TRANSPARENT)
}

fn paint(c: Rgba) -> Paint<'static> {
    Paint {
        shader: Shader::SolidColor(color(c)),
        blend_mode: BlendMode::SourceOver,
        anti_alias: true,
        force_hq_pipeline: false,
    }
}

/// 世界坐标线段。
fn seg(pm: &mut Pixmap, a: Point, b: Point, width: f32, c: Rgba, scale: f32) {
    let mut pb = PathBuilder::new();
    let (ax, ay) = dp(a, scale);
    let (bx, by) = dp(b, scale);
    pb.move_to(ax, ay);
    pb.line_to(bx, by);
    if let Some(path) = pb.finish() {
        let st = TsStroke {
            width,
            miter_limit: 4.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            dash: None,
        };
        pm.stroke_path(&path, &paint(c), &st, Transform::identity(), None);
    }
}

/// 世界坐标圆点。
fn disc(pm: &mut Pixmap, c: Point, r: f32, col: Rgba, scale: f32) {
    let (cx, cy) = dp(c, scale);
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, r);
    if let Some(path) = pb.finish() {
        pm.fill_path(
            &path,
            &paint(col),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// 多边形填充（世界坐标，可选绕中心旋转）。
fn poly(pm: &mut Pixmap, pts: &[Point], scale: f32, c: Rgba, rotation: Option<(Point, f32)>) {
    if pts.len() < 3 {
        return;
    }
    let mut pb = PathBuilder::new();
    for (i, p) in pts.iter().enumerate() {
        let p = match rotation {
            Some((ctr, rot)) => crate::gpu::rot_pt(*p, ctr, rot.sin(), rot.cos()),
            None => *p,
        };
        let (x, y) = dp(p, scale);
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        pm.fill_path(
            &path,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// 折线描边（世界坐标）。
fn polyline(
    pm: &mut Pixmap,
    pts: &[Point],
    closed: bool,
    width: f32,
    c: Rgba,
    scale: f32,
    rotation: Option<(Point, f32)>,
) {
    if pts.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    for (i, p) in pts.iter().enumerate() {
        let p = match rotation {
            Some((ctr, rot)) => crate::gpu::rot_pt(*p, ctr, rot.sin(), rot.cos()),
            None => *p,
        };
        let (x, y) = dp(p, scale);
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    if closed {
        pb.close();
    }
    if let Some(path) = pb.finish() {
        let st = TsStroke {
            width,
            miter_limit: 4.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash: None,
        };
        pm.stroke_path(&path, &paint(c), &st, Transform::identity(), None);
    }
}

/// 画一个元素。
fn draw_element(
    pm: &mut Pixmap,
    e: &Element,
    scale: f32,
    assets: &dyn AssetProvider,
    fonts: &mut text::Fonts,
) {
    let op = e.meta.opacity;
    match &e.body {
        ElementBody::Stroke(s) => {
            let outline = mesh::ribbon_outline(&s.points, s.width);
            poly(
                pm,
                &outline,
                scale,
                s.color.with_alpha(s.color.a * op),
                None,
            );
        }
        ElementBody::Shape(s) => {
            let rot = if s.rotation.abs() > 1e-6 {
                Some((s.rect.center(), s.rotation))
            } else {
                None
            };
            let g = crate::shape::build(s.kind, s.rect, s.corner_radius);
            if let Some(f) = s.fill {
                for p in &g.fill {
                    poly(pm, p, scale, f.with_alpha(f.a * op), rot);
                }
            }
            let sc = s.stroke_color.with_alpha(s.stroke_color.a * op);
            for p in &g.stroke {
                polyline(
                    pm,
                    &p.pts,
                    p.closed,
                    (s.stroke_width * scale).max(0.5),
                    sc,
                    scale,
                    rot,
                );
            }
        }
        ElementBody::Text(t) => {
            if t.text.is_empty() {
                return;
            }
            let d = crate::api::FontDesc {
                family: t.style.family.clone(),
                size: t.style.size * scale,
                bold: t.style.bold,
                italic: t.style.italic,
            };
            let origin = Point::new(t.origin.x * scale, t.origin.y * scale);
            let wrap = if t.wrap_width > 0.5 {
                t.wrap_width * scale
            } else {
                0.0
            };
            let (m, placed, under) = fonts.layout(&t.text, &d, wrap, t.style.align, origin);
            let base = t.style.color.with_alpha(t.style.color.a * op);
            for p in placed {
                let slot = match fonts.slot(p.key) {
                    Some(s) => s,
                    None => continue,
                };
                if slot.w == 0 || slot.h == 0 {
                    continue;
                }
                let x0 = (p.x + slot.bx as f32).round() as i32;
                let y0 = (p.y - slot.by as f32).round() as i32;
                let (r, g, b) = if p.color_glyph {
                    (255.0, 255.0, 255.0)
                } else {
                    (base.r * 255.0, base.g * 255.0, base.b * 255.0)
                };
                for gy in 0..slot.h as i32 {
                    for gx in 0..slot.w as i32 {
                        let cov = slot.coverage(gx as u32, gy as u32);
                        if cov == 0 {
                            continue;
                        }
                        let (rr, gg, bb) = if p.color_glyph {
                            let px = slot.rgba(gx as u32, gy as u32);
                            (px[0] as f32, px[1] as f32, px[2] as f32)
                        } else {
                            (r, g, b)
                        };
                        let a = cov as f32 / 255.0 * base.a;
                        blend(pm, x0 + gx, y0 + gy, rr, gg, bb, a);
                    }
                }
            }
            if t.style.underline {
                let w = (t.style.size * scale * 0.06).max(0.5) * 0.5;
                for (a, b) in under {
                    let (ax, ay) = dp(a, scale);
                    let (bx, by) = dp(b, scale);
                    ker(pm, ax, ay, bx, by, w, base);
                }
            }
            let _ = m;
        }
        ElementBody::Image(img) => {
            let src = match assets.image(&img.asset) {
                Some(s) => s,
                None => {
                    let c = Rgba::from_hex(0x9B9B9B).with_alpha(op);
                    poly(pm, &rect_pts(img.rect), scale, c, None);
                    return;
                }
            };
            blit_image(pm, &src, img, scale, op);
        }
        ElementBody::Media(m) => {
            let c = Rgba::from_hex(0x2E5B3A).with_alpha(op);
            poly(pm, &rect_pts(m.rect), scale, c, None);
            let ctr = m.rect.center();
            let s = (m.rect.width().min(m.rect.height()) * 0.12).max(6.0);
            poly(
                pm,
                &[
                    Point::new(ctr.x - s * 0.5, ctr.y - s),
                    Point::new(ctr.x + s, ctr.y),
                    Point::new(ctr.x - s * 0.5, ctr.y + s),
                ],
                scale,
                Rgba::WHITE.with_alpha(op),
                None,
            );
        }
        ElementBody::Group(_) => {}
    }
}

fn rect_pts(r: Rect) -> Vec<Point> {
    vec![
        r.min,
        Point::new(r.max.x, r.min.y),
        r.max,
        Point::new(r.min.x, r.max.y),
    ]
}

/// 一条粗线（下划线用）。
fn ker(pm: &mut Pixmap, ax: f32, ay: f32, bx: f32, by: f32, w: f32, c: Rgba) {
    let mut pb = PathBuilder::new();
    pb.move_to(ax, ay);
    pb.line_to(bx, by);
    if let Some(path) = pb.finish() {
        let st = TsStroke {
            width: w,
            miter_limit: 4.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            dash: None,
        };
        pm.stroke_path(&path, &paint(c), &st, Transform::identity(), None);
    }
}

/// 图片合成：翻转 + 面积平均降采样 + 圆角遮罩。
fn blit_image(
    pm: &mut Pixmap,
    src: &RGBAImage,
    img: &rustynote_foundation::ImageElement,
    scale: f32,
    op: f32,
) {
    let (pw, ph) = (pm.width(), pm.height());
    let r = img.rect;
    let x0 = (r.min.x * scale).floor().max(0.0) as i32;
    let y0 = (r.min.y * scale).floor().max(0.0) as i32;
    let x1 = ((r.max.x * scale).ceil() as i32).min(pw as i32);
    let y1 = ((r.max.y * scale).ceil() as i32).min(ph as i32);
    if x1 <= x0 || y1 <= y0 || src.width == 0 || src.height == 0 {
        return;
    }
    let dw = (r.width() * scale).max(1.0);
    let dh = (r.height() * scale).max(1.0);
    let rad = img.corner_radius * scale;
    let sx_step = src.width as f32 / dw;
    let sy_step = src.height as f32 / dh;
    let (sw, sh) = (src.width as f32, src.height as f32);
    for y in y0..y1 {
        for x in x0..x1 {
            let u = (x as f32 + 0.5 - r.min.x * scale) / dw;
            let v = (y as f32 + 0.5 - r.min.y * scale) / dh;
            let u = if img.flip_h { 1.0 - u } else { u };
            let v = if img.flip_v { 1.0 - v } else { v };
            if u < 0.0 || u > 1.0 || v < 0.0 || v > 1.0 {
                continue;
            }
            // 圆角遮罩（设备像素空间）
            if rad > 0.5 {
                let px = (x as f32 + 0.5 - r.min.x * scale) - dw * 0.5;
                let py = (y as f32 + 0.5 - r.min.y * scale) - dh * 0.5;
                let rr = rad.min(dw.min(dh) * 0.5);
                let qx = px.abs() - (dw * 0.5 - rr);
                let qy = py.abs() - (dh * 0.5 - rr);
                let d = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - rr;
                if d > 0.5 {
                    continue;
                }
                if d > -0.5 {
                    // 边缘 1px 抗锯齿
                    let a = (0.5 - d).clamp(0.0, 1.0);
                    let c = sample(src, u * sw, v * sh, sx_step, sy_step);
                    blend(
                        pm,
                        x,
                        y,
                        c[0] as f32,
                        c[1] as f32,
                        c[2] as f32,
                        c[3] as f32 / 255.0 * op * a,
                    );
                    continue;
                }
            }
            let c = sample(src, u * sw, v * sh, sx_step, sy_step);
            blend(
                pm,
                x,
                y,
                c[0] as f32,
                c[1] as f32,
                c[2] as f32,
                c[3] as f32 / 255.0 * op,
            );
        }
    }
}

/// 采样源位图：足迹大于 1.5px 时面积平均，否则双线性。
fn sample(src: &RGBAImage, sx: f32, sy: f32, step_x: f32, step_y: f32) -> [u8; 4] {
    if step_x > 1.5 || step_y > 1.5 {
        let nx = (step_x.min(8.0).ceil() as i32).max(1);
        let ny = (step_y.min(8.0).ceil() as i32).max(1);
        let mut acc = [0u32; 4];
        let mut n = 0u32;
        for j in 0..ny {
            for i in 0..nx {
                let px = sx - step_x * 0.5 + (i as f32 + 0.5) * step_x / nx as f32;
                let py = sy - step_y * 0.5 + (j as f32 + 0.5) * step_y / ny as f32;
                let c = bilinear(src, px, py);
                for k in 0..4 {
                    acc[k] += c[k] as u32;
                }
                n += 1;
            }
        }
        let n = n.max(1);
        return [
            (acc[0] / n) as u8,
            (acc[1] / n) as u8,
            (acc[2] / n) as u8,
            (acc[3] / n) as u8,
        ];
    }
    bilinear(src, sx - 0.5, sy - 0.5)
}

fn bilinear(src: &RGBAImage, x: f32, y: f32) -> [u8; 4] {
    let (w, h) = (src.width as i32, src.height as i32);
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let mut out = [0u8; 4];
    for k in 0..4 {
        let p = |xx: i32, yy: i32| src.pixels[((yy * w + xx) * 4 + k as i32) as usize] as f32;
        let top = p(x0, y0) + (p(x1, y0) - p(x0, y0)) * fx;
        let bot = p(x0, y1) + (p(x1, y1) - p(x0, y1)) * fx;
        out[k] = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// 直通 alpha 混合写入（目标为预乘 RGBA8）。
fn blend(pm: &mut Pixmap, x: i32, y: i32, r: f32, g: f32, b: f32, a: f32) {
    if a <= 0.0 {
        return;
    }
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    if x < 0 || y < 0 || x >= w || y >= h {
        return;
    }
    let a = a.clamp(0.0, 1.0);
    let pw = pm.width();
    let data = pm.data_mut();
    let o = ((y as u32 * pw + x as u32) * 4) as usize;
    let inv = 1.0 - a;
    let sr = r * a / 255.0;
    let sg = g * a / 255.0;
    let sb = b * a / 255.0;
    let d = [
        data[o] as f32 / 255.0,
        data[o + 1] as f32 / 255.0,
        data[o + 2] as f32 / 255.0,
        data[o + 3] as f32 / 255.0,
    ];
    let out = [
        sr + d[0] * inv,
        sg + d[1] * inv,
        sb + d[2] * inv,
        a + d[3] * inv,
    ];
    for k in 0..4 {
        data[o + k] = (out[k].clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}

/// 预乘 → 直通 alpha。
fn unpremultiply(pm: &Pixmap) -> RGBAImage {
    let (w, h) = (pm.width(), pm.height());
    let src = pm.data();
    let mut out = vec![0u8; (w * h * 4) as usize];
    for i in 0..(w * h) as usize {
        let o = i * 4;
        let a = src[o + 3] as u32;
        if a == 0 {
            continue;
        }
        for k in 0..3 {
            let v = src[o + k] as u32 * 255 / a;
            out[o + k] = v.min(255) as u8;
        }
        out[o + 3] = a as u8;
    }
    RGBAImage {
        width: w,
        height: h,
        pixels: out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::NoAssets;
    use rustynote_foundation::{
        BackgroundStyle, ElementMeta, ShapeElement, ShapeKind, Stroke, StrokePt, TextStyle,
    };

    fn page_with(elements: Vec<Element>) -> Page {
        let mut p = Page::new("t");
        p.background = Rgba::WHITE;
        p.elements = elements;
        p
    }

    #[test]
    fn offscreen_fills_page_background() {
        let p = page_with(vec![]);
        let img = Renderer::render_page_offscreen(&p, 0.25, &RenderOptions::default(), &NoAssets)
            .unwrap();
        assert_eq!(img.width, 400);
        assert_eq!(img.height, 225);
        let c = img.pixel(10, 10);
        assert!(c.r > 0.99 && c.g > 0.99 && c.b > 0.99 && c.a > 0.99);
    }

    #[test]
    fn offscreen_draws_shape_on_top() {
        let mut p = page_with(vec![]);
        p.elements.push(Element {
            meta: ElementMeta::new(1),
            body: ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Rect,
                rect: Rect::new(100.0, 100.0, 200.0, 100.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 4.0,
                fill: Some(Rgba::from_hex(0xE02020)),
                rotation: 0.0,
                corner_radius: 0.0,
            }),
        });
        let img =
            Renderer::render_page_offscreen(&p, 0.5, &RenderOptions::default(), &NoAssets).unwrap();
        // 世界 (100,100)-(300,200) → 设备 (50,50)-(150,100)
        let inside = img.pixel(100, 75);
        assert!(inside.r > 0.7 && inside.g < 0.35, "inside = {:?}", inside);
        let outside = img.pixel(10, 10);
        assert!(outside.r > 0.9 && outside.g > 0.9);
    }

    #[test]
    fn offscreen_draws_stroke() {
        let mut p = page_with(vec![]);
        p.elements.push(Element::new(
            ElementBody::Stroke(Stroke {
                points: vec![
                    StrokePt::new(Point::new(100.0, 100.0), 0.5),
                    StrokePt::new(Point::new(300.0, 100.0), 0.5),
                ],
                width: 20.0,
                color: Rgba::from_hex(0x1E7BE0),
                highlighter: false,
            }),
            1,
        ));
        let img =
            Renderer::render_page_offscreen(&p, 0.5, &RenderOptions::default(), &NoAssets).unwrap();
        let on = img.pixel(100, 50);
        assert!(on.b > 0.6 && on.r < 0.4, "笔画上 = {:?}", on);
        let off = img.pixel(100, 80);
        assert!(off.r > 0.9);
    }

    #[test]
    fn offscreen_background_style_lines() {
        let mut p = page_with(vec![]);
        p.background_style = BackgroundStyle::Ruled;
        let img = Renderer::render_page_offscreen(&p, 0.25, &RenderOptions::default(), &NoAssets)
            .unwrap();
        let c = img.pixel(5, 12); // 第 1 条横线 y=48*0.25=12
        assert!(c.r < 1.0, "横线处应非纯白: {:?}", c);
    }

    #[test]
    fn offscreen_draws_text() {
        let mut p = page_with(vec![]);
        p.elements.push(Element::new(
            ElementBody::Text(rustynote_foundation::TextElement {
                text: "Rusty".into(),
                origin: Point::new(100.0, 100.0),
                wrap_width: 0.0,
                style: TextStyle {
                    size: 48.0,
                    color: Rgba::BLACK,
                    ..Default::default()
                },
                measured: Rect::ZERO,
            }),
            1,
        ));
        let img =
            Renderer::render_page_offscreen(&p, 0.5, &RenderOptions::default(), &NoAssets).unwrap();
        let dark = img.pixels.chunks_exact(4).filter(|px| px[0] < 128).count();
        assert!(dark > 20, "应有文字像素，实际 {dark}");
    }

    #[test]
    fn offscreen_rejects_huge_scale() {
        let p = page_with(vec![]);
        assert!(
            Renderer::render_page_offscreen(&p, 16.0, &RenderOptions::default(), &NoAssets)
                .is_err()
        );
    }
}
