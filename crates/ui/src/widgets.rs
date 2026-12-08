//! 通用小部件：全部自绘，保持零额外资源与统一的按下态/悬停态。

use egui::{Color32, Painter, Rect, Response, RichText, Sense, StrokeKind, Ui, Vec2};

use crate::icons;
use crate::theme::Theme;

/// 面板/栏的统一边框。
pub fn panel_frame(t: &Theme) -> egui::Frame {
    egui::Frame::NONE
        .fill(t.panel)
        .inner_margin(egui::Margin::symmetric(t.pad as i8, 4))
}

/// 卡片（浮层内的小块）。
pub fn card_frame(t: &Theme) -> egui::Frame {
    egui::Frame::NONE
        .fill(t.panel_alt)
        .stroke(egui::Stroke::new(1.0_f32, t.border))
        .corner_radius(t.corner())
        .inner_margin(egui::Margin::symmetric(t.pad as i8, (t.pad * 0.625) as i8))
}

/// 自绘图标按钮。
pub fn icon_btn(
    ui: &mut Ui,
    t: &Theme,
    size: f32,
    draw: impl Fn(&Painter, Rect, Color32),
    active: bool,
    enabled: bool,
    tip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(size),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hov = enabled && resp.hovered();
    let p = ui.painter();
    let r = t.corner();
    if active {
        p.rect_filled(rect, r, t.accent_soft);
    } else if hov {
        p.rect_filled(rect, r, t.hover);
    }
    let col = if !enabled {
        t.fg_dim.gamma_multiply(1.0)
    } else if active {
        t.accent
    } else {
        t.fg
    };
    let glyph = Rect::from_center_size(rect.center(), Vec2::splat(t.icon.min(size - 6.0)));
    draw(p, glyph, if enabled { col } else { t.fg_dim });
    if enabled {
        if tip.is_empty() {
            resp
        } else {
            resp.on_hover_text(tip)
        }
    } else if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

/// 自绘文字按钮（有按下态）。
pub fn text_btn(
    ui: &mut Ui,
    t: &Theme,
    text: &str,
    active: bool,
    enabled: bool,
    tip: &str,
) -> Response {
    let font = egui::FontId::new(t.font, egui::FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), t.fg);
    let size = Vec2::new(galley.size().x + t.pad * 2.0, t.row_h);
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hov = enabled && resp.hovered();
    let p = ui.painter();
    if active {
        p.rect_filled(rect, t.corner(), t.accent_soft);
    } else if hov {
        p.rect_filled(rect, t.corner(), t.hover);
    }
    let col = if !enabled {
        t.fg_dim
    } else if active {
        t.accent
    } else {
        t.fg
    };
    let pos = rect.center() - galley.size() / 2.0;
    p.galley(pos, galley, col);
    if !enabled {
        p.rect_stroke(
            rect,
            t.corner(),
            egui::Stroke::new(1.0_f32, t.border),
            StrokeKind::Inside,
        );
    }

    if enabled {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

/// 色块按钮。
pub fn swatch(
    ui: &mut Ui,
    t: &Theme,
    size: f32,
    color: Color32,
    selected: bool,
    tip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, t.corner(), color);
    let border = if selected {
        egui::Stroke::new(2.0_f32, t.accent)
    } else if resp.hovered() {
        egui::Stroke::new(1.0_f32, t.fg_dim)
    } else {
        egui::Stroke::new(1.0_f32, t.border)
    };
    p.rect_stroke(rect, t.corner(), border, StrokeKind::Inside);
    if selected {
        // 选中对勾用对比色，保证深浅底都看得清。
        let g = Rect::from_center_size(rect.center(), Vec2::splat(size - 8.0));
        icons::check(p, g, contrast(color));
    }
    resp.on_hover_text(tip)
}

/// 线宽档位：一段粗细示意。
pub fn width_dot(
    ui: &mut Ui,
    t: &Theme,
    slot: f32,
    width: f32,
    selected: bool,
    tip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(slot), Sense::click());
    let hov = resp.hovered();
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, t.corner(), t.accent_soft);
    } else if hov {
        p.rect_filled(rect, t.corner(), t.hover);
    }
    let col = if selected { t.accent } else { t.fg };
    let vis = width.min(t.icon * 0.6);
    p.circle_filled(rect.center(), (vis * 0.5).max(1.0), col);
    resp.on_hover_text(tip)
}

/// 小标签（胶囊）。
pub fn chip(ui: &mut Ui, t: &Theme, text: &str, color: Color32) {
    let font = egui::FontId::new(t.font_small, egui::FontFamily::Proportional);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let size = Vec2::new(galley.size().x + t.pad * 1.25, t.font_small + 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, t.corner(), with_alpha(color, 40));
    let pos = rect.center() - galley.size() / 2.0;
    p.galley(pos, galley, color);
}

/// 徽标（状态用，比 chip 更实）。
pub fn badge(ui: &mut Ui, t: &Theme, text: &str, color: Color32) {
    let font = egui::FontId::new(t.font_small, egui::FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let size = Vec2::new(galley.size().x + t.pad * 1.6, t.font_small + 8.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, t.corner(), color);
    let pos = rect.center() - galley.size() / 2.0;
    p.galley(pos, galley, Color32::WHITE);
}

/// 小标题 + 下划线。
pub fn section(ui: &mut Ui, t: &Theme, title: &str) {
    ui.add_space(t.gap * 0.5);
    ui.label(RichText::new(title).color(t.fg).size(t.font).strong());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
    ui.painter().line_segment(
        [
            egui::pos2(rect.min.x, rect.center().y),
            egui::pos2(rect.max.x, rect.center().y),
        ],
        egui::Stroke::new(1.0_f32, t.border),
    );
    ui.add_space(t.gap * 0.5);
}

/// 键值行：左暗右亮。
pub fn kv(ui: &mut Ui, t: &Theme, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(t.fg_dim).size(t.font_small));
        ui.add_space(t.gap * 0.5);
        ui.label(RichText::new(value).color(t.fg).size(t.font_small));
    });
}

/// 细条（统计用）。
pub fn bar(ui: &mut Ui, t: &Theme, frac: f32, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 5.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, t.hover);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let filled = Rect::from_min_size(rect.min, Vec2::new(rect.width() * f, rect.height()));
        p.rect_filled(filled, 2.0, color);
    }
}

/// 开关（自绘，带中英标签由调用方拼）。
pub fn toggle(ui: &mut Ui, t: &Theme, on: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 18.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
            changed = true;
        }
        let p = ui.painter();
        let bg = if *on { t.accent } else { t.border };
        p.rect_filled(rect, 9.0, bg);
        let cx = if *on {
            rect.max.x - 9.0
        } else {
            rect.min.x + 9.0
        };
        p.circle_filled(egui::pos2(cx, rect.center().y), 7.0, Color32::WHITE);
        ui.add_space(t.gap * 0.5);
        ui.label(
            RichText::new(label)
                .color(if *on { t.fg } else { t.fg_dim })
                .size(t.font_small),
        );
        resp.on_hover_text(label);
    });
    changed
}

/// 与给定颜色对比更强的黑/白。
pub fn contrast(c: Color32) -> Color32 {
    let lum = 0.2126 * (c.r() as f32) + 0.7152 * (c.g() as f32) + 0.0722 * (c.b() as f32);
    if lum > 140.0 {
        Color32::from_rgb(0x20, 0x20, 0x20)
    } else {
        Color32::WHITE
    }
}

/// 加 alpha。
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}
