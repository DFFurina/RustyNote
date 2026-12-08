//! 右下角提示：最后 0.6 秒淡出。

use egui::{Align2, Color32, Id, Order, Vec2};

use crate::state::UiCtx;
use crate::theme::Theme;

/// 淡出时长（秒）。
const FADE: f32 = 0.6;
/// 默认显示时长（秒），app 用它初始化 `UiCtx::toast` 的剩余秒。
pub const TOAST_SECONDS: f32 = 3.0;

/// 画提示气泡。剩余秒数由 app 传入。
pub fn show(ctx: &egui::Context, t: &Theme, p: &UiCtx<'_>) {
    let Some((text, remain)) = p.toast.as_ref() else {
        return;
    };
    let alpha = (remain / FADE).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    let a = (alpha * 255.0).round() as u8;
    let bg = Color32::from_rgba_unmultiplied(
        t.toast_bg.r(),
        t.toast_bg.g(),
        t.toast_bg.b(),
        (alpha * 235.0) as u8,
    );
    let fg = Color32::from_rgba_unmultiplied(255, 255, 255, a);

    egui::Area::new(Id::new("rn_toast"))
        .order(Order::Foreground)
        .interactable(false)
        .anchor(
            Align2::RIGHT_BOTTOM,
            Vec2::new(-(t.pad * 2.0), -(t.toolbar_h + t.pad * 2.0)),
        )
        .show(ctx, |ui| {
            let galley = ui.painter().layout_no_wrap(
                text.clone(),
                egui::FontId::new(t.font, egui::FontFamily::Proportional),
                fg,
            );
            let size = galley.size() + Vec2::new(t.pad * 2.4, t.pad * 1.2);
            let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, t.corner(), bg);
            painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
        });
}
