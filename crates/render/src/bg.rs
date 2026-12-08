//! 背景样式：8 种 `BackgroundStyle` 的线段 / 点阵生成（世界坐标）。
//!
//! 线色统一取背景色的对比色并压低不透明度，保证在深浅底色上都可见。

use crate::mesh::{col4, QuadBatch};
use rustynote_foundation::{BackgroundStyle, Point, Rect, Rgba};

/// 一条背景线。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BgLine {
    pub a: Point,
    pub b: Point,
    pub w: f32,
    pub color: Rgba,
}

/// 一个背景点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BgDot {
    pub c: Point,
    pub r: f32,
    pub color: Rgba,
}

/// 背景几何。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BgGeom {
    pub lines: Vec<BgLine>,
    pub dots: Vec<BgDot>,
}

/// 单张页面最多生成的背景线数量（防超大页面爆内存）。
const MAX_LINES: usize = 40_000;

impl BgGeom {
    fn hline(&mut self, r: Rect, y: f32, w: f32, c: Rgba) {
        if self.lines.len() < MAX_LINES {
            self.lines.push(BgLine {
                a: Point::new(r.min.x, y),
                b: Point::new(r.max.x, y),
                w,
                color: c,
            });
        }
    }

    fn vline(&mut self, r: Rect, x: f32, w: f32, c: Rgba) {
        if self.lines.len() < MAX_LINES {
            self.lines.push(BgLine {
                a: Point::new(x, r.min.y),
                b: Point::new(x, r.max.y),
                w,
                color: c,
            });
        }
    }

    fn dash_h(&mut self, r: Rect, y: f32, w: f32, c: Rgba, dash: &mut Vec<BgLine>) {
        let mut x = r.min.x;
        let step = 8.0;
        while x < r.max.x {
            let e = (x + step * 0.5).min(r.max.x);
            dash.push(BgLine {
                a: Point::new(x, y),
                b: Point::new(e, y),
                w,
                color: c,
            });
            x += step;
        }
    }
}

/// 生成背景几何。`page` 为页面世界矩形，`bg` 为页面底色。
pub fn build(style: BackgroundStyle, page: Rect, bg: Rgba) -> BgGeom {
    let mut g = BgGeom::default();
    let base = bg.contrasting();
    let weak = base.with_alpha(0.16);
    let mid = base.with_alpha(0.30);
    let strong = base.with_alpha(0.42);
    let w = page.width();
    let h = page.height();
    if w <= 0.0 || h <= 0.0 {
        return g;
    }
    match style {
        BackgroundStyle::Plain => {}
        BackgroundStyle::Grid => {
            let s = 40.0;
            let mut y = page.min.y;
            while y <= page.max.y + 0.01 {
                g.hline(page, y, 1.0, weak);
                y += s;
            }
            let mut x = page.min.x;
            while x <= page.max.x + 0.01 {
                g.vline(page, x, 1.0, weak);
                x += s;
            }
        }
        BackgroundStyle::Dots => {
            let s = 40.0;
            let mut y = page.min.y + s * 0.5;
            while y <= page.max.y {
                let mut x = page.min.x + s * 0.5;
                while x <= page.max.x {
                    if g.dots.len() < MAX_LINES {
                        g.dots.push(BgDot {
                            c: Point::new(x, y),
                            r: 1.6,
                            color: mid,
                        });
                    }
                    x += s;
                }
                y += s;
            }
        }
        BackgroundStyle::SquareGrid => {
            let cell = 100.0;
            let rows = (h / cell).ceil().max(1.0) as usize;
            let cols = (w / cell).ceil().max(1.0) as usize;
            for r in 0..=rows {
                let y = page.min.y + r as f32 * cell;
                g.hline(page, y.min(page.max.y), 1.0, weak);
            }
            for c in 0..=cols {
                let x = page.min.x + c as f32 * cell;
                g.vline(page, x.min(page.max.x), 1.0, weak);
            }
            let mut dash = Vec::new();
            for r in 0..rows {
                let yc = (page.min.y + (r as f32 + 0.5) * cell).min(page.max.y);
                for c in 0..cols {
                    let x0 = page.min.x + c as f32 * cell;
                    let x1 = (x0 + cell).min(page.max.x);
                    let cell_r = Rect::new(x0, page.min.y, x1 - x0, h);
                    g.dash_h(cell_r, yc, 1.0, mid, &mut dash);
                    let mut y = page.min.y + r as f32 * cell;
                    while y < page.min.y + (r as f32 + 1.0) * cell && y <= page.max.y {
                        let e = (y + 4.0).min(page.max.y);
                        dash.push(BgLine {
                            a: Point::new((x0 + x1) * 0.5, y),
                            b: Point::new((x0 + x1) * 0.5, e),
                            w: 1.0,
                            color: mid,
                        });
                        y += 8.0;
                    }
                }
            }
            for l in dash {
                if g.lines.len() < MAX_LINES {
                    g.lines.push(l);
                }
            }
        }
        BackgroundStyle::PinyinFourLine => {
            let row = 120.0;
            let mut y0 = page.min.y;
            while y0 < page.max.y {
                for (k, alpha_hi) in [
                    (0.0, false),
                    (1.0 / 3.0, true),
                    (2.0 / 3.0, true),
                    (1.0, false),
                ] {
                    let y = (y0 + row * k).min(page.max.y);
                    let c = if alpha_hi { mid } else { strong };
                    if !alpha_hi && k > 0.9 {
                        g.hline(page, y, 1.2, c);
                    } else if alpha_hi {
                        let mut dash = Vec::new();
                        g.dash_h(page, y, 1.0, c, &mut dash);
                        for l in dash {
                            if g.lines.len() < MAX_LINES {
                                g.lines.push(l);
                            }
                        }
                    } else {
                        g.hline(page, y, 1.2, c);
                    }
                }
                y0 += row;
            }
        }
        BackgroundStyle::EnglishFourLine => {
            let row = 90.0;
            let mut y0 = page.min.y;
            while y0 < page.max.y {
                g.hline(page, y0.min(page.max.y), 1.0, weak);
                g.hline(page, (y0 + row / 3.0).min(page.max.y), 1.0, weak);
                g.hline(page, (y0 + row * 2.0 / 3.0).min(page.max.y), 1.0, weak);
                g.hline(page, (y0 + row).min(page.max.y), 1.6, strong);
                y0 += row;
            }
        }
        BackgroundStyle::MusicStaff => {
            let gap = 14.0;
            let staff_h = gap * 4.0;
            let between = 70.0;
            let mut y0 = page.min.y + 40.0;
            while y0 + staff_h < page.max.y {
                for i in 0..5 {
                    g.hline(page, y0 + i as f32 * gap, 1.0, mid);
                }
                y0 += staff_h + between;
            }
        }
        BackgroundStyle::Ruled => {
            let s = 48.0;
            let mut y = page.min.y + s;
            while y <= page.max.y {
                g.hline(page, y, 1.0, weak);
                y += s;
            }
        }
    }
    g
}

/// 背景几何 → 顶点（世界坐标，未变换）。
pub fn quads(g: &BgGeom) -> QuadBatch {
    let mut b = QuadBatch::new();
    for l in &g.lines {
        b.push_line(l.a, l.b, l.w * 0.5, col4(l.color, 1.0));
    }
    for d in &g.dots {
        b.push_dot(d.c, d.r, col4(d.color, 1.0));
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Rect {
        Rect::new(0.0, 0.0, 1600.0, 900.0)
    }

    #[test]
    fn plain_has_no_geometry() {
        let g = build(BackgroundStyle::Plain, page(), Rgba::WHITE);
        assert!(g.lines.is_empty() && g.dots.is_empty());
    }

    #[test]
    fn grid_line_counts() {
        let g = build(BackgroundStyle::Grid, page(), Rgba::WHITE);
        // 横向 900/40+1 = 23，纵向 1600/40+1 = 41
        assert_eq!(g.lines.iter().filter(|l| l.a.y == l.b.y).count(), 23);
        assert_eq!(g.lines.iter().filter(|l| l.a.x == l.b.x).count(), 41);
    }

    #[test]
    fn ruled_only_horizontal() {
        let g = build(BackgroundStyle::Ruled, page(), Rgba::WHITE);
        assert!(g.lines.iter().all(|l| l.a.y == l.b.y));
        assert_eq!(g.lines.len(), 18);
    }

    #[test]
    fn music_staff_five_lines_per_group() {
        let g = build(BackgroundStyle::MusicStaff, page(), Rgba::WHITE);
        assert!(g.lines.len() >= 5);
        assert_eq!(g.lines.len() % 5, 0);
    }

    #[test]
    fn dots_are_inside_page() {
        let g = build(BackgroundStyle::Dots, page(), Rgba::WHITE);
        assert!(!g.dots.is_empty());
        assert!(g.dots.iter().all(|d| page().contains(d.c)));
    }

    #[test]
    fn dark_background_uses_light_lines() {
        let g = build(BackgroundStyle::Ruled, page(), Rgba::from_hex(0x1E1E22));
        assert!(g.lines[0].color.r > 0.5);
    }

    #[test]
    fn quads_non_empty_for_all_styles() {
        for s in BackgroundStyle::ALL {
            let g = build(s, page(), Rgba::WHITE);
            let q = quads(&g);
            if s == BackgroundStyle::Plain {
                assert_eq!(q.len(), 0);
            } else {
                assert!(!q.is_empty(), "{:?}", s);
            }
        }
    }
}
