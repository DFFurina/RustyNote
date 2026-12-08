//! 顶点生成：笔迹带宽四边形、普通贴图四边形、虚线、包围盒裁剪。
//!
//! GPU 与软渲染共用这里的几何公式，保证「屏幕所见 == 导出位图」。
//! 世界坐标 Y 轴向下，与 foundation::geometry 一致。

use crate::err::clampf;
use rustynote_foundation::{Point, Rect, Rgba, StrokePt};
use std::f32::consts::PI;

/// 笔迹顶点：GPU 侧在顶点着色器里用 prev/cur/next 算法线并外扩。
///
/// 每个采样点生成 2 个顶点（side = +1 / -1），整笔一次 draw 的三角形带。
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StrokeVtx {
    pub cur: [f32; 2],
    pub prev: [f32; 2],
    pub next: [f32; 2],
    /// 该点半宽（世界坐标）。
    pub hw: f32,
    /// +1 / -1，决定法线方向。
    pub side: f32,
    pub color: [f32; 4],
}

/// 普通四边形顶点：贴图 + 可选圆角 SDF。
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct QuadVtx {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
    /// (半宽世界, 半高世界, 圆角半径世界, 模式)：模式 0 = 普通，1 = 圆角 SDF。
    pub sdf: [f32; 4],
    pub color: [f32; 4],
}

/// 颜色 + 透明度 → 顶点色（直通 alpha）。
pub fn col4(c: Rgba, opacity: f32) -> [f32; 4] {
    [c.r, c.g, c.b, clampf(c.a * opacity, 0.0, 1.0)]
}

/// 压力 → 半宽系数：w = 0.5 时保持原始线宽，0 时半宽，1 时 1.5 倍。
pub fn pressure_half(width: f32, w: f32) -> f32 {
    width * 0.5 * (0.5 + clampf(w, 0.0, 1.0))
}

/// 在三角形带中间插入退化三角形，避免两段折线被连成一条。
///
/// 折断顶点半宽为 0，四个顶点两两重合在两端点上，产生的三角形面积均为 0。
pub fn strip_break(out: &mut Vec<StrokeVtx>, a_last: Point, b_first: Point) {
    let zero = [0.0f32; 4];
    for p in [a_last, b_first] {
        for side in [-1.0f32, 1.0] {
            out.push(StrokeVtx {
                cur: p.to_array(),
                prev: p.to_array(),
                next: p.add(Point::new(1.0, 0.0)).to_array(),
                hw: 0.0,
                side,
                color: zero,
            });
        }
    }
}

/// 把多条独立折线的顶点拼成一个三角形带（段间自动折断）。
pub fn join_strips(parts: Vec<Vec<StrokeVtx>>) -> Vec<StrokeVtx> {
    let mut out: Vec<StrokeVtx> = Vec::new();
    let mut last: Option<Point> = None;
    for part in parts {
        if part.len() < 2 {
            continue;
        }
        if let Some(l) = last {
            if let Some(f) = part.first() {
                strip_break(&mut out, l, Point::new(f.cur[0], f.cur[1]));
            }
        }
        last = part.last().map(|v| Point::new(v.cur[0], v.cur[1]));
        out.extend(part);
    }
    out
}

/// 折线每个采样点的切线（首尾退化时用相邻点补齐）。
pub fn tangents(pts: &[Point]) -> Vec<Point> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(n.saturating_sub(1))];
        let mut d = next.sub(prev);
        if d.length_sq() <= 1e-12 {
            d = match (i, n) {
                (0, _) => pts.get(1).copied().unwrap_or(prev).sub(pts[0]),
                (_, _) => pts[i].sub(prev),
            };
        }
        out.push(d.normalized());
    }
    out
}

/// 整笔的三角形带顶点。`pts` 至少 1 个点；单点会补成一小段，画出圆点方块的等效几何。
pub fn stroke_ribbon(pts: &[StrokePt], width: f32, color: Rgba, opacity: f32) -> Vec<StrokeVtx> {
    if pts.is_empty() {
        return Vec::new();
    }
    let c = col4(color, opacity);
    // 单点：合成一小段，避免退化三角形。
    let (pos, hws): (Vec<Point>, Vec<f32>) = if pts.len() == 1 {
        let hw = pressure_half(width, pts[0].w).max(0.35);
        let p = pts[0].p;
        (
            vec![Point::new(p.x - hw, p.y), Point::new(p.x + hw, p.y)],
            vec![hw, hw],
        )
    } else {
        (
            pts.iter().map(|s| s.p).collect(),
            pts.iter().map(|s| pressure_half(width, s.w)).collect(),
        )
    };
    let t = tangents(&pos);
    let mut out = Vec::with_capacity(pos.len() * 2);
    for i in 0..pos.len() {
        let prev = if i == 0 {
            pos[0].add(t[0].scale(-1.0))
        } else {
            pos[i - 1]
        };
        let next = if i + 1 == pos.len() {
            pos[i].add(t[i])
        } else {
            pos[i + 1]
        };
        for side in [-1.0f32, 1.0] {
            out.push(StrokeVtx {
                cur: pos[i].to_array(),
                prev: prev.to_array(),
                next: next.to_array(),
                hw: hws[i],
                side,
                color: c,
            });
        }
    }
    out
}

/// 顶点的屏幕位置（与 GPU 顶点着色器同一公式，供单测与软渲染调用）。
pub fn stroke_vertex_pos(v: &StrokeVtx) -> Point {
    let prev = Point::new(v.prev[0], v.prev[1]);
    let cur = Point::new(v.cur[0], v.cur[1]);
    let next = Point::new(v.next[0], v.next[1]);
    let mut t = next.sub(prev);
    if t.length_sq() <= 1e-12 {
        t = Point::new(1.0, 0.0);
    }
    let t = t.normalized();
    let n = t.perp();
    cur.add(n.scale(v.hw * v.side))
}

/// 折线的带状外轮廓（软渲染填充用），含两端方形端帽。
pub fn ribbon_outline(pts: &[StrokePt], width: f32) -> Vec<Point> {
    if pts.is_empty() {
        return Vec::new();
    }
    let (pos, hws): (Vec<Point>, Vec<f32>) = if pts.len() == 1 {
        let hw = pressure_half(width, pts[0].w).max(0.35);
        let p = pts[0].p;
        (
            vec![Point::new(p.x - hw, p.y), Point::new(p.x + hw, p.y)],
            vec![hw, hw],
        )
    } else {
        (
            pts.iter().map(|s| s.p).collect(),
            pts.iter().map(|s| pressure_half(width, s.w)).collect(),
        )
    };
    let t = tangents(&pos);
    let n = pos.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let nrm = t[i].perp();
        left.push(pos[i].add(nrm.scale(hws[i])));
        right.push(pos[i].add(nrm.scale(-hws[i])));
    }
    let mut out = left;
    out.extend(right.into_iter().rev());
    out
}

/// 四边形批量收集器。
#[derive(Debug, Default, Clone)]
pub struct QuadBatch {
    pub vtx: Vec<QuadVtx>,
}

impl QuadBatch {
    pub fn new() -> Self {
        Self { vtx: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.vtx.is_empty()
    }

    pub fn len(&self) -> usize {
        self.vtx.len()
    }

    pub fn bytes(&self) -> u64 {
        (self.vtx.len() * std::mem::size_of::<QuadVtx>()) as u64
    }

    /// 按 a→b→c→d 顺序推入一个四边形（两个三角形）。
    pub fn push_quad(
        &mut self,
        a: Point,
        b: Point,
        c: Point,
        d: Point,
        uv: [[f32; 2]; 4],
        sdf: [f32; 4],
        color: [f32; 4],
    ) {
        for &(p, u) in &[(a, uv[0]), (b, uv[1]), (c, uv[2])] {
            self.vtx.push(QuadVtx {
                pos: p.to_array(),
                uv: u,
                sdf,
                color,
            });
        }
        for &(p, u) in &[(a, uv[0]), (c, uv[2]), (d, uv[3])] {
            self.vtx.push(QuadVtx {
                pos: p.to_array(),
                uv: u,
                sdf,
                color,
            });
        }
    }

    /// 单个三角形（图形三角化结果用）。
    pub fn push_tri(&mut self, a: Point, b: Point, c: Point, color: [f32; 4]) {
        let zero = [[0.0, 0.0]; 4];
        for p in [a, b, c] {
            self.vtx.push(QuadVtx {
                pos: p.to_array(),
                uv: zero[0],
                sdf: [0.0; 4],
                color,
            });
        }
    }

    /// 轴对齐矩形填充（uv 覆盖 0..1）。
    pub fn push_rect(&mut self, r: Rect, color: [f32; 4]) {
        self.push_rounded(r, 0.0, 0.0, color);
    }

    /// 圆角矩形填充，`radius` 为世界坐标半径，`mode` 1 时片元着色器按 SDF 裁圆角。
    pub fn push_rounded(&mut self, r: Rect, radius: f32, mode: f32, color: [f32; 4]) {
        let w = r.width();
        let h = r.height();
        let sdf = [w * 0.5, h * 0.5, radius.max(0.0), mode];
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        self.push_quad(
            Point::new(r.min.x, r.min.y),
            Point::new(r.max.x, r.min.y),
            Point::new(r.max.x, r.max.y),
            Point::new(r.min.x, r.max.y),
            uv,
            sdf,
            color,
        );
    }

    /// 四边形填充（四个角按给定顺序），用于贴图元素。
    pub fn push_textured(
        &mut self,
        corners: [Point; 4],
        uv: [[f32; 2]; 4],
        r: Rect,
        radius: f32,
        mode: f32,
        color: [f32; 4],
    ) {
        let sdf = [r.width() * 0.5, r.height() * 0.5, radius.max(0.0), mode];
        self.push_quad(
            corners[0], corners[1], corners[2], corners[3], uv, sdf, color,
        );
    }

    /// 带宽度的线段（世界坐标半宽）。
    pub fn push_line(&mut self, a: Point, b: Point, half_w: f32, color: [f32; 4]) {
        let d = b.sub(a);
        if d.length_sq() <= 1e-12 {
            return;
        }
        let n = d.normalized().perp().scale(half_w.max(0.01));
        let zero = [[0.0, 0.0]; 4];
        self.push_quad(
            a.add(n),
            b.add(n),
            b.sub(n),
            a.sub(n),
            zero,
            [0.0, 0.0, 0.0, 0.0],
            color,
        );
    }

    /// 圆点（用 8 边形近似，点阵背景用）。
    pub fn push_dot(&mut self, c: Point, r: f32, color: [f32; 4]) {
        let n = 8;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * 2.0 * PI;
            let a1 = (i + 1) as f32 / n as f32 * 2.0 * PI;
            let p0 = Point::new(c.x + a0.cos() * r, c.y + a0.sin() * r);
            let p1 = Point::new(c.x + a1.cos() * r, c.y + a1.sin() * r);
            let zero = [[0.0, 0.0]; 4];
            self.push_quad(c, p0, p1, c, zero, [0.0, 0.0, 0.0, 0.0], color);
        }
    }

    /// 虚线线段：`dash` 为实线长度，`gap` 为间隔长度。
    pub fn push_dashed(
        &mut self,
        a: Point,
        b: Point,
        half_w: f32,
        dash: f32,
        gap: f32,
        color: [f32; 4],
    ) {
        let d = b.sub(a);
        let len = d.length();
        if len <= 1e-6 {
            return;
        }
        let dir = d.scale(1.0 / len);
        let mut s = 0.0;
        let period = (dash + gap).max(0.5);
        while s < len {
            let e = (s + dash).min(len);
            self.push_line(a.add(dir.scale(s)), a.add(dir.scale(e)), half_w, color);
            s += period;
        }
    }

    /// 矩形虚线框（选中框 / 框选 / 吸附提示）。
    pub fn push_dashed_rect(&mut self, r: Rect, half_w: f32, dash: f32, gap: f32, color: [f32; 4]) {
        let (a, b, c, d) = (
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        );
        self.push_dashed(a, b, half_w, dash, gap, color);
        self.push_dashed(b, c, half_w, dash, gap, color);
        self.push_dashed(c, d, half_w, dash, gap, color);
        self.push_dashed(d, a, half_w, dash, gap, color);
    }

    /// 折线（带宽度的连续线段串）。
    pub fn push_polyline(&mut self, pts: &[Point], half_w: f32, color: [f32; 4]) {
        for w in pts.windows(2) {
            self.push_line(w[0], w[1], half_w, color);
        }
    }
}

/// 包围盒是否与可见区域相交（空盒视为不可见）。
pub fn visible(bounds: &Rect, visible_world: &Rect) -> bool {
    if bounds.is_empty() {
        return false;
    }
    bounds.intersects(visible_world)
}

/// 元素几何指纹：只在变化时才重建 GPU 顶点缓冲。
pub fn hash_bytes(mut h: u64, data: &[u8]) -> u64 {
    // FNV-1a 变体，够快够稳定（不用于安全场景）。
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn hash_f32(h: u64, v: f32) -> u64 {
    hash_bytes(h, &v.to_bits().to_le_bytes())
}

pub fn hash_u32(h: u64, v: u32) -> u64 {
    hash_bytes(h, &v.to_le_bytes())
}

/// 曲线细分段数：按半径和容差自适应。
pub fn arc_segments(radius: f32, tol: f32) -> usize {
    let r = radius.abs().max(0.5);
    let t = tol.max(0.01);
    let a = 1.0 - (t / r).min(1.0);
    let seg = (PI / a.clamp(-1.0, 1.0).acos()).ceil();
    clampf(seg, 6.0, 256.0) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::StrokePt;

    fn sp(x: f32, y: f32) -> StrokePt {
        StrokePt::new(Point::new(x, y), 0.5)
    }

    #[test]
    fn ribbon_vertex_count_is_two_per_point() {
        let pts = vec![sp(0.0, 0.0), sp(10.0, 0.0), sp(20.0, 5.0)];
        let v = stroke_ribbon(&pts, 4.0, Rgba::BLACK, 1.0);
        assert_eq!(v.len(), 6);
    }

    #[test]
    fn ribbon_expands_perpendicular_from_polyline() {
        let pts = vec![sp(0.0, 0.0), sp(10.0, 0.0), sp(20.0, 0.0)];
        let v = stroke_ribbon(&pts, 6.0, Rgba::BLACK, 1.0);
        // 中间点在 y = ±3 上（先 -1 侧后 +1 侧）
        let mid = &v[2..4];
        assert!((stroke_vertex_pos(&mid[0]).y + 3.0).abs() < 1e-4);
        assert!((stroke_vertex_pos(&mid[1]).y - 3.0).abs() < 1e-4);
    }

    #[test]
    fn single_point_does_not_degenerate() {
        let v = stroke_ribbon(&[sp(5.0, 5.0)], 8.0, Rgba::BLACK, 1.0);
        assert_eq!(v.len(), 4);
        let p0 = stroke_vertex_pos(&v[0]);
        let p1 = stroke_vertex_pos(&v[1]);
        // 单点被补成一小段，两点间距 = 2 * 半宽 = 8
        assert!((p0.distance(p1) - 8.0).abs() < 1e-3);
        assert!((p0.x - p1.x).abs() < 1e-3);
    }

    #[test]
    fn pressure_changes_half_width() {
        let light = pressure_half(10.0, 0.0);
        let normal = pressure_half(10.0, 0.5);
        let heavy = pressure_half(10.0, 1.0);
        assert!(light < normal && normal < heavy);
        assert!((normal - 5.0).abs() < 1e-6);
    }

    #[test]
    fn ribbon_outline_is_closed_band() {
        let pts = vec![sp(0.0, 0.0), sp(10.0, 0.0)];
        let o = ribbon_outline(&pts, 4.0);
        assert_eq!(o.len(), 4);
        // 上侧 +2 / 下侧 -2，左右两端各一点
        assert!((o[0].y - 2.0).abs() < 1e-4);
        assert!((o[2].y + 2.0).abs() < 1e-4);
    }

    #[test]
    fn quad_batch_emits_six_vertices() {
        let mut b = QuadBatch::new();
        b.push_rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0; 4]);
        assert_eq!(b.len(), 6);
        assert_eq!(b.bytes(), 6 * 48);
    }

    #[test]
    fn dashed_line_splits_by_period() {
        let mut b = QuadBatch::new();
        b.push_dashed(
            Point::new(0.0, 0.0),
            Point::new(100.0, 0.0),
            0.5,
            10.0,
            10.0,
            [1.0; 4],
        );
        // 周期 20，长度 100 → 5 段实线，每段 6 顶点
        assert_eq!(b.len(), 30);
    }

    #[test]
    fn strip_break_inserts_degenerate_vertices() {
        let a = stroke_ribbon(&[sp(0.0, 0.0), sp(10.0, 0.0)], 4.0, Rgba::BLACK, 1.0);
        let b = stroke_ribbon(&[sp(50.0, 50.0), sp(60.0, 50.0)], 4.0, Rgba::BLACK, 1.0);
        let joined = join_strips(vec![a, b]);
        assert_eq!(joined.len(), 4 + 4 + 4);
        // 折断顶点半宽为 0
        assert!(joined[4..8].iter().all(|v| v.hw == 0.0));
    }

    #[test]
    fn cull_rejects_empty_and_far_bounds() {
        let vis = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert!(visible(&Rect::new(10.0, 10.0, 50.0, 50.0), &vis));
        assert!(!visible(&Rect::new(500.0, 500.0, 10.0, 10.0), &vis));
        assert!(!visible(&Rect::empty(), &vis));
    }

    #[test]
    fn arc_segments_adaptive_by_radius() {
        assert!(arc_segments(4.0, 0.25) < arc_segments(200.0, 0.25));
        assert!(arc_segments(1e9, 0.25) <= 256);
    }
}
