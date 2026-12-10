//! 设置窗口：语言、主题、数据目录、启动项、快捷键、关于。

use egui::{RichText, Ui};

use crate::action::{UiAction, UiOutput};
use crate::i18n::{tool_label, tool_shortcut, Extra, Lang, TextKey};
use crate::state::{UiCtx, UiState};
use crate::theme::Theme;
use crate::widgets;

/// 画设置窗口。
pub fn show(ctx: &egui::Context, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput, st: &mut UiState) {
    let lang = p.lang;
    let mut open = true;
    egui::Window::new(lang.t(TextKey::Settings))
        .open(&mut open)
        .resizable(false)
        .collapsible(false)
        .default_width(380.0)
        .frame(widgets::card_frame(t))
        .show(ctx, |ui| body(ui, t, p, out, st));
    if !open {
        // 只发意向：开关的真相源在 core（见 `UiCtx::settings_open` 的说明），
        // 这里自己去改 `st.settings_open` 不会影响任何东西。
        out.push(UiAction::CloseSettings);
    }
}

/// 常用页面尺寸预设：(宽, 高, 显示名)。
///
/// A4 那两档按 150dpi 折算（297×210mm → 1754×1240），和 16:9 / 4:3 一起够用。
const PAGE_SIZE_PRESETS: [(f32, f32, &str); 4] = [
    (1600.0, 900.0, "16:9"),
    (1600.0, 1200.0, "4:3"),
    (1754.0, 1240.0, "A4 横"),
    (1240.0, 1754.0, "A4 竖"),
];

fn body(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput, st: &mut UiState) {
    let lang = p.lang;

    // ---- 语言 ----
    widgets::section(ui, t, lang.t(TextKey::Language));
    ui.horizontal(|ui| {
        for l in [Lang::Zh, Lang::En] {
            if ui
                .selectable_label(st.lang() == l, l.native_name())
                .clicked()
            {
                st.set_lang(l);
                out.push(UiAction::SetLang(l));
            }
        }
    });

    // ---- 页面尺寸 ----
    widgets::section(ui, t, Extra::PageSize.text(lang));
    ui.horizontal_wrapped(|ui| {
        for (w, h, name) in PAGE_SIZE_PRESETS {
            if ui.button(name).clicked() {
                out.push(UiAction::SetPageSize(w, h));
            }
        }
    });

    // ---- 主题 ----
    widgets::section(ui, t, lang.t(TextKey::Theme));
    ui.horizontal(|ui| {
        for (dark, label) in [
            (false, Extra::ThemeLight.text(lang)),
            (true, Extra::ThemeDark.text(lang)),
        ] {
            if ui.selectable_label(p.theme_dark == dark, label).clicked() {
                st.set_dark(dark);
                out.push(UiAction::SetTheme(dark));
            }
        }
    });

    // ---- 最近打开 ----
    //
    // 配置里一直存着这张表（上限 12），但 ui 里搜不到 `recent`——存了没人看。
    // 这里把它列出来，点了直接开。路径语义（挑文件名、排序、裁剪）都在 app 侧
    // 做完，这里只拿现成的显示名。
    widgets::section(ui, t, Extra::RecentFiles.text(lang));
    if p.recent.is_empty() {
        ui.label(
            RichText::new(Extra::RecentNone.text(lang))
                .color(t.fg_dim)
                .size(t.font_small),
        );
    } else {
        for (i, (name, path)) in p.recent.iter().enumerate() {
            let resp = ui
                .button(RichText::new(name).size(t.font_small))
                .on_hover_text(path);
            if resp.clicked() {
                out.push(UiAction::OpenRecent(i));
            }
        }
    }

    // ---- 数据目录 ----
    widgets::section(ui, t, Extra::DataDir.text(lang));
    ui.horizontal(|ui| {
        let dir = st.data_dir.clone().unwrap_or_else(|| "-".to_string());
        ui.label(
            RichText::new(dir.clone())
                .color(t.fg_dim)
                .size(t.font_small)
                .monospace(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let tip = Extra::OpenDataDir.text(lang);
            if ui.button(tip).clicked() {
                // 真的开系统文件管理器；原来只 copy_text 让用户自己粘路径，
                // 而平台层的 open_in_file_manager 一直没有调用方。
                out.push(UiAction::OpenDataDir);
            }
        });
    });

    // ---- 启动项 ----
    widgets::section(ui, t, Extra::StartOnBoot.text(lang));
    let mut boot = st.start_on_boot;
    if widgets::toggle(ui, t, &mut boot, Extra::StartOnBoot.text(lang)) {
        // 发出去给 app 写系统态。以前这里只改本地值，而 app 侧从不读回
        // （`start_on_boot()` 零调用点）——按下去看着有反应，重启就回去了。
        out.push(UiAction::SetStartOnBoot(boot));
    }
    let mut rl = p.restore_last;
    if widgets::toggle(ui, t, &mut rl, Extra::RestoreLast.text(lang)) {
        // 走 UiAction 而不是「改本地状态让 app 读回」——后者是 `start_on_boot`
        // 用的模式，而它有个隐患：UiCtx 每帧从 cfg 生成，UI 改的本地值会被
        // 下一帧覆盖回去。单一真相源（cfg）更省事，也不会出现「开关弹回原位」。
        out.push(UiAction::SetRestoreLast(rl));
    }

    // ---- 快捷键 ----
    widgets::section(ui, t, Extra::Shortcuts.text(lang));
    egui::Grid::new("rn_shortcuts")
        .num_columns(2)
        .spacing(egui::Vec2::new(12.0, 2.0))
        .show(ui, |ui| {
            for (k, s) in shortlist(lang) {
                ui.label(
                    RichText::new(k)
                        .color(t.fg_dim)
                        .size(t.font_small)
                        .monospace(),
                );
                ui.label(RichText::new(s).color(t.fg).size(t.font_small));
                ui.end_row();
            }
        });
    ui.add_space(t.gap);
    // 工具单键快捷键。
    egui::Grid::new("rn_tool_keys")
        .num_columns(4)
        .spacing(egui::Vec2::new(10.0, 2.0))
        .show(ui, |ui| {
            for (i, tool) in rustynote_foundation::Tool::ALL.iter().enumerate() {
                ui.label(
                    RichText::new(tool_shortcut(*tool))
                        .color(t.fg_dim)
                        .size(t.font_small)
                        .monospace(),
                );
                ui.label(
                    RichText::new(tool_label(lang, *tool))
                        .color(t.fg)
                        .size(t.font_small),
                );
                if i % 2 == 1 {
                    ui.end_row();
                }
            }
        });

    // ---- 关于 ----
    widgets::section(ui, t, lang.t(TextKey::About));
    widgets::kv(ui, t, TextKey::Author.text(lang), "DFFurina");
    widgets::kv(
        ui,
        t,
        Extra::Version.text(lang),
        rustynote_foundation::VERSION,
    );
    widgets::kv(
        ui,
        t,
        Extra::Protocol.text(lang),
        &format!("{}", rustynote_foundation::PROTOCOL_VERSION),
    );
    widgets::kv(
        ui,
        t,
        Extra::Repo.text(lang),
        "github.com/DFFurina/RustyNote",
    );
    widgets::kv(ui, t, "License", "MIT");
    ui.add_space(t.gap);
    if ui.button(lang.t(TextKey::Close)).clicked() {
        out.push(UiAction::CloseSettings);
    }
}

fn shortlist(lang: Lang) -> Vec<(&'static str, &'static str)> {
    let t = |k: TextKey| k.text(lang);
    vec![
        ("Ctrl+N", t(TextKey::NewDeck)),
        ("Ctrl+O", t(TextKey::OpenDeck)),
        ("Ctrl+S", t(TextKey::SaveDeck)),
        ("Ctrl+Z", t(TextKey::Undo)),
        ("Ctrl+Y", t(TextKey::Redo)),
        ("Ctrl+C", t(TextKey::Copy)),
        ("Ctrl+V", t(TextKey::Paste)),
        ("Ctrl+X", t(TextKey::Cut)),
        ("Ctrl+A", t(TextKey::SelectAll)),
        ("Del", t(TextKey::Delete)),
        ("Ctrl+=", t(TextKey::ZoomIn)),
        ("Ctrl+-", t(TextKey::ZoomOut)),
        ("Ctrl+0", t(TextKey::ZoomReset)),
        ("Ctrl+1", t(TextKey::FitPage)),
        // 这两个一直绑着（`core.rs` 的 Ctrl 分支里 `'e'` / `'p'`），但表里漏了。
        // 表漏项比表虚报轻，但同样是「对外说的和实际做的不一致」。
        ("Ctrl+E", t(TextKey::ExportPdf)),
        ("Ctrl+P", t(TextKey::Present)),
        ("F5", t(TextKey::Present)),
        ("F11", t(TextKey::Fullscreen)),
        ("Ctrl+,", t(TextKey::Settings)),
        ("Esc", t(TextKey::Close)),
    ]
}
