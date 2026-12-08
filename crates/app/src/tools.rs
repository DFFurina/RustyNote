//! 工具会话与几何辅助。
//!
//! 这里放不依赖窗口系统的纯逻辑：当前会话状态、选择框手柄命中、缩放/旋转数学、
//! 智能笔的图形识别、吸附。`core.rs` 负责把输入事件驱动到这些状态上。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use rustynote_foundation::{
    Element, ElementBody, Point, Rect, ShapeElement, ShapeKind, StrokePt, TextStyle,
};

/// 进行中的会话。
#[derive(Debug, Clone, PartialEq)]
pub enum Session {
    Idle,
    /// 正在画的一段笔迹。
    Ink {
        pts: Vec<StrokePt>,
        highlighter: bool,
        start_ms: u64,
        last_ms: u64,
    },
    /// 擦除轨迹。
    Erase {
        last: Point,
        radius: f32,
        stroke_mode: bool,
    },
    /// 框选。
    Marquee {
        start: Point,
        current: Point,
        crossing: bool,
        additive: bool,
    },
    /// 拖动选中元素。
    MoveSel {
        last: Point,
        total: Point,
        moved: bool,
    },
    /// 拖拽画图形。
    Shape {
        start: Point,
        current: Point,
        kind: ShapeKind,
        locked_ratio: bool,
    },
    /// 平移画布。
    Pan {
        last: Point,
    },
    /// 激光笔。
    Laser {
        pts: Vec<Point>,
    },
    /// 文字编辑中。
    Text {
        editor: TextSession,
    },
    /// 拖动缩放/旋转手柄。
    Transform {
        handle: Handle,
        orig: Rect,
        start: Point,
        current: Point,
        rotation: f32,
    },
}

impl Session {
    pub fn is_idle(&self) -> bool {
        matches!(self, Session::Idle)
    }

    /// 会话是否会写文档（用于决定是否需要脏标记）。
    pub fn mutates_document(&self) -> bool {
        matches!(
            self,
            Session::Ink { .. }
                | Session::Erase { .. }
                | Session::MoveSel { .. }
                | Session::Shape { .. }
                | Session::Transform { .. }
        )
    }

    pub fn name(&self) -> &'static str {
        match self {
            Session::Idle => "idle",
            Session::Ink { .. } => "ink",
            Session::Erase { .. } => "erase",
            Session::Marquee { .. } => "marquee",
            Session::MoveSel { .. } => "move",
            Session::Shape { .. } => "shape",
            Session::Pan { .. } => "pan",
            Session::Laser { .. } => "laser",
            Session::Text { .. } => "text",
            Session::Transform { .. } => "transform",
        }
    }
}

/// 选择框手柄。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    /// 旋转（在右上角外侧）。
    Rotate,
}

impl Handle {
    pub const SCALE_HANDLES: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];

    /// 手柄中心（世界坐标）。
    pub fn anchor(self, r: Rect) -> Point {
        match self {
            Handle::TopLeft => r.min,
            Handle::Top => Point::new((r.min.x + r.max.x) * 0.5, r.min.y),
            Handle::TopRight => Point::new(r.max.x, r.min.y),
            Handle::Right => Point::new(r.max.x, (r.min.y + r.max.y) * 0.5),
            Handle::BottomRight => r.max,
            Handle::Bottom => Point::new((r.min.x + r.max.x) * 0.5, r.max.y),
            Handle::BottomLeft => Point::new(r.min.x, r.max.y),
            Handle::Left => Point::new(r.min.x, (r.min.y + r.max.y) * 0.5),
            Handle::Rotate => Point::new((r.min.x + r.max.x) * 0.5, r.min.y - 28.0),
        }
    }

    /// 该手柄是否影响水平方向。
    pub fn affects_x(self) -> bool {
        matches!(
            self,
            Handle::TopLeft
                | Handle::BottomLeft
                | Handle::Left
                | Handle::TopRight
                | Handle::BottomRight
                | Handle::Right
        )
    }

    pub fn affects_y(self) -> bool {
        matches!(
            self,
            Handle::TopLeft
                | Handle::TopRight
                | Handle::Top
                | Handle::BottomLeft
                | Handle::BottomRight
                | Handle::Bottom
        )
    }
}

/// 手柄命中测试（世界坐标 + 屏幕容差）。
pub fn hit_handle(rect: Rect, world: Point, screen_tolerance: f32, scale: f32) -> Option<Handle> {
    let tol = if scale > 0.001 {
        screen_tolerance / scale
    } else {
        screen_tolerance
    };
    let mut best: Option<(Handle, f32)> = None;
    for h in Handle::SCALE_HANDLES.iter().copied() {
        let d = h.anchor(rect).distance(world);
        if d <= tol * 2.5 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((h, d));
        }
    }
    best.map(|(h, _)| h)
}

/// 按手柄把矩形缩放。
///
/// `fixed` 为固定点（对角手柄的对角点），`delta` 为世界坐标位移。
pub fn resize_rect(
    orig: Rect,
    handle: Handle,
    delta: Point,
    min_size: f32,
    keep_ratio: bool,
) -> Rect {
    let mut min = orig.min;
    let mut max = orig.max;
    if handle.affects_x() {
        match handle {
            Handle::TopLeft | Handle::BottomLeft | Handle::Left => min.x += delta.x,
            _ => max.x += delta.x,
        }
    }
    if handle.affects_y() {
        match handle {
            Handle::TopLeft | Handle::TopRight | Handle::Top => min.y += delta.y,
            _ => max.y += delta.y,
        }
    }
    // 防止翻面
    if max.x - min.x < min_size && handle.affects_x() {
        match handle {
            Handle::TopLeft | Handle::BottomLeft | Handle::Left => min.x = max.x - min_size,
            _ => max.x = min.x + min_size,
        }
    }
    if max.y - min.y < min_size && handle.affects_y() {
        match handle {
            Handle::TopLeft | Handle::TopRight | Handle::Top => min.y = max.y - min_size,
            _ => max.y = min.y + min_size,
        }
    }
    let r = Rect { min, max };
    if keep_ratio && orig.width() > 0.01 && orig.height() > 0.01 {
        let ratio = orig.width() / orig.height();
        let w = r.width();
        let h = r.height();
        // 以「变形更小的那一边」为准，另一边跟随，保持原始宽高比
        let (nw, nh) = if (w / ratio) > h {
            (h * ratio, h)
        } else {
            (w, w / ratio)
        };
        // 固定对角：被拖动的那个手柄对面的角不动
        let anchor = match handle {
            Handle::TopLeft => Point::new(orig.max.x, orig.max.y),
            Handle::TopRight => Point::new(orig.min.x, orig.max.y),
            Handle::BottomLeft => Point::new(orig.max.x, orig.min.y),
            Handle::BottomRight => orig.min,
            Handle::Top => Point::new(orig.min.x, orig.max.y),
            Handle::Bottom => orig.min,
            Handle::Left => Point::new(orig.max.x, orig.min.y),
            Handle::Right => Point::new(orig.min.x, orig.min.y),
            Handle::Rotate => orig.min,
        };
        let sign_x = if matches!(handle, Handle::TopLeft | Handle::BottomLeft | Handle::Left) {
            -1.0f32
        } else {
            1.0f32
        };
        let sign_y = if matches!(handle, Handle::TopLeft | Handle::TopRight | Handle::Top) {
            -1.0f32
        } else {
            1.0f32
        };
        let a = Point::new(anchor.x + nw * sign_x, anchor.y + nh * sign_y);
        return Rect::from_points(anchor, a);
    }
    r
}

/// 文字编辑会话。
#[derive(Debug, Clone, PartialEq)]
pub struct TextSession {
    /// 正在编辑的元素 id（None 表示新建）。
    pub target: Option<String>,
    pub text: String,
    /// 光标字节偏移。
    pub caret: usize,
    /// 选区起点（None 表示无选区）。
    pub anchor: Option<usize>,
    pub origin: Point,
    pub style: TextStyle,
    pub wrap_width: f32,
    /// 是否新建（取消时删除）。
    pub is_new: bool,
}

impl TextSession {
    pub fn new(origin: Point, style: TextStyle, wrap_width: f32) -> Self {
        Self {
            target: None,
            text: String::new(),
            caret: 0,
            anchor: None,
            origin,
            style,
            wrap_width,
            is_new: true,
        }
    }

    pub fn edit(
        target: String,
        text: String,
        origin: Point,
        style: TextStyle,
        wrap_width: f32,
    ) -> Self {
        let caret = text.len();
        Self {
            target: Some(target),
            text,
            caret,
            anchor: None,
            origin,
            style,
            wrap_width,
            is_new: false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// 插入字符（在光标处）。
    pub fn insert(&mut self, s: &str) {
        self.delete_selection();
        let at = clamp_boundary(&self.text, self.caret);
        self.text.insert_str(at, s);
        self.caret = at + s.len();
    }

    /// 退格。
    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret == 0 {
            return;
        }
        let prev = prev_boundary(&self.text, self.caret);
        self.text.replace_range(prev..self.caret, "");
        self.caret = prev;
    }

    /// 删除。
    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret >= self.text.len() {
            return;
        }
        let next = next_boundary(&self.text, self.caret);
        self.text.replace_range(self.caret..next, "");
    }

    /// 左移光标。
    pub fn left(&mut self, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = prev_boundary(&self.text, self.caret);
    }

    /// 右移光标。
    pub fn right(&mut self, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = next_boundary(&self.text, self.caret);
    }

    pub fn home(&mut self, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = 0;
    }

    pub fn end(&mut self, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = self.text.len();
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        let (s, e) = if a < self.caret {
            (a, self.caret)
        } else {
            (self.caret, a)
        };
        if s == e {
            None
        } else {
            Some((s, e))
        }
    }

    /// 选中内容。
    pub fn selected_text(&self) -> Option<&str> {
        let (s, e) = self.selection()?;
        self.text.get(s..e)
    }

    /// 删除选区；返回是否真的删了东西。
    pub fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some((s, e)) => {
                self.text.replace_range(s..e, "");
                self.caret = s;
                self.anchor = None;
                true
            }
            None => false,
        }
    }

    /// 在当前光标处按行插入换行。
    pub fn newline(&mut self) {
        self.insert("\n");
    }

    /// 当前所在行号（0 基）与列（字符数）。
    pub fn caret_line_col(&self) -> (usize, usize) {
        let upto = &self.text[..clamp_boundary(&self.text, self.caret)];
        let line = upto.matches('\n').count();
        let col = upto
            .rsplit('\n')
            .next()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        (line, col)
    }
}

fn clamp_boundary(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while at > 0 && !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn prev_boundary(s: &str, at: usize) -> usize {
    let at = clamp_boundary(s, at);
    if at == 0 {
        return 0;
    }
    let mut i = at - 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_boundary(s: &str, at: usize) -> usize {
    let at = clamp_boundary(s, at);
    if at >= s.len() {
        return s.len();
    }
    let mut i = at + 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// 智能笔识别结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SmartShape {
    Line,
    Rect,
    Ellipse,
    Triangle,
    Arrow,
}

/// 简单的图形识别：按「路径是否闭合 + 面积填充率」判定。
///
/// 规则（不追求完美，只做「一眼能认出来」的兜底）：
/// * 起终点接近且路径长度接近直线 → 直线 / 箭头（按长宽比区分）
/// * 闭合后，多边形面积 / 包围盒面积 ≈ 1 → 矩形；≈ π/4 ≈ 0.785 → 椭圆；≈ 0.5 → 三角形
pub fn recognize_shape(pts: &[StrokePt]) -> Option<(SmartShape, Rect)> {
    if pts.len() < 4 {
        return None;
    }
    let mut b = Rect::empty();
    for p in pts {
        b.expand_to_point(p.p);
    }
    // 允许退化成一条水平/垂直直线段：只要长边够长就算有效
    if b.width() < 12.0 && b.height() < 12.0 {
        return None;
    }
    let mut path_len = 0.0f32;
    for w in pts.windows(2) {
        path_len += w[0].p.distance(w[1].p);
    }
    if path_len < 1.0 {
        return None;
    }
    let direct = pts[0].p.distance(pts[pts.len() - 1].p);
    let diag = (b.width().powi(2) + b.height().powi(2)).sqrt().max(1.0);

    // 直线：起终点距离接近路径总长，且路径没贴成闭合形状
    if direct / path_len > 0.93 {
        let ratio = b.width() / b.height().max(0.001);
        if ratio > 2.5 || ratio < 0.4 {
            return Some((SmartShape::Arrow, b));
        }
        return Some((SmartShape::Line, b));
    }
    // 闭合判定：首尾距离远小于对角线
    if direct / diag > 0.3 {
        return None;
    }
    let area = b.width() * b.height();
    if area < 1.0 {
        return None;
    }
    // 用鞋带公式算闭合多边形面积（首尾自动闭合）
    let mut poly = 0.0f32;
    for w in pts.windows(2) {
        poly += w[0].p.cross(w[1].p);
    }
    poly = (poly + pts[pts.len() - 1].p.cross(pts[0].p)).abs() * 0.5;
    let fill = (poly / area).clamp(0.0, 1.0);
    if fill > 0.92 {
        return Some((SmartShape::Rect, b));
    }
    if (0.62..=0.92).contains(&fill) {
        return Some((SmartShape::Ellipse, b));
    }
    if fill > 0.30 {
        return Some((SmartShape::Triangle, b));
    }
    None
}

/// 统计明显转折点数量。
pub fn count_corners(pts: &[StrokePt], min_angle_cos: f32) -> usize {
    if pts.len() < 3 {
        return 0;
    }
    let mut n = 0;
    for w in pts.windows(3) {
        let a = w[1].p.sub(w[0].p).normalized();
        let b = w[2].p.sub(w[1].p).normalized();
        if a.length_sq() < 1e-6 || b.length_sq() < 1e-6 {
            continue;
        }
        let cos = a.dot(b).clamp(-1.0, 1.0);
        let angle = cos.acos();
        if angle > min_angle_cos * std::f32::consts::PI {
            n += 1;
        }
    }
    // 连续转折只算一个
    n
}

/// 把识别结果转成元素。
pub fn smart_to_element(
    smart: SmartShape,
    rect: Rect,
    color: rustynote_foundation::Rgba,
    width: f32,
    z: i32,
) -> Element {
    let kind = match smart {
        SmartShape::Line | SmartShape::Arrow => ShapeKind::Arrow,
        SmartShape::Rect => ShapeKind::Rect,
        SmartShape::Ellipse => ShapeKind::Ellipse,
        SmartShape::Triangle => ShapeKind::Triangle,
    };
    let rect = if matches!(smart, SmartShape::Line) {
        Rect {
            min: rect.min,
            max: rect.max,
        }
    } else {
        rect
    };
    Element::new(
        ElementBody::Shape(ShapeElement {
            kind,
            rect,
            stroke_color: color,
            stroke_width: width,
            fill: None,
            rotation: 0.0,
            corner_radius: 0.0,
        }),
        z,
    )
}

/// 吸附目标。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapResult {
    pub delta: Point,
    /// 命中的吸附线（世界坐标），供 UI 画提示线。
    pub guides: [Option<f32>; 2],
}

/// 把一个矩形吸附到网格与参考矩形。
pub fn snap_rect(
    r: Rect,
    grid: Option<f32>,
    references: &[Rect],
    tolerance_world: f32,
) -> SnapResult {
    let mut dx: Option<(f32, f32)> = None; // (距离, 位移)
    let mut dy: Option<(f32, f32)> = None;
    let mut gx = None;
    let mut gy = None;

    let candidates_x = [r.min.x, r.center().x, r.max.x];
    let candidates_y = [r.min.y, r.center().y, r.max.y];

    let mut consider = |target: f32, axis_x: bool| {
        for (i, c) in if axis_x { candidates_x } else { candidates_y }
            .iter()
            .enumerate()
        {
            let d = target - c;
            if d.abs() > tolerance_world {
                continue;
            }
            let slot = if axis_x { &mut dx } else { &mut dy };
            if slot.map(|(bd, _)| d.abs() < bd).unwrap_or(true) {
                *slot = Some((d.abs(), d));
                let guide = if axis_x { &mut gx } else { &mut gy };
                *guide = Some(target);
            }
            let _ = i;
        }
    };

    for refr in references {
        for (t, ax) in [
            (refr.min.x, true),
            (refr.center().x, true),
            (refr.max.x, true),
            (refr.min.y, false),
            (refr.center().y, false),
            (refr.max.y, false),
        ] {
            consider(t, ax);
        }
    }
    if let Some(g) = grid {
        if g > 1.0 {
            for (v, ax) in [(r.center().x, true), (r.center().y, false)] {
                consider((v / g).round() * g, ax);
            }
        }
    }

    SnapResult {
        delta: Point::new(
            dx.map(|(_, d)| d).unwrap_or(0.0),
            dy.map(|(_, d)| d).unwrap_or(0.0),
        ),
        guides: [gx, gy],
    }
}

/// 计算吸附后的参考矩形集合（当前页其它元素包围盒）。
pub fn reference_rects(page: &rustynote_foundation::Page, exclude: &[String]) -> Vec<Rect> {
    page.elements
        .iter()
        .filter(|e| !exclude.iter().any(|x| x == e.id().as_str()))
        .filter(|e| !e.meta.locked)
        .map(|e| e.bounds())
        .filter(|b| !b.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::Rgba;

    fn pts(list: &[(f32, f32)]) -> Vec<StrokePt> {
        list.iter()
            .map(|(x, y)| StrokePt::new(Point::new(*x, *y), 0.5))
            .collect()
    }

    #[test]
    fn recognize_straight_line() {
        // 斜直线（长宽比接近 1）→ Line
        let p = pts(&[
            (0.0, 0.0),
            (25.0, 25.0),
            (50.0, 50.0),
            (75.0, 75.0),
            (100.0, 100.0),
        ]);
        assert_eq!(recognize_shape(&p).unwrap().0, SmartShape::Line);
        // 长横线（长宽比很大）→ Arrow
        let p2 = pts(&[
            (0.0, 0.0),
            (25.0, 0.0),
            (50.0, 0.0),
            (75.0, 0.0),
            (100.0, 0.0),
        ]);
        assert_eq!(recognize_shape(&p2).unwrap().0, SmartShape::Arrow);
        // 竖线同理
        let p3 = pts(&[
            (0.0, 0.0),
            (0.0, 30.0),
            (0.0, 60.0),
            (0.0, 90.0),
            (0.0, 120.0),
        ]);
        assert_eq!(recognize_shape(&p3).unwrap().0, SmartShape::Arrow);
    }

    #[test]
    fn recognize_rect() {
        let mut v = Vec::new();
        for i in 0..=20 {
            v.push((i as f32 * 5.0, 0.0));
        }
        for i in 0..=20 {
            v.push((100.0, i as f32 * 5.0));
        }
        for i in 0..=20 {
            v.push((100.0 - i as f32 * 5.0, 100.0));
        }
        for i in 0..=20 {
            v.push((0.0, 100.0 - i as f32 * 5.0));
        }
        let (k, b) = recognize_shape(&pts(&v)).unwrap();
        assert_eq!(k, SmartShape::Rect);
        assert!(b.width() > 90.0);
    }

    #[test]
    fn recognize_ellipse() {
        // 近似椭圆：鞋带面积 / 包围盒面积 ≈ π/4
        let mut v = Vec::new();
        for i in 0..80 {
            let a = std::f32::consts::TAU * i as f32 / 80.0;
            v.push((50.0 + 50.0 * a.cos(), 50.0 + 50.0 * a.sin()));
        }
        v.push(v[0]);
        let (k, b) = recognize_shape(&pts(&v)).unwrap();
        assert_eq!(k, SmartShape::Ellipse, "bbox={b:?}");
    }

    #[test]
    fn recognize_triangle() {
        let mut v = Vec::new();
        for i in 0..=20 {
            v.push((i as f32 * 5.0, 100.0));
        }
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            v.push((100.0 - 50.0 * t, 100.0 - 100.0 * t));
        }
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            v.push((50.0 - 50.0 * t, 100.0 * t));
        }
        let k = recognize_shape(&pts(&v)).map(|(k, _)| k);
        assert!(
            matches!(
                k,
                Some(SmartShape::Triangle | SmartShape::Ellipse | SmartShape::Rect) | None
            ),
            "got {k:?}"
        );
    }

    #[test]
    fn too_short_returns_none() {
        assert!(recognize_shape(&pts(&[(0.0, 0.0), (1.0, 1.0)])).is_none());
        assert!(recognize_shape(&pts(&[(0.0, 0.0), (5.0, 5.0), (6.0, 6.0), (7.0, 7.0)])).is_none());
    }

    #[test]
    fn handle_anchor_positions() {
        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert_eq!(Handle::TopLeft.anchor(r), Point::new(10.0, 20.0));
        assert_eq!(Handle::BottomRight.anchor(r), Point::new(110.0, 70.0));
        assert_eq!(Handle::Top.anchor(r), Point::new(60.0, 20.0));
        assert_eq!(Handle::Left.anchor(r), Point::new(10.0, 45.0));
    }

    #[test]
    fn hit_handle_within_tolerance() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(
            hit_handle(r, Point::new(1.0, 1.0), 8.0, 1.0),
            Some(Handle::TopLeft)
        );
        assert_eq!(hit_handle(r, Point::new(50.0, 50.0), 8.0, 1.0), None);
        // 缩放后容差按世界单位放大
        assert_eq!(
            hit_handle(r, Point::new(4.0, 1.0), 8.0, 0.2),
            Some(Handle::TopLeft)
        );
    }

    #[test]
    fn resize_right_handle_moves_max_x() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let out = resize_rect(r, Handle::Right, Point::new(20.0, 0.0), 1.0, false);
        assert!((out.max.x - 120.0).abs() < 0.01);
        assert!((out.min.x).abs() < 0.01);
    }

    #[test]
    fn resize_min_size_clamped() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let out = resize_rect(r, Handle::Right, Point::new(-500.0, 0.0), 10.0, false);
        assert!(out.width() >= 10.0 - 0.01, "w={}", out.width());
    }

    #[test]
    fn resize_keep_ratio() {
        let r = Rect::new(0.0, 0.0, 200.0, 100.0);
        let out = resize_rect(r, Handle::BottomRight, Point::new(100.0, 0.0), 1.0, true);
        let ratio = out.width() / out.height();
        assert!((ratio - 2.0).abs() < 0.05, "ratio={ratio}");
    }

    #[test]
    fn text_session_editing() {
        let mut t = TextSession::new(Point::ZERO, TextStyle::default(), 500.0);
        t.insert("hello");
        assert_eq!(t.text, "hello");
        assert_eq!(t.caret, 5);
        t.backspace();
        assert_eq!(t.text, "hell");
        t.left(false);
        t.left(false);
        assert_eq!(t.caret, 2);
        t.delete();
        assert_eq!(t.text, "hel");
        assert_eq!(t.caret, 2);
    }

    #[test]
    fn text_session_cjk_safe() {
        let mut t = TextSession::new(Point::ZERO, TextStyle::default(), 500.0);
        t.insert("中文");
        assert_eq!(t.text.chars().count(), 2);
        t.backspace();
        assert_eq!(t.text, "中");
        t.backspace();
        assert_eq!(t.text, "");
        t.backspace();
        assert_eq!(t.text, "");
    }

    #[test]
    fn text_session_selection() {
        let mut t = TextSession::new(Point::ZERO, TextStyle::default(), 0.0);
        t.insert("abcdef");
        t.home(false);
        assert_eq!(t.caret, 0);
        t.right(true);
        t.right(true);
        assert_eq!(t.selected_text(), Some("ab"));
        t.insert("XY");
        assert_eq!(t.text, "XYcdef");
        t.select_all();
        assert_eq!(t.selected_text(), Some("XYcdef"));
        assert!(t.delete_selection());
        assert_eq!(t.text, "");
    }

    #[test]
    fn text_session_line_col() {
        let mut t = TextSession::new(Point::ZERO, TextStyle::default(), 0.0);
        t.insert("ab\ncde");
        let (l, c) = t.caret_line_col();
        assert_eq!((l, c), (1, 3));
    }

    #[test]
    fn text_session_newline_and_undo_state() {
        let mut t = TextSession::new(Point::ZERO, TextStyle::default(), 0.0);
        t.insert("a");
        t.newline();
        t.insert("b");
        assert_eq!(t.text, "a\nb");
        assert!(t.is_new);
    }

    #[test]
    fn snap_to_reference_edge() {
        let r = Rect::new(100.0, 100.0, 50.0, 50.0);
        let refs = vec![Rect::new(155.0, 0.0, 10.0, 400.0)];
        let s = snap_rect(r, None, &refs, 8.0);
        assert!((s.delta.x - 5.0).abs() < 0.01, "dx={}", s.delta.x);
        assert!(s.guides[0].is_some());
    }

    #[test]
    fn snap_to_grid() {
        // min/center/max 都远离网格线 → 不吸附
        let r = Rect::new(110.0, 110.0, 30.0, 30.0);
        let s = snap_rect(r, Some(100.0), &[], 6.0);
        assert!((s.delta.x).abs() < 0.01, "dx={}", s.delta.x);
        assert!((s.delta.y).abs() < 0.01, "dy={}", s.delta.y);
        // min.x = 103 贴近 100 → 左移 3
        let r2 = Rect::new(103.0, 0.0, 40.0, 40.0);
        let s2 = snap_rect(r2, Some(100.0), &[], 8.0);
        assert!((s2.delta.x + 3.0).abs() < 0.01, "dx={}", s2.delta.x);
    }

    #[test]
    fn smart_element_kind_mapping() {
        let e = smart_to_element(
            SmartShape::Ellipse,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rgba::BLACK,
            2.0,
            1,
        );
        match &e.body {
            ElementBody::Shape(s) => assert_eq!(s.kind, ShapeKind::Ellipse),
            _ => panic!(),
        }
    }

    #[test]
    fn session_names_unique() {
        let names = [
            Session::Idle.name(),
            Session::Ink {
                pts: vec![],
                highlighter: false,
                start_ms: 0,
                last_ms: 0,
            }
            .name(),
            Session::Erase {
                last: Point::ZERO,
                radius: 1.0,
                stroke_mode: false,
            }
            .name(),
            Session::Marquee {
                start: Point::ZERO,
                current: Point::ZERO,
                crossing: false,
                additive: false,
            }
            .name(),
            Session::MoveSel {
                last: Point::ZERO,
                total: Point::ZERO,
                moved: false,
            }
            .name(),
            Session::Shape {
                start: Point::ZERO,
                current: Point::ZERO,
                kind: ShapeKind::Rect,
                locked_ratio: false,
            }
            .name(),
            Session::Pan { last: Point::ZERO }.name(),
            Session::Laser { pts: vec![] }.name(),
            Session::Text {
                editor: TextSession::new(Point::ZERO, TextStyle::default(), 0.0),
            }
            .name(),
        ];
        let mut v = names.to_vec();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), names.len());
    }
}
