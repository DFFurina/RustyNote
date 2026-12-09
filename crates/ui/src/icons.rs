//! 图标：全部用矢量路径自绘。
//!
//! 零外部图片、零 emoji，启动即可画；函数签名统一 `(painter, rect, color)`。

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

/// 单位坐标 -> 屏幕坐标。
fn u(r: Rect, x: f32, y: f32) -> Pos2 {
    Pos2::new(r.min.x + r.width() * x, r.min.y + r.height() * y)
}

/// 单位坐标矩形 -> 屏幕矩形。
fn ur(r: Rect, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(u(r, x0, y0), u(r, x1, y1))
}

/// 半透明同色。
fn soft(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn seg(p: &Painter, a: Pos2, b: Pos2, w: f32, c: Color32) {
    p.line_segment([a, b], Stroke::new(w, c));
}

/// 折线（单位坐标点表）。
fn pline(p: &Painter, r: Rect, pts: &[(f32, f32)], w: f32, c: Color32) {
    let v: Vec<Pos2> = pts.iter().map(|(x, y)| u(r, *x, *y)).collect();
    if v.len() >= 2 {
        p.add(Shape::line(v, Stroke::new(w, c)));
    }
}

/// 闭合折线（单位坐标点表）。
fn ploop(p: &Painter, r: Rect, pts: &[(f32, f32)], w: f32, c: Color32) {
    let v: Vec<Pos2> = pts.iter().map(|(x, y)| u(r, *x, *y)).collect();
    if v.len() >= 3 {
        p.add(Shape::closed_line(v, Stroke::new(w, c)));
    }
}

/// 实心多边形（凸）。
fn pfill(p: &Painter, r: Rect, pts: &[(f32, f32)], c: Color32) {
    let v: Vec<Pos2> = pts.iter().map(|(x, y)| u(r, *x, *y)).collect();
    if v.len() >= 3 {
        p.add(Shape::convex_polygon(v, c, Stroke::NONE));
    }
}

fn dot(p: &Painter, r: Rect, x: f32, y: f32, rr: f32, c: Color32) {
    p.circle_filled(u(r, x, y), r.width() * rr, c);
}

fn ring(p: &Painter, r: Rect, x: f32, y: f32, rr: f32, w: f32, c: Color32) {
    p.circle_stroke(u(r, x, y), r.width() * rr, Stroke::new(w, c));
}

fn boxf(p: &Painter, r: Rect, x0: f32, y0: f32, x1: f32, y1: f32, rr: f32, c: Color32) {
    p.rect_filled(ur(r, x0, y0, x1, y1), rr, c);
}

fn boxs(p: &Painter, r: Rect, x0: f32, y0: f32, x1: f32, y1: f32, rr: f32, w: f32, c: Color32) {
    p.rect_stroke(
        ur(r, x0, y0, x1, y1),
        rr,
        Stroke::new(w, c),
        StrokeKind::Middle,
    );
}

// ---------------------------------------------------------------------------
// 工具图标
// ---------------------------------------------------------------------------

/// 选择：箭头指针。
pub fn tool_select(p: &Painter, r: Rect, c: Color32) {
    let pts = [
        (0.24, 0.16),
        (0.24, 0.82),
        (0.44, 0.62),
        (0.56, 0.88),
        (0.68, 0.8),
        (0.56, 0.55),
        (0.8, 0.52),
    ];
    pfill(p, r, &pts, c);
}

/// 笔：斜置笔杆 + 笔尖。
pub fn tool_pen(p: &Painter, r: Rect, c: Color32) {
    let w = (r.width() * 0.09).max(1.0);
    seg(p, u(r, 0.30, 0.82), u(r, 0.72, 0.26), w, c);
    pline(p, r, &[(0.30, 0.82), (0.40, 0.62)], w, c);
    pfill(p, r, &[(0.24, 0.88), (0.30, 0.82), (0.40, 0.72)], c);
    seg(p, u(r, 0.66, 0.22), u(r, 0.78, 0.34), w, c);
}

/// 荧光笔：粗笔头 + 半透明笔迹。
pub fn tool_highlighter(p: &Painter, r: Rect, c: Color32) {
    boxf(p, r, 0.32, 0.18, 0.68, 0.56, 1.0, c);
    pfill(
        p,
        r,
        &[(0.32, 0.56), (0.68, 0.56), (0.58, 0.78), (0.42, 0.78)],
        c,
    );
    boxf(p, r, 0.30, 0.80, 0.70, 0.90, 1.0, soft(c, 90));
}

/// 智能笔：笔 + 识别星火。
pub fn tool_smart_pen(p: &Painter, r: Rect, c: Color32) {
    tool_pen(p, r, c);
    pline(p, r, &[(0.86, 0.16), (0.86, 0.34)], 1.4, soft(c, 200));
    pline(p, r, &[(0.76, 0.25), (0.96, 0.25)], 1.4, soft(c, 200));
}

/// 对象橡皮：擦块 + 顶面。
pub fn tool_eraser_object(p: &Painter, r: Rect, c: Color32) {
    pfill(
        p,
        r,
        &[(0.24, 0.66), (0.46, 0.30), (0.80, 0.48), (0.58, 0.84)],
        c,
    );
    pfill(
        p,
        r,
        &[(0.46, 0.30), (0.62, 0.38), (0.44, 0.74), (0.24, 0.66)],
        soft(c, 120),
    );
}

/// 笔画橡皮：擦块 + 波浪线。
pub fn tool_eraser_stroke(p: &Painter, r: Rect, c: Color32) {
    pfill(
        p,
        r,
        &[(0.18, 0.58), (0.38, 0.22), (0.68, 0.38), (0.48, 0.74)],
        c,
    );
    pline(
        p,
        r,
        &[(0.62, 0.84), (0.74, 0.74), (0.86, 0.84), (0.94, 0.74)],
        1.6,
        soft(c, 200),
    );
}

/// 文字：T。
pub fn tool_text(p: &Painter, r: Rect, c: Color32) {
    let w = (r.width() * 0.1).max(1.2);
    seg(p, u(r, 0.22, 0.24), u(r, 0.78, 0.24), w, c);
    seg(p, u(r, 0.50, 0.24), u(r, 0.50, 0.80), w, c);
    seg(p, u(r, 0.34, 0.80), u(r, 0.66, 0.80), w, c);
}

/// 图形：方 + 圆。
pub fn tool_shape(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.20, 0.22, 0.62, 0.64, 2.0, 1.4, c);
    ring(p, r, 0.68, 0.66, 0.20, 1.4, c);
}

/// 直线：斜线 + 两端点。
pub fn tool_line(p: &Painter, r: Rect, c: Color32) {
    seg(
        p,
        u(r, 0.22, 0.78),
        u(r, 0.78, 0.22),
        (r.width() * 0.09).max(1.0),
        c,
    );
    dot(p, r, 0.22, 0.78, 0.06, c);
    dot(p, r, 0.78, 0.22, 0.06, c);
}

/// 图片：相框 + 山 + 太阳。
pub fn tool_image(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.20, 0.24, 0.80, 0.76, 2.0, 1.3, c);
    pline(
        p,
        r,
        &[
            (0.22, 0.72),
            (0.42, 0.48),
            (0.56, 0.62),
            (0.66, 0.52),
            (0.78, 0.72),
        ],
        1.4,
        c,
    );
    dot(p, r, 0.66, 0.36, 0.06, c);
}

/// 思维导图：中心节点 + 两条分支。
pub fn tool_mindmap(p: &Painter, r: Rect, c: Color32) {
    ploop(
        p,
        r,
        &[(0.08, 0.36), (0.40, 0.36), (0.40, 0.64), (0.08, 0.64)],
        1.2,
        c,
    );
    ploop(
        p,
        r,
        &[(0.62, 0.12), (0.92, 0.12), (0.92, 0.36), (0.62, 0.36)],
        1.1,
        soft(c, 200),
    );
    ploop(
        p,
        r,
        &[(0.62, 0.64), (0.92, 0.64), (0.92, 0.88), (0.62, 0.88)],
        1.1,
        soft(c, 200),
    );
    // 分支连线
    pline(
        p,
        r,
        &[(0.40, 0.50), (0.52, 0.50), (0.52, 0.24), (0.62, 0.24)],
        1.0,
        soft(c, 190),
    );
    pline(
        p,
        r,
        &[(0.52, 0.50), (0.52, 0.76), (0.62, 0.76)],
        1.0,
        soft(c, 190),
    );
}

/// 表格：外框 + 一横一竖。
pub fn tool_table(p: &Painter, r: Rect, c: Color32) {
    ploop(
        p,
        r,
        &[(0.16, 0.22), (0.84, 0.22), (0.84, 0.78), (0.16, 0.78)],
        1.3,
        c,
    );
    pline(p, r, &[(0.16, 0.50), (0.84, 0.50)], 1.1, c);
    pline(p, r, &[(0.50, 0.22), (0.50, 0.78)], 1.1, c);
}

/// 保存：软盘（外框 + 上部滑块 + 下部标签框）。
pub fn save(p: &Painter, r: Rect, c: Color32) {
    ploop(
        p,
        r,
        &[
            (0.22, 0.20),
            (0.70, 0.20),
            (0.80, 0.30),
            (0.80, 0.80),
            (0.22, 0.80),
        ],
        1.3,
        c,
    );
    // 上部滑块（实心）
    pfill(
        p,
        r,
        &[(0.34, 0.20), (0.62, 0.20), (0.62, 0.40), (0.34, 0.40)],
        soft(c, 220),
    );
    // 下部标签框
    ploop(
        p,
        r,
        &[(0.34, 0.54), (0.66, 0.54), (0.66, 0.80), (0.34, 0.80)],
        1.1,
        soft(c, 210),
    );
}

/// 文档：带折角页。
pub fn tool_document(p: &Painter, r: Rect, c: Color32) {
    ploop(
        p,
        r,
        &[
            (0.26, 0.18),
            (0.62, 0.18),
            (0.78, 0.34),
            (0.78, 0.82),
            (0.26, 0.82),
        ],
        1.3,
        c,
    );
    pline(
        p,
        r,
        &[(0.62, 0.18), (0.62, 0.34), (0.78, 0.34)],
        1.2,
        soft(c, 200),
    );
    pline(p, r, &[(0.36, 0.56), (0.68, 0.56)], 1.0, soft(c, 200));
    pline(p, r, &[(0.36, 0.68), (0.60, 0.68)], 1.0, soft(c, 200));
}

/// 截图：取景四角。
pub fn tool_screenshot(p: &Painter, r: Rect, c: Color32) {
    let w = 1.6;
    pline(p, r, &[(0.20, 0.34), (0.20, 0.20), (0.34, 0.20)], w, c);
    pline(p, r, &[(0.66, 0.20), (0.80, 0.20), (0.80, 0.34)], w, c);
    pline(p, r, &[(0.80, 0.66), (0.80, 0.80), (0.66, 0.80)], w, c);
    pline(p, r, &[(0.34, 0.80), (0.20, 0.80), (0.20, 0.66)], w, c);
    dot(p, r, 0.50, 0.50, 0.10, c);
}

/// 激光笔：星芒。
pub fn tool_laser(p: &Painter, r: Rect, c: Color32) {
    pline(p, r, &[(0.50, 0.16), (0.50, 0.84)], 1.5, c);
    pline(p, r, &[(0.16, 0.50), (0.84, 0.50)], 1.5, c);
    pline(p, r, &[(0.28, 0.28), (0.72, 0.72)], 1.2, soft(c, 180));
    pline(p, r, &[(0.72, 0.28), (0.28, 0.72)], 1.2, soft(c, 180));
    dot(p, r, 0.50, 0.50, 0.08, c);
}

/// 手：掌形。
pub fn tool_hand(p: &Painter, r: Rect, c: Color32) {
    boxf(p, r, 0.34, 0.42, 0.66, 0.80, 3.0, c);
    pline(p, r, &[(0.36, 0.46), (0.32, 0.26)], 2.2, c);
    pline(p, r, &[(0.46, 0.44), (0.46, 0.20)], 2.2, c);
    pline(p, r, &[(0.56, 0.44), (0.58, 0.22)], 2.2, c);
    pline(p, r, &[(0.64, 0.48), (0.72, 0.34)], 2.2, c);
}

/// 放大镜。
pub fn tool_magnifier(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.44, 0.42, 0.24, 1.6, c);
    seg(
        p,
        u(r, 0.62, 0.60),
        u(r, 0.82, 0.82),
        (r.width() * 0.10).max(1.2),
        c,
    );
}

// ---------------------------------------------------------------------------
// 界面图标
// ---------------------------------------------------------------------------

/// 撤销：左弧箭头。
pub fn undo(p: &Painter, r: Rect, c: Color32) {
    pline(
        p,
        r,
        &[
            (0.28, 0.40),
            (0.58, 0.40),
            (0.72, 0.52),
            (0.58, 0.66),
            (0.36, 0.66),
        ],
        1.5,
        c,
    );
    pfill(p, r, &[(0.16, 0.40), (0.30, 0.28), (0.30, 0.52)], c);
}

/// 重做：右弧箭头。
pub fn redo(p: &Painter, r: Rect, c: Color32) {
    pline(
        p,
        r,
        &[
            (0.72, 0.40),
            (0.42, 0.40),
            (0.28, 0.52),
            (0.42, 0.66),
            (0.64, 0.66),
        ],
        1.5,
        c,
    );
    pfill(p, r, &[(0.84, 0.40), (0.70, 0.28), (0.70, 0.52)], c);
}

/// 页面：叠放矩形。
pub fn page(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.30, 0.18, 0.72, 0.68, 1.5, 1.3, soft(c, 170));
    boxf(p, r, 0.22, 0.30, 0.64, 0.80, 1.5, c);
}

/// 投屏：屏幕 + 广播弧。
pub fn cast(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.16, 0.28, 0.68, 0.70, 2.0, 1.3, c);
    seg(p, u(r, 0.36, 0.80), u(r, 0.56, 0.80), 1.4, c);
    pline(
        p,
        r,
        &[(0.76, 0.36), (0.88, 0.48), (0.76, 0.60)],
        1.3,
        soft(c, 200),
    );
    seg(p, u(r, 0.80, 0.44), u(r, 0.92, 0.44), 1.2, soft(c, 160));
}

/// 更多：三点。
pub fn more(p: &Painter, r: Rect, c: Color32) {
    for x in [0.26, 0.50, 0.74] {
        dot(p, r, x, 0.50, 0.08, c);
    }
}

/// 设置：齿轮（八齿 + 圆心）。
pub fn settings(p: &Painter, r: Rect, c: Color32) {
    let w = 1.5;
    for k in 0..8 {
        let a = std::f32::consts::TAU * (k as f32) / 8.0;
        let (s, cs) = a.sin_cos();
        let inner = u(r, 0.5 + cs * 0.24, 0.5 + s * 0.24);
        let outer = u(r, 0.5 + cs * 0.40, 0.5 + s * 0.40);
        seg(p, inner, outer, w, c);
    }
    ring(p, r, 0.50, 0.50, 0.26, w, c);
    dot(p, r, 0.50, 0.50, 0.09, soft(c, 120));
}

/// 语言：地球。
pub fn language(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.50, 0.50, 0.32, 1.4, c);
    pline(p, r, &[(0.18, 0.50), (0.82, 0.50)], 1.2, c);
    pline(
        p,
        r,
        &[
            (0.50, 0.18),
            (0.42, 0.50),
            (0.50, 0.82),
            (0.58, 0.50),
            (0.50, 0.18),
        ],
        1.1,
        c,
    );
}

/// 浅色主题：太阳。
pub fn theme_light(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.50, 0.50, 0.22, 1.4, c);
    for k in 0..8 {
        let a = std::f32::consts::TAU * (k as f32) / 8.0;
        let (s, cs) = a.sin_cos();
        seg(
            p,
            u(r, 0.5 + cs * 0.30, 0.5 + s * 0.30),
            u(r, 0.5 + cs * 0.40, 0.5 + s * 0.40),
            1.3,
            c,
        );
    }
}

/// 深色主题：月亮。
pub fn theme_dark(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.46, 0.50, 0.32, 1.5, c);
    pfill(
        p,
        r,
        &[
            (0.60, 0.14),
            (0.86, 0.24),
            (0.90, 0.52),
            (0.70, 0.86),
            (0.44, 0.78),
            (0.52, 0.44),
        ],
        soft(c, 40),
    );
}

/// 关闭：X。
pub fn close(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.28, 0.28), u(r, 0.72, 0.72), 1.5, c);
    seg(p, u(r, 0.72, 0.28), u(r, 0.28, 0.72), 1.5, c);
}

/// 最小化。
pub fn minimize(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.26, 0.52), u(r, 0.74, 0.52), 1.5, c);
}

/// 最大化。
pub fn maximize(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.28, 0.28, 0.72, 0.72, 1.0, 1.4, c);
}

/// 还原窗口。
pub fn restore(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.36, 0.22, 0.78, 0.62, 1.0, 1.3, soft(c, 170));
    boxs(p, r, 0.22, 0.36, 0.64, 0.78, 1.0, 1.3, c);
}

/// 关闭（危险色调用）。
pub fn danger_close(p: &Painter, r: Rect, c: Color32) {
    close(p, r, c);
}

pub fn chevron_up(p: &Painter, r: Rect, c: Color32) {
    pline(p, r, &[(0.30, 0.60), (0.50, 0.36), (0.70, 0.60)], 1.5, c);
}

pub fn chevron_down(p: &Painter, r: Rect, c: Color32) {
    pline(p, r, &[(0.30, 0.40), (0.50, 0.64), (0.70, 0.40)], 1.5, c);
}

pub fn chevron_right(p: &Painter, r: Rect, c: Color32) {
    pline(p, r, &[(0.42, 0.28), (0.66, 0.50), (0.42, 0.72)], 1.5, c);
}

pub fn plus(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.28, 0.50), u(r, 0.72, 0.50), 1.5, c);
    seg(p, u(r, 0.50, 0.28), u(r, 0.50, 0.72), 1.5, c);
}

pub fn minus(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.28, 0.50), u(r, 0.72, 0.50), 1.5, c);
}

pub fn trash(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.22, 0.30), u(r, 0.78, 0.30), 1.4, c);
    pline(
        p,
        r,
        &[(0.34, 0.30), (0.36, 0.80), (0.64, 0.80), (0.66, 0.30)],
        1.3,
        c,
    );
    seg(p, u(r, 0.44, 0.20), u(r, 0.56, 0.20), 1.3, c);
}

pub fn copy(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.20, 0.20, 0.62, 0.62, 1.5, 1.3, soft(c, 170));
    boxs(p, r, 0.36, 0.36, 0.78, 0.78, 1.5, 1.3, c);
}

pub fn check(p: &Painter, r: Rect, c: Color32) {
    pline(p, r, &[(0.24, 0.52), (0.44, 0.72), (0.78, 0.28)], 1.8, c);
}

pub fn warn(p: &Painter, r: Rect, c: Color32) {
    ploop(p, r, &[(0.50, 0.16), (0.90, 0.82), (0.10, 0.82)], 1.4, c);
    seg(p, u(r, 0.50, 0.38), u(r, 0.50, 0.62), 1.6, c);
    dot(p, r, 0.50, 0.72, 0.045, c);
}

pub fn info(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.50, 0.50, 0.32, 1.4, c);
    seg(p, u(r, 0.50, 0.44), u(r, 0.50, 0.70), 1.5, c);
    dot(p, r, 0.50, 0.32, 0.045, c);
}

pub fn search(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.42, 0.42, 0.20, 1.4, c);
    seg(p, u(r, 0.58, 0.58), u(r, 0.78, 0.78), 1.4, c);
}

pub fn record(p: &Painter, r: Rect, c: Color32) {
    dot(p, r, 0.50, 0.50, 0.26, c);
}

pub fn lock(p: &Painter, r: Rect, c: Color32) {
    boxf(p, r, 0.28, 0.46, 0.72, 0.80, 1.5, c);
    pline(
        p,
        r,
        &[
            (0.36, 0.46),
            (0.36, 0.34),
            (0.50, 0.24),
            (0.64, 0.34),
            (0.64, 0.46),
        ],
        1.4,
        c,
    );
}

pub fn wifi(p: &Painter, r: Rect, c: Color32) {
    pline(
        p,
        r,
        &[(0.16, 0.62), (0.50, 0.26), (0.84, 0.62)],
        1.4,
        soft(c, 170),
    );
    pline(p, r, &[(0.28, 0.62), (0.50, 0.40), (0.72, 0.62)], 1.4, c);
    dot(p, r, 0.50, 0.72, 0.06, c);
}

pub fn eye(p: &Painter, r: Rect, c: Color32) {
    pline(
        p,
        r,
        &[
            (0.14, 0.50),
            (0.34, 0.30),
            (0.66, 0.30),
            (0.86, 0.50),
            (0.66, 0.70),
            (0.34, 0.70),
            (0.14, 0.50),
        ],
        1.3,
        c,
    );
    dot(p, r, 0.50, 0.50, 0.10, c);
}

/// 热点：同心广播弧 + 中心点。
pub fn hotspot(p: &Painter, r: Rect, c: Color32) {
    dot(p, r, 0.50, 0.68, 0.07, c);
    pline(p, r, &[(0.30, 0.56), (0.50, 0.36), (0.70, 0.56)], 1.4, c);
    pline(
        p,
        r,
        &[(0.16, 0.62), (0.50, 0.22), (0.84, 0.62)],
        1.3,
        soft(c, 160),
    );
}

/// 二维码：三定位角 + 点阵。
pub fn qr(p: &Painter, r: Rect, c: Color32) {
    for (x, y) in [(0.18, 0.18), (0.62, 0.18), (0.18, 0.62)] {
        boxs(p, r, x, y, x + 0.20, y + 0.20, 1.0, 1.2, c);
        boxf(p, r, x + 0.06, y + 0.06, x + 0.14, y + 0.14, 0.7, c);
    }
    for (x, y) in [(0.62, 0.62), (0.74, 0.62), (0.62, 0.74), (0.74, 0.74)] {
        boxf(p, r, x, y, x + 0.08, y + 0.08, 0.5, c);
    }
}

/// 刷新：圆弧 + 箭头。
pub fn refresh(p: &Painter, r: Rect, c: Color32) {
    ring(p, r, 0.50, 0.52, 0.28, 1.4, c);
    pfill(p, r, &[(0.78, 0.24), (0.92, 0.40), (0.70, 0.42)], c);
}

/// 适应页面：四角 + 中心方。
pub fn fit(p: &Painter, r: Rect, c: Color32) {
    let w = 1.4;
    pline(p, r, &[(0.20, 0.36), (0.20, 0.20), (0.36, 0.20)], w, c);
    pline(p, r, &[(0.64, 0.20), (0.80, 0.20), (0.80, 0.36)], w, c);
    pline(p, r, &[(0.80, 0.64), (0.80, 0.80), (0.64, 0.80)], w, c);
    pline(p, r, &[(0.36, 0.80), (0.20, 0.80), (0.20, 0.64)], w, c);
    boxs(p, r, 0.40, 0.40, 0.60, 0.60, 1.0, 1.2, soft(c, 150));
}

/// 背景：方格。
pub fn bg_grid(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.18, 0.18, 0.82, 0.82, 1.5, 1.3, c);
    pline(p, r, &[(0.40, 0.18), (0.40, 0.82)], 1.0, soft(c, 150));
    pline(p, r, &[(0.60, 0.18), (0.60, 0.82)], 1.0, soft(c, 150));
    pline(p, r, &[(0.18, 0.40), (0.82, 0.40)], 1.0, soft(c, 150));
    pline(p, r, &[(0.18, 0.60), (0.82, 0.60)], 1.0, soft(c, 150));
}

/// 背景：点阵。
pub fn bg_dots(p: &Painter, r: Rect, c: Color32) {
    for i in 0..4 {
        for j in 0..4 {
            let x = 0.24 + 0.17 * i as f32;
            let y = 0.24 + 0.17 * j as f32;
            dot(p, r, x, y, 0.03, c);
        }
    }
}

/// 背景：横线。
pub fn bg_ruled(p: &Painter, r: Rect, c: Color32) {
    for k in 0..4 {
        let y = 0.24 + 0.17 * k as f32;
        pline(p, r, &[(0.16, y), (0.84, y)], 1.1, c);
    }
}

/// 拖拽把手：两列点。
pub fn grip(p: &Painter, r: Rect, c: Color32) {
    for y in [0.30, 0.50, 0.70] {
        dot(p, r, 0.38, y, 0.05, c);
        dot(p, r, 0.62, y, 0.05, c);
    }
}

pub fn arrow_up(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.50, 0.78), u(r, 0.50, 0.26), 1.5, c);
    pline(p, r, &[(0.32, 0.42), (0.50, 0.24), (0.68, 0.42)], 1.5, c);
}

/// 填充：一个填满的方块。
pub fn fill_solid(p: &Painter, r: Rect, c: Color32) {
    pfill(
        p,
        r,
        &[(0.22, 0.22), (0.78, 0.22), (0.78, 0.78), (0.22, 0.78)],
        c,
    );
}

/// 无填充：斜线划掉的空心方块。
pub fn fill_none(p: &Painter, r: Rect, c: Color32) {
    ploop(
        p,
        r,
        &[(0.22, 0.22), (0.78, 0.22), (0.78, 0.78), (0.22, 0.78)],
        1.4,
        c,
    );
    seg(p, u(r, 0.24, 0.76), u(r, 0.76, 0.24), 1.5, c);
}

/// 水平翻转：两个相对的三角箭头，中间一条竖虚线。
pub fn flip_h(p: &Painter, r: Rect, c: Color32) {
    pfill(p, r, &[(0.14, 0.30), (0.14, 0.70), (0.40, 0.50)], c);
    pfill(p, r, &[(0.86, 0.30), (0.86, 0.70), (0.60, 0.50)], c);
    seg(p, u(r, 0.50, 0.20), u(r, 0.50, 0.80), 1.1, soft(c, 170));
}

/// 垂直翻转。
pub fn flip_v(p: &Painter, r: Rect, c: Color32) {
    pfill(p, r, &[(0.30, 0.14), (0.70, 0.14), (0.50, 0.40)], c);
    pfill(p, r, &[(0.30, 0.86), (0.70, 0.86), (0.50, 0.60)], c);
    seg(p, u(r, 0.20, 0.50), u(r, 0.80, 0.50), 1.1, soft(c, 170));
}

// ---------------------------------------------------------------------------
// 表格增删行列
// ---------------------------------------------------------------------------

/// 表格示意 + 右下角加减号。
///
/// `by_row` 决定格子的排布方向，好让「加行」和「加列」能一眼分开：
/// 横排格子 = 动行，竖排格子 = 动列。
fn table_glyph(p: &Painter, r: Rect, c: Color32, by_row: bool, plus: bool) {
    if by_row {
        for k in 0..3 {
            let y = 0.18 + 0.24 * k as f32;
            seg(p, u(r, 0.14, y), u(r, 0.62, y), 1.3, soft(c, 200));
        }
        for k in 0..2 {
            let x = 0.14 + 0.48 * k as f32;
            seg(p, u(r, x, 0.18), u(r, x, 0.66), 1.1, soft(c, 160));
        }
    } else {
        for k in 0..3 {
            let x = 0.18 + 0.22 * k as f32;
            seg(p, u(r, x, 0.18), u(r, x, 0.66), 1.3, soft(c, 200));
        }
        for k in 0..2 {
            let y = 0.18 + 0.48 * k as f32;
            seg(p, u(r, 0.18, y), u(r, 0.62, y), 1.1, soft(c, 160));
        }
    }
    if plus {
        seg(p, u(r, 0.84, 0.56), u(r, 0.84, 0.86), 1.8, c);
    }
    seg(p, u(r, 0.70, 0.71), u(r, 0.98, 0.71), 1.8, c);
}

pub fn table_add_row(p: &Painter, r: Rect, c: Color32) {
    table_glyph(p, r, c, true, true);
}

pub fn table_del_row(p: &Painter, r: Rect, c: Color32) {
    table_glyph(p, r, c, true, false);
}

pub fn table_add_col(p: &Painter, r: Rect, c: Color32) {
    table_glyph(p, r, c, false, true);
}

pub fn table_del_col(p: &Painter, r: Rect, c: Color32) {
    table_glyph(p, r, c, false, false);
}

// ---------------------------------------------------------------------------
// 文字样式
// ---------------------------------------------------------------------------

/// 字母 A 的近似轮廓（三角两笔 + 中间横杠），用于字号图标。
fn a_glyph(p: &Painter, r: Rect, c: Color32, x0: f32, x1: f32) {
    let mid = (x0 + x1) / 2.0;
    pline(p, r, &[(x0, 0.78), (mid, 0.22), (x1, 0.78)], 1.5, c);
    seg(p, u(r, x0 + 0.05, 0.58), u(r, x1 - 0.05, 0.58), 1.3, c);
}

/// 字号变大：A + 加号。
pub fn fmt_size_up(p: &Painter, r: Rect, c: Color32) {
    a_glyph(p, r, c, 0.10, 0.54);
    seg(p, u(r, 0.76, 0.36), u(r, 0.76, 0.72), 1.8, c);
    seg(p, u(r, 0.58, 0.54), u(r, 0.94, 0.54), 1.8, c);
}

/// 字号变小：A + 减号。
pub fn fmt_size_down(p: &Painter, r: Rect, c: Color32) {
    a_glyph(p, r, c, 0.10, 0.54);
    seg(p, u(r, 0.58, 0.54), u(r, 0.94, 0.54), 1.8, c);
}

/// 加粗：一支很粗的竖笔 + 上下基线。
pub fn fmt_bold(p: &Painter, r: Rect, c: Color32) {
    pfill(
        p,
        r,
        &[(0.40, 0.20), (0.60, 0.20), (0.60, 0.80), (0.40, 0.80)],
        c,
    );
    seg(p, u(r, 0.24, 0.20), u(r, 0.76, 0.20), 1.1, soft(c, 170));
    seg(p, u(r, 0.24, 0.80), u(r, 0.76, 0.80), 1.1, soft(c, 170));
}

/// 斜体：斜竖笔 + 上下基线。
pub fn fmt_italic(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.42, 0.20), u(r, 0.58, 0.80), 1.8, c);
    seg(p, u(r, 0.24, 0.20), u(r, 0.76, 0.20), 1.1, soft(c, 170));
    seg(p, u(r, 0.24, 0.80), u(r, 0.76, 0.80), 1.1, soft(c, 170));
}

/// 下划线：U 形状 + 一条下划线。
pub fn fmt_underline(p: &Painter, r: Rect, c: Color32) {
    pline(p, r, &[(0.30, 0.24), (0.30, 0.54)], 1.5, c);
    pline(p, r, &[(0.70, 0.24), (0.70, 0.54)], 1.5, c);
    pline(p, r, &[(0.30, 0.54), (0.50, 0.66), (0.70, 0.54)], 1.5, c);
    seg(p, u(r, 0.20, 0.84), u(r, 0.80, 0.84), 1.9, c);
}

/// 对齐：四条长短不一的横线，按对齐方向贴边。
fn align_lines(p: &Painter, r: Rect, c: Color32, left: bool, right: bool) {
    // (y, 长度)
    let rows: [(f32, f32); 4] = [(0.22, 0.68), (0.42, 0.46), (0.62, 0.60), (0.82, 0.38)];
    for (y, len) in rows {
        let (x0, x1) = if left {
            (0.16, 0.16 + len)
        } else if right {
            (1.0 - 0.16 - len, 1.0 - 0.16)
        } else {
            ((1.0 - len) / 2.0, (1.0 + len) / 2.0)
        };
        seg(p, u(r, x0, y), u(r, x1, y), 1.5, c);
    }
}

pub fn align_left(p: &Painter, r: Rect, c: Color32) {
    align_lines(p, r, c, true, false);
}

pub fn align_center(p: &Painter, r: Rect, c: Color32) {
    align_lines(p, r, c, false, false);
}

pub fn align_right(p: &Painter, r: Rect, c: Color32) {
    align_lines(p, r, c, false, true);
}

// ---------------------------------------------------------------------------
// 层级 / 锁定 / 编组
// ---------------------------------------------------------------------------

/// 置顶：实心块压到最前 + 向上箭头。
pub fn bring_front(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.16, 0.42, 0.56, 0.82, 1.4, 1.4, soft(c, 160));
    boxf(p, r, 0.16, 0.42, 0.56, 0.82, 1.4, c);
    seg(p, u(r, 0.70, 0.86), u(r, 0.70, 0.26), 1.5, c);
    pline(p, r, &[(0.56, 0.40), (0.70, 0.22), (0.84, 0.40)], 1.5, c);
}

/// 置底：实心块沉到最后 + 向下箭头。
pub fn send_back(p: &Painter, r: Rect, c: Color32) {
    boxf(p, r, 0.16, 0.18, 0.56, 0.58, 1.4, c);
    boxs(p, r, 0.16, 0.18, 0.56, 0.58, 1.4, 1.4, soft(c, 160));
    seg(p, u(r, 0.70, 0.14), u(r, 0.70, 0.74), 1.5, c);
    pline(p, r, &[(0.56, 0.60), (0.70, 0.78), (0.84, 0.60)], 1.5, c);
}

/// 上移一层：空心块 + 向上箭头。
pub fn layer_up(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.16, 0.42, 0.56, 0.82, 1.4, 1.4, c);
    seg(p, u(r, 0.70, 0.86), u(r, 0.70, 0.26), 1.5, c);
    pline(p, r, &[(0.56, 0.40), (0.70, 0.22), (0.84, 0.40)], 1.5, c);
}

/// 下移一层：空心块 + 向下箭头。
pub fn layer_down(p: &Painter, r: Rect, c: Color32) {
    boxs(p, r, 0.16, 0.18, 0.56, 0.58, 1.4, 1.4, c);
    seg(p, u(r, 0.70, 0.14), u(r, 0.70, 0.74), 1.5, c);
    pline(p, r, &[(0.56, 0.60), (0.70, 0.78), (0.84, 0.60)], 1.5, c);
}

/// 解锁：锁体 + 向右抬起的锁梁。
pub fn unlock(p: &Painter, r: Rect, c: Color32) {
    boxf(p, r, 0.28, 0.48, 0.72, 0.82, 1.5, c);
    pline(
        p,
        r,
        &[
            (0.36, 0.48),
            (0.36, 0.34),
            (0.50, 0.24),
            (0.64, 0.34),
            (0.64, 0.40),
        ],
        1.4,
        c,
    );
}

/// 编组：虚线外框 + 框里两个块。
pub fn group(p: &Painter, r: Rect, c: Color32) {
    for (x, y) in [(0.18, 0.18), (0.66, 0.18), (0.18, 0.66), (0.66, 0.66)] {
        seg(p, u(r, x, y), u(r, x + 0.16, y), 1.2, soft(c, 160));
        seg(p, u(r, x, y), u(r, x, y + 0.16), 1.2, soft(c, 160));
    }
    boxf(p, r, 0.30, 0.30, 0.52, 0.52, 1.0, c);
    boxf(p, r, 0.50, 0.50, 0.72, 0.72, 1.0, c);
}

/// 取消编组：两个错开的块 + 一条断开线。
pub fn ungroup(p: &Painter, r: Rect, c: Color32) {
    boxf(p, r, 0.16, 0.14, 0.46, 0.44, 1.0, c);
    boxf(p, r, 0.54, 0.56, 0.84, 0.86, 1.0, c);
    seg(p, u(r, 0.56, 0.16), u(r, 0.84, 0.44), 1.3, soft(c, 190));
}

pub fn arrow_down(p: &Painter, r: Rect, c: Color32) {
    seg(p, u(r, 0.50, 0.22), u(r, 0.50, 0.74), 1.5, c);
    pline(p, r, &[(0.32, 0.58), (0.50, 0.76), (0.68, 0.58)], 1.5, c);
}

/// 按工具分派图标。
pub fn tool_icon(t: rustynote_foundation::Tool, p: &Painter, r: Rect, c: Color32) {
    use rustynote_foundation::Tool as T;
    match t {
        T::Select => tool_select(p, r, c),
        T::Pen => tool_pen(p, r, c),
        T::Highlighter => tool_highlighter(p, r, c),
        T::SmartPen => tool_smart_pen(p, r, c),
        T::EraserObject => tool_eraser_object(p, r, c),
        T::EraserStroke => tool_eraser_stroke(p, r, c),
        T::Text => tool_text(p, r, c),
        T::Shape => tool_shape(p, r, c),
        T::Line => tool_line(p, r, c),
        T::Image => tool_image(p, r, c),
        T::Document => tool_document(p, r, c),
        T::Screenshot => tool_screenshot(p, r, c),
        T::Laser => tool_laser(p, r, c),
        T::Hand => tool_hand(p, r, c),
        T::Magnifier => tool_magnifier(p, r, c),
    }
}

/// 图形缩略图（图形选择面板用）。
pub fn shape_icon(k: rustynote_foundation::ShapeKind, p: &Painter, r: Rect, c: Color32) {
    use rustynote_foundation::ShapeKind as K;
    let w = 1.4;
    match k {
        K::Rect => boxs(p, r, 0.18, 0.26, 0.82, 0.74, 1.0, w, c),
        K::RoundRect => boxs(p, r, 0.18, 0.26, 0.82, 0.74, 8.0, w, c),
        K::Ellipse => {
            p.add(Shape::ellipse_stroke(
                u(r, 0.50, 0.50),
                egui::Vec2::new(r.width() * 0.32, r.height() * 0.24),
                Stroke::new(w, c),
            ));
        }
        K::Triangle => ploop(p, r, &[(0.50, 0.22), (0.84, 0.76), (0.16, 0.76)], w, c),
        K::RightTriangle => ploop(p, r, &[(0.20, 0.76), (0.80, 0.76), (0.20, 0.22)], w, c),
        K::Rhombus => ploop(
            p,
            r,
            &[(0.50, 0.20), (0.84, 0.50), (0.50, 0.80), (0.16, 0.50)],
            w,
            c,
        ),
        K::Pentagon => {
            let pts: Vec<(f32, f32)> = (0..5)
                .map(|i| {
                    let a = std::f32::consts::TAU * (i as f32) / 5.0 - std::f32::consts::FRAC_PI_2;
                    (0.5 + a.cos() * 0.32, 0.5 + a.sin() * 0.30)
                })
                .collect();
            ploop(p, r, &pts, w, c);
        }
        K::Hexagon => {
            let pts: Vec<(f32, f32)> = (0..6)
                .map(|i| {
                    let a = std::f32::consts::TAU * (i as f32) / 6.0;
                    (0.5 + a.cos() * 0.34, 0.5 + a.sin() * 0.28)
                })
                .collect();
            ploop(p, r, &pts, w, c);
        }
        K::Star => {
            let mut pts: Vec<(f32, f32)> = Vec::with_capacity(10);
            for i in 0..10 {
                let rad = if i % 2 == 0 { 0.32 } else { 0.14 };
                let a = std::f32::consts::TAU * (i as f32) / 10.0 - std::f32::consts::FRAC_PI_2;
                pts.push((0.5 + a.cos() * rad, 0.5 + a.sin() * rad * 1.1));
            }
            ploop(p, r, &pts, w, c);
        }
        K::Heart => {
            let pts: Vec<(f32, f32)> = (0..24)
                .map(|i| {
                    let t = std::f32::consts::TAU * (i as f32) / 24.0;
                    let x = 16.0 * t.sin().powi(3) / 40.0;
                    let y = -(13.0 * t.cos()
                        - 5.0 * (2.0 * t).cos()
                        - 2.0 * (3.0 * t).cos()
                        - (4.0 * t).cos())
                        / 40.0;
                    (0.5 + x, 0.52 + y)
                })
                .collect();
            ploop(p, r, &pts, w, c);
        }
        K::Arrow => {
            pline(p, r, &[(0.16, 0.50), (0.84, 0.50)], w, c);
            pline(p, r, &[(0.66, 0.34), (0.86, 0.50), (0.66, 0.66)], w, c);
        }
        K::DoubleArrow => {
            pline(p, r, &[(0.18, 0.50), (0.82, 0.50)], w, c);
            pline(p, r, &[(0.30, 0.36), (0.16, 0.50), (0.30, 0.64)], w, c);
            pline(p, r, &[(0.70, 0.36), (0.84, 0.50), (0.70, 0.64)], w, c);
        }
        K::Bracket => {
            pline(
                p,
                r,
                &[(0.36, 0.22), (0.22, 0.22), (0.22, 0.78), (0.36, 0.78)],
                w,
                c,
            );
            pline(
                p,
                r,
                &[(0.64, 0.22), (0.78, 0.22), (0.78, 0.78), (0.64, 0.78)],
                w,
                c,
            );
        }
        K::Cylinder => {
            p.add(Shape::ellipse_stroke(
                u(r, 0.50, 0.28),
                egui::Vec2::new(r.width() * 0.30, r.height() * 0.12),
                Stroke::new(w, c),
            ));
            pline(p, r, &[(0.20, 0.28), (0.20, 0.72)], w, c);
            pline(p, r, &[(0.80, 0.28), (0.80, 0.72)], w, c);
            pline(
                p,
                r,
                &[(0.20, 0.72), (0.34, 0.84), (0.66, 0.84), (0.80, 0.72)],
                w,
                c,
            );
        }
        K::Parallelogram => ploop(
            p,
            r,
            &[(0.32, 0.24), (0.86, 0.24), (0.68, 0.76), (0.14, 0.76)],
            w,
            c,
        ),
        K::Trapezoid => ploop(
            p,
            r,
            &[(0.34, 0.24), (0.66, 0.24), (0.84, 0.76), (0.16, 0.76)],
            w,
            c,
        ),
        K::Cross => ploop(
            p,
            r,
            &[
                (0.40, 0.20),
                (0.60, 0.20),
                (0.60, 0.40),
                (0.80, 0.40),
                (0.80, 0.60),
                (0.60, 0.60),
                (0.60, 0.80),
                (0.40, 0.80),
                (0.40, 0.60),
                (0.20, 0.60),
                (0.20, 0.40),
                (0.40, 0.40),
            ],
            w,
            c,
        ),
        K::Check => pline(p, r, &[(0.22, 0.54), (0.42, 0.74), (0.80, 0.26)], 1.8, c),
        K::Cloud => {
            pline(p, r, &[(0.26, 0.66), (0.66, 0.66)], w, c);
            p.add(Shape::ellipse_stroke(
                u(r, 0.38, 0.52),
                egui::Vec2::new(r.width() * 0.16, r.height() * 0.14),
                Stroke::new(w, c),
            ));
            p.add(Shape::ellipse_stroke(
                u(r, 0.60, 0.54),
                egui::Vec2::new(r.width() * 0.18, r.height() * 0.16),
                Stroke::new(w, c),
            ));
        }
    }
}
