//! 输入事件抽象。
//!
//! 平台层（winit）把原始事件归一化成这里的类型，`AppCore` 只处理归一化事件，
//! 这样工具会话与快捷键逻辑可以脱离窗口系统做单元测试。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use rustynote_foundation::Point;

/// 修饰键状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// macOS 的 Command 键（其它平台恒 false）。
    pub meta: bool,
}

impl Mods {
    pub fn none() -> Self {
        Self::default()
    }

    /// 通用「命令键」：Windows/Linux 是 Ctrl，macOS 是 Command。
    pub fn command(&self) -> bool {
        if cfg!(target_os = "macos") {
            self.meta
        } else {
            self.ctrl
        }
    }
}

/// 归一化按键。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Delete,
    Escape,
    Enter,
    Tab,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Function(u8),
}

/// 一次输入事件。
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    PointerDown {
        p: Point,
        button: u8,
        pressure: f32,
        time_ms: u64,
        mods: Mods,
    },
    PointerMove {
        p: Point,
        pressure: f32,
        time_ms: u64,
        mods: Mods,
    },
    PointerUp {
        p: Point,
        button: u8,
        time_ms: u64,
        mods: Mods,
    },
    PointerLeave,
    /// 滚轮；`ctrl` 为真时表示缩放（触控板捏合也走这里）。
    Wheel {
        p: Point,
        dx: f32,
        dy: f32,
        ctrl: bool,
        mods: Mods,
    },
    Key {
        key: Key,
        pressed: bool,
        mods: Mods,
        text: Option<String>,
    },
    /// 窗口尺寸/DPI 变化。
    Resize {
        width: u32,
        height: u32,
        dpi: f32,
    },
    /// 输入焦点丢失：必须结束进行中的会话。
    FocusLost,
}

impl InputEvent {
    pub fn time_ms(&self) -> u64 {
        match self {
            InputEvent::PointerDown { time_ms, .. } => *time_ms,
            InputEvent::PointerMove { time_ms, .. } => *time_ms,
            InputEvent::PointerUp { time_ms, .. } => *time_ms,
            _ => 0,
        }
    }

    pub fn point(&self) -> Option<Point> {
        match self {
            InputEvent::PointerDown { p, .. }
            | InputEvent::PointerMove { p, .. }
            | InputEvent::PointerUp { p, .. }
            | InputEvent::Wheel { p, .. } => Some(*p),
            _ => None,
        }
    }

    pub fn pressure(&self) -> f32 {
        match self {
            InputEvent::PointerDown { pressure, .. } | InputEvent::PointerMove { pressure, .. } => {
                *pressure
            }
            _ => 0.0,
        }
    }
}

/// 指针按钮编号（与 winit 对齐）。
pub const BTN_LEFT: u8 = 0;
pub const BTN_RIGHT: u8 = 1;
pub const BTN_MIDDLE: u8 = 2;
/// 触摸 / 笔尖统一使用左键编号。
pub const BTN_TOUCH: u8 = 0;

/// 双击判定间隔。
pub const DOUBLE_CLICK_MS: u64 = 350;
/// 长按判定间隔。
pub const LONG_PRESS_MS: u64 = 550;
/// 拖动起步阈值（像素）。
pub const DRAG_THRESHOLD: f32 = 4.0;

/// 双击 / 长按检测器。
#[derive(Debug, Clone, Default)]
pub struct GestureDetector {
    /// 上一次按下的时刻；None 表示还没按下过（避免 t=0 被误判为双击）。
    last_down: Option<(u64, Point)>,
    down_ms: u64,
    down_pos: Point,
    clicked: bool,
}

impl GestureDetector {
    pub fn on_down(&mut self, p: Point, t: u64) -> bool {
        let is_double = match self.last_down {
            Some((ms, pos)) => t.saturating_sub(ms) <= DOUBLE_CLICK_MS && pos.distance(p) <= 12.0,
            None => false,
        };
        self.down_ms = t;
        self.down_pos = p;
        self.clicked = false;
        if is_double {
            self.last_down = None;
            true
        } else {
            self.last_down = Some((t, p));
            false
        }
    }

    pub fn on_up(&mut self, p: Point, t: u64) -> bool {
        let is_click = t.saturating_sub(self.down_ms) <= LONG_PRESS_MS
            && self.down_pos.distance(p) <= DRAG_THRESHOLD;
        self.clicked = is_click;
        is_click
    }

    pub fn is_long_press(&self, t: u64) -> bool {
        t.saturating_sub(self.down_ms) >= LONG_PRESS_MS && !self.clicked
    }

    pub fn dragging(&self, p: Point) -> bool {
        self.down_pos.distance(p) > DRAG_THRESHOLD
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_key_per_platform() {
        let m = Mods {
            ctrl: true,
            ..Default::default()
        };
        let mm = Mods {
            meta: true,
            ..Default::default()
        };
        if cfg!(target_os = "macos") {
            assert!(mm.command());
            assert!(!m.command());
        } else {
            assert!(m.command());
            assert!(!mm.command());
        }
    }

    #[test]
    fn double_click_detection() {
        let mut g = GestureDetector::default();
        assert!(!g.on_down(Point::new(10.0, 10.0), 100));
        g.on_up(Point::new(10.0, 10.0), 120);
        assert!(g.on_down(Point::new(11.0, 11.0), 200));
    }

    #[test]
    fn double_click_far_apart_is_not_double() {
        let mut g = GestureDetector::default();
        assert!(!g.on_down(Point::new(0.0, 0.0), 0));
        g.on_up(Point::new(0.0, 0.0), 10);
        assert!(!g.on_down(Point::new(100.0, 100.0), 100));
    }

    #[test]
    fn drag_threshold() {
        let mut g = GestureDetector::default();
        g.on_down(Point::new(0.0, 0.0), 0);
        assert!(!g.dragging(Point::new(1.0, 0.0)));
        assert!(g.dragging(Point::new(10.0, 0.0)));
    }

    #[test]
    fn long_press() {
        let mut g = GestureDetector::default();
        g.on_down(Point::new(0.0, 0.0), 1000);
        assert!(!g.is_long_press(1100));
        assert!(g.is_long_press(1600));
    }

    #[test]
    fn event_time_and_point() {
        let e = InputEvent::PointerDown {
            p: Point::new(3.0, 4.0),
            button: 0,
            pressure: 0.5,
            time_ms: 77,
            mods: Mods::none(),
        };
        assert_eq!(e.time_ms(), 77);
        assert_eq!(e.point(), Some(Point::new(3.0, 4.0)));
        assert_eq!(e.pressure(), 0.5);
        assert_eq!(InputEvent::FocusLost.point(), None);
    }
}
