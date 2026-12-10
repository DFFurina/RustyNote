//! 界面状态与每帧入口。

use egui::{Context, Rect, TextureHandle, Vec2};

use rustynote_foundation::{
    BackgroundStyle, MirrorState, PenStyle, Rgba, ShapeKind, StatsReport, Tool,
};

use crate::action::{UiAction, UiOutput};
use crate::i18n::{Lang, TextKey};
use crate::mirror::{MirrorPanelState, PanelPlacement};
use crate::theme::{install_fonts_once, Theme};
use crate::widgets;
use crate::{mirror, pages, settings, toast, toolbar, topbar};

/// 录制状态（app 每帧填）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecorderState {
    pub active: bool,
    pub seconds: u32,
}

/// 中央画布可用区域（逻辑点）。app 用它把 GPU 画布铺在正确位置。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CanvasLayout {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// app 每帧传入的界面上下文。
pub struct UiCtx<'a> {
    pub lang: Lang,
    pub theme_dark: bool,
    pub tool: Tool,
    pub pen: PenStyle,
    pub shape: ShapeKind,
    pub bg: BackgroundStyle,
    pub page_bg: Rgba,
    pub zoom: f32,
    pub page: usize,
    pub page_count: usize,
    pub present: bool,
    pub fullscreen: bool,
    /// 设置窗口是否打开。**真相源在 core**：顶栏拿不到 `UiState`，只能发
    /// `UiAction::OpenSettings` 这样的意向出去，由 core 改状态再从这里读回来。
    /// （之前 ui 自己拿 `self.settings_open` 当条件，而没人能设它，
    /// 结果是齿轮、Ctrl+, 、语言全部点了没反应。）
    pub settings_open: bool,
    /// 「最近打开」列表：`(显示名, 完整路径)`，最近的在最前。空表示没有。
    ///
    /// 传给 UI 的是**已经算好的显示名**，UI 不碰 `PathBuf`——挑文件名、排序、
    /// 裁剪都在 app 侧做完，展示层不该关心路径语义。
    pub recent: Vec<(String, String)>,
    /// 启动时恢复上次课件（设置面板里的开关）。
    pub restore_last: bool,
    pub mirror: MirrorPanelState,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    /// 选区 > 1 个元素，才谈得上编组。
    pub can_group: bool,
    /// 选区里有组合，才能取消编组。
    pub can_ungroup: bool,
    /// 选区里有未锁定元素，才能锁定。
    pub can_lock: bool,
    /// 选区里有锁定元素，才能解锁。
    pub can_unlock: bool,
    /// 选区全部已锁定（锁定按钮据此显示激活态）。
    pub all_locked: bool,
    pub devices: &'a [rustynote_cast::DeviceInfo],
    pub hotspot: Option<rustynote_cast::HotspotInfo>,
    /// 提示文案 + 剩余秒数。
    pub toast: Option<(String, f32)>,
    pub recorder: RecorderState,
    pub dirty: bool,
    pub file_name: Option<String>,
    /// 当前文字样式（底部工具条显示字号与 B/I/U/对齐的选中态）。
    pub text_size: f32,
    pub text_bold: bool,
    pub text_italic: bool,
    pub text_underline: bool,
    pub text_align: rustynote_foundation::TextAlign,
    /// 当前形状填充档（None = 只描边）。
    pub shape_fill: Option<Rgba>,
}

/// 本机投屏信息（app 填：设备名 / 局域网地址 / 信令端口）。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HostInfo {
    pub name: Option<String>,
    pub ip: Option<String>,
    pub port: u16,
}

/// 界面状态。
pub struct UiState {
    lang: Lang,
    dark: bool,
    theme: Theme,
    applied: Option<bool>,

    /// 页面缩略图纹理（app 填；索引即页号）。
    pub thumbnails: Vec<TextureHandle>,

    layout: CanvasLayout,

    /// 上一帧各面板的实际矩形 `[x, y, w, h]`，供 GUI 自测诊断布局。
    /// 只在 `--smoke` 时打印，正常运行不看它。
    pub debug_rects: Vec<(&'static str, [f32; 4])>,

    /// 本机投屏信息（app 填）。
    pub host_info: HostInfo,
    /// 数据目录（app 填，设置窗口只读展示）。
    pub(crate) data_dir: Option<String>,

    pub(crate) mirror_open: bool,
    pub(crate) settings_open: bool,
    pub(crate) busy: Option<String>,

    pub(crate) shape_open: bool,
    pub(crate) color_open: bool,
    pub(crate) page_menu_open: bool,
    pub(crate) more_open: bool,
    pub(crate) anchor_shape: Option<Rect>,
    pub(crate) anchor_color: Option<Rect>,
    pub(crate) anchor_page: Option<Rect>,
    pub(crate) anchor_more: Option<Rect>,
    pub(crate) custom_color: Rgba,

    pub(crate) page_drag: Option<usize>,
    pub(crate) page_drop: Option<usize>,

    /// 配对码输入与已选设备。
    pub(crate) pin_input: String,
    /// 手动直连的目标地址。多播/广播被禁时靠它——写不出二维码、也发现不到
    /// 任何设备的网络里，只有手输对方 IP 能连上。
    pub(crate) manual_ip: String,
    /// 可用显示器：(xcap id, 名称, 宽, 高)。**打开投屏面板时枚举一次**并缓存——
    /// 枚举要调系统 API，逐帧调太贵。
    pub(crate) displays: Vec<(u32, String, u32, u32)>,
    /// 当前选中的显示器 id（None = 主显示器）。改动会推给 core。
    pub(crate) selected_display: Option<u32>,
    pub(crate) selected_device: Option<String>,
    pub(crate) host_only: bool,
    pub(crate) auto_quality_local: bool,
    /// 开机启动。
    ///
    /// 走「UI 改本地状态、app 每帧读回并持久化」这条模式，所以没有对应的
    /// `UiAction`。**但 app 侧过去一直没读**（`start_on_boot()` 零调用点），
    /// 于是这个开关也是假的——改完状态没人接，重启就回去了。
    pub(crate) start_on_boot: bool,

    qr_cache: Option<(String, Option<TextureHandle>)>,
    preview_cache: Option<u64>,
    preview_tex: Option<TextureHandle>,

    stats_prev: Option<(f64, u64, u64)>,
    fps: f32,
    kbps: f32,
}

impl UiState {
    pub fn new(lang: Lang, dark: bool) -> Self {
        let theme = if dark { Theme::dark() } else { Theme::light() };
        Self {
            lang,
            dark,
            theme,
            applied: None,
            thumbnails: Vec::new(),
            layout: CanvasLayout::default(),
            debug_rects: Vec::new(),
            host_info: HostInfo::default(),
            data_dir: None,
            mirror_open: false,
            settings_open: false,
            busy: None,
            shape_open: false,
            color_open: false,
            page_menu_open: false,
            more_open: false,
            anchor_shape: None,
            anchor_color: None,
            anchor_page: None,
            anchor_more: None,
            custom_color: rustynote_foundation::Rgba::from_hex(0x1E7BE0),
            page_drag: None,
            page_drop: None,
            pin_input: String::new(),
            manual_ip: String::new(),
            displays: Vec::new(),
            selected_display: None,
            selected_device: None,
            host_only: true,
            auto_quality_local: true,
            start_on_boot: false,
            qr_cache: None,
            preview_cache: None,
            preview_tex: None,
            stats_prev: None,
            fps: 0.0,
            kbps: 0.0,
        }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    pub fn set_lang(&mut self, l: Lang) {
        self.lang = l;
    }

    pub fn set_dark(&mut self, d: bool) {
        self.dark = d;
        self.theme = if d { Theme::dark() } else { Theme::light() };
        // 下一帧重新写一遍 egui 样式，避免沿用旧的 Visuals。
        self.applied = None;
    }

    /// 导出等长任务进行中：置为 `Some(文案)` 即弹进度窗。
    pub fn set_busy(&mut self, busy: Option<String>) {
        self.busy = busy;
    }

    pub fn busy(&self) -> Option<&str> {
        self.busy.as_deref()
    }

    /// 中央画布的可用逻辑区域（上一帧 `show` 之后有效）。
    pub fn canvas_area(&self) -> CanvasLayout {
        self.layout
    }

    /// 面板开合（app 也可用）。
    pub fn set_mirror_open(&mut self, open: bool) {
        // 打开投屏面板时枚举一次显示器并缓存。放到这里而不是逐帧做，
        // 是因为枚举要调系统 API；也不要放启动路径上，那会拖慢启动速度。
        if open && self.displays.is_empty() {
            self.displays = rustynote_cast::CaptureSource::list_displays();
        }
        self.mirror_open = open;
    }

    pub fn set_settings_open(&mut self, open: bool) {
        self.settings_open = open;
    }

    pub fn mirror_open(&self) -> bool {
        self.mirror_open
    }

    pub fn settings_open(&self) -> bool {
        self.settings_open
    }

    /// 仅局域网直连开关（UiAction 无对应项，app 读取并下发到 cast）。
    pub fn host_only(&self) -> bool {
        self.host_only
    }

    pub fn start_on_boot(&self) -> bool {
        self.start_on_boot
    }

    /// 由 app 每帧同步系统里的真实开机自启状态。
    ///
    /// 这个值不来自配置：真相源是注册表 / LaunchAgent，所以要主动同步，
    /// 否则面板会一直显示 `UiState::new()` 里写死的那个 `false`。
    pub fn set_start_on_boot(&mut self, on: bool) {
        self.start_on_boot = on;
    }

    pub fn set_host_info(&mut self, name: Option<String>, ip: Option<String>, port: u16) {
        self.host_info = HostInfo { name, ip, port };
    }

    pub fn set_data_dir(&mut self, dir: Option<String>) {
        self.data_dir = dir;
    }

    /// 配对二维码内容。
    pub fn pairing_content(&self, p: &UiCtx<'_>) -> String {
        // 热点开着时**优先用热点地址**：对端是连到这个热点上的，用局域网地址
        // 生成的二维码会把对方引到另一个网段去（两边不互通，连不上）。
        // 热点没开才回落到局域网地址。
        let ip = p
            .hotspot
            .as_ref()
            .and_then(|h| h.ip)
            .map(|ip| ip.to_string())
            .or_else(|| self.host_info.ip.clone());
        crate::qr::pairing_content(
            ip.as_deref(),
            self.host_info.port,
            &p.mirror.pin,
            rustynote_foundation::PROTOCOL_VERSION,
        )
    }

    /// 二维码纹理（内容不变就复用）。
    pub fn qr_texture(&mut self, ctx: &Context, content: &str) -> Option<&TextureHandle> {
        let need = match &self.qr_cache {
            Some((k, _)) => k != content,
            None => true,
        };
        if need {
            let tex = crate::qr::pairing_qr(content, 4).ok().map(|(w, h, px)| {
                ctx.load_texture(
                    "rustynote-pairing-qr",
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px),
                    egui::TextureOptions::LINEAR,
                )
            });
            self.qr_cache = Some((content.to_string(), tex));
        }
        self.qr_cache.as_ref().and_then(|(_, t)| t.as_ref())
    }

    /// 投屏首帧预览纹理（尺寸或抽样内容变化才重建）。
    pub fn preview_texture(&mut self, ctx: &Context, p: &UiCtx<'_>) -> Option<&TextureHandle> {
        let Some((w, h, px)) = p.mirror.preview.as_ref() else {
            self.preview_cache = None;
            self.preview_tex = None;
            return None;
        };
        let mut key = ((*w as u64) << 40) | ((*h as u64) << 8);
        for b in px.iter().step_by(257) {
            key = key.wrapping_mul(31).wrapping_add(*b as u64);
        }
        if self.preview_cache != Some(key) {
            self.preview_tex = Some(ctx.load_texture(
                "rustynote-mirror-preview",
                egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], px),
                egui::TextureOptions::LINEAR,
            ));
            self.preview_cache = Some(key);
        }
        self.preview_tex.as_ref()
    }

    /// 采样统计：帧率 / 码率由前后两帧的累计值差分得到。
    pub fn sample_stats(&mut self, now: f64, stats: Option<StatsReport>) -> (f32, f32) {
        let Some(s) = stats else {
            self.stats_prev = None;
            self.fps = 0.0;
            self.kbps = 0.0;
            return (0.0, 0.0);
        };
        match self.stats_prev {
            Some((t0, f0, b0)) => {
                let dt = now - t0;
                if dt >= 0.25 {
                    self.fps = (s.frames_sent.saturating_sub(f0) as f32 / dt as f32).max(0.0);
                    self.kbps =
                        ((s.bytes_sent.saturating_sub(b0) as f32) * 8.0 / 1000.0 / dt as f32)
                            .max(0.0);
                    self.stats_prev = Some((now, s.frames_sent, s.bytes_sent));
                }
            }
            None => self.stats_prev = Some((now, s.frames_sent, s.bytes_sent)),
        }
        (self.fps, self.kbps)
    }

    /// 每帧入口：画标题栏、工具栏、页面栏、投屏面板、设置、提示。
    pub fn show(&mut self, ctx: &Context, params: &UiCtx<'_>) -> UiOutput {
        install_fonts_once(ctx);
        let mut out = UiOutput::default();

        let dark = params.theme_dark;
        self.lang = params.lang;
        if self.applied != Some(dark) || self.dark != dark {
            let theme = if dark { Theme::dark() } else { Theme::light() };
            theme.apply(ctx);
            self.theme = theme;
            self.applied = Some(dark);
        }
        self.dark = dark;
        let t = self.theme.clone();

        let screen = ctx.content_rect();
        let width = screen.width();
        let _ppp = ctx.pixels_per_point();
        let present = params.present;
        let chrome = !present && !params.fullscreen;
        let placement = mirror::placement(width, &t);
        self.debug_rects.clear();
        self.debug_rects.push((
            "screen",
            [screen.min.x, screen.min.y, screen.width(), screen.height()],
        ));

        // ---- 顶部标题栏 ----
        if chrome {
            let wrap = egui::TopBottomPanel::top("rn_topbar")
                .exact_height(t.topbar_h)
                .resizable(false)
                .frame(egui::Frame::NONE.fill(t.panel))
                .show(ctx, |ui| {
                    topbar::show(ui, &t, params, &mut out);
                });
            let r = wrap.response.rect;
            self.debug_rects
                .push(("topbar", [r.min.x, r.min.y, r.width(), r.height()]));
        }

        // ---- 投屏面板（窄窗口自动改底部抽屉；先占位因此贴在窗口最右） ----
        if self.mirror_open && chrome {
            match placement {
                PanelPlacement::Right => {
                    egui::SidePanel::right("rn_mirror")
                        .exact_width(t.mirror_w)
                        .resizable(false)
                        .frame(widgets::panel_frame(&t))
                        .show(ctx, |ui| {
                            mirror::show(ui, &t, params, &mut out, self);
                        });
                }
                PanelPlacement::Bottom => {
                    let h = t.mirror_drawer_h.min(screen.height() * 0.55);
                    egui::TopBottomPanel::bottom("rn_mirror_drawer")
                        .exact_height(h)
                        .resizable(false)
                        .frame(widgets::panel_frame(&t))
                        .show(ctx, |ui| {
                            mirror::show(ui, &t, params, &mut out, self);
                        });
                }
            }
        }

        // ---- 右侧页面栏（排在投屏面板左侧） ----
        if chrome && params.page_count > 0 {
            let rail = if width >= t.narrow_w {
                t.rail_w
            } else {
                t.rail_narrow_w
            };
            egui::SidePanel::right("rn_rail")
                .exact_width(rail)
                .resizable(false)
                .frame(widgets::panel_frame(&t))
                .show(ctx, |ui| {
                    pages::show(ui, &t, params, &mut out, self);
                });
        }
        // ---- 底部工具栏 ----
        if chrome {
            egui::TopBottomPanel::bottom("rn_toolbar")
                .exact_height(t.toolbar_h)
                .resizable(false)
                .frame(
                    egui::Frame::NONE
                        .fill(t.panel)
                        .inner_margin(egui::Margin::symmetric(t.pad as i8, 4)),
                )
                .show(ctx, |ui| {
                    toolbar::show(ui, &t, params, &mut out, self);
                });
        }

        // ---- 中央区域：让给 GPU 画布，不画任何底色 ----
        let central = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| ui.max_rect());
        let r = central.inner;
        self.layout = CanvasLayout {
            x: r.min.x,
            y: r.min.y,
            w: r.width(),
            h: r.height(),
        };

        // ---- 弹层 / 设置 / 提示 ----
        toolbar::show_popups(ctx, &t, params, &mut out, self);
        close_popups_on_outside_click(ctx, self);

        if params.settings_open {
            settings::show(ctx, &t, params, &mut out, self);
        }
        if self.busy.is_some() {
            busy_dialog(ctx, &t, self);
        }
        toast::show(ctx, &t, params);

        // ---- 快捷键：Esc 逐层关闭 ----
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.more_open || self.page_menu_open || self.color_open || self.shape_open {
                self.more_open = false;
                self.page_menu_open = false;
                self.color_open = false;
                self.shape_open = false;
            } else if self.mirror_open {
                self.mirror_open = false;
            } else if params.settings_open {
                out.push(UiAction::CloseSettings);
            }
        }

        // ---- 需要持续刷新的状态 ----
        if params.recorder.active || !matches!(params.mirror.state, MirrorState::Idle) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if params.toast.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }

        // 指针是否落在界面上：只有中央画布区域算“让给 app”。
        if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
            if !self.layout_contains(pos) {
                out.wants_pointer_capture = true;
            }
        }
        // 界面自己没设光标时保持默认，不谎报变化。
        out.cursor_changed =
            ctx.output(|o| o.cursor_icon != egui::CursorIcon::Default) || out.cursor_changed;
        out
    }

    fn layout_contains(&self, pos: egui::Pos2) -> bool {
        let l = self.layout;
        Rect::from_min_size(egui::pos2(l.x, l.y), Vec2::new(l.w, l.h)).contains(pos)
    }
}

/// 点空白处收起弹层。
fn close_popups_on_outside_click(ctx: &Context, st: &mut UiState) {
    if !(st.more_open || st.page_menu_open || st.color_open || st.shape_open) {
        return;
    }
    if !ctx.input(|i| i.pointer.any_pressed()) {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    let anchors = [
        st.anchor_more,
        st.anchor_page,
        st.anchor_color,
        st.anchor_shape,
    ];
    let inside = anchors
        .iter()
        .flatten()
        .any(|r| r.expand(6.0).contains(pos));
    if !inside {
        st.more_open = false;
        st.page_menu_open = false;
        st.color_open = false;
        st.shape_open = false;
    }
}

/// 导出进度窗。
fn busy_dialog(ctx: &Context, t: &Theme, st: &mut UiState) {
    let text = st.busy.clone().unwrap_or_default();
    let mut close = false;
    egui::Window::new("rn_busy")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(widgets::card_frame(t))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(egui::RichText::new(text).color(t.fg).size(t.font_large));
            });
            ui.add_space(t.gap);
            if ui.button(TextKey::Cancel.text(st.lang)).clicked() {
                close = true;
            }
        });
    if close {
        st.busy = None;
    }
}
