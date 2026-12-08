//! 右侧页面栏：竖向缩略图列表，支持切页、拖拽排序、右键菜单。

use egui::{Rect, RichText, Sense, Ui, Vec2};

use crate::action::{UiAction, UiOutput};
use crate::i18n::{Extra, TextKey};
use crate::icons;
use crate::state::{UiCtx, UiState};
use crate::theme::Theme;
use crate::widgets;

/// 画页面栏（在 `SidePanel::right` 内调用）。
pub fn show(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput, st: &mut UiState) {
    let lang = p.lang;

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} ({})", lang.t(TextKey::Pages), p.page_count))
                .color(t.fg)
                .size(t.font),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_btn(
                ui,
                t,
                t.row_h,
                icons::plus,
                false,
                true,
                lang.t(TextKey::AddPage),
            )
            .clicked()
            {
                out.push(UiAction::AddPage);
            }
        });
    });
    ui.add_space(t.gap * 0.5);

    let tw = (ui.available_width() - t.gap).max(40.0);
    let th = tw * 9.0 / 16.0;
    let item_h = th + t.row_h + t.gap;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for i in 0..p.page_count {
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), item_h),
                    Sense::click_and_drag(),
                );
                let active = i == p.page;
                let dragging = st.page_drag == Some(i);
                let hovered = resp.hovered();

                let thumb = Rect::from_min_size(
                    egui::pos2(
                        rect.min.x + (rect.width() - tw) * 0.5,
                        rect.min.y + t.gap * 0.5,
                    ),
                    Vec2::new(tw, th),
                );

                if active {
                    ui.painter().rect_filled(rect, t.corner(), t.accent_soft);
                } else if hovered {
                    ui.painter().rect_filled(rect, t.corner(), t.hover);
                }

                // 缩略图：app 填入纹理就画，否则画占位页面。
                match st.thumbnails.get(i) {
                    Some(tex) => {
                        let size = tex.size_vec2();
                        let fit = fit_into(size, thumb.size());
                        let target = Rect::from_center_size(thumb.center(), fit);
                        ui.painter().rect_filled(
                            target,
                            2.0,
                            crate::toolbar::to_color32(p.page_bg),
                        );
                        ui.painter().image(
                            tex.id(),
                            target,
                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    }
                    None => {
                        ui.painter()
                            .rect_filled(thumb, 2.0, crate::toolbar::to_color32(p.page_bg));
                        let g = Rect::from_center_size(
                            thumb.center(),
                            Vec2::splat((th * 0.5).min(28.0)),
                        );
                        icons::page(ui.painter(), g, t.fg_dim);
                    }
                }
                let stroke = if active {
                    egui::Stroke::new(2.0_f32, t.accent)
                } else {
                    egui::Stroke::new(1.0_f32, t.border)
                };
                ui.painter()
                    .rect_stroke(thumb, 2.0, stroke, egui::StrokeKind::Inside);

                // 页码标签。
                let label = format!("{} {}", lang.t(TextKey::Page), i + 1);
                ui.painter().text(
                    egui::pos2(thumb.center().x, thumb.max.y + t.gap * 0.5),
                    egui::Align2::CENTER_TOP,
                    label,
                    egui::FontId::new(t.font_small, egui::FontFamily::Proportional),
                    if active { t.accent } else { t.fg_dim },
                );

                if resp.clicked() && !active {
                    out.push(UiAction::GotoPage(i));
                }

                // ---- 拖拽排序（自己跟踪，避免每帧建大 Vec） ----
                if resp.drag_started() {
                    st.page_drag = Some(i);
                    st.page_drop = Some(i);
                }
                if dragging {
                    if let Some(pos) = ui.ctx().pointer_latest_pos() {
                        if pos.y >= rect.center().y {
                            st.page_drop = Some(i);
                        } else if st.page_drop.is_none() {
                            st.page_drop = Some(i);
                        }
                    }
                    ui.painter().rect_stroke(
                        rect,
                        t.corner(),
                        egui::Stroke::new(2.0_f32, t.accent),
                        egui::StrokeKind::Inside,
                    );
                }
                if resp.drag_stopped() && st.page_drag == Some(i) {
                    if let Some(to) = st.page_drop {
                        if to != i {
                            out.push(UiAction::MovePage(i, to));
                        }
                    }
                    st.page_drag = None;
                    st.page_drop = None;
                }

                // ---- 右键菜单 ----
                resp.context_menu(|ui| {
                    if ui.button(Extra::Duplicate.text(lang)).clicked() {
                        out.push(UiAction::DuplicatePage(i));
                        ui.close();
                    }
                    if ui.button(lang.t(TextKey::DeletePage)).clicked() {
                        out.push(UiAction::DeletePage(i));
                        ui.close();
                    }
                    if ui.button(Extra::MoveUp.text(lang)).clicked() {
                        if i > 0 {
                            out.push(UiAction::MovePage(i, i - 1));
                        }
                        ui.close();
                    }
                    if ui.button(Extra::MoveDown.text(lang)).clicked() {
                        if i + 1 < p.page_count {
                            out.push(UiAction::MovePage(i, i + 1));
                        }
                        ui.close();
                    }
                    if ui.button(lang.t(TextKey::Screenshot)).clicked() {
                        out.push(UiAction::Screenshot);
                        ui.close();
                    }
                });
            }

            ui.add_space(t.gap);

            // 页间上下切换，键盘不可用时也能用。
            ui.horizontal(|ui| {
                if widgets::icon_btn(
                    ui,
                    t,
                    t.row_h,
                    icons::arrow_up,
                    false,
                    p.page > 0,
                    lang.t(TextKey::PageUp),
                )
                .clicked()
                {
                    out.push(UiAction::GotoPage(p.page.saturating_sub(1)));
                }
                if widgets::icon_btn(
                    ui,
                    t,
                    t.row_h,
                    icons::arrow_down,
                    false,
                    p.page + 1 < p.page_count,
                    lang.t(TextKey::PageDown),
                )
                .clicked()
                {
                    out.push(UiAction::GotoPage(
                        (p.page + 1).min(p.page_count.saturating_sub(1)),
                    ));
                }
                if widgets::icon_btn(
                    ui,
                    t,
                    t.row_h,
                    icons::copy,
                    false,
                    true,
                    lang.t(TextKey::DuplicatePage),
                )
                .clicked()
                {
                    out.push(UiAction::DuplicatePage(p.page));
                }
                if widgets::icon_btn(
                    ui,
                    t,
                    t.row_h,
                    icons::trash,
                    false,
                    p.page_count > 1,
                    lang.t(TextKey::DeletePage),
                )
                .clicked()
                {
                    out.push(UiAction::DeletePage(p.page));
                }
            });
        });
}

/// 等比缩放到给定框内。
pub fn fit_into(src: Vec2, dst: Vec2) -> Vec2 {
    if src.x <= 0.0 || src.y <= 0.0 {
        return Vec2::ZERO;
    }
    let k = (dst.x / src.x).min(dst.y / src.y);
    Vec2::new(src.x * k, src.y * k)
}
