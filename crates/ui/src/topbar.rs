//! 顶部工具栏：无边框自绘，按原软件「备课模式顶部工具栏」的结构排。
//!
//! 结构（左 → 右）：**文件动作 ｜ 插入 ｜ 拖动区（弹性）｜ 状态 chip ｜ 视图动作 ｜ 窗口按钮**
//!
//! 原软件这套在反编译产物里是 23 个 `HeadToolBarItem`（文字/形状/表格/思维导图/
//! 多媒体/数学工具/学科工具/课堂活动/AI 工具…，清单见 `tools/list_toolbar_items.py`）。
//! 这里**只摆已经能用起来的项**——没实现的先不放空按钮，点了没反应比没有更糟。
//!
//! app 用 `decorations(false)`，所以最小化/最大化/关闭由这里画并按
//! `ViewportCommand` 直接发给窗口；拖动区用 `UiOutput::wants_drag` 上报。

use egui::{Sense, Ui, Vec2};
use rustynote_foundation::Tool;

use crate::action::{UiAction, UiOutput};
use crate::i18n::{tool_label, Extra, TextKey};
use crate::icons;
use crate::state::UiCtx;
use crate::theme::Theme;
use crate::widgets;

/// 画顶部工具栏。高度由调用方的面板决定，这里只画内容。
pub fn show(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    // 两层都得有，各修过一个坑：
    // * 少了 `ui.horizontal` → egui 默认垂直布局，每个按钮各占一行，顶栏被撑到 382px
    //   （1280x800 下画布只剩 365px 高）
    // * 横排之后内容实测宽 1546px > 窗口 1280 → 超出部分被画到窗口外，所以要能横向滚
    egui::ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| inner(ui, t, p, out));
        });
}

fn inner(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput) {
    let lang = p.lang;
    let s = t.button * 0.78;
    // 高度用主题里的固定值。**不能**用 `ui.available_height()`：
    // 在 TopBottomPanel 的 ui 里，内容布局之前它拿到的是「占位」的大值。
    let h = (t.topbar_h - t.pad * 0.5).max(16.0);

    // macOS：左侧留出红绿灯位置。
    #[cfg(target_os = "macos")]
    ui.add_space(78.0);

    // ---- 左：文件动作 ----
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
        icons::save,
        false,
        true,
        &format!("{} (Ctrl+S)", lang.t(TextKey::SaveDeck)),
    )
    .clicked()
    {
        out.push(UiAction::SaveDeck);
    }

    sep(ui, t, h);

    // ---- 中：插入 ----
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::tool_text,
        p.tool == Tool::Text,
        true,
        &format!("{} (T)", tool_label(lang, Tool::Text)),
    )
    .clicked()
    {
        out.push(UiAction::SetTool(Tool::Text));
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::tool_shape,
        p.tool == Tool::Shape,
        true,
        &format!("{} (S)", tool_label(lang, Tool::Shape)),
    )
    .clicked()
    {
        out.push(UiAction::SetTool(Tool::Shape));
    }
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::tool_image,
        false,
        true,
        &format!("{} (Ctrl+I)", Extra::Image.text(lang)),
    )
    .clicked()
    {
        out.push(UiAction::ImportFile);
    }
    // 表格：默认插 3×3。行列数以后可以做成下拉选择，先给一个能用的默认值。
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::tool_table,
        false,
        true,
        Extra::Table.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::InsertTable(3, 3));
    }
    // 思维导图：默认 3 个分支
    if widgets::icon_btn(
        ui,
        t,
        s,
        icons::tool_mindmap,
        false,
        true,
        Extra::MindMap.text(lang),
    )
    .clicked()
    {
        out.push(UiAction::InsertMindMap(3));
    }

    // ---- 拖动区：吃掉中间的剩余宽度 ----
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

    // ---- 右：状态 chip（录制中 / 投屏中才有） ----
    if p.recorder.active {
        widgets::chip(ui, t, Extra::Rec.text(lang), t.danger);
    }
    if !matches!(p.mirror.state, rustynote_foundation::MirrorState::Idle) {
        let (txt, col) = crate::mirror::state_badge(lang, p.mirror.state, t);
        widgets::chip(ui, t, txt, col);
    }

    sep(ui, t, h);

    // ---- 右：视图动作 ----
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

    sep(ui, t, h);

    // ---- 右：窗口按钮 ----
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

/// 竖向分隔线，用来分组（文件 ｜ 插入 ｜ 视图 ｜ 窗口）。
fn sep(ui: &mut Ui, t: &Theme, h: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, h * 0.6), Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
        egui::Stroke::new(1.0_f32, t.border),
    );
}

fn toggle_maximize(ctx: &egui::Context) {
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
}
