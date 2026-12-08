//! 抓屏：显示器枚举、整屏 / 区域取帧、变化区域检测。
//!
//! 帧统一为 RGBA8（每像素 4 字节，行优先）。

use std::time::{SystemTime, UNIX_EPOCH};

use crate::err::CastError;

/// 抓屏源。
#[derive(Clone, Debug, PartialEq)]
pub enum CaptureSource {
    /// 主显示器。
    PrimaryDisplay,
    /// 指定显示器（xcap 显示器 id）。
    Display(u32),
    /// 虚拟桌面坐标下的矩形区域。
    Region { x: i32, y: i32, w: u32, h: u32 },
    /// 合成测试图（移动渐变 + 帧号 + 灰阶条）。
    ///
    /// 用途有二：
    /// 1. 无桌面会话（CI、远程/无人值守）下验证编码→分片→传输→解码全链路；
    /// 2. 投影对位：把测试卡投到幕布上检查拉伸与色偏。
    TestPattern {
        width: u32,
        height: u32,
        /// 每秒生成的帧号（由调用方传入，仅用于画面上的计数与运动）。
        tick: u64,
    },
}

/// 一帧 RGBA8 图像。
#[derive(Clone, Debug, PartialEq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub ts_ms: u64,
}

impl CapturedFrame {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>, ts_ms: u64) -> Self {
        Self {
            width,
            height,
            pixels,
            ts_ms,
        }
    }

    /// 分配一帧全零图像。
    pub fn blank(width: u32, height: u32, ts_ms: u64) -> Self {
        Self {
            width,
            height,
            pixels: vec![0u8; width as usize * height as usize * 4],
            ts_ms,
        }
    }

    pub fn stride(&self) -> usize {
        self.width as usize * 4
    }

    /// 尺寸与像素长度自洽检查。
    pub fn is_consistent(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.pixels.len() == self.width as usize * self.height as usize * 4
    }
}

/// 当前毫秒时间戳。
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl CaptureSource {
    /// 枚举显示器：`(id, 名称, 宽, 高)`。无显示器或权限不足时返回空表。
    pub fn list_displays() -> Vec<(u32, String, u32, u32)> {
        let mons = match xcap::Monitor::all() {
            Ok(m) => m,
            Err(e) => {
                log::warn!("capture: 枚举显示器失败 {}", e);
                return Vec::new();
            }
        };
        let mut out = Vec::with_capacity(mons.len());
        for m in mons {
            let id = match m.id() {
                Ok(v) => v,
                Err(e) => {
                    log::warn!("capture: 读取显示器 id 失败 {}", e);
                    continue;
                }
            };
            let name = m.name().unwrap_or_else(|_| format!("Display {id}"));
            let w = m.width().unwrap_or(0);
            let h = m.height().unwrap_or(0);
            out.push((id, name, w, h));
        }
        out
    }

    /// 抓取一帧。
    pub fn grab(&self) -> Result<CapturedFrame, CastError> {
        match self {
            CaptureSource::PrimaryDisplay => {
                let m = pick_primary()?;
                grab_monitor(&m)
            }
            CaptureSource::TestPattern {
                width,
                height,
                tick,
            } => Ok(test_pattern(*width, *height, *tick)),
            CaptureSource::Display(id) => {
                let m = pick_display(*id)?;
                grab_monitor(&m)
            }
            CaptureSource::Region { x, y, w, h } => {
                if *w == 0 || *h == 0 {
                    return Err(CastError::Capture("区域尺寸为 0".into()));
                }
                let m = pick_at_point(*x, *y)?;
                let mx = m.x().unwrap_or(0);
                let my = m.y().unwrap_or(0);
                let lx = (*x - mx).max(0) as u32;
                let ly = (*y - my).max(0) as u32;
                let mw = m.width().unwrap_or(0);
                let mh = m.height().unwrap_or(0);
                let rw = (*w).min(mw.saturating_sub(lx)).max(1);
                let rh = (*h).min(mh.saturating_sub(ly)).max(1);
                let img = m.capture_region(lx, ly, rw, rh).map_err(map_xcap)?;
                to_frame(img)
            }
        }
    }
}

fn map_xcap(e: xcap::XCapError) -> CastError {
    CastError::Capture(e.to_string())
}

/// 合成测试图：移动彩色渐变 + 顶部灰阶条 + 每秒移动的方块。
///
/// 只依赖帧号（`tick`），因此是**确定性**的，适合断言「收到的第 N 帧内容正确」。
pub fn test_pattern(width: u32, height: u32, tick: u64) -> CapturedFrame {
    let w = width.max(2);
    let h = height.max(2);
    let mut px = vec![0u8; w as usize * h as usize * 4];
    let t = tick as f32;
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            // 渐变底：随 tick 缓慢平移，保证连续帧之间有整体变化
            let fx = (x as f32 + t * 3.0) / w as f32;
            let fy = (y as f32 + t * 1.5) / h as f32;
            let mut r = (fx * 255.0) as u8;
            let mut g = (fy * 255.0) as u8;
            let mut b = (((fx + fy) * 0.5) * 255.0) as u8;
            // 顶部 1/8 高度画 8 级灰阶条（用于检查色偏与伽马）
            if y < h / 8 {
                let step = (x * 8 / w).min(7);
                let v = (step * 255 / 7) as u8;
                r = v;
                g = v;
                b = v;
            }
            // 一个随 tick 水平移动的白色方块（判断运动与丢帧）
            let bw = (w / 16).max(4);
            let bx = ((t * 40.0) as u32) % w.saturating_sub(bw).max(1);
            if x >= bx && x < bx + bw && y >= h / 2 && y < h / 2 + bw {
                r = 255;
                g = 255;
                b = 255;
            }
            px[o] = r;
            px[o + 1] = g;
            px[o + 2] = b;
            px[o + 3] = 255;
        }
    }
    CapturedFrame::new(w, h, px, now_ms())
}

fn pick_primary() -> Result<xcap::Monitor, CastError> {
    let mons = xcap::Monitor::all().map_err(map_xcap)?;
    if mons.is_empty() {
        return Err(CastError::Capture("没有可用显示器".into()));
    }
    for m in &mons {
        if m.is_primary().unwrap_or(false) {
            return Ok(m.clone());
        }
    }
    Ok(mons[0].clone())
}

fn pick_display(id: u32) -> Result<xcap::Monitor, CastError> {
    let mons = xcap::Monitor::all().map_err(map_xcap)?;
    for m in mons {
        if m.id().unwrap_or(u32::MAX) == id {
            return Ok(m);
        }
    }
    Err(CastError::NotFound(format!("显示器 {id}")))
}

fn pick_at_point(x: i32, y: i32) -> Result<xcap::Monitor, CastError> {
    match xcap::Monitor::from_point(x, y) {
        Ok(m) => Ok(m),
        Err(e) => {
            log::warn!("capture: from_point({x},{y}) 失败 {}，回退主显示器", e);
            pick_primary()
        }
    }
}

fn grab_monitor(m: &xcap::Monitor) -> Result<CapturedFrame, CastError> {
    let img = m.capture_image().map_err(map_xcap)?;
    to_frame(img)
}

/// xcap re-export 的 RGBA 图像类型。
pub type FrameImage = xcap::image::RgbaImage;

fn to_frame(img: FrameImage) -> Result<CapturedFrame, CastError> {
    let w = img.width();
    let h = img.height();
    let px = img.into_raw();
    let f = CapturedFrame::new(w, h, px, now_ms());
    if !f.is_consistent() {
        return Err(CastError::Capture(format!(
            "像素长度与尺寸不符 {w}x{h} len={}",
            f.pixels.len()
        )));
    }
    Ok(f)
}

/// 变化区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl DirtyRect {
    pub fn full(w: u32, h: u32) -> Self {
        Self { x: 0, y: 0, w, h }
    }

    pub fn area(&self) -> usize {
        self.w as usize * self.h as usize
    }

    /// 变化像素占比（0.0 ~ 1.0）。
    pub fn ratio(&self, w: u32, h: u32) -> f32 {
        let total = w as usize * h as usize;
        if total == 0 {
            return 0.0;
        }
        self.area() as f32 / total as f32
    }
}

/// 对齐到 16 像素边界并夹在画布内。
pub fn align_rect(r: DirtyRect, w: u32, h: u32) -> DirtyRect {
    let x0 = (r.x / 16) * 16;
    let y0 = (r.y / 16) * 16;
    let x1 = ((r.x + r.w).div_ceil(16) * 16).min(w);
    let y1 = ((r.y + r.h).div_ceil(16) * 16).min(h);
    DirtyRect {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0).max(1),
        h: y1.saturating_sub(y0).max(1),
    }
}

/// 帧间差检测状态。持有上一帧并按行扫描出变化包围盒。
#[derive(Default)]
pub struct DiffState {
    prev: Vec<u8>,
    w: u32,
    h: u32,
    frames: u64,
}

impl DiffState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.prev.clear();
        self.w = 0;
        self.h = 0;
    }

    pub fn dims(&self) -> Option<(u32, u32)> {
        if self.prev.is_empty() {
            None
        } else {
            Some((self.w, self.h))
        }
    }

    pub fn prev(&self) -> Option<&[u8]> {
        if self.prev.is_empty() {
            None
        } else {
            Some(&self.prev)
        }
    }

    /// 已比对帧数。
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// 与上一帧比较并更新状态。
    ///
    /// 返回 `None` 表示画面无变化；首帧或尺寸变化返回整屏矩形。
    pub fn analyse(&mut self, f: &CapturedFrame) -> Option<DirtyRect> {
        self.frames += 1;
        if !f.is_consistent() {
            return None;
        }
        let (w, h) = (f.width, f.height);
        if self.prev.len() != f.pixels.len() || self.w != w || self.h != h {
            self.prev = f.pixels.clone();
            self.w = w;
            self.h = h;
            return Some(DirtyRect::full(w, h));
        }
        let stride = w as usize * 4;
        let mut min_y = h;
        let mut max_y = 0u32;
        let mut min_x = w;
        let mut max_x = 0u32;
        let mut any = false;
        for y in 0..h as usize {
            let a = &self.prev[y * stride..(y + 1) * stride];
            let b = &f.pixels[y * stride..(y + 1) * stride];
            if a == b {
                continue;
            }
            any = true;
            let mut first = 0usize;
            while first < w as usize && a[first * 4..first * 4 + 4] == b[first * 4..first * 4 + 4] {
                first += 1;
            }
            let mut last = w as usize;
            while last > first && a[(last - 1) * 4..last * 4] == b[(last - 1) * 4..last * 4] {
                last -= 1;
            }
            if first < min_x as usize {
                min_x = first as u32;
            }
            if last as u32 > max_x {
                max_x = last as u32;
            }
            if (y as u32) < min_y {
                min_y = y as u32;
            }
            max_y = y as u32;
        }
        self.prev.copy_from_slice(&f.pixels);
        if !any {
            return None;
        }
        Some(align_rect(
            DirtyRect {
                x: min_x,
                y: min_y,
                w: max_x - min_x,
                h: max_y - min_y + 1,
            },
            w,
            h,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, fill: u8) -> CapturedFrame {
        CapturedFrame::new(w, h, vec![fill; w as usize * h as usize * 4], 1)
    }

    fn set_px(f: &mut CapturedFrame, x: u32, y: u32, v: u8) {
        let i = (y as usize * f.width as usize + x as usize) * 4;
        f.pixels[i] = v;
        f.pixels[i + 1] = v;
        f.pixels[i + 2] = v;
        f.pixels[i + 3] = 255;
    }

    #[test]
    fn list_displays_never_panics() {
        // 无显示器环境（服务会话 / CI）应返回空表而不是 panic。
        let v = CaptureSource::list_displays();
        println!("displays={:?}", v);
        assert!(v.len() < 64);
    }

    #[test]
    fn test_pattern_is_deterministic_and_valid() {
        let a = test_pattern(64, 48, 7);
        let b = test_pattern(64, 48, 7);
        assert!(a.is_consistent());
        assert_eq!(a.pixels, b.pixels, "同一 tick 的测试图必须逐像素一致");
        // 不同 tick 必须不同（否则判断不出丢帧/卡住）
        let c = test_pattern(64, 48, 8);
        assert_ne!(a.pixels, c.pixels, "不同 tick 的测试图应不同");
    }

    #[test]
    fn test_pattern_has_grayscale_bar_and_moving_block() {
        let f = test_pattern(160, 80, 0);
        assert!(f.is_consistent());
        // 顶部灰阶条：最左接近黑，最右接近白
        let left = f.pixels[0];
        let last_row_px = ((159usize * 4) as usize).min(f.pixels.len() - 4);
        let right = f.pixels[last_row_px];
        assert!(left < 40, "灰阶条左端应偏黑，实际 {left}");
        assert!(right > 200, "灰阶条右端应偏白，实际 {right}");
        // 存在纯白像素（移动方块）
        assert!(f
            .pixels
            .chunks_exact(4)
            .any(|p| p[0] == 255 && p[1] == 255 && p[2] == 255));
    }

    #[test]
    fn test_pattern_source_grab_works_without_desktop() {
        // 这条不依赖真实桌面，因此在无桌面会话下也能验证内容通路
        let src = CaptureSource::TestPattern {
            width: 32,
            height: 24,
            tick: 3,
        };
        let f = src.grab().expect("测试图抓取不应失败");
        assert_eq!((f.width, f.height), (32, 24));
        assert!(f.is_consistent());
    }

    #[test]
    fn test_pattern_differs_across_ticks_so_diff_detects_change() {
        let mut d = DiffState::new();
        let f1 = test_pattern(64, 64, 0);
        let _ = d.analyse(&f1);
        let f2 = test_pattern(64, 64, 1);
        assert!(d.analyse(&f2).is_some(), "tick 变化后应检测到变化区");
    }

    #[test]
    fn first_frame_is_full_rect() {
        let mut d = DiffState::new();
        let f = frame(64, 32, 7);
        let r = d.analyse(&f).expect("首帧应为全屏");
        assert_eq!(r, DirtyRect::full(64, 32));
        assert_eq!(d.frames(), 1);
        assert!(d.dims().is_some());
    }

    #[test]
    fn identical_frame_reports_none() {
        let mut d = DiffState::new();
        let f = frame(64, 64, 3);
        let _ = d.analyse(&f);
        assert!(d.analyse(&f).is_none(), "完全相同的帧不应产生变化区");
    }

    #[test]
    fn small_change_yields_small_rect() {
        let mut d = DiffState::new();
        let mut f = frame(128, 128, 0);
        let _ = d.analyse(&f);
        set_px(&mut f, 20, 30, 200);
        let r = d.analyse(&f).expect("应有变化");
        // 对齐到 16 像素后包围盒仍远小于整屏。
        assert!(r.area() * 8 < 128 * 128, "变化区应远小于整屏: {:?}", r);
        assert!(r.x <= 20 && r.y <= 30);
    }

    #[test]
    fn size_change_is_full_rect() {
        let mut d = DiffState::new();
        let _ = d.analyse(&frame(64, 64, 1));
        let r = d.analyse(&frame(100, 50, 1)).expect("尺寸变化应为全屏");
        assert_eq!(r, DirtyRect::full(100, 50));
    }

    #[test]
    fn align_rect_clamps() {
        let r = DirtyRect {
            x: 15,
            y: 1,
            w: 3,
            h: 3,
        };
        let a = align_rect(r, 100, 100);
        assert_eq!(a.x, 0);
        assert_eq!(a.y, 0);
        assert_eq!(a.w, 32);
        assert_eq!(a.h, 16);
        let b = align_rect(
            DirtyRect {
                x: 90,
                y: 96,
                w: 40,
                h: 40,
            },
            100,
            100,
        );
        assert_eq!(b.x + b.w, 100);
        assert_eq!(b.y + b.h, 100);
    }

    #[test]
    fn blank_frame_is_consistent() {
        let f = CapturedFrame::blank(4, 3, 0);
        assert!(f.is_consistent());
        assert_eq!(f.pixels.len(), 4 * 3 * 4);
        assert_eq!(f.stride(), 16);
    }

    #[test]
    fn region_zero_size_errors() {
        let s = CaptureSource::Region {
            x: 0,
            y: 0,
            w: 0,
            h: 10,
        };
        assert!(matches!(s.grab(), Err(CastError::Capture(_))));
    }
}
