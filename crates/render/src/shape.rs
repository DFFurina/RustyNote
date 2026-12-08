//! 图形元素几何：19 种 `ShapeKind` 的轮廓生成、自适应细分、三角化。

use crate::api::rot_pt;
use crate::mesh::{arc_segments, QuadBatch};
use rustynote_foundation::{Point, Rect, ShapeKind};
use std::f32::consts::PI;

/// 描边宽度按世界坐标缩放的容差（世界像素）。
const TOL: f32 = 0.22;

/// 一条描边路径。
#[derive(Debug, Clone, PartialEq)]
pub struct PathPart {
    pub pts: Vec<Point>,
    pub closed: bool,
}

/// 图形几何：可填充多边形 + 描边路径（均在世界坐标、未旋转）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapeGeom {
    pub fill: Vec<Vec<Point>>,
    pub stroke: Vec<PathPart>,
}

impl ShapeGeom {
    fn push_fill(&mut self, pts: Vec<Point>) {
        if pts.len() >= 3 {
            self.fill.push(pts);
        }
    }

    fn push_path(&mut self, pts: Vec<Point>, closed: bool) {
        if pts.len() >= 2 {
            self.stroke.push(PathPart { pts, closed });
        }
    }
}

/// 椭圆 / 圆弧采样。
pub fn arc_pts(c: Point, rx: f32, ry: f32, a0: f32, a1: f32) -> Vec<Point> {
    let seg = arc_segments(rx.abs().max(ry.abs()), TOL);
    let mut out = Vec::with_capacity(seg + 1);
    for i in 0..=seg {
        let t = i as f32 / seg as f32;
        let a = a0 + (a1 - a0) * t;
        out.push(Point::new(c.x + a.cos() * rx, c.y + a.sin() * ry));
    }
    out
}

/// 正多边形顶点。
pub fn regular_pts(c: Point, rx: f32, ry: f32, n: usize, start: f32) -> Vec<Point> {
    (0..n)
        .map(|i| {
            let a = start + i as f32 / n as f32 * 2.0 * PI;
            Point::new(c.x + a.cos() * rx, c.y + a.sin() * ry)
        })
        .collect()
}

/// 生成图形几何。
pub fn build(kind: ShapeKind, r: Rect, corner_radius: f32) -> ShapeGeom {
    let mut g = ShapeGeom::default();
    let w = r.width();
    let h = r.height();
    if w <= 0.0 || h <= 0.0 {
        return g;
    }
    let c = r.center();
    let (l, t, rr, b) = (r.min.x, r.min.y, r.max.x, r.max.y);
    match kind {
        ShapeKind::Rect => {
            let q = vec![
                Point::new(l, t),
                Point::new(rr, t),
                Point::new(rr, b),
                Point::new(l, b),
            ];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::RoundRect => {
            let rad = corner_radius.max(0.0).min(w.min(h) * 0.5);
            let q = round_rect_pts(r, rad);
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Ellipse => {
            let q = arc_pts(c, w * 0.5, h * 0.5, 0.0, 2.0 * PI);
            g.push_fill(q[..q.len() - 1].to_vec());
            g.push_path(q, true);
        }
        ShapeKind::Triangle => {
            let q = vec![Point::new(c.x, t), Point::new(rr, b), Point::new(l, b)];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::RightTriangle => {
            let q = vec![Point::new(l, t), Point::new(l, b), Point::new(rr, b)];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Rhombus => {
            let q = vec![
                Point::new(c.x, t),
                Point::new(rr, c.y),
                Point::new(c.x, b),
                Point::new(l, c.y),
            ];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Pentagon => {
            let q = regular_pts(c, w * 0.5, h * 0.5, 5, -PI * 0.5);
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Hexagon => {
            let q = regular_pts(c, w * 0.5, h * 0.5, 6, -PI * 0.5);
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Star => {
            let mut q = Vec::with_capacity(10);
            for i in 0..10 {
                let a = -PI * 0.5 + i as f32 / 10.0 * 2.0 * PI;
                let k = if i % 2 == 0 { 1.0 } else { 0.42 };
                q.push(Point::new(
                    c.x + a.cos() * w * 0.5 * k,
                    c.y + a.sin() * h * 0.5 * k,
                ));
            }
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Heart => {
            let q = heart_pts(r);
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Arrow => {
            let q = arrow_pts(r, true, false);
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::DoubleArrow => {
            let q = arrow_pts(r, true, true);
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Bracket => {
            let gap = w * 0.12;
            g.push_path(
                vec![
                    Point::new(l + gap, t),
                    Point::new(l, t),
                    Point::new(l, b),
                    Point::new(l + gap, b),
                ],
                false,
            );
            g.push_path(
                vec![
                    Point::new(rr - gap, t),
                    Point::new(rr, t),
                    Point::new(rr, b),
                    Point::new(rr - gap, b),
                ],
                false,
            );
        }
        ShapeKind::Cylinder => {
            let ry = h * 0.12;
            let top = Point::new(c.x, t + ry);
            let bot = Point::new(c.x, b - ry);
            let mut body = vec![Point::new(l, t + ry), Point::new(l, b - ry)];
            body.extend(arc_pts(bot, w * 0.5, ry, PI, 2.0 * PI));
            body.push(Point::new(rr, t + ry));
            body.extend(arc_pts(top, w * 0.5, ry, 2.0 * PI, PI));
            g.push_fill(body.clone());
            g.push_path(body, true);
            let ell = arc_pts(top, w * 0.5, ry, 0.0, 2.0 * PI);
            g.push_fill(ell[..ell.len() - 1].to_vec());
            g.push_path(ell, true);
        }
        ShapeKind::Parallelogram => {
            let k = w * 0.22;
            let q = vec![
                Point::new(l + k, t),
                Point::new(rr, t),
                Point::new(rr - k, b),
                Point::new(l, b),
            ];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Trapezoid => {
            let k = w * 0.2;
            let q = vec![
                Point::new(l + k, t),
                Point::new(rr - k, t),
                Point::new(rr, b),
                Point::new(l, b),
            ];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Cross => {
            let (ax, ay) = (w * 0.17, h * 0.17);
            let (cx0, cx1) = (c.x - ax, c.x + ax);
            let (cy0, cy1) = (c.y - ay, c.y + ay);
            let q = vec![
                Point::new(cx0, t),
                Point::new(cx1, t),
                Point::new(cx1, cy0),
                Point::new(rr, cy0),
                Point::new(rr, cy1),
                Point::new(cx1, cy1),
                Point::new(cx1, b),
                Point::new(cx0, b),
                Point::new(cx0, cy1),
                Point::new(l, cy1),
                Point::new(l, cy0),
                Point::new(cx0, cy0),
            ];
            g.push_fill(q.clone());
            g.push_path(q, true);
        }
        ShapeKind::Check => {
            g.push_path(
                vec![
                    Point::new(l, t + h * 0.55),
                    Point::new(l + w * 0.35, b),
                    Point::new(rr, t),
                ],
                false,
            );
        }
        ShapeKind::Cloud => cloud(&mut g, r),
    }
    g
}

/// 圆角矩形轮廓（逆时针顺序，屏幕 Y 向下）。
pub fn round_rect_pts(r: Rect, rad: f32) -> Vec<Point> {
    if rad <= 0.0 {
        return vec![
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        ];
    }
    let seg = arc_segments(rad, TOL).min(24);
    let mut out = Vec::new();
    let arc = |cx: f32, cy: f32, a0: f32, a1: f32, out: &mut Vec<Point>| {
        for i in 0..=seg {
            let a = a0 + (a1 - a0) * i as f32 / seg as f32;
            out.push(Point::new(cx + a.cos() * rad, cy + a.sin() * rad));
        }
    };
    let (l, t, rr, b) = (r.min.x + rad, r.min.y + rad, r.max.x - rad, r.max.y - rad);
    arc(rr, t, -PI * 0.5, 0.0, &mut out);
    arc(rr, b, 0.0, PI * 0.5, &mut out);
    arc(l, b, PI * 0.5, PI, &mut out);
    arc(l, t, PI, PI * 1.5, &mut out);
    out
}

/// 心形参数曲线，映射到矩形内。
pub fn heart_pts(r: Rect) -> Vec<Point> {
    let n = 96;
    let mut raw = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / n as f32 * 2.0 * PI;
        let s = t.sin();
        let x = 16.0 * s * s * s;
        let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
        raw.push(Point::new(x, y));
    }
    // x ∈ [-16,16]，y ∈ [-17,12.2]
    let (x0, x1, y0, y1) = (-16.0, 16.0, -17.0, 12.2);
    raw.iter()
        .map(|p| {
            let u = (p.x - x0) / (x1 - x0);
            let v = (y1 - p.y) / (y1 - y0);
            Point::new(r.min.x + u * r.width(), r.min.y + v * r.height())
        })
        .collect()
}

/// 箭头 / 双向箭头轮廓。
pub fn arrow_pts(r: Rect, right: bool, left: bool) -> Vec<Point> {
    let (l, t, rr, b) = (r.min.x, r.min.y, r.max.x, r.max.y);
    let cy = r.center().y;
    let body = 0.30;
    let head = 0.34;
    let mut q = Vec::new();
    if left {
        q.push(Point::new(l, cy));
        q.push(Point::new(l + r.width() * head, t));
        q.push(Point::new(l + r.width() * head, t + r.height() * body));
    } else {
        q.push(Point::new(l, t + r.height() * body));
    }
    if right {
        q.push(Point::new(rr - r.width() * head, t + r.height() * body));
        q.push(Point::new(rr - r.width() * head, t));
        q.push(Point::new(rr, cy));
        q.push(Point::new(rr - r.width() * head, b));
        q.push(Point::new(rr - r.width() * head, b - r.height() * body));
    } else {
        q.push(Point::new(rr, t + r.height() * body));
        q.push(Point::new(rr, b - r.height() * body));
    }
    if left {
        q.push(Point::new(l + r.width() * head, b - r.height() * body));
        q.push(Point::new(l + r.width() * head, b));
    } else {
        q.push(Point::new(l, b - r.height() * body));
    }
    q
}

/// 云朵：三个椭圆加一个底座，外轮廓取并集边界。
fn cloud(g: &mut ShapeGeom, r: Rect) {
    let (w, h) = (r.width(), r.height());
    let mk = |cx: f32, cy: f32, rx: f32, ry: f32| {
        (
            Point::new(r.min.x + cx * w, r.min.y + cy * h),
            rx * w,
            ry * h,
        )
    };
    let ells = [
        mk(0.26, 0.62, 0.255, 0.30),
        mk(0.50, 0.46, 0.27, 0.34),
        mk(0.75, 0.63, 0.235, 0.29),
    ];
    let base = Rect::new(r.min.x + 0.10 * w, r.min.y + 0.60 * h, 0.80 * w, 0.30 * h);
    let base_pts = round_rect_pts(base, h * 0.15);

    let inside = |p: Point| -> bool {
        if base_pts_contains(&base_pts, p) {
            return true;
        }
        ells.iter().any(|&(c, rx, ry)| {
            let dx = (p.x - c.x) / rx.max(1e-3);
            let dy = (p.y - c.y) / ry.max(1e-3);
            dx * dx + dy * dy < 0.998
        })
    };

    for &(c, rx, ry) in &ells {
        let pts = arc_pts(c, rx, ry, 0.0, 2.0 * PI);
        g.push_fill(pts[..pts.len() - 1].to_vec());
    }
    g.push_fill(base_pts.clone());

    // 外轮廓：各形状边界去掉落在其它形状内部的部分，按顺序拼成开口路径。
    let mut outline: Vec<Point> = Vec::new();
    for &(c, rx, ry) in &ells {
        let pts = arc_pts(c, rx, ry, 0.0, 2.0 * PI);
        push_runs(&mut outline, &pts, true, &inside);
    }
    push_runs(&mut outline, &base_pts, true, &|p: Point| {
        ells.iter().any(|&(c, rx, ry)| {
            let dx = (p.x - c.x) / rx.max(1e-3);
            let dy = (p.y - c.y) / ry.max(1e-3);
            dx * dx + dy * dy < 0.998
        })
    });
    if outline.len() >= 3 {
        g.push_path(outline, true);
    }
}

/// 保留不落在其它形状内部的连续点段。
fn push_runs(out: &mut Vec<Point>, pts: &[Point], closed: bool, inside: &dyn Fn(Point) -> bool) {
    let n = pts.len();
    let total = if closed { n } else { n.saturating_sub(1) };
    let mut i = 0;
    while i < total {
        if inside(pts[i]) {
            i += 1;
            continue;
        }
        let mut run = vec![pts[i]];
        let mut j = i + 1;
        while j < total && !inside(pts[j]) {
            run.push(pts[j]);
            j += 1;
        }
        if run.len() >= 2 {
            out.extend(run);
        }
        i = j.max(i + 1);
    }
}

fn base_pts_contains(pts: &[Point], p: Point) -> bool {
    // 点是否在多边形内（射线法）。
    let mut inside = false;
    let n = pts.len();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if x > p.x {
                inside = !inside;
            }
        }
    }
    inside
}

/// 多边形有向面积（鞋带公式）。
pub fn signed_area(poly: &[Point]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

fn point_in_tri(p: Point, a: Point, b: Point, c: Point) -> bool {
    let d1 = b.sub(a).cross(p.sub(a));
    let d2 = c.sub(b).cross(p.sub(b));
    let d3 = a.sub(c).cross(p.sub(c));
    let neg = d1 < -1e-9 || d2 < -1e-9 || d3 < -1e-9;
    let pos = d1 > 1e-9 || d2 > 1e-9 || d3 > 1e-9;
    !(neg && pos)
}

/// 耳切三角化；失败时退化为扇形。
pub fn triangles(poly: &[Point]) -> Vec<[Point; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let mut idx: Vec<usize> = (0..n).collect();
    if signed_area(poly) < 0.0 {
        idx.reverse();
    }
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0usize;
    while idx.len() > 3 && guard < n * n + 16 {
        guard += 1;
        let mut clipped = false;
        for i in 0..idx.len() {
            let i0 = idx[(i + idx.len() - 1) % idx.len()];
            let i1 = idx[i];
            let i2 = idx[(i + 1) % idx.len()];
            let (a, b, c) = (poly[i0], poly[i1], poly[i2]);
            if b.sub(a).cross(c.sub(b)) <= 1e-9 {
                continue;
            }
            let mut ok = true;
            for &j in &idx {
                if j == i0 || j == i1 || j == i2 {
                    continue;
                }
                if point_in_tri(poly[j], a, b, c) {
                    ok = false;
                    break;
                }
            }
            if ok {
                out.push([a, b, c]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        out.push([poly[idx[0]], poly[idx[1]], poly[idx[2]]]);
    }
    if out.is_empty() {
        for i in 1..n - 1 {
            out.push([poly[0], poly[i], poly[i + 1]]);
        }
    }
    out
}

/// 沿折线生成带宽度的四边形（相邻段共用顶点法线，无缝隙）。
pub fn band_quads(batch: &mut QuadBatch, pts: &[Point], hw: f32, closed: bool, color: [f32; 4]) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let mut nrm = Vec::with_capacity(n);
    for i in 0..n {
        let prev = if i == 0 {
            if closed {
                pts[n - 1]
            } else {
                pts[0]
            }
        } else {
            pts[i - 1]
        };
        let next = if i + 1 == n {
            if closed {
                pts[0]
            } else {
                pts[n - 1]
            }
        } else {
            pts[i + 1]
        };
        let mut d = next.sub(prev);
        if d.length_sq() <= 1e-12 {
            d = Point::new(1.0, 0.0);
        }
        nrm.push(d.normalized().perp());
    }
    let seg_count = if closed { n } else { n - 1 };
    for i in 0..seg_count {
        let j = (i + 1) % n;
        let a = pts[i];
        let b = pts[j];
        let (na, nb) = (nrm[i].scale(hw), nrm[j].scale(hw));
        let zero = [[0.0, 0.0]; 4];
        batch.push_quad(
            a.add(na),
            b.add(nb),
            b.sub(nb),
            a.sub(na),
            zero,
            [0.0; 4],
            color,
        );
    }
}

/// 图形填充 + 描边的世界坐标顶点（未旋转）。
pub fn batches(
    kind: ShapeKind,
    r: Rect,
    corner_radius: f32,
    stroke_w: f32,
    fill: Option<[f32; 4]>,
    stroke: [f32; 4],
) -> (QuadBatch, QuadBatch, ShapeGeom) {
    let g = build(kind, r, corner_radius);
    let mut fill_b = QuadBatch::new();
    if let Some(fc) = fill {
        for poly in &g.fill {
            for tri in triangles(poly) {
                fill_b.push_tri(tri[0], tri[1], tri[2], fc);
            }
        }
    }
    let mut stroke_b = QuadBatch::new();
    let hw = (stroke_w * 0.5).max(0.05);
    for p in &g.stroke {
        band_quads(&mut stroke_b, &p.pts, hw, p.closed, stroke);
    }
    (fill_b, stroke_b, g)
}

/// 绕矩形中心旋转一批顶点（原地）。
pub fn rotate_batch(batch: &mut QuadBatch, r: Rect, rotation: f32) {
    if rotation.abs() <= 1e-6 {
        return;
    }
    let (s, c) = rotation.sin_cos();
    let center = r.center();
    for v in &mut batch.vtx {
        let p = rot_pt(Point::new(v.pos[0], v.pos[1]), center, s, c);
        v.pos = p.to_array();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_19_kinds_produce_geometry() {
        assert_eq!(ShapeKind::ALL.len(), 19);
        for k in ShapeKind::ALL {
            let g = build(k, Rect::new(0.0, 0.0, 200.0, 120.0), 12.0);
            assert!(!g.fill.is_empty() || !g.stroke.is_empty(), "{:?} 无几何", k);
        }
    }

    #[test]
    fn rect_triangulation_covers_area() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);
        let g = build(ShapeKind::Rect, r, 0.0);
        let tris = triangles(&g.fill[0]);
        assert_eq!(tris.len(), 2);
        let area: f32 = tris
            .iter()
            .map(|t| (t[1].sub(t[0]).cross(t[2].sub(t[0]))).abs() * 0.5)
            .sum();
        assert!((area - 5000.0).abs() < 1.0);
    }

    #[test]
    fn star_triangulation_area_matches_shoelace() {
        let g = build(ShapeKind::Star, Rect::new(0.0, 0.0, 100.0, 100.0), 0.0);
        let poly = &g.fill[0];
        let expect = signed_area(poly).abs();
        let area: f32 = triangles(poly)
            .iter()
            .map(|t| (t[1].sub(t[0]).cross(t[2].sub(t[0]))).abs() * 0.5)
            .sum();
        assert!(
            (area - expect).abs() < expect * 0.02,
            "area {area} vs {expect}"
        );
    }

    #[test]
    fn circle_subdivision_is_adaptive() {
        let small = build(ShapeKind::Ellipse, Rect::new(0.0, 0.0, 8.0, 8.0), 0.0);
        let big = build(ShapeKind::Ellipse, Rect::new(0.0, 0.0, 800.0, 800.0), 0.0);
        assert!(small.fill[0].len() < big.fill[0].len());
    }

    #[test]
    fn stroke_band_width_is_world_units() {
        // 直折线：顶点正好落在 ±半宽上
        let mut b = QuadBatch::new();
        band_quads(
            &mut b,
            &[
                Point::new(0.0, 0.0),
                Point::new(100.0, 0.0),
                Point::new(200.0, 0.0),
            ],
            3.0,
            false,
            [1.0; 4],
        );
        let ys: Vec<f32> = b.vtx.iter().map(|v| v.pos[1]).collect();
        let min = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!((min + 3.0).abs() < 1e-3, "min {min}");
        assert!((max - 3.0).abs() < 1e-3, "max {max}");
        // 两段 → 2 个四边形 → 12 顶点
        assert_eq!(b.len(), 12);
    }

    #[test]
    fn closed_shape_outline_uses_bisector_normals() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);
        let (_, sb, _) = batches(ShapeKind::Rect, r, 0.0, 6.0, None, [0.0; 4]);
        // 4 条边各 6 顶点
        assert_eq!(sb.len(), 24);
        let ys: Vec<f32> = sb.vtx.iter().map(|v| v.pos[1]).collect();
        let min = ys.iter().cloned().fold(f32::INFINITY, f32::min);
        let max = ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        // 角上取角平分线法线（斜接），偏移不超过半宽 3
        assert!(min >= -3.001 && max <= 53.001, "越界 min {min} max {max}");
        assert!(
            min < -2.0 && max > 52.0,
            "应有接近线宽的偏移 min {min} max {max}"
        );
    }

    #[test]
    fn open_paths_have_no_fill() {
        let g = build(ShapeKind::Check, Rect::new(0.0, 0.0, 40.0, 40.0), 0.0);
        assert!(g.fill.is_empty());
        assert_eq!(g.stroke.len(), 1);
        assert!(!g.stroke[0].closed);
    }

    #[test]
    fn rotation_keeps_center_fixed() {
        let r = Rect::new(0.0, 0.0, 100.0, 50.0);
        let (mut b, _, _) = batches(ShapeKind::Rect, r, 0.0, 1.0, Some([1.0; 4]), [0.0; 4]);
        let before = b.vtx.iter().map(|v| Point::new(v.pos[0], v.pos[1])).fold(
            Rect::empty(),
            |mut acc, p| {
                acc.expand_to_point(p);
                acc
            },
        );
        rotate_batch(&mut b, r, PI * 0.25);
        let after = b.vtx.iter().map(|v| Point::new(v.pos[0], v.pos[1])).fold(
            Rect::empty(),
            |mut acc, p| {
                acc.expand_to_point(p);
                acc
            },
        );
        assert!((before.center().x - after.center().x).abs() < 1e-3);
        assert!((before.center().y - after.center().y).abs() < 1e-3);
        assert!(after.width() > before.width());
    }

    #[test]
    fn zero_size_rect_yields_nothing() {
        let g = build(ShapeKind::Rect, Rect::new(0.0, 0.0, 0.0, 0.0), 0.0);
        assert!(g.fill.is_empty() && g.stroke.is_empty());
    }
}
