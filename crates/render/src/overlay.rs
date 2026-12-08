//! 叠加层几何：选中框、框选、吸附提示、激光笔轨迹、进行中的笔迹。
//!
//! 线宽按屏幕像素给（世界坐标 = px / scale），这样缩放时叠加层视觉粗细恒定。

use crate::api::OverlayData;
use crate::mesh::{self, QuadVtx, StrokeVtx};
use rustynote_foundation::{LaserTrace, Point, Rect, Rgba};

/// 选中框颜色。
pub const SEL_COLOR: Rgba = Rgba::from_hex_alpha(0x1E7BE0, 0.95);
/// 框选虚线颜色。
pub const MARQUEE_COLOR: Rgba = Rgba::from_hex_alpha(0x1E7BE0, 0.85);
/// 框选内部淡填充。
pub const MARQUEE_FILL: Rgba = Rgba::from_hex_alpha(0x1E7BE0, 0.10);
/// 吸附提示颜色。
pub const SNAP_COLOR: Rgba = Rgba::from_hex_alpha(0xF5A623, 0.95);
/// 图形预览颜色。
pub const PREVIEW_COLOR: Rgba = Rgba::from_hex_alpha(0x1E7BE0, 0.90);
/// 文字插入符颜色。
pub const CARET_COLOR: Rgba = Rgba::from_hex_alpha(0x1E7BE0, 0.95);
/// 激光笔轨迹存活时间参考值（毫秒）。
pub const LASER_TTL: f32 = 1500.0;

/// 叠加层几何：笔迹顶点 + 四边形顶点。
#[derive(Debug, Default, Clone)]
pub struct Batches {
    pub strokes: Vec<StrokeVtx>,
    pub quads: Vec<QuadVtx>,
}

impl Batches {
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty() && self.quads.is_empty()
    }
}

/// 选中框的把手尺寸（屏幕像素）。
const HANDLE: f32 = 4.0;

/// 生成叠加层几何。`scale` 为视图缩放，用于把屏幕像素折算成世界坐标。
pub fn build(ov: &OverlayData, scale: f32) -> (Vec<StrokeVtx>, Vec<QuadVtx>, Vec<StrokeVtx>) {
    let s = scale.max(0.01);
    let px = 1.0 / s;
    let mut b = Batches::default();
    let mut q = mesh::QuadBatch::new();
    // 进行中的笔迹
    if let Some(st) = &ov.live_stroke {
        b.strokes
            .extend(mesh::stroke_ribbon(&st.points, st.width, st.color, 1.0));
    }
    // 进行中的图形预览：按图形真实轮廓画描边带，外加包围盒虚线
    if let Some((kind, r)) = &ov.live_shape {
        let rr = Rect::from_points(r.min, r.max);
        if rr.width() > 0.5 && rr.height() > 0.5 {
            let geom = crate::shape::build(*kind, rr, 0.0);
            for part in &geom.stroke {
                crate::shape::band_quads(
                    &mut q,
                    &part.pts,
                    px * 1.25,
                    part.closed,
                    mesh::col4(PREVIEW_COLOR, 1.0),
                );
            }
            q.push_dashed_rect(
                rr,
                px * 0.6,
                px * 3.0,
                px * 3.0,
                mesh::col4(PREVIEW_COLOR, 0.45),
            );
        }
    }
    // 文字插入符
    if let Some(c) = &ov.caret {
        q.push_rect(*c, mesh::col4(CARET_COLOR, 1.0));
    }
    // 选中框（虚线 + 四角把手）
    for r in &ov.selection {
        q.push_dashed_rect(
            *r,
            px * 0.75,
            px * 6.0,
            px * 4.0,
            mesh::col4(SEL_COLOR, 1.0),
        );
        for c in corners(*r) {
            q.push_rect(
                Rect::new(
                    c.x - HANDLE * px,
                    c.y - HANDLE * px,
                    HANDLE * 2.0 * px,
                    HANDLE * 2.0 * px,
                ),
                mesh::col4(SEL_COLOR, 1.0),
            );
        }
    }
    // 框选
    if let Some(r) = &ov.marquee {
        let rr = Rect::from_points(r.min, r.max);
        q.push_rect(rr, mesh::col4(MARQUEE_FILL, 1.0));
        q.push_dashed_rect(
            rr,
            px * 0.75,
            px * 6.0,
            px * 4.0,
            mesh::col4(MARQUEE_COLOR, 1.0),
        );
    }
    // 吸附提示
    if let Some(r) = &ov.snapping {
        let rr = r.inflate(2.0 * px);
        q.push_dashed_rect(rr, px, px * 5.0, px * 3.0, mesh::col4(SNAP_COLOR, 1.0));
    }
    b.quads.append(&mut q.vtx);
    // 激光笔
    let lz = laser_ribbon(&ov.laser, s);
    (b.strokes, b.quads, lz)
}

/// 会话共享的激光笔轨迹（世界页面层用）。
pub fn laser(traces: &[LaserTrace], scale: f32, cursor: bool) -> (Vec<StrokeVtx>, Vec<QuadVtx>) {
    let s = scale.max(0.01);
    let strokes = laser_ribbon(traces, s);
    let mut quads = Vec::new();
    if cursor {
        if let Some(t) = traces.last() {
            if let Some(p) = t.points.last() {
                let mut b = mesh::QuadBatch::new();
                let r = 10.0 / s;
                let ring = circle(*p, r, 24);
                let hw = 1.5 / s;
                crate::shape::band_quads(&mut b, &ring, hw, true, mesh::col4(t.color, 0.9));
                quads.append(&mut b.vtx);
            }
        }
    }
    (strokes, quads)
}

/// 激光笔轨迹 → 发光笔迹顶点（外发光 + 亮芯；轨迹末端是最新位置，最亮最粗）。
pub fn laser_ribbon(traces: &[LaserTrace], scale: f32) -> Vec<StrokeVtx> {
    let mut parts: Vec<Vec<StrokeVtx>> = Vec::new();
    for t in traces {
        if t.points.len() < 2 {
            continue;
        }
        let fade = (t.ttl_ms as f32 / LASER_TTL).clamp(0.0, 1.0);
        // 外发光：老的一端暗淡，末端最亮
        parts.push(tapered(
            &t.points,
            5.0 / scale,
            8.0 / scale,
            t.color,
            0.02 * fade,
            0.25 * fade,
        ));
        // 亮芯
        parts.push(tapered(
            &t.points,
            1.0 / scale,
            3.0 / scale,
            t.color,
            0.15 * fade,
            1.0 * fade,
        ));
    }
    mesh::join_strips(parts)
}

/// 变宽度 + 变透明的折线顶点：`a_*` 对应首点，`b_*` 对应末点。
fn tapered(pts: &[Point], hw_a: f32, hw_b: f32, color: Rgba, a_a: f32, a_b: f32) -> Vec<StrokeVtx> {
    let n = pts.len();
    if n < 2 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let t = i as f32 / (n - 1) as f32;
        let hw = hw_a + (hw_b - hw_a) * t;
        let a = a_a + (a_b - a_a) * t;
        let prev = if i == 0 { pts[0] } else { pts[i - 1] };
        let next = if i + 1 == n { pts[n - 1] } else { pts[i + 1] };
        let c = [color.r, color.g, color.b, a];
        for side in [-1.0f32, 1.0] {
            out.push(StrokeVtx {
                cur: pts[i].to_array(),
                prev: prev.to_array(),
                next: next.to_array(),
                hw,
                side,
                color: c,
            });
        }
    }
    out
}

/// 四角与四边中点。
fn corners(r: Rect) -> [Point; 4] {
    [
        r.min,
        Point::new(r.max.x, r.min.y),
        r.max,
        Point::new(r.min.x, r.max.y),
    ]
}

/// 圆的采样点（环形叠加层用）。
pub fn circle(c: Point, r: f32, n: usize) -> Vec<Point> {
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            Point::new(c.x + a.cos() * r, c.y + a.sin() * r)
        })
        .collect()
}

/// 圆角矩形描边（自定义叠加层用）。

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::{LaserTrace, Stroke};

    #[test]
    fn empty_overlay_is_empty() {
        let (s, q, l) = build(&OverlayData::default(), 1.0);
        assert!(s.is_empty() && q.is_empty() && l.is_empty());
    }

    #[test]
    fn selection_draws_dashed_box_and_handles() {
        let ov = OverlayData {
            selection: vec![Rect::new(0.0, 0.0, 100.0, 50.0)],
            ..Default::default()
        };
        let (_, q, _) = build(&ov, 1.0);
        // 4 边虚线（400/10 * 6 顶点）+ 4 个把手 * 6
        assert!(q.len() > 4 * 6, "顶点数 {}", q.len());
    }

    #[test]
    fn line_width_scales_with_view() {
        let ov = OverlayData {
            snapping: Some(Rect::new(0.0, 0.0, 10.0, 10.0)),
            ..Default::default()
        };
        let (_, a, _) = build(&ov, 1.0);
        let (_, b, _) = build(&ov, 4.0);
        let aa = a.iter().map(|v| v.pos[1]).fold(f32::INFINITY, f32::min);
        let ba = b.iter().map(|v| v.pos[1]).fold(f32::INFINITY, f32::min);
        // 放大 4 倍后，屏幕粗细不变 → 世界坐标偏移更小
        assert!((-aa) > (-ba));
    }

    #[test]
    fn marquee_has_fill() {
        let ov = OverlayData {
            marquee: Some(Rect::new(0.0, 0.0, 20.0, 20.0)),
            ..Default::default()
        };
        let (_, q, _) = build(&ov, 1.0);
        assert!(q.len() >= 6 + 4 * 6);
    }

    #[test]
    fn laser_fades_and_tapers() {
        let t = LaserTrace {
            points: (0..10).map(|i| Point::new(i as f32 * 10.0, 0.0)).collect(),
            color: Rgba::from_hex(0xE02020),
            ttl_ms: 750,
        };
        let v = laser_ribbon(std::slice::from_ref(&t), 1.0);
        // 两组各 20 顶点 + 段间 4 个折断顶点
        assert_eq!(v.len(), 44);
        let core_start = 20 + 4;
        assert!(v[core_start].hw < v[core_start + 18].hw, "末端应更粗");
        assert!(
            v[core_start].color[3] < v[core_start + 18].color[3],
            "末端应更亮"
        );
    }

    #[test]
    fn live_stroke_is_meshed() {
        let s = Stroke {
            points: vec![
                rustynote_foundation::StrokePt::new(Point::new(0.0, 0.0), 0.5),
                rustynote_foundation::StrokePt::new(Point::new(5.0, 5.0), 0.5),
            ],
            width: 2.0,
            color: Rgba::BLACK,
            highlighter: false,
        };
        let ov = OverlayData {
            live_stroke: Some(s),
            ..Default::default()
        };
        let (v, _, _) = build(&ov, 1.0);
        assert_eq!(v.len(), 4);
    }

    #[test]
    fn laser_cursor_ring() {
        let t = LaserTrace {
            points: vec![Point::new(1.0, 1.0), Point::new(2.0, 2.0)],
            color: Rgba::BLACK,
            ttl_ms: 100,
        };
        let (_, q) = laser(&[t], 1.0, true);
        assert!(!q.is_empty());
        let (_, q2) = laser(&[], 1.0, true);
        assert!(q2.is_empty());
    }
}
