//! 底部工具栏：工具组 + 颜色盘 + 线宽 + 右侧动作。
//!
//! 弹层（图形选择、颜色盘、更多菜单、页面菜单）由 `show_popups` 在面板之后绘制，
//! 这样不会被工具栏自身的裁剪区截断。

use egui::{Grid, Rect, RichText, Sense, Ui, Vec2};

use rustynote_foundation::{BackgroundStyle, Palette, PenStyle, Rgba, ShapeKind, TextAlign, Tool};

use crate::action::{UiAction, UiOutput};
use crate::i18n::{background_label, shape_label, tool_label, tool_shortcut, Extra, TextKey};
use crate::icons;
use crate::state::{UiCtx, UiState};
use crate::theme::Theme;
use crate::widgets;

/// 快捷色盘展示的颜色数（其余在展开面板里）。
const QUICK_COLORS: usize = 8;

/// 画工具栏主行。
pub fn show(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput, st: &mut UiState) {
    // 窄窗口下横向可滚，绝不挤爆工具栏、也不裁掉按钮。
    egui::ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal(|ui| row(ui, t, p, out, st));
        });
}

/// 工具栏主行内容。
fn row(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput, st: &mut UiState) {
    let lang = p.lang;
    let bs = t.button * 0.86;

    // ---- 左侧：工具组 ----
    for tool in Tool::ALL {
        let active = p.tool == tool;
        let tip = format!("{} ({})", tool_label(lang, tool), tool_shortcut(tool));
        let draw = |pt: &egui::Painter, r: Rect, c: egui::Color32| icons::tool_icon(tool, pt, r, c);
        let resp = widgets::icon_btn(ui, t, bs, draw, active, true, &tip);
        if resp.clicked() {
            out.push(UiAction::SetTool(tool));
            if matches!(tool, Tool::Shape) {
                st.anchor_shape = Some(resp.rect);
                st.shape_open = !st.shape_open;
            } else {
                st.shape_open = false;
            }
        }
    }

    separator(ui, t);

    // ---- 中间：颜色盘 ----
    let highlighter = p.tool == Tool::Highlighter;
    let colors: &[Rgba] = if highlighter {
        &Palette::HIGHLIGHTER
    } else {
        &Palette::PEN
    };
    let count = if highlighter {
        colors.len()
    } else {
        QUICK_COLORS.min(colors.len())
    };
    for c in colors.iter().take(count) {
        let selected = same_rgba(*c, p.pen.color);
        let tip = hex_label(*c);
        if widgets::swatch(ui, t, bs * 0.72, to_color32(*c), selected, &tip).clicked() {
            out.push(UiAction::SetPenColor(*c));
        }
    }
    if !highlighter {
        let more = widgets::icon_btn(
            ui,
            t,
            bs * 0.72,
            icons::chevron_up,
            st.color_open,
            true,
            Extra::Custom.text(lang),
        );
        st.anchor_color = Some(more.rect);
        if more.clicked() {
            st.color_open = !st.color_open;
        }
    } else {
        st.color_open = false;
    }

    separator(ui, t);

    // ---- 中间：线宽 6 档 ----
    for w in PenStyle::WIDTHS {
        let tip = format!("{} {:.1}", Extra::Width.text(lang), w);
        let selected = (p.pen.width - w).abs() < 0.01;
        if widgets::width_dot(ui, t, bs * 0.62, w, selected, &tip).clicked() {
            out.push(UiAction::SetPenWidth(w));
        }
    }

    separator(ui, t);

    // ---- 中间：填充 / 翻转 ----
    fill_flip_group(ui, t, p, out);

    separator(ui, t);

    // ---- 中间：表格增删行列（作用于选中的表格格子）----
    table_group(ui, t, p, out);

    separator(ui, t);

    // ---- 中间：文字样式（字号档位 / B / I / U / 对齐）----
    text_group(ui, t, p, out);

    separator(ui, t);

    // ---- 右侧：层级 / 锁定 / 编组（作用于选区，无选中一律禁用）----
    layer_group(ui, t, p, out);

    separator(ui, t);

    // ---- 右侧：撤销 / 重做 / 页面 / 投屏 / 更多 ----
    let undo_tip = format!("{} (Ctrl+Z)", lang.t(TextKey::Undo));
    if widgets::icon_btn(ui, t, bs, icons::undo, false, p.can_undo, &undo_tip).clicked() {
        out.push(UiAction::Undo);
    }
    let redo_tip = format!("{} (Ctrl+Y)", lang.t(TextKey::Redo));
    if widgets::icon_btn(ui, t, bs, icons::redo, false, p.can_redo, &redo_tip).clicked() {
        out.push(UiAction::Redo);
    }

    let page_txt = format!(
        "{} {}/{}",
        lang.t(TextKey::Page),
        p.page + 1,
        p.page_count.max(1)
    );
    let page_resp = widgets::text_btn(
        ui,
        t,
        &page_txt,
        st.page_menu_open,
        true,
        lang.t(TextKey::Pages),
    );
    st.anchor_page = Some(page_resp.rect);
    if page_resp.clicked() {
        st.page_menu_open = !st.page_menu_open;
    }

    let casting = !matches!(p.mirror.state, rustynote_foundation::MirrorState::Idle);
    let cast_resp = widgets::icon_btn(
        ui,
        t,
        bs,
        icons::cast,
        casting || st.mirror_open,
        true,
        lang.t(TextKey::Cast),
    );
    if cast_resp.clicked() {
        st.mirror_open = true;
        if casting {
            out.push(UiAction::CastStop);
        } else {
            out.push(UiAction::CastStart);
        }
    }
    if cast_resp.secondary_clicked() {
        st.mirror_open = true;
    }

    let more_resp = widgets::icon_btn(
        ui,
        t,
        bs,
        icons::more,
        st.more_open,
        true,
        Extra::ToolbarMore.text(lang),
    );
    st.anchor_more = Some(more_resp.rect);
    if more_resp.clicked() {
        st.more_open = !st.more_open;
    }

    // 状态提示（跟在动作按钮后面，窄窗口滚动时也能看到）。
    if p.zoom > 0.0 {
        let z = format!("{} {:.0}%", Extra::Zoom.text(lang), p.zoom * 100.0);
        ui.label(RichText::new(z).color(t.fg_dim).size(t.font_small));
    }
    if casting && p.mirror.auto_quality {
        widgets::chip(ui, t, Extra::Auto.text(lang), t.ok);
    }
}

/// 层级 / 锁定 / 编组按钮组。全部作用于当前选区，无选中时禁用。
/// 填充色循环档：无 → 白 → 淡黄 → 淡绿 → 淡蓝 → 无。
///
/// 用档位循环而不是再开一个弹层：填充是低频操作，一个按钮点几下就够，
/// 不值得为它多占一块弹层状态。
const FILL_STEPS: [Option<Rgba>; 5] = [
    None,
    Some(Rgba::WHITE),
    Some(Rgba::from_hex(0xFFF3B0)),
    Some(Rgba::from_hex(0xC8E6C9)),
    Some(Rgba::from_hex(0xBBDEFB)),
];

fn next_fill(cur: Option<Rgba>) -> Option<Rgba> {
    let i = FILL_STEPS.iter().position(|f| *f == cur).unwrap_or(0);
    FILL_STEPS[(i + 1) % FILL_STEPS.len()]
}

/// 填充与翻转。两个翻转按钮只对图片有效，没选中时是禁用态
/// （真按下去而选中的不是图片时，core 会 toast 说明，不静默）。
fn fill_flip_group(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    let lang = p.lang;
    let bs = t.button * 0.86;

    let has_fill = p.shape_fill.is_some();
    // 用 if/else 而不是把函数指针塞进元组：后者容易撞上 clippy 的 type_complexity。
    let clicked = if has_fill {
        widgets::icon_btn(
            ui,
            t,
            bs,
            icons::fill_solid,
            true,
            true,
            Extra::Fill.text(lang),
        )
        .clicked()
    } else {
        widgets::icon_btn(
            ui,
            t,
            bs,
            icons::fill_none,
            false,
            true,
            Extra::NoFill.text(lang),
        )
        .clicked()
    };
    if clicked {
        out.push(UiAction::SetShapeFill(next_fill(p.shape_fill)));
    }

    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::flip_h,
        false,
        p.has_selection,
        Extra::FlipH.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::FlipHorizontal);
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::flip_v,
        false,
        p.has_selection,
        Extra::FlipV.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::FlipVertical);
    }
}

/// 表格增删行列。
///
/// 只在「选中少于两个元素」时禁用——那是最明显的无效情况。选中了别的东西
/// （不是规整表格）时按钮是可用的，core 会在推断失败时给提示，不静默。
fn table_group(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    let lang = p.lang;
    let bs = t.button * 0.86;
    // can_group 就是「选中 ≥2 个」，正好是表格式判断的下界
    let on = p.can_group;

    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::table_add_row,
        false,
        on,
        Extra::AddRow.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::AddTableRow);
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::table_del_row,
        false,
        on,
        Extra::DelRow.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::RemoveTableRow);
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::table_add_col,
        false,
        on,
        Extra::AddCol.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::AddTableCol);
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::table_del_col,
        false,
        on,
        Extra::DelCol.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::RemoveTableCol);
    }
}

/// 文字样式组：字号档位 -/+、B / I / U、三个对齐。
///
/// 这里**不禁用**：即使没选中文字，改的也是「下一次新建文字的默认样式」，
/// 属于有效操作（`core::set_text_style` 会同时改掉选中的文字元素）。
fn text_group(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    let lang = p.lang;
    let bs = t.button * 0.86;

    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::fmt_size_down,
        false,
        true,
        Extra::FontDown.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::SetTextSize(next_font_size(p.text_size, -1)));
    }
    widgets::chip(ui, t, &format!("{:.0}", p.text_size), t.fg_dim);
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::fmt_size_up,
        false,
        true,
        Extra::FontUp.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::SetTextSize(next_font_size(p.text_size, 1)));
    }

    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::fmt_bold,
        p.text_bold,
        true,
        Extra::Bold.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::ToggleBold);
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::fmt_italic,
        p.text_italic,
        true,
        Extra::Italic.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::ToggleItalic);
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::fmt_underline,
        p.text_underline,
        true,
        Extra::Underline.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::ToggleUnderline);
    }

    let a = p.text_align;
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::align_left,
        a == TextAlign::Left,
        true,
        Extra::AlignLeft.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::SetTextAlign(TextAlign::Left));
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::align_center,
        a == TextAlign::Center,
        true,
        Extra::AlignCenter.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::SetTextAlign(TextAlign::Center));
    }
    if widgets::icon_btn(
        ui,
        t,
        bs,
        icons::align_right,
        a == TextAlign::Right,
        true,
        Extra::AlignRight.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::SetTextAlign(TextAlign::Right));
    }
}

/// 字号按**档位**跳，不按 ±1：从 32 调到 96 用 ±1 要点 64 次。
fn next_font_size(cur: f32, dir: i32) -> f32 {
    const STEPS: [f32; 11] = [
        12.0, 16.0, 20.0, 24.0, 32.0, 40.0, 48.0, 64.0, 80.0, 96.0, 128.0,
    ];
    if dir < 0 {
        STEPS
            .iter()
            .rev()
            .find(|&&s| s < cur - 0.5)
            .copied()
            .unwrap_or(STEPS[0])
    } else {
        STEPS
            .iter()
            .find(|&&s| s > cur + 0.5)
            .copied()
            .unwrap_or(STEPS[STEPS.len() - 1])
    }
}

fn layer_group(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    let lang = p.lang;
    let bs = t.button * 0.86;

    if layer_btn(
        ui,
        t,
        bs,
        icons::bring_front,
        false,
        p.has_selection,
        Extra::BringToFront.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::BringToFront);
    }
    if layer_btn(
        ui,
        t,
        bs,
        icons::send_back,
        false,
        p.has_selection,
        Extra::SendToBack.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::SendToBack);
    }
    if layer_btn(
        ui,
        t,
        bs,
        icons::layer_up,
        false,
        p.has_selection,
        Extra::RaiseLayer.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::RaiseLayer);
    }
    if layer_btn(
        ui,
        t,
        bs,
        icons::layer_down,
        false,
        p.has_selection,
        Extra::LowerLayer.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::LowerLayer);
    }

    // 全锁时按钮显示激活态，点一下即解锁
    let lock_tip = if p.all_locked {
        Extra::Unlock.text(lang)
    } else {
        Extra::Lock.text(lang)
    };
    if layer_btn(
        ui,
        t,
        bs,
        icons::lock,
        p.all_locked,
        p.can_lock || p.can_unlock,
        lock_tip,
    )
    .clicked()
    {
        out.push(UiAction::ToggleLock);
    }

    if layer_btn(
        ui,
        t,
        bs,
        icons::group,
        false,
        p.can_group,
        Extra::Group.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::GroupSelection);
    }
    if layer_btn(
        ui,
        t,
        bs,
        icons::ungroup,
        false,
        p.can_ungroup,
        Extra::Ungroup.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::UngroupSelection);
    }
    // `menu_item_w` 返回「是否点了」；`layer_group` 没有菜单的 `close` 变量
    // （那是菜单函数自己的），所以这里不设它。
    let _ = menu_item_w(ui, t, Extra::Clone.text(lang), "", out, UiAction::Clone);
}

/// 自绘图标按钮（本文件内部用的薄封装，省得每处都写 7 个参数）。
fn layer_btn(
    ui: &mut Ui,
    t: &Theme,
    size: f32,
    draw: fn(&egui::Painter, Rect, egui::Color32),
    active: bool,
    enabled: bool,
    tip: &str,
) -> egui::Response {
    widgets::icon_btn(ui, t, size, draw, active, enabled, tip)
}

fn separator(ui: &mut Ui, t: &Theme) {
    let h = ui.available_height();
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(9.0, if h.is_finite() { h * 0.6 } else { 20.0 }),
        Sense::hover(),
    );
    let x = rect.center().x;
    ui.painter().line_segment(
        [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
        egui::Stroke::new(1.0_f32, t.border),
    );
}

/// 弹层。
pub fn show_popups(
    ctx: &egui::Context,
    t: &Theme,
    p: &UiCtx<'_>,
    out: &mut UiOutput,
    st: &mut UiState,
) {
    let lang = p.lang;

    if st.shape_open {
        let pos = popup_pos(ctx, st.anchor_shape, 7.0 * 34.0 + 20.0, 150.0);
        let mut picked: Option<ShapeKind> = None;
        egui::Window::new("rn_shape_popup")
            .title_bar(false)
            .resizable(false)
            .fixed_pos(pos)
            .frame(widgets::card_frame(t))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(lang.t(TextKey::Shape))
                        .color(t.fg_dim)
                        .size(t.font_small),
                );
                Grid::new("rn_shape_grid")
                    .num_columns(7)
                    .spacing(Vec2::splat(2.0))
                    .show(ui, |ui| {
                        for (i, k) in ShapeKind::ALL.iter().enumerate() {
                            let active = p.shape == *k;
                            let draw = |pt: &egui::Painter, r: Rect, c: egui::Color32| {
                                icons::shape_icon(*k, pt, r, c)
                            };
                            if widgets::icon_btn(
                                ui,
                                t,
                                32.0,
                                draw,
                                active,
                                true,
                                shape_label(lang, *k),
                            )
                            .clicked()
                            {
                                picked = Some(*k);
                            }
                            if i % 7 == 6 {
                                ui.end_row();
                            }
                        }
                    });
            });
        if let Some(k) = picked {
            out.push(UiAction::SetShape(k));
            st.shape_open = false;
        }
    }

    if st.color_open {
        let before = to_color32(st.custom_color);
        let mut custom = before;
        let mut picked: Option<Rgba> = None;
        let pos = popup_pos(ctx, st.anchor_color, 320.0, 132.0);
        egui::Window::new("rn_color_popup")
            .title_bar(false)
            .resizable(false)
            .fixed_pos(pos)
            .frame(widgets::card_frame(t))
            .show(ctx, |ui| {
                Grid::new("rn_color_grid")
                    .num_columns(8)
                    .spacing(Vec2::splat(3.0))
                    .show(ui, |ui| {
                        for (i, c) in Palette::PEN.iter().enumerate() {
                            if widgets::swatch(
                                ui,
                                t,
                                26.0,
                                to_color32(*c),
                                same_rgba(*c, p.pen.color),
                                &hex_label(*c),
                            )
                            .clicked()
                            {
                                picked = Some(*c);
                            }
                            if i % 8 == 7 {
                                ui.end_row();
                            }
                        }
                    });
                ui.add_space(t.gap * 0.5);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(Extra::Custom.text(lang))
                            .color(t.fg_dim)
                            .size(t.font_small),
                    );
                    ui.color_edit_button_srgba(&mut custom);
                });
            });
        if custom != before {
            st.custom_color = from_color32(custom);
        }
        if let Some(c) = picked {
            out.push(UiAction::SetPenColor(c));
            st.color_open = false;
        }
    }

    if st.page_menu_open {
        let pos = popup_pos(ctx, st.anchor_page, 196.0, 240.0);
        egui::Window::new("rn_page_menu")
            .title_bar(false)
            .resizable(false)
            .fixed_pos(pos)
            .frame(widgets::card_frame(t))
            .show(ctx, |ui| {
                let mut close = false;
                close |= menu_item(
                    ui,
                    t,
                    lang.t(TextKey::AddPage),
                    "Ctrl+Enter",
                    out,
                    UiAction::AddPage,
                );
                close |= menu_item(
                    ui,
                    t,
                    lang.t(TextKey::DuplicatePage),
                    "",
                    out,
                    UiAction::DuplicatePage(p.page),
                );
                close |= menu_item(
                    ui,
                    t,
                    lang.t(TextKey::DeletePage),
                    "",
                    out,
                    UiAction::DeletePage(p.page),
                );
                close |= menu_item(
                    ui,
                    t,
                    lang.t(TextKey::ClearPage),
                    "",
                    out,
                    UiAction::ClearPage,
                );
                close |= menu_item(
                    ui,
                    t,
                    lang.t(TextKey::ClearDeck),
                    "",
                    out,
                    UiAction::ClearDeck,
                );
                ui.separator();
                ui.label(
                    RichText::new(lang.t(TextKey::Background))
                        .color(t.fg_dim)
                        .size(t.font_small),
                );
                Grid::new("rn_bg_grid")
                    .num_columns(2)
                    .spacing(Vec2::splat(2.0))
                    .show(ui, |ui| {
                        for (i, b) in BackgroundStyle::ALL.iter().enumerate() {
                            if ui
                                .selectable_label(p.bg == *b, background_label(lang, *b))
                                .clicked()
                            {
                                out.push(UiAction::SetBackground(*b));
                                close = true;
                            }
                            if i % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });
                ui.separator();
                ui.label(
                    RichText::new(Extra::Custom.text(lang))
                        .color(t.fg_dim)
                        .size(t.font_small),
                );
                Grid::new("rn_bgcolor_grid")
                    .num_columns(4)
                    .spacing(Vec2::splat(3.0))
                    .show(ui, |ui| {
                        for (i, (_name, hex)) in Palette::BOARD_BG.iter().enumerate() {
                            let c = Rgba::from_hex(*hex);
                            if widgets::swatch(
                                ui,
                                t,
                                22.0,
                                to_color32(c),
                                same_rgba(c, p.page_bg),
                                &hex_label(c),
                            )
                            .clicked()
                            {
                                out.push(UiAction::SetPageBackground(c));
                                close = true;
                            }
                            if i % 4 == 3 {
                                ui.end_row();
                            }
                        }
                    });
                if close {
                    st.page_menu_open = false;
                }
            });
    }

    if st.more_open {
        let pos = popup_pos(ctx, st.anchor_more, 2.0 * 168.0 + 26.0, 430.0);
        egui::Window::new("rn_more_menu")
            .title_bar(false)
            .resizable(false)
            .fixed_pos(pos)
            .frame(widgets::card_frame(t))
            .show(ctx, |ui| {
                let mut close = false;
                Grid::new("rn_more_grid")
                    .num_columns(2)
                    .spacing(Vec2::splat(2.0))
                    .show(ui, |ui| {
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::NewDeck),
                            "Ctrl+N",
                            out,
                            UiAction::NewDeck,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::OpenDeck),
                            "Ctrl+O",
                            out,
                            UiAction::OpenDeck,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::SaveDeck),
                            "Ctrl+S",
                            out,
                            UiAction::SaveDeck,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::SaveDeck),
                            "Ctrl+Shift+S",
                            out,
                            UiAction::SaveDeckAs,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::ExportPng),
                            "",
                            out,
                            UiAction::ExportPng,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::ExportPdf),
                            "",
                            out,
                            UiAction::ExportPdf,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Screenshot),
                            "",
                            out,
                            UiAction::Screenshot,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::InsertPageFromFile),
                            "",
                            out,
                            UiAction::ImportFile,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Image),
                            "",
                            out,
                            UiAction::ImportImage,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::InsertPageFromFile),
                            "",
                            out,
                            UiAction::ImportFile,
                        );
                        ui.end_row();
                        close |=
                            menu_item_w(ui, t, lang.t(TextKey::Cut), "Ctrl+X", out, UiAction::Cut);
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Copy),
                            "Ctrl+C",
                            out,
                            UiAction::Copy,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Paste),
                            "Ctrl+V",
                            out,
                            UiAction::Paste,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::SelectAll),
                            "Ctrl+A",
                            out,
                            UiAction::SelectAll,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Delete),
                            "Del",
                            out,
                            UiAction::DeleteSelection,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::ZoomIn),
                            "Ctrl+=",
                            out,
                            UiAction::ZoomIn,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::ZoomOut),
                            "Ctrl+-",
                            out,
                            UiAction::ZoomOut,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::ZoomReset),
                            "Ctrl+0",
                            out,
                            UiAction::ZoomReset,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::FitPage),
                            "Ctrl+1",
                            out,
                            UiAction::FitPage,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Fullscreen),
                            "F11",
                            out,
                            UiAction::ToggleFullscreen,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Present),
                            "F5",
                            out,
                            UiAction::TogglePresent,
                        );
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Whiteboard),
                            "",
                            out,
                            UiAction::ToggleWhiteboard,
                        );
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Background),
                            "",
                            out,
                            UiAction::ToggleBackground,
                        );
                        let rec_action = if p.recorder.active {
                            UiAction::RecordStop
                        } else {
                            UiAction::RecordStart
                        };
                        let rec_text = if p.recorder.active {
                            lang.t(TextKey::RecordStop)
                        } else {
                            lang.t(TextKey::RecordStart)
                        };
                        close |= menu_item_w(ui, t, rec_text, "", out, rec_action);
                        ui.end_row();
                        close |= menu_item_w(
                            ui,
                            t,
                            lang.t(TextKey::Settings),
                            "Ctrl+,",
                            out,
                            UiAction::OpenSettings,
                        );
                        let lang_txt = format!(
                            "{}: {}",
                            lang.t(TextKey::Language),
                            lang.swapped().native_name()
                        );
                        close |= menu_item_w(ui, t, &lang_txt, "", out, UiAction::SetLangSwap);
                        ui.end_row();
                        let theme_txt = if p.theme_dark {
                            Extra::ThemeLight.text(lang)
                        } else {
                            Extra::ThemeDark.text(lang)
                        };
                        close |= menu_item_w(
                            ui,
                            t,
                            theme_txt,
                            "",
                            out,
                            UiAction::SetTheme(!p.theme_dark),
                        );
                        close |=
                            menu_item_w(ui, t, lang.t(TextKey::About), "", out, UiAction::About);
                        ui.end_row();
                        close |= menu_item_w(ui, t, lang.t(TextKey::Exit), "", out, UiAction::Exit);
                    });
                if close {
                    st.more_open = false;
                }
            });
    }
}

/// 菜单项（整行宽自适应）。
fn menu_item(
    ui: &mut Ui,
    t: &Theme,
    text: &str,
    shortcut: &str,
    out: &mut UiOutput,
    action: UiAction,
) -> bool {
    menu_item_w(ui, t, text, shortcut, out, action)
}

/// 菜单项（固定宽度，供两列网格使用）。
fn menu_item_w(
    ui: &mut Ui,
    t: &Theme,
    text: &str,
    shortcut: &str,
    out: &mut UiOutput,
    action: UiAction,
) -> bool {
    let w = ui.available_width().clamp(120.0, 190.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, t.row_h), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, t.corner(), t.hover);
    }
    let font = egui::FontId::new(t.font, egui::FontFamily::Proportional);
    let galley = p.layout_no_wrap(text.to_string(), font, t.fg);
    p.galley(
        egui::pos2(
            rect.min.x + t.pad * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        t.fg,
    );
    if !shortcut.is_empty() {
        let sfont = egui::FontId::new(t.font_small, egui::FontFamily::Proportional);
        let sg = p.layout_no_wrap(shortcut.to_string(), sfont, t.fg_dim);
        p.galley(
            egui::pos2(
                rect.max.x - t.pad * 0.5 - sg.size().x,
                rect.center().y - sg.size().y * 0.5,
            ),
            sg,
            t.fg_dim,
        );
    }
    if resp.clicked() {
        out.push(action);
        true
    } else {
        false
    }
}

/// 弹层位置：优先贴在锚点上方，顶到屏幕就改到下方。
fn popup_pos(ctx: &egui::Context, anchor: Option<Rect>, w: f32, h: f32) -> egui::Pos2 {
    let screen = ctx.content_rect();
    let a = anchor.unwrap_or_else(|| {
        Rect::from_min_size(
            egui::pos2(screen.center().x, screen.max.y - 60.0),
            Vec2::ZERO,
        )
    });
    let mut x = a.center().x - w * 0.5;
    if x + w > screen.max.x - 6.0 {
        x = screen.max.x - 6.0 - w;
    }
    if x < screen.min.x + 6.0 {
        x = screen.min.x + 6.0;
    }
    let mut y = a.min.y - 8.0 - h;
    if y < screen.min.y + 6.0 {
        y = (a.max.y + 8.0).min(screen.max.y - 6.0 - h);
    }
    egui::pos2(x.max(screen.min.x + 6.0), y)
}

pub(crate) fn to_color32(c: Rgba) -> egui::Color32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    egui::Color32::from_rgba_unmultiplied(q(c.r), q(c.g), q(c.b), q(c.a))
}

pub(crate) fn from_color32(c: egui::Color32) -> Rgba {
    // Color32 是预乘存储，这里按 alpha 还原成 sRGB 分量。
    let a = c.a() as f32 / 255.0;
    if a <= 0.0 {
        return Rgba::TRANSPARENT;
    }
    let un = |v: u8| (v as f32 / 255.0).clamp(0.0, 1.0);
    Rgba::new(un(c.r()) / a, un(c.g()) / a, un(c.b()) / a, a)
}

pub(crate) fn same_rgba(a: Rgba, b: Rgba) -> bool {
    (a.to_hex() == b.to_hex()) && (a.a - b.a).abs() < 0.02
}

fn hex_label(c: Rgba) -> String {
    format!("#{:06X}", c.to_hex())
}
