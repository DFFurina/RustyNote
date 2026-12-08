# 接线吸附功能 + 清理无用 API 警告
import sys

sys.stdout.reconfigure(encoding='utf-8')

p = 'D:/RustyNote/crates/app/src/core.rs'
s = open(p, encoding='utf-8-sig').read()

reps = [
    # 1) snap_guides -> snap_hint（一个矩形，供叠加层画虚线提示）
    (
        """    /// 吸附参考（上一帧计算，供渲染画提示线）。
    pub snap_guides: [Option<f32>; 2],""",
        """    /// 吸附命中时的提示框（世界坐标，供叠加层绘制）。
    pub snap_hint: Option<Rect>,""",
    ),
    ("""            snap_guides: [None, None],""", """            snap_hint: None,"""),
    (
        """        self.session = Session::Idle;
        self.snap_guides = [None, None];
    }""",
        """        self.session = Session::Idle;
        self.snap_hint = None;
    }""",
    ),
    # 2) 新增吸附计算
    (
        """    /// 把包围盒变化映射到选中元素：目前支持平移 + 等比缩放（图形/图片/文字）。""",
        """    /// 把某页其它元素的包围盒 + 网格作为吸附参考，返回需要追加的位移。
    ///
    /// `moving` 是「移动后」的目标包围盒；返回的位移需要额外加到本次移动上。
    fn snap_delta(&mut self, moving: Rect, exclude: &[String]) -> Point {
        if !self.cfg.snap_enabled {
            self.snap_hint = None;
            return Point::ZERO;
        }
        let refs = reference_rects(self.scene.current_page(), exclude);
        let tol = self.view.px_to_world(self.cfg.snap_tolerance.max(1.0));
        let grid = if self.bg_style == BackgroundStyle::Grid {
            Some(40.0)
        } else if self.bg_style == BackgroundStyle::Dots {
            Some(40.0)
        } else {
            None
        };
        let r = snap_rect(moving, grid, &refs, tol);
        if r.delta.x.abs() > 0.0 || r.delta.y.abs() > 0.0 {
            self.snap_hint = Some(moving.translate(r.delta));
        } else {
            self.snap_hint = None;
        }
        r.delta
    }

    /// 把包围盒变化映射到选中元素：目前支持平移 + 等比缩放（图形/图片/文字）。""",
    ),
    # 3) 拖动选中元素时应用吸附
    (
        """            Session::MoveSel { last, total, moved } => {
                let d = world.sub(last);
                if !moved && self.gesture.dragging(world) {
                    self.scene.translate_selection(total.add(d));
                    self.session = Session::MoveSel { last: world, total: total.add(d), moved: true };
                } else if moved {
                    self.scene.translate_selection(d);
                    self.session = Session::MoveSel { last: world, total: total.add(d), moved: true };
                } else {
                    self.session = Session::MoveSel { last: world, total, moved };
                }
            }""",
        """            Session::MoveSel { last, total, moved } => {
                let d = world.sub(last);
                if !moved && self.gesture.dragging(world) {
                    self.scene.translate_selection(total.add(d));
                    self.session = Session::MoveSel { last: world, total: total.add(d), moved: true };
                } else if moved {
                    // 先按原始位移走，再按吸附结果补一次（吸附以当前包围盒为准）
                    self.scene.translate_selection(d);
                    let mut t = total.add(d);
                    if let Some(b) = self.scene.selection_bounds() {
                        let ids: Vec<String> = self.scene.selection().ids().to_vec();
                        let sd = self.snap_delta(b, &ids);
                        if sd.x.abs() > 0.0 || sd.y.abs() > 0.0 {
                            self.scene.translate_selection(sd);
                            t = t.add(sd);
                        }
                    }
                    self.session = Session::MoveSel { last: world, total: t, moved: true };
                } else {
                    self.session = Session::MoveSel { last: world, total, moved };
                }
            }""",
    ),
    # 4) 松手时清掉提示
    (
        """            Session::MoveSel { .. } => {}""",
        """            Session::MoveSel { .. } => self.snap_hint = None,""",
    ),
    # 5) 图形落定时应用吸附
    (
        """            Session::Shape { start, current, kind, .. } => {
                let r = Rect::from_points(start, current);
                if r.width() > 3.0 || r.height() > 3.0 {
                    let id = self.scene.add_shape(kind, r, self.pen.color, self.pen.width, None);""",
        """            Session::Shape { start, current, kind, .. } => {
                let mut r = Rect::from_points(start, current);
                let sd = self.snap_delta(r, &[]);
                r = r.translate(sd);
                self.snap_hint = None;
                if r.width() > 3.0 || r.height() > 3.0 {
                    let id = self.scene.add_shape(kind, r, self.pen.color, self.pen.width, None);""",
    ),
]
for old, new in reps:
    if old not in s:
        print('MISS:', old.splitlines()[0][:70])
    else:
        s = s.replace(old, new)
        print('OK  :', old.splitlines()[0][:70])

# 6) 去掉不再使用的 caret_world / center_page，并把有意保留的公开 API 标注允许 dead_code
s = s.replace(
    """    /// 屏幕光标（文字编辑时的插入符）世界坐标。
    pub fn caret_world(&self) -> Option<Point> {
        let Session::Text { editor } = &self.session else { return None };
        let (line, col) = editor.caret_line_col();
        let lh = editor.style.size * editor.style.line_spacing.max(1.0);
        Some(Point::new(editor.origin.x + col as f32 * editor.style.size * 0.58, editor.origin.y + line as f32 * lh))
    }

""",
    "",
)
s = s.replace(
    """    fn center_page(&mut self) {
        let p = self.scene.current_page().clone();
        self.view.center_on(Rect::new(0.0, 0.0, p.size.width, p.size.height), 8.0);
    }

""",
    "",
)

# 模块级 allow：这是刻意保留的公开 API 面（外壳/测试/后续功能会用到）
s = s.replace(
    "//! 本模块**不依赖窗口系统与 GPU**，只依赖 foundation / scene / cast / platform，\n//! 因此工具交互、快捷键、投屏状态机都能用单元测试覆盖。窗口与渲染在 `main.rs`。\n",
    "//! 本模块**不依赖窗口系统与 GPU**，只依赖 foundation / scene / cast / platform，\n//! 因此工具交互、快捷键、投屏状态机都能用单元测试覆盖。窗口与渲染在 `main.rs`。\n//!\n//! 这里保留了一批外壳当前尚未调用的查询/操作接口（撤销撤销、录制目录、缓存统计等），\n//! 属于刻意的公开 API 面，故整体允许 dead_code。\n#![allow(dead_code)]\n",
)
open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('core.rs written')
