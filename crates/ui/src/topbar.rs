//! 顶部标题栏：无边框自绘。
//!
//! app 用 `decorations(false)`，因此最小化/最大化/关闭由这里画并按
//! `ViewportCommand` 直接发给窗口；拖动区用 `UiOutput::wants_drag` 上报。

use egui::{Sense, Ui, Vec2};

use crate::action::{UiAction, UiOutput};
use crate::i18n::{Extra, TextKey};
use crate::icons;
use crate::state::UiCtx;
use crate::theme::Theme;
use crate::widgets;

/// 画标题栏。高度由调用方的面板决定，这里只画内容。
pub fn show(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    // 整条标题栏必须是**横排**。之前这里没有包 horizontal，而 egui 默认是自上而下
    // 的垂直布局，于是每个按钮各占一行，顶栏被撑到 382px——1280x800 下画布只剩
    // 365px 高，看起来完全不像一个白板。这是「界面不像」的直接原因之一。
    //
    // 同时要像底部工具条那样套一层横向滚动区：横排之后顶栏内容实测宽 1546px，
    // 超过 1280 的窗口宽度会被画到窗口外（窄窗口更明显）。
    egui::ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| inner(ui, t, p, out));
        });
}

fn inner(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    let lang = p.lang;

    // macOS：左侧留出红绿灯位置。
    #[cfg(target_os = "macos")]
    ui.add_space(78.0);

    // ---- 左侧：常用文件动作 ----
    let s = t.button * 0.78;
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::plus,
        false,
        true,
        &format!("{} (Ctrl+N)", lang.t(TextKey::NewDeck)),
    )
    .clicked()
    {
        out.push(UiAction::NewDeck);
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::tool_document,
        false,
        true,
        &format!("{} (Ctrl+O)", lang.t(TextKey::OpenDeck)),
    )
    .clicked()
    {
        out.push(UiAction::OpenDeck);
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::check,
        false,
        true,
        &format!("{} (Ctrl+S)", lang.t(TextKey::SaveDeck)),
    )
    .clicked()
    {
        out.push(UiAction::SaveDeck);
    }

    // ---- 中间：标题 + 状态徽标 ----
    let title = p
        .file_name
        .clone()
        .unwrap_or_else(|| "RustyNote".to_string());
    let title_text = if p.dirty { format!("{title} *") } else { title };
    let galley = ui.painter().layout_no_wrap(
        title_text,
        egui::FontId::new(t.font, egui::FontFamily::Proportional),
        t.fg,
    );
    let tw = galley.size().x + t.pad;
    // 高度用主题里的固定值。**不能**用 `ui.available_height()`：
    // 在 TopBottomPanel 的 ui 里，内容布局之前它拿到的是「占位」的大值，
    // 拿它去 allocate 会把面板越撑越大。
    let h_avail = (t.topbar_h - t.pad * 0.5).max(16.0);
    let (trect, _) = ui.allocate_exact_size(Vec2::new(tw, h_avail), Sense::hover());
    ui.painter().galley(
        trect.left_center() + Vec2::new(t.pad * 0.5, 0.0),
        galley,
        t.fg,
    );

    if p.recorder.active {
        widgets::chip(
            ui,
            t,
            &format!("{} {}", Extra::Rec.text(lang), fmt_time(p.recorder.seconds)),
            t.danger,
        );
    }
    if !matches!(p.mirror.state, rustynote_foundation::MirrorState::Idle) {
        let (txt, col) = crate::mirror::state_badge(lang, p.mirror.state, t);
        widgets::chip(ui, t, txt, col);
    }

    // 拖动区：吃掉中间的剩余宽度。
    let h = (h_avail - 2.0).max(8.0);
    let (_, dresp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(0.0), h),
        Sense::click_and_drag(),
    );
    if dresp.drag_started() {
        // 拖动交回 app：它拿不到 winit 窗口，只能靠这个标记。
        out.wants_drag = true;
        out.cursor_changed = true;
    }
    if dresp.double_clicked() {
        toggle_maximize(ui.ctx());
    }
    dresp.on_hover_cursor(egui::CursorIcon::Grab);

    // ---- 右侧：视图动作 ----
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::eye,
        p.present,
        true,
        &format!("{} (F5)", lang.t(TextKey::Present)),
    )
    .clicked()
    {
        out.push(UiAction::TogglePresent);
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::fit,
        p.fullscreen,
        true,
        &format!("{} (F11)", lang.t(TextKey::Fullscreen)),
    )
    .clicked()
    {
        out.push(UiAction::ToggleFullscreen);
    }
    let theme_icon = if p.theme_dark {
        icons::theme_light
    } else {
        icons::theme_dark
    };
    let theme_tip = if p.theme_dark {
        Extra::ThemeLight.text(lang)
    } else {
        Extra::ThemeDark.text(lang)
    };
    if widgets::icon_btn(ui, t, s, theme_icon, false, true, theme_tip).clicked() {
        out.push(UiAction::SetTheme(!p.theme_dark));
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::language,
        false,
        true,
        lang.t(TextKey::Language),
    )
    .clicked()
    {
        out.push(UiAction::SetLangSwap);
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::settings,
        false,
        true,
        &format!("{} (Ctrl+,)", lang.t(TextKey::Settings)),
    )
    .clicked()
    {
        out.push(UiAction::OpenSettings);
    }

    // ---- 右侧：窗口按钮 ----
    let ws = t.button * 0.72;
    if widgets::icon_btn(ui, t, ws, icons::minimize, false, true, "").clicked() {
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
    let maxed = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
    let max_icon = if maxed {
        icons::restore
    } else {
        icons::maximize
    };
    if widgets::icon_btn(ui, t, ws, max_icon, false, true, "").clicked() {
        toggle_maximize(ui.ctx());
    }
    if widgets::icon_btn(ui, t, ws, icons::close, false, true, lang.t(TextKey::Exit)).clicked() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        out.push(UiAction::Exit);
    }
}

fn toggle_maximize(ctx: &egui::Context) {
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
}

fn fmt_time(sec: u32) -> String {
    format!("{:02}:{:02}", sec / 60, sec % 60)
}
