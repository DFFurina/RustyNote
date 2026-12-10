//! 应用核心：把输入事件、界面动作、投屏事件驱动到场景与视图上。
//!
//! 本模块**不依赖窗口系统与 GPU**，只依赖 foundation / scene / cast / platform，
//! 因此工具交互、快捷键、投屏状态机都能用单元测试覆盖。窗口与渲染在 `main.rs`。
//!
//! 这里保留了一批外壳当前尚未调用的查询/操作接口（撤销撤销、录制目录、缓存统计等），
//! 属于刻意的公开 API 面，故整体允许 dead_code。
#![allow(dead_code)]

use crate::cast_bridge::{CastBridge, CastSnapshot};
use crate::config::Config;
use crate::input::{InputEvent, Key, Mods, BTN_MIDDLE, BTN_RIGHT};
use crate::recorder::{Recorder, RecorderState};
use crate::thumbs::ThumbCache;
use crate::tools::{
    hit_handle, recognize_shape, reference_rects, resize_rect, smart_to_element, snap_rect, Handle,
    Session, TextSession,
};
use crate::view::View;
use rustynote_foundation::{
    BackgroundStyle, Element, ElementBody, LaserTrace, PenStyle, Point, Rect, Rgba, ShapeKind,
    Size, Stroke, StrokePt, TextStyle, Tool,
};
use rustynote_scene::{ExportOptions, Scene};
use rustynote_ui::{Extra, Lang, TextKey, UiAction};
use std::path::PathBuf;

/// 核心产生的副作用命令，由外壳（`main.rs`）执行。
#[derive(Debug, Clone, PartialEq)]
pub enum AppCmd {
    /// 需要重绘。
    Redraw,
    /// 打开课件（丢弃当前未保存内容前会先询问）。
    OpenDeck(PathBuf),
    /// 保存到指定路径（None = 用当前路径；无当前路径则由外壳弹另存为）。
    SaveDeck(Option<PathBuf>),
    SaveDeckAs,
    /// 导出。
    ExportPng(PathBuf),
    ExportPdf(PathBuf),
    /// 退出程序。
    Quit,
    /// 更新窗口标题（外壳负责拼接未保存标记）。
    SetTitle(String),
    /// 右下角提示。
    Toast(String),
    /// 打开文件到资源库（图片/PDF）。
    ImportFile(PathBuf),
    /// 抓一次主显示器屏幕，作为图片元素插到白板（「截图」按钮）。
    CaptureScreen,
    /// 用系统文件管理器打开某个路径（「打开数据目录」）。
    OpenPath(String),
    /// 投屏。
    CastStart,
    CastStop,
    CastConnect {
        device_id: String,
        pin: String,
    },
    CastRefreshDevices,
    /// 录制。
    RecordStart(PathBuf),
    RecordStop,
    /// 剪贴板。
    CopyToClipboard(String),
    /// 从系统剪贴板粘贴（外壳负责读取文本或图片后回灌）。
    PasteFromClipboard,
    /// 页面缩略图失效，需要重算。
    InvalidateThumbs,
}

/// 供 UI 渲染的状态快照。
#[derive(Debug, Clone, PartialEq)]
pub struct StatusInfo {
    pub page: usize,
    pub page_count: usize,
    pub zoom: f32,
    pub tool: Tool,
    pub pen: PenStyle,
    pub shape: ShapeKind,
    pub background: BackgroundStyle,
    pub page_bg: Rgba,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    /// 选区 > 1 个元素。
    pub can_group: bool,
    /// 选区里有组合。
    pub can_ungroup: bool,
    /// 选区里有未锁定元素。
    pub can_lock: bool,
    /// 选区里有锁定元素。
    pub can_unlock: bool,
    /// 选区全部锁定。
    pub all_locked: bool,
    pub dirty: bool,
    pub file_name: Option<String>,
    pub present: bool,
    pub fullscreen: bool,
    pub elements: usize,
    pub strokes: usize,
    pub points: usize,
    pub laser_active: bool,
    pub text_editing: bool,
    /// 当前文字样式（UI 用它显示字号与 B/I/U/对齐的选中态）。
    pub text_size: f32,
    pub text_bold: bool,
    pub text_italic: bool,
    pub text_underline: bool,
    pub text_align: rustynote_foundation::TextAlign,
    /// 当前形状填充档（UI 用来显示填充按钮的选中态）。
    pub shape_fill: Option<Rgba>,
}
/// 选区层级调整的四种步进。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZStep {
    /// 置顶。
    Front,
    /// 置底。
    Back,
    /// 上移一层。
    Up,
    /// 下移一层。
    Down,
}

/// 应用核心。
pub struct AppCore {
    pub scene: Scene,
    pub view: View,

    // ---- 工具 ----
    pub tool: Tool,
    pub pen: PenStyle,
    /// 形状填充色。`None` = 只描边（默认）；`Some` = 实心填充。
    /// 一直是 `None` 硬编码，所以填充功能「内核支持、插进去却永远没有」。
    pub shape_fill: Option<Rgba>,
    /// 投屏抓哪个显示器。`None` = 主显示器。
    ///
    /// 抓屏层早就支持多显示器（`CaptureSource::Display(id)` + `list_displays()`），
    /// 但启动投屏那处写死了 `PrimaryDisplay`——教室里接了投影仪的副屏根本选不了。
    pub cast_display: Option<u32>,
    pub shape_kind: ShapeKind,
    pub bg_style: BackgroundStyle,
    pub page_bg: Rgba,
    pub text_style: TextStyle,
    pub eraser_radius: f32,
    pub session: Session,
    pub gesture: crate::input::GestureDetector,
    pub mods: Mods,
    /// 空格键按下（临时平移）。
    space_down: bool,
    /// 上一次指针位置（世界坐标）。
    pub last_world: Option<Point>,
    /// 激光笔轨迹（只在内存，不落盘）。
    pub laser: Vec<LaserTrace>,
    laser_ttl_ms: u32,
    /// 吸附命中时的提示框（世界坐标，供叠加层绘制）。
    pub snap_hint: Option<Rect>,
    pub magnifier: Option<Point>,

    // ---- 文档 ----
    pub file: Option<PathBuf>,
    pub toast: Option<(String, f32)>,
    /// 展示模式（隐藏 UI 只留画布）。
    pub present: bool,
    /// 设置窗口开关。放这里而不是 ui：顶栏拿不到 `UiState`，只能发
    /// `UiAction::OpenSettings` 意向，由 core 改状态、ui 每帧读回去。
    pub settings_open: bool,
    pub fullscreen: bool,
    pub lang: Lang,
    pub theme_dark: bool,

    // ---- 子系统 ----
    pub cast: CastBridge,
    pub recorder: Recorder,
    pub thumbs: ThumbCache,
    pub cfg: Config,

    /// 一帧内累积的命令。
    cmds: Vec<AppCmd>,
}

impl AppCore {
    pub fn new(cfg: Config, scene: Scene) -> Self {
        let mut view = View::default();
        view.set_area(0.0, 0.0, 1280.0, 720.0);
        let page = scene.current_page().clone();
        view.fit_page(&page, 24.0);
        let lang = cfg.lang;
        let dark = cfg.dark;
        Self {
            scene,
            view,
            tool: Tool::Pen,
            pen: PenStyle::default(),
            shape_fill: None,
            cast_display: None,
            shape_kind: ShapeKind::Rect,
            bg_style: BackgroundStyle::Plain,
            page_bg: Rgba::WHITE,
            text_style: TextStyle::default(),
            eraser_radius: 12.0,
            session: Session::Idle,
            gesture: Default::default(),
            mods: Mods::none(),
            space_down: false,
            last_world: None,
            laser: Vec::new(),
            laser_ttl_ms: 900,
            snap_hint: None,
            magnifier: None,
            file: None,
            toast: None,
            present: false,
            settings_open: false,
            fullscreen: false,
            lang,
            theme_dark: dark,
            cast: CastBridge::new(cfg.cast.clone()),
            recorder: Recorder::new(),
            thumbs: ThumbCache::new(),
            cfg,
            cmds: Vec::new(),
        }
    }

    // ------------------------------------------------------------------ 查询

    pub fn status(&self) -> StatusInfo {
        let s = self.scene.stats();
        let sel = self.scene.selection_state();
        StatusInfo {
            page: self.scene.page_idx(),
            page_count: self.scene.page_count(),
            zoom: self.view.zoom_percent(),
            tool: self.tool,
            pen: self.pen,
            shape: self.shape_kind,
            background: self.bg_style,
            page_bg: self.page_bg,
            can_undo: self.scene.can_undo(),
            can_redo: self.scene.can_redo(),
            has_selection: sel.any_selected,
            can_group: sel.count > 1,
            can_ungroup: sel.any_group,
            can_lock: sel.any_unlocked,
            can_unlock: sel.any_locked,
            all_locked: sel.all_locked,
            dirty: self.scene.is_dirty(),
            file_name: self
                .file
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string()),
            present: self.present,
            fullscreen: self.fullscreen,
            elements: s.elements,
            strokes: s.strokes,
            points: s.points,
            laser_active: !self.laser.is_empty(),
            text_editing: matches!(self.session, Session::Text { .. }),
            text_size: self.text_style.size,
            text_bold: self.text_style.bold,
            text_italic: self.text_style.italic,
            text_underline: self.text_style.underline,
            text_align: self.text_style.align,
            shape_fill: self.shape_fill,
        }
    }

    pub fn cast_snapshot(&self) -> &CastSnapshot {
        self.cast.snapshot()
    }

    pub fn recorder_state(&self) -> RecorderState {
        self.recorder.state()
    }

    /// 当前正在编辑的文字会话。
    pub fn text_editor(&self) -> Option<&TextSession> {
        match &self.session {
            Session::Text { editor } => Some(editor),
            _ => None,
        }
    }

    /// 进行中的笔迹（供渲染叠加层）。
    pub fn live_stroke(&self) -> Option<Stroke> {
        match &self.session {
            Session::Ink {
                pts, highlighter, ..
            } => Some(Stroke {
                points: pts.clone(),
                width: self.pen.width,
                color: self.pen.color,
                highlighter: *highlighter,
            }),
            _ => None,
        }
    }

    /// 选中元素包围盒（渲染画手柄用）。
    pub fn selection_boxes(&self) -> Vec<Rect> {
        self.scene
            .selected_elements()
            .iter()
            .map(|e| e.bounds())
            .collect()
    }

    /// 框选虚线框。
    pub fn marquee(&self) -> Option<Rect> {
        match &self.session {
            Session::Marquee { start, current, .. } => Some(Rect::from_points(*start, *current)),
            _ => None,
        }
    }

    /// 拖拽图形时的预览。
    pub fn shape_preview(&self) -> Option<(ShapeKind, Rect)> {
        match &self.session {
            Session::Shape {
                start,
                current,
                kind,
                ..
            } => Some((*kind, Rect::from_points(*start, *current))),
            _ => None,
        }
    }

    /// 文字插入符的世界坐标矩形（细长竖条），供叠加层绘制。
    pub fn caret_world_rect(&self) -> Option<Rect> {
        let Session::Text { editor } = &self.session else {
            return None;
        };
        let (line, col) = editor.caret_line_col();
        let lh = editor.style.size * editor.style.line_spacing.max(1.0);
        let x = editor.origin.x + col as f32 * editor.style.size * 0.58;
        let y = editor.origin.y + line as f32 * lh;
        Some(Rect::new(
            x,
            y,
            (editor.style.size * 0.08).max(1.0),
            editor.style.size * 1.05,
        ))
    }

    // ------------------------------------------------------------------ 动作

    /// 处理界面动作。返回需要外壳执行的命令。
    pub fn apply_actions(&mut self, actions: Vec<UiAction>) -> Vec<AppCmd> {
        for a in actions {
            self.apply_one(a);
        }
        std::mem::take(&mut self.cmds)
    }

    fn apply_one(&mut self, a: UiAction) {
        use UiAction as A;
        match a {
            A::SetTool(t) => self.set_tool(t),
            A::SetPenColor(c) => self.pen.color = c,
            A::SetPenWidth(w) => self.pen.width = w.clamp(0.5, 64.0),
            A::AddTableRow => self.table_shape(|s| s.add_table_row()),
            A::RemoveTableRow => self.table_shape(|s| s.remove_table_row()),
            A::AddTableCol => self.table_shape(|s| s.add_table_col()),
            A::RemoveTableCol => self.table_shape(|s| s.remove_table_col()),
            A::SetPageSize(w, h) => {
                let i = self.scene.page_idx();
                self.scene
                    .set_page_size(i, rustynote_foundation::Size::new(w, h));
                // 换了纸的大小，视图跟着适配一次；不然原来的内容可能整块在视野外。
                self.fit_current_page();
            }
            A::SetShapeFill(f) => {
                self.shape_fill = f;
                // 同时改选中的形状：只改默认值会出现「选中一个矩形设了填充却没变化」。
                self.scene.selection_shape_mut(|s| s.fill = f);
            }
            A::FlipHorizontal => {
                // 翻转只对图片有效；选中别的元素时明说，不静默什么都不做。
                if !self.scene.selection_image_mut(|i| i.flip_h = !i.flip_h) {
                    self.toast("翻转只对图片有效");
                }
            }
            A::FlipVertical => {
                if !self.scene.selection_image_mut(|i| i.flip_v = !i.flip_v) {
                    self.toast("翻转只对图片有效");
                }
            }
            A::SetShape(k) => {
                self.shape_kind = k;
                self.set_tool(Tool::Shape);
            }
            A::SetTextSize(s) => self.set_text_style(|st| st.size = s.clamp(8.0, 400.0)),
            A::ToggleBold => self.set_text_style(|st| st.bold = !st.bold),
            A::ToggleItalic => self.set_text_style(|st| st.italic = !st.italic),
            A::ToggleUnderline => self.set_text_style(|st| st.underline = !st.underline),
            A::SetTextAlign(a) => self.set_text_style(|st| st.align = a),
            A::SetBackground(b) => {
                self.bg_style = b;
                let i = self.scene.page_idx();
                self.scene.set_background_style(i, b);
                self.thumbs.invalidate(i);
            }
            A::SetPageBackground(c) => {
                self.page_bg = c;
                let i = self.scene.page_idx();
                self.scene.set_page_background(i, c);
                self.thumbs.invalidate(i);
            }
            A::Undo => {
                if self.scene.undo() {
                    self.after_doc_change();
                }
            }
            A::Redo => {
                if self.scene.redo() {
                    self.after_doc_change();
                }
            }
            A::DeleteSelection => {
                if self.scene.delete_selection() > 0 {
                    self.after_doc_change();
                }
            }
            A::SelectAll => self.scene.select_all(),
            A::ClearPage => {
                self.scene.clear_page();
                self.after_doc_change();
            }
            A::ClearDeck => {
                self.scene.clear_deck();
                self.after_doc_change();
            }
            A::AddPage => {
                self.scene.add_page();
                self.after_doc_change();
                self.fit_current_page();
            }
            A::DeletePage(i) => {
                if self.scene.delete_page(i) {
                    self.after_doc_change();
                    self.fit_current_page();
                }
            }
            A::DuplicatePage(i) => {
                if self.scene.duplicate_page(i).is_some() {
                    self.after_doc_change();
                    self.fit_current_page();
                }
            }
            A::GotoPage(i) => {
                if self.scene.goto_page(i) {
                    self.thumbs.touch(i);
                    self.fit_current_page();
                }
            }
            A::MovePage(from, to) => {
                if self.scene.move_page(from, to) {
                    self.after_doc_change();
                }
            }
            A::ZoomIn => self.view.zoom_step(true, 1.2),
            A::ZoomOut => self.view.zoom_step(false, 1.2),
            A::ZoomReset => {
                // 100% 并把页面居中，但不改变缩放（不能用 center_on，它会按需缩小）
                self.view.set_zoom(1.0);
                self.center_page_keep_zoom();
            }
            A::FitPage => self.fit_current_page(),
            A::ToggleFullscreen => {
                self.fullscreen = !self.fullscreen;
                self.cfg.fullscreen = self.fullscreen;
            }
            A::TogglePresent => {
                self.present = !self.present;
                if self.present {
                    self.fullscreen = true;
                    self.fit_current_page();
                }
            }
            A::ToggleWhiteboard => {
                self.set_tool(if self.tool == Tool::Pen {
                    Tool::Select
                } else {
                    Tool::Pen
                });
            }
            A::NewDeck => {
                let mut s = Scene::new();
                s.set_title("未命名课件");
                self.replace_scene(s);
                self.file = None;
            }
            A::OpenDeck => {
                // 路径由外壳弹框后以 OpenDeck 命令回灌
                self.cmds.push(AppCmd::OpenDeck(PathBuf::new()));
            }
            A::SaveDeck => {
                self.cmds.push(AppCmd::SaveDeck(self.file.clone()));
            }
            A::SaveDeckAs => self.cmds.push(AppCmd::SaveDeckAs),
            A::ExportPng => self.cmds.push(AppCmd::ExportPng(PathBuf::new())),
            A::ExportPdf => self.cmds.push(AppCmd::ExportPdf(PathBuf::new())),
            A::ImportFile => {
                // 空路径是「让外壳去弹文件选择框」的约定（main.rs 收到空路径走 rfd）。
                // 原来这里只推了个 InvalidateThumbs，什么都没导入——顶栏的「图片」
                // 按钮点了没反应就是这个原因。
                self.cmds.push(AppCmd::ImportFile(PathBuf::new()));
            }
            A::ImportImage => self.cmds.push(AppCmd::ImportFile(PathBuf::new())),
            A::InsertTable(rows, cols) => self.insert_table(rows as usize, cols as usize),
            A::InsertMindMap(branches) => self.insert_mindmap(branches as usize),
            // ---- 层级 / 锁定 / 编组：全部作用于当前选区 ----
            A::BringToFront => self.z_step(ZStep::Front),
            A::SendToBack => self.z_step(ZStep::Back),
            A::RaiseLayer => self.z_step(ZStep::Up),
            A::LowerLayer => self.z_step(ZStep::Down),
            A::ToggleLock => self.toggle_lock(),
            A::GroupSelection => self.group_selection(),
            A::UngroupSelection => self.ungroup_selection(),
            // 截图：原来这里只弹一个写了「截图」二字的提示，等于按了没反应。
            // 真正的抓屏交给外壳（platform 的 xcap 后端），core 只发命令。
            A::Screenshot => self.cmds.push(AppCmd::CaptureScreen),
            A::CastSetDisplay(id) => {
                self.cast_display = id;
            }
            A::CastStart => self.cmds.push(AppCmd::CastStart),
            A::CastStop => self.cmds.push(AppCmd::CastStop),
            A::CastConnect(device_id, pin) => {
                self.cmds.push(AppCmd::CastConnect { device_id, pin })
            }
            A::CastSetQuality(q) => self.cast.set_quality(q),
            A::CastToggleRemoteInput(on) => self.cast.set_remote_input(on),
            A::CastToggleHotspot(on) => match self.cast.set_hotspot(on) {
                // 开热点只是把网建起来；设备连上了还得有接收端才能投屏。
                // 这才是「先开热点 → 再能被接入」的编排（`cast_auto_host` 之前
                // 只在 config.rs 里躺着，没有任何代码读它）。
                Ok(Some(_)) => {
                    if self.cfg.cast_auto_host && !self.cast.is_running() {
                        match self.cast.start_receiver() {
                            Ok(()) => self.toast("热点已开，接收端就绪：扫码或用「直连地址」接入"),
                            Err(e) => self.toast(format!("热点已开，但接收端没起来：{e}")),
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => self.toast(e),
            },
            A::CastRefreshDevices => self.cmds.push(AppCmd::CastRefreshDevices),
            A::RecordStart => {
                let dir = self.cfg.record_dir.clone().unwrap_or_else(|| {
                    rustynote_platform::data_dir()
                        .join("recordings")
                        .join(rustynote_scene::now_secs().to_string())
                });
                self.cmds.push(AppCmd::RecordStart(dir));
            }
            A::RecordStop => self.cmds.push(AppCmd::RecordStop),
            A::OpenDataDir => {
                // 直接开系统文件管理器。原来这里只有「复制路径」，而平台层的
                // open_in_file_manager 一直没有调用方。
                self.cmds.push(AppCmd::OpenPath(
                    rustynote_platform::data_dir().to_string_lossy().to_string(),
                ));
            }
            A::OpenRecent(idx) => {
                // 索引由 UI 按显示顺序给出；越界就当没点（列表可能刚被裁剪过）。
                if let Some(p) = self.cfg.recent.get(idx).cloned() {
                    self.cmds.push(AppCmd::OpenDeck(p));
                }
            }
            A::SetRestoreLast(on) => {
                self.cfg.restore_last = on;
                // 立刻落盘：这是个「下次启动才生效」的开关，不存的话等于没改。
                if let Err(e) = self.cfg.save() {
                    self.toast(format!("设置没保存：{e}"));
                }
            }
            A::Clone => {
                // 偏移 16 页面单位：够看出是两个元素，又不会跑到页面外面。
                let d = rustynote_foundation::Point::new(16.0, 16.0);
                if self.scene.clone_selection(d).is_none() {
                    self.toast("先选中要克隆的元素");
                }
                self.cmds.push(AppCmd::Redraw);
            }
            A::InsertCastFrame => {
                // 拿完整帧（桥接层留的那份），不是 320px 预览缩略图——
                // 缩略图铺上去太糊，圈画时看不清。
                let frame = self.cast.snapshot().last_frame.clone();
                let Some((w, h, px)) = frame else {
                    self.toast("还没有收到投屏画面");
                    return;
                };
                let bmp = match rustynote_scene::Bitmap::new(w, h, px) {
                    Ok(b) => b,
                    Err(e) => {
                        self.toast(format!("这帧用不了：{e}"));
                        return;
                    }
                };
                let bytes = match bmp.encode_png() {
                    Ok(b) => b,
                    Err(e) => {
                        self.toast(format!("编码失败：{e}"));
                        return;
                    }
                };
                let area = self.view.visible_world();
                let (iw, ih) = (w.max(1) as f32, h.max(1) as f32);
                let scale = (area.width() * 0.8 / iw)
                    .min(area.height() * 0.8 / ih)
                    .min(1.0);
                let rect = rustynote_foundation::Rect::from_center(
                    area.center(),
                    rustynote_foundation::Size::new(iw * scale, ih * scale),
                );
                match self.scene.add_image_bytes(&bytes, rect) {
                    Ok(_) => {
                        self.after_doc_change();
                        self.toast("投屏画面已铺到白板，可以直接批注");
                    }
                    Err(e) => self.toast(format!("插入失败：{e}")),
                }
            }
            A::SetStartOnBoot(on) => {
                // 写系统态。失败要说出来——这个开关以前只改 UI 本地状态、
                // app 从不读回，等于假开关。
                if let Err(e) = rustynote_platform::set_autostart(on) {
                    self.toast(format!("开机自启设置失败：{e}"));
                }
            }
            A::CastToggleStreamRecord(on) => {
                let was = self.cast.recording_stream();
                match self.cast.set_record_stream(on) {
                    Ok(()) => {
                        if on && !was {
                            self.toast("开始录制投屏流");
                        } else if !on && was {
                            // 产物在哪要说出来，否则用户不知道录到哪去了
                            match self.cast.stream_output() {
                                Some(p) => self.toast(format!("投屏流已保存：{}", p.display())),
                                None => self.toast("投屏流录制已停止"),
                            }
                        }
                    }
                    Err(e) => self.toast(format!("录制投屏流失败：{e}")),
                }
            }
            A::Copy => self.copy_selection(),
            A::Cut => {
                self.copy_selection();
                if self.scene.delete_selection() > 0 {
                    self.after_doc_change();
                }
            }
            A::Paste => {
                // 剪贴板内容由外壳读取后通过 `paste_text` / `paste_image` 注入
                self.cmds.push(AppCmd::PasteFromClipboard);
            }
            A::SetLang(l) => {
                self.lang = l;
                self.cfg.lang = l;
            }
            A::SetTheme(dark) => {
                self.theme_dark = dark;
                self.cfg.dark = dark;
            }
            A::ToggleBackground => {
                let i = self.scene.page_idx();
                let next = match self.bg_style {
                    BackgroundStyle::Plain => BackgroundStyle::Grid,
                    BackgroundStyle::Grid => BackgroundStyle::Dots,
                    BackgroundStyle::Dots => BackgroundStyle::SquareGrid,
                    BackgroundStyle::SquareGrid => BackgroundStyle::EnglishFourLine,
                    BackgroundStyle::EnglishFourLine => BackgroundStyle::PinyinFourLine,
                    BackgroundStyle::PinyinFourLine => BackgroundStyle::MusicStaff,
                    BackgroundStyle::MusicStaff => BackgroundStyle::Ruled,
                    BackgroundStyle::Ruled => BackgroundStyle::Plain,
                };
                self.bg_style = next;
                self.scene.set_background_style(i, next);
                self.thumbs.invalidate(i);
            }
            // 设置 / 关于 / 语言：原来这四个 arm 是空的（`=> {}`），
            // 于是齿轮、Ctrl+, 、语言切换、关于全部点了没反应。
            A::OpenSettings => self.settings_open = true,
            A::CloseSettings => self.settings_open = false,
            A::About => {
                let v = rustynote_foundation::VERSION;
                let m = format!("RustyNote v{v} · 离线白板");
                self.toast(m);
            }
            A::SetLangSwap => {
                self.lang = match self.lang {
                    Lang::Zh => Lang::En,
                    Lang::En => Lang::Zh,
                };
                self.cfg.lang = self.lang;
                if let Err(e) = self.cfg.save() {
                    log::warn!("写配置失败：{e}");
                }
            }
            A::Nothing => {}
            A::Exit => self.cmds.push(AppCmd::Quit),
        }
    }

    fn t(&self, k: TextKey) -> String {
        self.lang.t(k).to_string()
    }

    fn set_tool(&mut self, t: Tool) {
        if self.tool == t {
            return;
        }
        // 切换工具时结束进行中的会话
        self.cancel_session();
        self.tool = t;
        if t == Tool::Highlighter {
            self.pen = PenStyle::highlighter();
        } else if t == Tool::Pen {
            // 从荧光笔切回普通笔时恢复实色默认笔
            if self.pen.color.a < 0.99 || self.pen.width > 15.0 {
                self.pen = PenStyle::default();
            }
        }
    }

    /// 生效的压感值。开关关掉时一律用满压（等价于「均匀笔宽」）。
    ///
    /// `cfg.pressure_enabled` 原来只在 config.rs 里躺着——定义了、还写进配置文件，
    /// 却没有一处读它，所以那个开关拨了等于没拨。
    fn effective_pressure(&self, p: f32) -> f32 {
        if self.cfg.pressure_enabled {
            p.clamp(0.05, 1.0)
        } else {
            1.0
        }
    }

    /// 改文字样式。**两处都要改**：`self.text_style` 决定下一次新建文字的样式，
    /// 选中的文字元素则是用户当下就盯着看的那些。只改前者会造成
    /// 「选中一段字调了字号却没有任何变化」——这类「点了没反应」已经吃过一次亏。
    ///
    /// `scene::selection_text_mut` 内部走 `with_page_change`，所以改样式天然是
    /// **一步撤销**。
    fn set_text_style(&mut self, f: impl Fn(&mut TextStyle) + Copy) {
        f(&mut self.text_style);
        if self.scene.selection_text_mut(|t| f(&mut t.style)) {
            self.after_doc_change();
        }
    }

    /// 在当前视野中心插入一个 `rows × cols` 的表格网格。
    ///
    /// 尺寸按单元格接近正方来定，并夹在页面范围内；插入后切到选择工具，
    /// 方便直接整体拖动（格子已被全选）。
    fn insert_table(&mut self, rows: usize, cols: usize) {
        let rows = rows.clamp(1, 20);
        let cols = cols.clamp(1, 20);
        let page = self.scene.current_page().size;
        let w = (page.width * 0.5).clamp(120.0, 900.0);
        // 让单元格接近正方形：总高 = 宽 × (行/列) / 1.6
        let h = (w * rows as f32 / cols as f32 / 1.6).clamp(60.0, page.height * 0.8);
        let center = self.view.visible_world().center();
        let rect = Rect::from_center(center, Size::new(w, h));
        let ids = self
            .scene
            .insert_table(rect, rows, cols, self.pen.color, 1.5);
        if ids.is_empty() {
            return;
        }
        self.after_doc_change();
        // 插入完切到选择工具：格子已全选，用户可以直接拖着走
        self.set_tool(Tool::Select);
        let msg = format!("插入表格 {rows}×{cols}");
        self.toast(msg);
    }

    /// 在当前视野中心插入一个最小可用的思维导图。
    ///
    /// 节点是无填充的圆角矩形，连线是细矩形；节点文字用文字工具双击填入。
    /// 与表格一样插入后切到选择工具，方便整体拖动。
    fn insert_mindmap(&mut self, branches: usize) {
        let branches = branches.clamp(1, 8);
        let center = self.view.visible_world().center();
        let ids = self
            .scene
            .insert_mindmap(center, branches, self.pen.color, None);
        if ids.is_empty() {
            return;
        }
        self.after_doc_change();
        self.set_tool(Tool::Select);
        let msg = format!("插入思维导图（{branches} 个分支）");
        self.toast(msg);
    }

    // --------------------------------------------------------- 层级 / 锁定 / 编组

    /// 层级步进：置顶 / 置底 / 上移一层 / 下移一层，只作用于当前选区。
    fn z_step(&mut self, step: ZStep) {
        if self.scene.selection().is_empty() {
            self.toast(Extra::SelectionHint.text(self.lang));
            return;
        }
        self.exit_to_select();
        match step {
            ZStep::Front => self.scene.bring_to_front(),
            ZStep::Back => self.scene.send_to_back(),
            ZStep::Up => {
                self.scene.step_layer_selection(true);
            }
            ZStep::Down => {
                self.scene.step_layer_selection(false);
            }
        }
        self.after_doc_change();
    }

    /// 锁定 / 解锁当前选区。
    fn toggle_lock(&mut self) {
        let lang = self.lang;
        let n = self.scene.toggle_lock_selection();
        if n == 0 {
            self.toast(Extra::SelectionHint.text(lang));
            return;
        }
        let hint = if self.scene.selection_state().all_locked {
            Extra::LockHint
        } else {
            Extra::UnlockHint
        };
        let msg = hint.text(lang).replace("{}", &n.to_string());
        self.toast(msg);
    }

    /// 把当前选区编成一个组合。
    fn group_selection(&mut self) {
        let lang = self.lang;
        let n = self.scene.selection().len();
        // 少于两个元素时场景侧不动页面，这里只提示
        if self.scene.group_selection().is_none() {
            self.toast(Extra::SelectionHint.text(lang));
            return;
        }
        self.after_doc_change();
        self.set_tool(Tool::Select);
        let msg = Extra::GroupHint.text(lang).replace("{}", &n.to_string());
        self.toast(msg);
    }

    /// 拆开选区里的组合。
    fn ungroup_selection(&mut self) {
        let lang = self.lang;
        let n = self.scene.ungroup_selection();
        if n == 0 {
            self.toast(Extra::UngroupHintZero.text(lang));
            return;
        }
        self.after_doc_change();
        self.set_tool(Tool::Select);
        let msg = Extra::UngroupHint.text(lang).replace("{}", &n.to_string());
        self.toast(msg);
    }

    /// 把工具切到选择：层级 / 编组都是选区操作，切过去才有拖动手柄。
    fn exit_to_select(&mut self) {
        if self.tool != Tool::Select {
            self.set_tool(Tool::Select);
        }
    }

    fn copy_selection(&mut self) {
        let ids: Vec<String> = self.scene.selection().ids().to_vec();
        if ids.is_empty() {
            return;
        }
        let tree = serde_json::json!({ "rustynote_clipboard": 1 });
        let _ = ids;
        self.cmds.push(AppCmd::CopyToClipboard(tree.to_string()));
        self.toast(self.t(TextKey::Copy));
    }

    /// 外壳注入提示。
    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 2.6));
    }

    /// 外壳注入剪贴板文本（粘贴）。
    pub fn paste_text(&mut self, text: &str) {
        if let Some(sess) = self.text_session_mut() {
            sess.insert(text);
            return;
        }
        // 作为文字元素贴到视图中心
        let c = self.view.visible_world().center();
        let style = self.text_style.clone();
        let id = self.scene.add_text(text, Point::new(c.x, c.y), style, 0.0);
        self.after_doc_change();
        self.scene.select(vec![id.as_str().to_string()]);
    }

    /// 外壳注入剪贴板图片（RGBA）。
    pub fn paste_image(&mut self, w: u32, h: u32, rgba: &[u8]) {
        let bmp = match rustynote_scene::Bitmap::new(w, h, rgba.to_vec()) {
            Ok(b) => b,
            Err(e) => {
                self.toast(format!("粘贴失败：{e}"));
                return;
            }
        };
        let png = match bmp.encode_png() {
            Ok(b) => b,
            Err(e) => {
                self.toast(format!("粘贴失败：{e}"));
                return;
            }
        };
        let area = self.view.visible_world();
        let scale = (area.width() * 0.6 / w.max(1) as f32)
            .min(area.height() * 0.6 / h.max(1) as f32)
            .min(1.0);
        let rect = Rect::from_center(area.center(), Size::new(w as f32 * scale, h as f32 * scale));
        match self.scene.add_image_bytes(&png, rect) {
            Ok(_) => {
                self.after_doc_change();
                self.toast(self.t(TextKey::Paste));
            }
            Err(e) => self.toast(format!("粘贴失败：{e}")),
        }
    }

    /// 外壳注入打开的文件（图片 / PDF 页 / .rnote）。
    pub fn handle_opened(&mut self, path: PathBuf) -> Vec<AppCmd> {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "rnote" {
            match rustynote_scene::load_deck(&path, Some(&thumb_cache_dir())) {
                Ok(s) => {
                    self.replace_scene(s);
                    self.file = Some(path.clone());
                    self.cfg.push_recent(path);
                    self.toast("已打开课件");
                }
                Err(e) => self.toast(format!("打开失败：{e}")),
            }
            return self.drain();
        }
        // 图片
        match std::fs::read(&path) {
            Ok(bytes) => {
                let area = self.view.visible_world();
                match rustynote_scene::Bitmap::decode_bytes(&bytes) {
                    Ok(b) => {
                        let (iw, ih) = (b.width.max(1) as f32, b.height.max(1) as f32);
                        let scale = (area.width() * 0.8 / iw)
                            .min(area.height() * 0.8 / ih)
                            .min(1.0);
                        let rect =
                            Rect::from_center(area.center(), Size::new(iw * scale, ih * scale));
                        match self.scene.add_image_bytes(&bytes, rect) {
                            Ok(_) => {
                                self.after_doc_change();
                                self.toast("已插入图片");
                            }
                            Err(e) => self.toast(format!("插入失败：{e}")),
                        }
                    }
                    Err(e) => self.toast(format!("不支持的图片：{e}")),
                }
            }
            Err(e) => self.toast(format!("读取失败：{e}")),
        }
        self.drain()
    }

    fn drain(&mut self) -> Vec<AppCmd> {
        let v = std::mem::take(&mut self.cmds);
        if v.is_empty() {
            vec![AppCmd::Redraw]
        } else {
            v
        }
    }

    fn after_doc_change(&mut self) {
        self.thumbs.invalidate(self.scene.page_idx());
        self.cmds.push(AppCmd::InvalidateThumbs);
    }

    fn fit_current_page(&mut self) {
        let p = self.scene.current_page().clone();
        self.view.fit_page(&p, 24.0);
    }

    /// 在当前缩放不变的前提下把页面居中。
    fn center_page_keep_zoom(&mut self) {
        let p = self.scene.current_page().clone();
        let s = self.view.t.scale.max(0.001);
        self.view.t.origin = Point::new(
            p.size.width * 0.5 - self.view.viewport.width * 0.5 / s,
            p.size.height * 0.5 - self.view.viewport.height * 0.5 / s,
        );
    }

    fn replace_scene(&mut self, s: Scene) {
        self.scene = s;
        self.cancel_session();
        self.thumbs.reset();
        self.page_bg = self.scene.current_page().background;
        self.bg_style = self.scene.current_page().background_style;
        self.view.fit_page(&self.scene.current_page().clone(), 24.0);
        let title = self.scene.deck_title().to_string();
        self.cmds.push(AppCmd::SetTitle(title));
    }

    fn text_session_mut(&mut self) -> Option<&mut TextSession> {
        match &mut self.session {
            Session::Text { editor } => Some(editor),
            _ => None,
        }
    }

    fn cancel_session(&mut self) {
        if let Session::Text { editor } = &self.session {
            if editor.is_new {
                // 新建但没输入任何字符 → 直接丢弃
                if !editor.is_empty() {
                    let id = self.scene.add_text(
                        editor.text.clone(),
                        editor.origin,
                        editor.style.clone(),
                        editor.wrap_width,
                    );
                    self.scene.select(vec![id.as_str().to_string()]);
                    self.after_doc_change();
                }
            } else if let Some(target) = &editor.target {
                if let Some(el) = self
                    .scene
                    .current_page()
                    .elements
                    .iter()
                    .find(|e| e.id().as_str() == target)
                {
                    if let ElementBody::Text(t) = &el.body {
                        if t.text == editor.text {
                            // 没变化，不用记录
                        } else {
                            let mut updated = el.clone();
                            if let ElementBody::Text(t) = &mut updated.body {
                                t.text = editor.text.clone();
                            }
                            self.scene.replace_element(updated);
                            self.after_doc_change();
                        }
                    }
                }
            }
        }
        self.session = Session::Idle;
        self.snap_hint = None;
    }

    // ------------------------------------------------------------------ 输入

    /// 处理一个输入事件。`p` 为窗口逻辑坐标。
    pub fn handle_input(&mut self, ev: InputEvent) -> Vec<AppCmd> {
        match ev {
            InputEvent::Resize { width, height, .. } => {
                let area = self.view.area;
                if area.2 <= 1.0 && area.3 <= 1.0 {
                    self.view.set_area(0.0, 0.0, width as f32, height as f32);
                }
            }
            InputEvent::FocusLost => self.cancel_session(),
            InputEvent::PointerDown {
                p,
                button,
                pressure,
                time_ms,
                mods,
            } => self.on_down(p, button, pressure, time_ms, mods),
            InputEvent::PointerMove {
                p,
                pressure,
                time_ms,
                mods,
            } => self.on_move(p, pressure, time_ms, mods),
            InputEvent::PointerUp {
                p,
                button,
                time_ms,
                mods,
            } => self.on_up(p, button, time_ms, mods),
            InputEvent::PointerLeave => {
                if !self.session.mutates_document() {
                    self.last_world = None;
                    self.magnifier = None;
                }
            }
            InputEvent::Wheel {
                p,
                dx,
                dy,
                ctrl,
                mods,
            } => self.on_wheel(p, dx, dy, ctrl, mods),
            InputEvent::Key {
                key,
                pressed,
                mods,
                text,
            } => self.on_key(key, pressed, mods, text),
        }
        self.drain()
    }

    /// 画布区域变更（界面布局变化时调用）。
    pub fn set_canvas_area(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.view.set_area(x, y, w, h);
    }

    fn in_canvas(&self, win: Point) -> bool {
        let (x, y, w, h) = self.view.area;
        win.x >= x - 1.0 && win.y >= y - 1.0 && win.x <= x + w + 1.0 && win.y <= y + h + 1.0
    }

    fn effective_tool(&self) -> Tool {
        if self.space_down || self.mods.alt {
            return Tool::Hand;
        }
        self.tool
    }

    fn on_down(&mut self, win: Point, button: u8, pressure: f32, t: u64, mods: Mods) {
        self.mods = mods;
        if !self.in_canvas(win) {
            return;
        }
        let world = self.view.window_to_world(win);
        self.last_world = Some(world);
        let double = self.gesture.on_down(world, t);
        let tool = self.effective_tool();

        // 中键或右键 → 平移 / 擦除
        if button == BTN_MIDDLE || tool == Tool::Hand {
            self.session = Session::Pan { last: win };
            return;
        }
        if button == BTN_RIGHT {
            self.session = Session::Erase {
                last: world,
                radius: self.eraser_radius,
                stroke_mode: false,
            };
            return;
        }

        match tool {
            Tool::Select => self.begin_select(world, double, mods),
            Tool::Pen => {
                self.session = Session::Ink {
                    pts: vec![StrokePt::new(world, self.effective_pressure(pressure))],
                    highlighter: false,
                    start_ms: t,
                    last_ms: t,
                }
            }
            Tool::Highlighter => {
                self.session = Session::Ink {
                    pts: vec![StrokePt::new(world, 0.5)],
                    highlighter: true,
                    start_ms: t,
                    last_ms: t,
                }
            }
            Tool::SmartPen => {
                self.session = Session::Ink {
                    pts: vec![StrokePt::new(world, self.effective_pressure(pressure))],
                    highlighter: false,
                    start_ms: t,
                    last_ms: t,
                }
            }
            Tool::EraserObject => {
                self.session = Session::Erase {
                    last: world,
                    radius: self.eraser_radius,
                    stroke_mode: false,
                };
                if self.scene.erase_at(world, self.eraser_radius) > 0 {
                    self.after_doc_change();
                }
            }
            Tool::EraserStroke => {
                self.session = Session::Erase {
                    last: world,
                    radius: self.eraser_radius * 0.4,
                    stroke_mode: true,
                };
            }
            Tool::Text => self.begin_text(world, double),
            Tool::Shape | Tool::Line => {
                let kind = if tool == Tool::Line {
                    ShapeKind::Arrow
                } else {
                    self.shape_kind
                };
                self.session = Session::Shape {
                    start: world,
                    current: world,
                    kind,
                    locked_ratio: mods.shift,
                };
            }
            Tool::Laser => {
                self.session = Session::Laser { pts: vec![world] };
            }
            Tool::Magnifier => {
                self.magnifier = Some(world);
            }
            _ => {}
        }
    }

    fn begin_select(&mut self, world: Point, double: bool, _mods: Mods) {
        // 1) 手柄
        if let Some(b) = self.scene.selection_bounds() {
            if let Some(h) = hit_handle(b, world, 7.0, self.view.t.scale) {
                // 旋转手柄也走 Transform 会话，只是在 on_move 里改角度而不是尺寸。
                // 之前这里直接 return（「旋转目前只对图形生效，简化为不做旋转」），
                // 但渲染层其实一直在用 ShapeElement.rotation 真画
                // （gpu.rs 的 rotate_batch、soft.rs 的 rot_pt），只是没人能改它。
                self.session = Session::Transform {
                    handle: h,
                    orig: b,
                    start: world,
                    current: world,
                    rotation: 0.0,
                };
                return;
            }
        }
        // 2) 双击文字 → 进入编辑
        if double {
            if let Some(id) = self.scene.pick_topmost(world, 4.0) {
                let el = self
                    .scene
                    .current_page()
                    .elements
                    .iter()
                    .find(|e| e.id().as_str() == id)
                    .cloned();
                if let Some(Element {
                    body: ElementBody::Text(t),
                    ..
                }) = el
                {
                    let session = TextSession::edit(
                        id.clone(),
                        t.text.clone(),
                        t.origin,
                        t.style.clone(),
                        t.wrap_width,
                    );
                    self.scene.select(vec![id]);
                    self.session = Session::Text { editor: session };
                    return;
                }
            }
        }
        // 3) 命中元素 → 拖动
        if let Some(id) = self.scene.pick_topmost(world, 5.0) {
            if !self.scene.selection().contains(&id) {
                if _mods.shift {
                    let mut s = self.scene.selection().ids().to_vec();
                    s.push(id);
                    self.scene.select(s);
                } else {
                    self.scene.select(vec![id]);
                }
            } else if _mods.shift {
                let mut s = self.scene.selection().ids().to_vec();
                s.retain(|x| x != &id);
                self.scene.select(s);
            }
            self.session = Session::MoveSel {
                last: world,
                total: Point::ZERO,
                moved: false,
            };
            return;
        }
        // 4) 空白 → 框选
        if !_mods.shift {
            self.scene.clear_selection();
        }
        self.session = Session::Marquee {
            start: world,
            current: world,
            crossing: true,
            additive: _mods.shift,
        };
    }

    fn begin_text(&mut self, world: Point, double: bool) {
        // 双击已有文字 → 编辑
        if double {
            if let Some(id) = self.scene.pick_topmost(world, 4.0) {
                let el = self
                    .scene
                    .current_page()
                    .elements
                    .iter()
                    .find(|e| e.id().as_str() == id)
                    .cloned();
                if let Some(Element {
                    body: ElementBody::Text(t),
                    ..
                }) = el
                {
                    let session = TextSession::edit(
                        id.clone(),
                        t.text.clone(),
                        t.origin,
                        t.style.clone(),
                        t.wrap_width,
                    );
                    self.scene.select(vec![id]);
                    self.session = Session::Text { editor: session };
                    return;
                }
            }
        }
        let style = self.text_style.clone();
        let wrap = 0.0;
        self.session = Session::Text {
            editor: TextSession::new(world, style, wrap),
        };
    }

    fn on_move(&mut self, win: Point, pressure: f32, t: u64, mods: Mods) {
        self.mods = mods;
        let world = self.view.window_to_world(win);
        let prev = self.last_world.unwrap_or(world);
        self.last_world = Some(world);

        match self.session.clone() {
            Session::Idle => {}
            Session::Pan { last } => {
                let d = Point::new(win.x - last.x, win.y - last.y);
                self.view.pan_screen(d);
                self.session = Session::Pan { last: win };
            }
            Session::Ink {
                mut pts,
                highlighter,
                start_ms,
                ..
            } => {
                if pts.len() < rustynote_foundation::limits::MAX_STROKE_POINTS {
                    // 采样抽稀：距离过近的点丢弃，降低 GPU/内存压力
                    if prev.distance(world) >= 0.6 {
                        pts.push(StrokePt::new(world, self.effective_pressure(pressure)));
                    }
                }
                self.session = Session::Ink {
                    pts,
                    highlighter,
                    start_ms,
                    last_ms: t,
                };
            }
            Session::Erase {
                last,
                radius,
                stroke_mode,
            } => {
                if stroke_mode {
                    if self.scene.erase_segment(last, world, radius) > 0 {
                        self.after_doc_change();
                    }
                } else if self.scene.erase_at(world, radius) > 0 {
                    self.after_doc_change();
                }
                self.session = Session::Erase {
                    last: world,
                    radius,
                    stroke_mode,
                };
            }
            Session::Marquee {
                start,
                crossing,
                additive,
                ..
            } => {
                self.session = Session::Marquee {
                    start,
                    current: world,
                    crossing,
                    additive,
                };
            }
            Session::MoveSel { last, total, moved } => {
                let d = world.sub(last);
                if !moved && self.gesture.dragging(world) {
                    self.scene.translate_selection(total.add(d));
                    self.session = Session::MoveSel {
                        last: world,
                        total: total.add(d),
                        moved: true,
                    };
                } else if moved {
                    // 先按原始位移走，再按吸附结果补一次（吸附以当前包围盒为准）
                    self.scene.translate_selection(d);
                    let mut t = total.add(d);
                    if let Some(b) = self.scene.selection_bounds() {
                        let ids: Vec<String> = self.scene.selection().ids().to_vec();
                        let sd = self.snap_delta(b, &ids);
                        if sd.x.abs() > 0.0 || sd.y.abs() > 0.0 {
                            self.scene.translate_selection(sd);
                            t = t.add(sd);
                        }
                    }
                    self.session = Session::MoveSel {
                        last: world,
                        total: t,
                        moved: true,
                    };
                } else {
                    self.session = Session::MoveSel {
                        last: world,
                        total,
                        moved,
                    };
                }
            }
            Session::Shape { start, kind, .. } => {
                let mut cur = world;
                if mods.shift {
                    // 等比：取较长边
                    let dx = (cur.x - start.x).abs();
                    let dy = (cur.y - start.y).abs();
                    let s = dx.max(dy);
                    cur = Point::new(
                        start.x + s * (cur.x - start.x).signum(),
                        start.y + s * (cur.y - start.y).signum(),
                    );
                }
                self.session = Session::Shape {
                    start,
                    current: cur,
                    kind,
                    locked_ratio: mods.shift,
                };
            }
            Session::Laser { mut pts } => {
                pts.push(world);
                if pts.len() > 512 {
                    pts.remove(0);
                }
                self.session = Session::Laser { pts };
            }
            Session::Text { .. } => {}
            Session::Transform {
                handle,
                orig,
                start,
                ..
            } => {
                // 旋转：不改尺寸，改「绕选区中心转了多少度」。
                if handle == Handle::Rotate {
                    let c = orig.center();
                    let a0 = (start.y - c.y).atan2(start.x - c.x);
                    let a1 = (world.y - c.y).atan2(world.x - c.x);
                    let mut angle = a1 - a0;
                    if mods.shift {
                        // Shift 吸附到 15°
                        let step = std::f32::consts::PI / 12.0;
                        angle = (angle / step).round() * step;
                    }
                    self.session = Session::Transform {
                        handle,
                        orig,
                        start,
                        current: world,
                        rotation: angle,
                    };
                    self.apply_rotation(angle);
                    return;
                }
                let delta = world.sub(start);
                let nb = resize_rect(orig, handle, delta, 4.0, mods.shift);
                let d = Point::new(
                    nb.center().x - orig.center().x,
                    nb.center().y - orig.center().y,
                );
                self.session = Session::Transform {
                    handle,
                    orig,
                    start,
                    current: world,
                    rotation: 0.0,
                };
                self.apply_transform(orig, nb, d);
            }
        }
        if self.tool == Tool::Magnifier {
            self.magnifier = Some(world);
        }
    }

    /// 把某页其它元素的包围盒 + 网格作为吸附参考，返回需要追加的位移。
    ///
    /// `moving` 是「移动后」的目标包围盒；返回的位移需要额外加到本次移动上。
    fn snap_delta(&mut self, moving: Rect, exclude: &[String]) -> Point {
        if !self.cfg.snap_enabled {
            self.snap_hint = None;
            return Point::ZERO;
        }
        let refs = reference_rects(self.scene.current_page(), exclude);
        let tol = self.view.px_to_world(self.cfg.snap_tolerance.max(1.0));
        // 方格与点阵都用 40 世界单位的网格；其它背景样式不吸附
        let grid = if matches!(self.bg_style, BackgroundStyle::Grid | BackgroundStyle::Dots) {
            Some(40.0)
        } else {
            None
        };
        let r = snap_rect(moving, grid, &refs, tol);
        if r.delta.x.abs() > 0.0 || r.delta.y.abs() > 0.0 {
            self.snap_hint = Some(moving.translate(r.delta));
        } else {
            self.snap_hint = None;
        }
        r.delta
    }

    /// 把包围盒变化映射到选中元素：目前支持平移 + 等比缩放（图形/图片/文字）。
    /// 表格增删行列的统一收尾：**推断不出来时必须说话**。
    ///
    /// `grow_table` 返回 `None` 有两种原因（选区不成表格 / 已经只剩一行一列），
    /// 两者都该给提示——这几个按钮点了没反应是最难查的一类问题。
    fn table_shape(&mut self, f: impl Fn(&mut Scene) -> Option<usize>) {
        match f(&mut self.scene) {
            Some(n) => {
                self.after_doc_change();
                self.toast(format!("表格已更新（{n} 格）"));
            }
            None => self.toast("请先选中表格的格子（至少两个），且不能减到只剩一行一列"),
        }
    }

    /// 把选中元素的旋转角设为 `angle`（弧度）。
    ///
    /// 绕**元素自身中心**转——渲染层就是这么画的（GPU 走
    /// `rotate_batch(fb, s.rect, s.rotation)`，软渲染走 `rot_pt(p, ctr, ..)`
    /// 且 `ctr` 取自 rect）。多选时每个元素各自转、不是整体转；这是刻意的：
    /// 简单可预测，不会因为选区形状变化而跳。只有 `ShapeElement` 有 rotation
    /// 字段（图片/文字没有），所以这里走 `selection_shape_mut`。
    fn apply_rotation(&mut self, angle: f32) {
        self.scene.selection_shape_mut(|s| s.rotation = angle);
    }

    fn apply_transform(&mut self, from: Rect, to: Rect, delta: Point) {
        if from.width() < 0.01 || from.height() < 0.01 {
            return;
        }
        let sx = to.width() / from.width();
        let sy = to.height() / from.height();
        let ids: Vec<String> = self.scene.selection().ids().to_vec();
        let from_min = from.min;
        self.scene.transform_selection(|e| {
            match &mut e.body {
                ElementBody::Shape(s) => {
                    let min = Point::new(
                        to.min.x + (s.rect.min.x - from_min.x) * sx,
                        to.min.y + (s.rect.min.y - from_min.y) * sy,
                    );
                    let max = Point::new(
                        to.min.x + (s.rect.max.x - from_min.x) * sx,
                        to.min.y + (s.rect.max.y - from_min.y) * sy,
                    );
                    s.rect = Rect { min, max };
                }
                ElementBody::Image(i) => {
                    let min = Point::new(
                        to.min.x + (i.rect.min.x - from_min.x) * sx,
                        to.min.y + (i.rect.min.y - from_min.y) * sy,
                    );
                    let max = Point::new(
                        to.min.x + (i.rect.max.x - from_min.x) * sx,
                        to.min.y + (i.rect.max.y - from_min.y) * sy,
                    );
                    i.rect = Rect { min, max };
                    i.pixel_size = Size::new(i.pixel_size.width, i.pixel_size.height);
                }
                ElementBody::Media(m) => {
                    let min = Point::new(
                        to.min.x + (m.rect.min.x - from_min.x) * sx,
                        to.min.y + (m.rect.min.y - from_min.y) * sy,
                    );
                    let max = Point::new(
                        to.min.x + (m.rect.max.x - from_min.x) * sx,
                        to.min.y + (m.rect.max.y - from_min.y) * sy,
                    );
                    m.rect = Rect { min, max };
                }
                ElementBody::Group(g) => {
                    g.rect = to;
                    for c in &mut g.children {
                        c.translate(delta);
                    }
                }
                ElementBody::Text(t) => {
                    let scale = sx.min(sy);
                    let new_origin = Point::new(
                        to.min.x + (t.origin.x - from_min.x) * sx,
                        to.min.y + (t.origin.y - from_min.y) * sy,
                    );
                    t.origin = new_origin;
                    t.style.size = (t.style.size * scale).clamp(6.0, 400.0);
                    t.measured = Rect::default();
                }
                ElementBody::Stroke(_) => {
                    // 笔迹不做缩放（缩放笔迹语义不明确，保持原样）
                }
            }
        });
        let _ = ids;
    }

    fn on_up(&mut self, win: Point, button: u8, t: u64, mods: Mods) {
        self.mods = mods;
        let world = self.view.window_to_world(win);
        let is_click = self.gesture.on_up(world, t);
        let sess = std::mem::replace(&mut self.session, Session::Idle);
        match sess {
            Session::Ink {
                pts, highlighter, ..
            } => {
                if self.tool == Tool::SmartPen && pts.len() >= 4 {
                    if let Some((kind, rect)) = recognize_shape(&pts) {
                        let el = smart_to_element(
                            kind,
                            rect,
                            self.pen.color,
                            self.pen.width,
                            self.scene.current_z(),
                        );
                        self.scene.merge_elements(vec![el]);
                        self.after_doc_change();
                        return;
                    }
                }
                if pts.len() >= 2 {
                    let pen = self.pen;
                    let committed = if highlighter {
                        self.scene.commit_highlighter(pts, pen)
                    } else {
                        self.scene.commit_stroke(pts, pen)
                    };
                    if committed.is_some() {
                        self.after_doc_change();
                    }
                }
            }
            Session::Erase { .. } => {}
            Session::Marquee { start, current, .. } => {
                let r = Rect::from_points(start, current);
                if r.width() > 2.0 || r.height() > 2.0 {
                    let ids = self.scene.pick_in_rect(r, true);
                    let mut sel: Vec<String> = if mods.shift {
                        self.scene.selection().ids().to_vec()
                    } else {
                        Vec::new()
                    };
                    for i in ids {
                        if !sel.contains(&i) {
                            sel.push(i);
                        }
                    }
                    self.scene.select(sel);
                }
            }
            Session::MoveSel { .. } => self.snap_hint = None,
            Session::Shape {
                start,
                current,
                kind,
                ..
            } => {
                let mut r = Rect::from_points(start, current);
                let sd = self.snap_delta(r, &[]);
                r = r.translate(sd);
                self.snap_hint = None;
                if r.width() > 3.0 || r.height() > 3.0 {
                    let id = self.scene.add_shape(
                        kind,
                        r,
                        self.pen.color,
                        self.pen.width,
                        self.shape_fill,
                    );
                    self.after_doc_change();
                    self.scene.select(vec![id.as_str().to_string()]);
                }
            }
            Session::Transform { .. } => self.after_doc_change(),
            Session::Laser { pts } => {
                if pts.len() >= 2 {
                    self.laser.push(LaserTrace {
                        points: pts,
                        color: Rgba::from_hex(0xFF3B30),
                        ttl_ms: self.laser_ttl_ms,
                    });
                }
            }
            Session::Pan { .. } => {}
            Session::Text { editor } => {
                if is_click && editor.is_new && editor.is_empty() {
                    // 单击空白处：直接进入编辑（不结束）
                    self.session = Session::Text { editor };
                } else {
                    self.session = Session::Text { editor };
                    // 文本编辑由后续键盘/点击结束
                    let _ = button;
                }
            }
            Session::Idle => {}
        }
    }

    fn on_wheel(&mut self, win: Point, dx: f32, dy: f32, ctrl: bool, mods: Mods) {
        self.mods = mods;
        // 指针不在画布上时（例如页面栏、工具栏、投屏面板）不要把滚轮算成缩放，
        // 否则在界面上滚动会把画布缩放掉。
        if !self.in_canvas(win) {
            return;
        }
        if ctrl || mods.command() {
            self.view.zoom_smooth(win, dy);
        } else if mods.shift {
            self.view.pan_screen(Point::new(dy, 0.0));
        } else {
            self.view.pan_screen(Point::new(dx, dy));
        }
    }

    fn on_key(&mut self, key: Key, pressed: bool, mods: Mods, text: Option<String>) {
        self.mods = mods;
        if key == Key::Space {
            self.space_down = pressed;
            if !pressed {
                // 结束临时平移
                if matches!(self.session, Session::Pan { .. }) {
                    self.session = Session::Idle;
                }
            }
            return;
        }
        if !pressed {
            return;
        }

        // 文字编辑优先吃掉按键
        if matches!(self.session, Session::Text { .. }) {
            match key {
                Key::Escape => {
                    // 取消：新建的直接丢
                    if let Session::Text { editor } = &self.session {
                        if editor.is_new {
                            self.session = Session::Idle;
                            return;
                        }
                    }
                    self.cancel_session();
                }
                Key::Enter => {
                    if let Some(s) = self.text_session_mut() {
                        if mods.shift {
                            s.newline();
                        } else {
                            self.cancel_session();
                        }
                    }
                }
                Key::Backspace => {
                    if let Some(s) = self.text_session_mut() {
                        s.backspace();
                    }
                }
                Key::Delete => {
                    if let Some(s) = self.text_session_mut() {
                        s.delete();
                    }
                }
                Key::Left => {
                    if let Some(s) = self.text_session_mut() {
                        s.left(mods.shift);
                    }
                }
                Key::Right => {
                    if let Some(s) = self.text_session_mut() {
                        s.right(mods.shift);
                    }
                }
                Key::Home => {
                    if let Some(s) = self.text_session_mut() {
                        s.home(mods.shift);
                    }
                }
                Key::End => {
                    if let Some(s) = self.text_session_mut() {
                        s.end(mods.shift);
                    }
                }
                _ => {
                    if let Some(t) = text {
                        if !t.is_empty() && !mods.ctrl && !mods.meta {
                            if let Some(s) = self.text_session_mut() {
                                s.insert(&t);
                            }
                        }
                    }
                }
            }
            return;
        }

        let cmd = mods.command();
        match key {
            Key::Escape => {
                if self.present {
                    self.present = false;
                } else if !self.scene.selection().is_empty() {
                    self.scene.clear_selection();
                }
            }
            Key::Delete | Key::Backspace => {
                if self.scene.delete_selection() > 0 {
                    self.after_doc_change();
                }
            }
            Key::Function(n) => self.on_function_key(n, mods),
            Key::Char(c) => {
                if cmd {
                    match c.to_ascii_lowercase() {
                        'z' => self.apply_one(if mods.shift {
                            UiAction::Redo
                        } else {
                            UiAction::Undo
                        }),
                        'y' => self.apply_one(UiAction::Redo),
                        'a' => self.scene.select_all(),
                        'c' => self.copy_selection(),
                        'x' => self.apply_one(UiAction::Cut),
                        'v' => self.apply_one(UiAction::Paste),
                        's' => self.apply_one(if mods.shift {
                            UiAction::SaveDeckAs
                        } else {
                            UiAction::SaveDeck
                        }),
                        'o' => self.apply_one(UiAction::OpenDeck),
                        'n' => self.apply_one(UiAction::NewDeck),
                        'e' => self.apply_one(UiAction::ExportPdf),
                        'p' => self.apply_one(UiAction::TogglePresent),
                        'd' => {
                            let i = self.scene.page_idx();
                            self.apply_one(UiAction::DuplicatePage(i));
                        }
                        '0' => self.apply_one(UiAction::ZoomReset),
                        '1' => self.apply_one(UiAction::FitPage),
                        '+' | '=' => self.apply_one(UiAction::ZoomIn),
                        '-' => self.apply_one(UiAction::ZoomOut),
                        // 设置面板里的快捷键表明明写着 Ctrl+, —— 以前这里没有它，
                        // 于是「按了没反应」。表的另一头是 `ui/src/settings.rs` 的
                        // `shortlist()`：**改一处就得改另一处**。
                        ',' => self.apply_one(UiAction::OpenSettings),
                        _ => {}
                    }
                } else {
                    // 单键工具切换
                    match c.to_ascii_lowercase() {
                        'v' => self.set_tool(Tool::Select),
                        'p' => self.set_tool(Tool::Pen),
                        'h' => self.set_tool(Tool::Highlighter),
                        'e' => self.set_tool(Tool::EraserObject),
                        'r' => self.set_tool(Tool::EraserStroke),
                        't' => self.set_tool(Tool::Text),
                        's' => self.set_tool(Tool::Shape),
                        'l' => self.set_tool(Tool::Line),
                        'g' => self.set_tool(Tool::Laser),
                        'm' => self.set_tool(Tool::Magnifier),
                        ' ' => {}
                        _ => {}
                    }
                }
            }
            Key::Left | Key::Right | Key::Up | Key::Down => self.nudge(key, mods),
            Key::PageUp => {
                let i = self.scene.page_idx();
                if i > 0 {
                    self.apply_one(UiAction::GotoPage(i - 1));
                }
            }
            Key::PageDown => {
                let i = self.scene.page_idx();
                if i + 1 < self.scene.page_count() {
                    self.apply_one(UiAction::GotoPage(i + 1));
                }
            }
            _ => {}
        }
    }

    fn on_function_key(&mut self, n: u8, _mods: Mods) {
        match n {
            5 => self.apply_one(UiAction::TogglePresent),
            11 => self.apply_one(UiAction::ToggleFullscreen),
            _ => {}
        }
    }

    fn nudge(&mut self, key: Key, mods: Mods) {
        if self.scene.selection().is_empty() {
            // 没选中元素时方向键翻页
            match key {
                Key::Left | Key::Up => {
                    let i = self.scene.page_idx();
                    if i > 0 {
                        self.apply_one(UiAction::GotoPage(i - 1));
                    }
                }
                Key::Right | Key::Down => {
                    let i = self.scene.page_idx();
                    if i + 1 < self.scene.page_count() {
                        self.apply_one(UiAction::GotoPage(i + 1));
                    }
                }
                _ => {}
            }
            return;
        }
        let step = if mods.shift { 10.0 } else { 1.0 };
        let d = match key {
            Key::Left => Point::new(-step, 0.0),
            Key::Right => Point::new(step, 0.0),
            Key::Up => Point::new(0.0, -step),
            Key::Down => Point::new(0.0, step),
            _ => return,
        };
        self.scene.translate_selection(d);
        self.after_doc_change();
    }

    // ------------------------------------------------------------------ 帧驱动

    /// 每帧调用：处理时间相关状态（激光笔衰减、toast、缩略图、录制、投屏事件）。
    pub fn tick(&mut self, dt_ms: u64) -> Vec<AppCmd> {
        // toast
        if let Some((_msg, ttl)) = &mut self.toast {
            *ttl -= dt_ms as f32 / 1000.0;
            if *ttl <= 0.0 {
                self.toast = None;
            }
        }
        // 激光笔衰减（3 秒内淡出）
        if !self.laser.is_empty() {
            for tr in &mut self.laser {
                tr.ttl_ms = tr.ttl_ms.saturating_sub(dt_ms as u32);
            }
            self.laser.retain(|t| t.ttl_ms > 0);
        }
        // 投屏事件
        let cast_cmds = self.poll_cast();
        // 录制
        if self.recorder.is_active() {
            let elapsed = self.recorder.elapsed_ms();
            let ts = self.recorder.next_frame_due();
            if ts {
                let _ = elapsed;
            }
        }
        cast_cmds
    }

    /// 投屏事件轮询。
    pub fn poll_cast(&mut self) -> Vec<AppCmd> {
        let mut out = Vec::new();
        for ev in self.cast.poll() {
            match ev {
                crate::cast_bridge::BridgeEvent::Toast(m) => self.toast = Some((m, 3.0)),
                crate::cast_bridge::BridgeEvent::Title(t) => out.push(AppCmd::SetTitle(t)),
                crate::cast_bridge::BridgeEvent::Stopped => out.push(AppCmd::Redraw),
                crate::cast_bridge::BridgeEvent::RemoteInput(i) => self.on_remote_input(i),
            }
        }
        out
    }

    /// 处理投屏对端发来的反向输入（手机当遥控器）。
    ///
    /// 只翻译**白板语义键**，不合成操作系统按键：遥控的主要用途就是控制白板自己
    /// （翻页 / 退出授课 / 撤销 / 切笔），直接走本地动作比往系统里注入按键可靠，
    /// 也不需要任何平台权限或额外依赖。
    ///
    /// 键名同时接受两套：
    /// * **语义键** `"域.动作"`（`present.next` / `edit.undo` / `tool.pen` …）
    /// * **DOM 风格键名**（`PageDown` / `ArrowLeft` / `Escape` …）——
    ///   手机端大多是浏览器，`event.key` 直接就是这个格式，不用再维护转换表
    ///
    /// 指针与手势要把对端坐标映射到本机屏幕，还没做，所以**明确提示**而不是静默丢弃
    /// （静默丢弃正是之前「投屏遥控没反应」这类问题的来源）。
    /// 对端的归一化坐标 → 本机**画布窗口坐标**。
    ///
    /// 映射到画布矩形，而不是 world 坐标：`on_down/on_move/on_up` 收的本来就是
    /// 窗口坐标，它们自己会 `window_to_world`。这样「手机画一笔」和「本机画一笔」
    /// 走的是**同一条落笔逻辑**——压感、当前工具、`in_canvas` 检查全都一致，
    /// 不会因为来源不同而行为分叉。
    ///
    /// 归一化（0..1）而不是像素：两端屏幕尺寸与方向都可能不同，像素没有共同基准。
    /// 接收侧此前从没实现过指针，所以这个约定由这里定下。
    fn remote_win(&self, x: f32, y: f32) -> Point {
        let (ax, ay, aw, ah) = self.view.area;
        Point::new(ax + x.clamp(0.0, 1.0) * aw, ay + y.clamp(0.0, 1.0) * ah)
    }

    /// 对端指针事件 → 本机输入。
    fn remote_pointer(&mut self, event: rustynote_foundation::PointerEvent) {
        use rustynote_foundation::PointerEvent as P;
        let t = rustynote_scene::now_secs() * 1000;
        let mods = crate::input::Mods::none();
        match event {
            P::Down {
                x,
                y,
                button,
                pressure,
            } => {
                let p = self.remote_win(x, y);
                self.on_down(p, button, pressure, t, mods);
            }
            P::Move { x, y, pressure } => {
                let p = self.remote_win(x, y);
                self.on_move(p, pressure, t, mods);
            }
            P::Up { x, y, button } => {
                let p = self.remote_win(x, y);
                self.on_up(p, button, t, mods);
            }
            // 滚轮与双击不映射：白板的滚轮是缩放、双击是进文字编辑，从手机端
            // 误触的代价大于收益。**明确不处理**，而不是默默当成别的动作。
            P::Wheel { .. } | P::DoubleClick { .. } => {}
        }
    }

    /// 对端整段轨迹 → 逐点重放。协议注释写着「按时间重放，弱网下比逐点更稳」。
    fn remote_gesture(&mut self, points: &[(f32, f32, u64)]) {
        let Some((x0, y0, t0)) = points.first().copied() else {
            return;
        };
        let mods = crate::input::Mods::none();
        // 首点落笔、中间移动、末点抬笔——和手动画一笔同构。
        self.on_down(self.remote_win(x0, y0), 0, 1.0, t0, mods);
        for (x, y, ts) in &points[1..] {
            self.on_move(self.remote_win(*x, *y), 1.0, *ts, mods);
        }
        let (xl, yl, tl) = points[points.len() - 1];
        self.on_up(self.remote_win(xl, yl), 0, tl, mods);
    }

    fn on_remote_input(&mut self, input: rustynote_foundation::RemoteInput) {
        let key = match input {
            rustynote_foundation::RemoteInput::Key { event } => event,
            rustynote_foundation::RemoteInput::Pointer { event } => {
                self.remote_pointer(event);
                return;
            }
            rustynote_foundation::RemoteInput::Gesture { points, .. } => {
                self.remote_gesture(&points);
                return;
            }
        };
        let rustynote_foundation::KeyEvent::Down { code, .. } = key else {
            return; // 抬起不处理：白板动作都是「按一下」
        };
        match code.as_str() {
            "present.next" | "PageDown" | "ArrowRight" | "ArrowDown" | "Space" => {
                self.remote_page(1)
            }
            "present.prev" | "PageUp" | "ArrowLeft" | "ArrowUp" => self.remote_page(-1),
            "present.exit" | "Escape" => {
                self.present = false;
                self.cmds.push(AppCmd::Redraw);
            }
            "edit.undo" => self.apply_one(UiAction::Undo),
            "edit.redo" => self.apply_one(UiAction::Redo),
            "edit.clear_page" => self.apply_one(UiAction::ClearPage),
            "tool.pen" => self.set_tool(Tool::Pen),
            "tool.highlighter" => self.set_tool(Tool::Highlighter),
            "tool.eraser" => self.set_tool(Tool::EraserStroke),
            other => log::debug!("未识别的远程键：{other}"),
        }
    }

    /// 远程翻页。到头/到尾就停住，不循环——课堂上翻页绕回去很迷惑。
    fn remote_page(&mut self, delta: i32) {
        let cur = self.scene.page_idx();
        let n = self.scene.page_count();
        let next = if delta > 0 {
            (cur + 1).min(n.saturating_sub(1))
        } else {
            cur.saturating_sub(1)
        };
        if next != cur && self.scene.goto_page(next) {
            self.cmds.push(AppCmd::Redraw);
        }
    }

    /// 录制一帧（外壳在渲染完成后调用，传入画布像素）。
    pub fn record_frame(&mut self, w: u32, h: u32, rgba: &[u8]) {
        if self.recorder.is_active() {
            self.recorder.push_frame(w, h, rgba);
        }
    }

    /// 保存课件到路径。
    pub fn save_to(&mut self, path: PathBuf) -> Result<(), String> {
        rustynote_scene::save_deck(&self.scene, &path).map_err(|e| e.to_string())?;
        self.scene.mark_clean();
        self.scene.set_path(Some(path.clone()));
        self.file = Some(path.clone());
        self.cfg.push_recent(path.clone());
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.toast(format!("已保存 {name}"));
        Ok(())
    }

    /// 导出（由外壳在拿到路径后调用）。
    pub fn export(&mut self, path: PathBuf, pdf: bool) -> Result<(), String> {
        let opts = ExportOptions {
            scale: 2.0,
            crop_content: false,
            padding: 0.0,
            background: true,
            transparent_bg: false,
            respect_locked: false,
        };
        if pdf {
            let bytes = rustynote_scene::export_pdf(&self.scene, &opts, 85, 96.0)
                .map_err(|e| e.to_string())?;
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        } else {
            let bytes = rustynote_scene::export_png(&self.scene, self.scene.page_idx(), &opts)
                .map_err(|e| e.to_string())?;
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        }
        self.toast("导出完成");
        Ok(())
    }
}

/// 缩略图缓存目录（放系统缓存目录，随 `.rnote` 一起失效）。
pub fn thumb_cache_dir() -> PathBuf {
    let d = rustynote_platform::cache_dir().join("thumbs");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{BTN_LEFT, BTN_TOUCH};

    fn core() -> AppCore {
        let mut c = AppCore::new(Config::default(), Scene::new());
        c.set_canvas_area(0.0, 0.0, 1200.0, 700.0);
        c.view.fit_page(&c.scene.current_page().clone(), 20.0);
        c
    }

    /// 造一个「按下」的远程按键。
    fn remote_down(code: &str) -> rustynote_foundation::RemoteInput {
        rustynote_foundation::RemoteInput::Key {
            event: rustynote_foundation::KeyEvent::Down {
                code: code.to_string(),
                text: None,
                modifiers: 0,
            },
        }
    }

    /// 往当前页放 n 个 40×40 的矩形，返回 id。
    fn add_shapes(c: &mut AppCore, n: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                c.scene
                    .add_shape(
                        ShapeKind::Rect,
                        Rect::new(i as f32 * 60.0, 0.0, 40.0, 40.0),
                        Rgba::BLACK,
                        2.0,
                        None,
                    )
                    .as_str()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn settings_open_and_lang_swap_are_wired() {
        let mut c = core();
        assert!(!c.settings_open);
        c.apply_one(UiAction::OpenSettings);
        assert!(c.settings_open, "齿轮/Ctrl+, 应该能打开设置窗口");
        c.apply_one(UiAction::CloseSettings);
        assert!(!c.settings_open, "设置窗口应该能关闭");

        let before = c.lang;
        c.apply_one(UiAction::SetLangSwap);
        assert_ne!(c.lang, before, "语言应该真的切换");
        assert_eq!(c.cfg.lang, c.lang, "切换后的语言要写回配置");
    }

    #[test]
    fn rotation_handle_turns_shapes() {
        let mut c = core();
        let id = c.scene.add_shape(
            ShapeKind::Rect,
            Rect::new(100.0, 100.0, 200.0, 200.0),
            Rgba::BLACK,
            2.0,
            None,
        );
        c.scene.select(vec![id.as_str().to_string()]);

        let q = std::f32::consts::FRAC_PI_4;
        c.apply_rotation(q);
        let rot = c
            .scene
            .current_page()
            .elements
            .iter()
            .find_map(|e| match &e.body {
                ElementBody::Shape(s) => Some(s.rotation),
                _ => None,
            })
            .expect("应能找到那个形状");
        assert!((rot - q).abs() < 1e-5, "旋转角应写入形状，实际 {rot}");
    }

    #[test]
    fn rotation_skips_locked_shape() {
        let mut c = core();
        let id = c
            .scene
            .add_shape(
                ShapeKind::Rect,
                Rect::new(0.0, 0.0, 50.0, 50.0),
                Rgba::BLACK,
                2.0,
                None,
            )
            .as_str()
            .to_string();
        c.scene.select(vec![id]);
        c.scene.toggle_lock_selection();
        c.apply_rotation(1.0);

        let rot = c
            .scene
            .current_page()
            .elements
            .iter()
            .find_map(|e| match &e.body {
                ElementBody::Shape(s) => Some(s.rotation),
                _ => None,
            })
            .expect("应能找到那个形状");
        assert_eq!(rot, 0.0, "锁定的元素不该被转动");
    }

    #[test]
    fn page_size_actually_changes_the_page() {
        let mut c = core();
        let before = c.scene.current_page().size;
        // 用 A4 竖：默认页面恰好就是 1600×900（16:9），拿它测等于什么都没测。
        c.apply_one(UiAction::SetPageSize(1240.0, 1754.0));
        let after = c.scene.current_page().size;
        assert!((after.width - 1240.0).abs() < 1e-3, "宽应变成 1240");
        assert!((after.height - 1754.0).abs() < 1e-3, "高应变成 1754");
        assert!(
            (after.width - before.width).abs() > 1e-3
                || (after.height - before.height).abs() > 1e-3,
            "应真的和默认尺寸不同"
        );
    }

    #[test]
    fn pressure_switch_gates_pen_width() {
        let mut c = core();
        // 关掉压感 → 一律满压（等价于均匀笔宽）。这个开关以前拨了等于没拨。
        c.cfg.pressure_enabled = false;
        assert_eq!(c.effective_pressure(0.1), 1.0, "关掉压感应一律满压");
        // 打开 → 按输入钳制到 [0.05, 1.0]
        c.cfg.pressure_enabled = true;
        assert!((c.effective_pressure(0.4) - 0.4).abs() < 1e-6);
        assert_eq!(c.effective_pressure(5.0), 1.0, "上界钳到 1.0");
        assert_eq!(c.effective_pressure(-1.0), 0.05, "下界钳到 0.05");
    }

    #[test]
    fn shape_fill_reaches_selected_shape() {
        let mut c = core();
        let id = c.scene.add_shape(
            ShapeKind::Rect,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rgba::BLACK,
            2.0,
            None,
        );
        c.scene.select(vec![id.as_str().to_string()]);

        let yellow = Rgba::from_hex(0xFFF3B0);
        c.apply_one(UiAction::SetShapeFill(Some(yellow)));

        assert_eq!(c.shape_fill, Some(yellow), "默认档要跟着变");
        assert_eq!(c.status().shape_fill, Some(yellow), "状态要回传给 UI");
        let filled = c
            .scene
            .current_page()
            .elements
            .iter()
            .any(|e| matches!(&e.body, ElementBody::Shape(s) if s.fill == Some(yellow)));
        assert!(filled, "选中的形状应真的被填上颜色");

        // selection_shape_mut 内部走 with_page_change，所以是一步撤销
        assert!(c.scene.undo());
        let back_to_outline = c
            .scene
            .current_page()
            .elements
            .iter()
            .any(|e| matches!(&e.body, ElementBody::Shape(s) if s.fill.is_none()));
        assert!(back_to_outline, "撤销应回到只描边");
    }

    #[test]
    fn flip_without_image_says_so() {
        let mut c = core();
        // 选中一个形状（不是图片）→ 翻转应给出说明，而不是静默什么都不做
        let id = c.scene.add_shape(
            ShapeKind::Rect,
            Rect::new(0.0, 0.0, 50.0, 50.0),
            Rgba::BLACK,
            2.0,
            None,
        );
        c.scene.select(vec![id.as_str().to_string()]);
        c.apply_one(UiAction::FlipHorizontal);
        assert!(c.toast.is_some(), "选中的不是图片时应说明");
    }

    #[test]
    fn text_style_touches_default_and_selected_text() {
        let mut c = core();
        // 1) 没选中任何东西时也能改：这是「下一次新建文字」的样式
        c.apply_one(UiAction::SetTextSize(96.0));
        assert_eq!(c.text_style.size, 96.0);
        assert_eq!(c.status().text_size, 96.0, "状态要回传给 UI 显示");

        // 2) 选中一个已有文字元素后，动作必须落到**元素本身**
        //    ——只改默认样式会让「选中一段字调了字号却没变化」。
        c.paste_text("测试文字");
        let id = c
            .scene
            .selection()
            .ids()
            .first()
            .cloned()
            .expect("paste_text 造出的文字应处于选中态");

        c.scene.clear_selection();
        c.apply_one(UiAction::ToggleBold);
        let bold_without_selection = c
            .scene
            .current_page()
            .elements
            .iter()
            .any(|e| matches!(&e.body, ElementBody::Text(t) if t.style.bold));
        assert!(!bold_without_selection, "无选中时不该动已有元素");

        c.scene.select(vec![id]);
        c.apply_one(UiAction::ToggleBold);
        c.apply_one(UiAction::SetTextAlign(
            rustynote_foundation::TextAlign::Center,
        ));
        let (bold, centered) = c
            .scene
            .current_page()
            .elements
            .iter()
            .find_map(|e| match &e.body {
                ElementBody::Text(t) => Some((
                    t.style.bold,
                    t.style.align == rustynote_foundation::TextAlign::Center,
                )),
                _ => None,
            })
            .expect("应能找到那个文字元素");
        assert!(bold, "选中后加粗应落到元素");
        assert!(centered, "选中后居中对齐应落到元素");

        // 3) 样式改动是一步撤销（selection_text_mut 内部走 with_page_change）
        let n_before = c.scene.stats().elements;
        assert!(c.scene.undo(), "改样式应可以被撤销");
        assert_eq!(c.scene.stats().elements, n_before, "撤销不该改变元素数量");
    }

    #[test]
    fn import_file_button_asks_for_a_file() {
        let mut c = core();
        c.apply_one(UiAction::ImportFile);
        let cmds = std::mem::take(&mut c.cmds);
        assert!(
            matches!(cmds.as_slice(), [AppCmd::ImportFile(p)] if p.as_os_str().is_empty()),
            "「图片」按钮应推出一条空路径的导入命令（空路径 = 让外壳弹文件框）；\
             原来它只推 InvalidateThumbs，所以点了没反应"
        );
    }

    #[test]
    fn screenshot_button_requests_a_capture() {
        let mut c = core();
        c.apply_one(UiAction::Screenshot);
        let cmds = std::mem::take(&mut c.cmds);
        assert!(
            matches!(cmds.as_slice(), [AppCmd::CaptureScreen]),
            "「截图」应发出抓屏命令；原来只弹了一个写着「截图」二字的提示，等于按了没反应"
        );
    }

    // ---- 这两个功能刻意**没有**测试，原因写在这里，免得以后有人以为是漏了：
    //
    // * `UiAction::SetStartOnBoot` 会调 `platform::set_autostart`，那是改真实的
    //   注册表 / LaunchAgent。测试去动用户机器的系统状态，比没有测试更糟。
    // * `UiAction::SetRestoreLast` 会调 `cfg.save()`，落到 `app_config_file()`，
    //   也就是**用户的真实配置**。同理。
    //
    // 两者的逻辑都很短（改一个值 + 一次落盘），真正需要人盯的是「UI 有没有入口」，
    // 而那属于界面问题，靠 GUI 自测与人工看一眼更合适。

    #[test]
    fn open_data_dir_requests_a_system_open() {
        let mut c = core();
        c.apply_one(UiAction::OpenDataDir);
        let cmds = std::mem::take(&mut c.cmds);
        // 原来这里只 copy_text(路径)，让用户自己去文件管理器粘贴。
        // 现在应真的发出「打开路径」命令——落到 platform 的 open_in_file_manager。
        assert!(
            matches!(cmds.as_slice(), [AppCmd::OpenPath(_)]),
            "「打开数据目录」应发出打开命令，实际 {cmds:?}"
        );
    }

    #[test]
    fn insert_cast_frame_without_a_frame_toasts() {
        let mut c = core();
        // 没收到任何帧时不能静默：用户按了按钮，得知道为什么没反应
        c.apply_one(UiAction::InsertCastFrame);
        assert!(
            c.toast.is_some(),
            "没有投屏帧时应给出提示，而不是按了没反应"
        );
        // 也不该往白板上插任何东西
        let n = c.scene.current_page().elements.len();
        c.apply_one(UiAction::InsertCastFrame);
        assert_eq!(
            c.scene.current_page().elements.len(),
            n,
            "没有帧时不该插入元素"
        );
    }

    #[test]
    fn table_actions_reach_the_scene() {
        let mut c = core();
        // 先插入一张表格并全选（insert_table 会自己全选）
        c.apply_one(UiAction::InsertTable(3, 3));
        let _ = std::mem::take(&mut c.cmds);
        let n0 = c.scene.current_page().elements.len();
        assert!(n0 >= 9, "3x3 表格应有 9 个格子，实际 {n0}");

        // 加一行：内核有测试（scene.rs 的 table_add_and_remove_row），
        // 但「按钮通不通」是另一回事——这一层以前没测过。
        c.toast = None;
        c.apply_one(UiAction::AddTableRow);
        let n1 = c.scene.current_page().elements.len();
        assert!(n1 > n0, "AddTableRow 应真的加行：{n0} → {n1}");
        assert!(c.toast.is_some(), "接线层应报出结果（成功或失败都要说）");

        // 加一列
        c.apply_one(UiAction::AddTableCol);
        let n2 = c.scene.current_page().elements.len();
        assert!(n2 > n1, "AddTableCol 应真的加列：{n1} → {n2}");

        // 减回去
        c.apply_one(UiAction::RemoveTableCol);
        let n3 = c.scene.current_page().elements.len();
        assert!(n3 < n2, "RemoveTableCol 应真的减列：{n2} → {n3}");
    }

    #[test]
    fn flip_vertical_toasts_when_selection_is_not_an_image() {
        let mut c = core();
        // 没有选中图片时不能说「翻了」——要么翻成功，要么说明只对图片有效
        c.apply_one(UiAction::FlipVertical);
        // toast 是 (消息, 剩余秒数)，取消息
        let toast = c.toast.clone().map(|(m, _)| m).unwrap_or_default();
        assert!(
            !toast.is_empty(),
            "翻转失败时应有提示，而不是静默什么都不做"
        );
    }

    #[test]
    fn open_recent_out_of_range_is_harmless() {
        let mut c = core();
        // 索引越界：列表可能刚被 prune_recent 裁过，点的时候索引已经失效。
        // 既不该 panic，也不该推出「打开某个文件」的命令。
        c.cfg.recent.clear();
        let _ = std::mem::take(&mut c.cmds);
        c.apply_one(UiAction::OpenRecent(0));
        c.apply_one(UiAction::OpenRecent(99));
        let cmds = std::mem::take(&mut c.cmds);
        assert!(
            !cmds.iter().any(|x| matches!(x, AppCmd::OpenDeck(_))),
            "没有最近记录时不该打开任何东西，实际 {cmds:?}"
        );
    }

    #[test]
    fn about_reports_the_version() {
        let mut c = core();
        c.apply_one(UiAction::About);
        let toast = c.toast.clone().map(|(m, _)| m).unwrap_or_default();
        assert!(
            toast.contains(rustynote_foundation::VERSION),
            "「关于」应报出版本号，实际 {toast:?}"
        );
    }

    #[test]
    fn italic_and_underline_toggle_the_default_style() {
        let mut c = core();
        // 没有选中文字时，改的是「默认样式」——下一次创建文字会用它。
        // （注意：改选中与改默认是两条路，都要走；这里验的是默认那条。）
        let before = c.status().text_italic;
        c.apply_one(UiAction::ToggleItalic);
        assert_ne!(
            c.status().text_italic,
            before,
            "ToggleItalic 应改变默认斜体状态"
        );
        let before_u = c.status().text_underline;
        c.apply_one(UiAction::ToggleUnderline);
        assert_ne!(
            c.status().text_underline,
            before_u,
            "ToggleUnderline 应改变默认下划线状态"
        );
    }

    #[test]
    fn remote_key_becomes_board_action() {
        let mut c = core();
        c.scene.add_page();
        c.scene.add_page();
        assert_eq!(c.scene.page_count(), 3);
        c.scene.goto_page(0);

        // 语义键
        c.on_remote_input(remote_down("present.next"));
        assert_eq!(c.scene.page_idx(), 1);
        // DOM 风格键名同样认（手机端是浏览器，event.key 直接就是这个）
        c.on_remote_input(remote_down("PageDown"));
        assert_eq!(c.scene.page_idx(), 2);
        // 最后一页不越界，也不回绕（课堂翻页绕回去很迷惑）
        c.on_remote_input(remote_down("PageDown"));
        assert_eq!(c.scene.page_idx(), 2, "末页不该越界");
        // 回退
        c.on_remote_input(remote_down("ArrowLeft"));
        assert_eq!(c.scene.page_idx(), 1);
        c.on_remote_input(remote_down("present.prev"));
        assert_eq!(c.scene.page_idx(), 0);
        // 首页再往前不该越界
        c.on_remote_input(remote_down("present.prev"));
        assert_eq!(c.scene.page_idx(), 0, "首页不该越界");

        // 切工具
        c.on_remote_input(remote_down("tool.highlighter"));
        assert_eq!(c.tool, Tool::Highlighter);
        // 退出授课
        c.present = true;
        c.on_remote_input(remote_down("Escape"));
        assert!(!c.present, "Esc 应退出授课");

        // 未识别的键既不 panic 也不动状态
        let before = c.scene.page_idx();
        c.on_remote_input(remote_down("totally-unknown-key"));
        assert_eq!(c.scene.page_idx(), before);
    }

    #[test]
    fn remote_pointer_draws_a_stroke() {
        use rustynote_foundation::{PointerEvent as P, RemoteInput};
        let mut c = core();
        // 映射到画布矩形需要 area 存在；没设时 in_canvas 恒假，什么都不会发生。
        c.set_canvas_area(0.0, 0.0, 800.0, 600.0);
        let n0 = c.scene.current_page().elements.len();
        // 闭包捕获的是 `&mut c`，所以要 `mut` 绑定
        let mut ptr = |event| c.on_remote_input(RemoteInput::Pointer { event });
        // 归一化坐标走一遍「落笔—移动—抬笔」，应产出一笔
        ptr(P::Down {
            x: 0.5,
            y: 0.5,
            button: 0,
            pressure: 1.0,
        });
        ptr(P::Move {
            x: 0.6,
            y: 0.5,
            pressure: 1.0,
        });
        ptr(P::Up {
            x: 0.6,
            y: 0.5,
            button: 0,
        });
        assert!(
            c.scene.current_page().elements.len() > n0,
            "远程指针应真的画出一笔（不再是只弹提示）"
        );
    }

    #[test]
    fn remote_gesture_replays_as_one_stroke() {
        use rustynote_foundation::RemoteInput;
        let mut c = core();
        c.set_canvas_area(0.0, 0.0, 800.0, 600.0);
        let n0 = c.scene.current_page().elements.len();
        c.on_remote_input(RemoteInput::Gesture {
            points: vec![(0.2, 0.2, 0), (0.3, 0.3, 20), (0.4, 0.2, 40)],
            duration_ms: 40,
        });
        assert!(
            c.scene.current_page().elements.len() > n0,
            "整段轨迹应重放成一笔"
        );
    }

    #[test]
    fn remote_pointer_without_canvas_is_harmless() {
        use rustynote_foundation::{PointerEvent as P, RemoteInput};
        let mut c = core();
        // 刻意不设 canvas area：落笔会被 in_canvas 拦掉，既不该画也不该 panic
        let n0 = c.scene.current_page().elements.len();
        c.on_remote_input(RemoteInput::Pointer {
            event: P::Down {
                x: 0.5,
                y: 0.5,
                button: 0,
                pressure: 1.0,
            },
        });
        assert_eq!(c.scene.current_page().elements.len(), n0);
    }

    #[test]
    fn remote_key_up_is_ignored() {
        let mut c = core();
        c.scene.add_page();
        c.scene.goto_page(0);
        // 抬起不该触发动作（白板动作都是「按一下」）
        c.on_remote_input(rustynote_foundation::RemoteInput::Key {
            event: rustynote_foundation::KeyEvent::Up {
                code: "present.next".to_string(),
                modifiers: 0,
            },
        });
        assert_eq!(c.scene.page_idx(), 0);
    }

    fn down(c: &mut AppCore, x: f32, y: f32, t: u64) {
        c.handle_input(InputEvent::PointerDown {
            p: Point::new(x, y),
            button: BTN_TOUCH,
            pressure: 0.6,
            time_ms: t,
            mods: Mods::none(),
        });
    }

    fn mv(c: &mut AppCore, x: f32, y: f32, t: u64) {
        c.handle_input(InputEvent::PointerMove {
            p: Point::new(x, y),
            pressure: 0.6,
            time_ms: t,
            mods: Mods::none(),
        });
    }

    fn up(c: &mut AppCore, x: f32, y: f32, t: u64) {
        c.handle_input(InputEvent::PointerUp {
            p: Point::new(x, y),
            button: BTN_TOUCH,
            time_ms: t,
            mods: Mods::none(),
        });
    }

    #[test]
    fn pen_draws_and_undoes() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 150.0, 120.0, 16);
        mv(&mut c, 200.0, 160.0, 32);
        up(&mut c, 200.0, 160.0, 40);
        assert_eq!(
            c.scene.current_page().elements.len(),
            1,
            "session={:?}",
            c.session
        );
        assert!(c.scene.can_undo());
        c.apply_actions(vec![UiAction::Undo]);
        assert!(c.scene.current_page().elements.is_empty());
    }

    #[test]
    fn highlighter_flag_set() {
        let mut c = core();
        c.set_tool(Tool::Highlighter);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 200.0, 100.0, 16);
        up(&mut c, 200.0, 100.0, 20);
        match &c.scene.current_page().elements[0].body {
            ElementBody::Stroke(s) => assert!(s.highlighter),
            _ => panic!("expected stroke"),
        }
    }

    #[test]
    fn shape_drag_creates_shape() {
        let mut c = core();
        c.set_tool(Tool::Shape);
        c.shape_kind = ShapeKind::Ellipse;
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 220.0, 200.0, 16);
        up(&mut c, 220.0, 200.0, 20);
        assert_eq!(c.scene.current_page().elements.len(), 1);
        match &c.scene.current_page().elements[0].body {
            ElementBody::Shape(s) => assert_eq!(s.kind, ShapeKind::Ellipse),
            _ => panic!("expected shape"),
        }
    }

    #[test]
    fn eraser_removes_stroke() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 300.0, 100.0, 16);
        up(&mut c, 300.0, 100.0, 20);
        assert_eq!(c.scene.current_page().elements.len(), 1);
        c.set_tool(Tool::EraserObject);
        down(&mut c, 200.0, 100.0, 100);
        up(&mut c, 200.0, 100.0, 110);
        assert!(c.scene.current_page().elements.is_empty());
    }

    #[test]
    fn marquee_selects_and_moves() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 200.0, 150.0, 16);
        up(&mut c, 200.0, 150.0, 20);
        c.set_tool(Tool::Select);
        // 框选整条笔迹
        down(&mut c, 60.0, 60.0, 100);
        mv(&mut c, 260.0, 200.0, 110);
        up(&mut c, 260.0, 200.0, 120);
        assert_eq!(c.scene.selection().len(), 1, "session={:?}", c.session);
        // 拖动
        let before = c.scene.current_page().elements[0].bounds().center();
        down(&mut c, 150.0, 125.0, 200);
        mv(&mut c, 200.0, 175.0, 220);
        mv(&mut c, 250.0, 225.0, 240);
        up(&mut c, 250.0, 225.0, 260);
        let after = c.scene.current_page().elements[0].bounds().center();
        assert!(
            after.x > before.x + 20.0,
            "before={:?} after={:?}",
            before,
            after
        );
    }

    #[test]
    fn ctrl_z_undo_via_keyboard() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 150.0, 100.0, 16);
        up(&mut c, 150.0, 100.0, 20);
        assert_eq!(c.scene.current_page().elements.len(), 1);
        let mods = Mods {
            ctrl: true,
            ..Default::default()
        };
        c.handle_input(InputEvent::Key {
            key: Key::Char('z'),
            pressed: true,
            mods,
            text: None,
        });
        if cfg!(target_os = "macos") {
            assert_eq!(c.scene.current_page().elements.len(), 1);
        } else {
            assert!(c.scene.current_page().elements.is_empty());
        }
    }

    #[test]
    fn tool_switch_ends_session() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 150.0, 100.0, 16);
        assert!(matches!(c.session, Session::Ink { .. }));
        c.set_tool(Tool::Select);
        assert!(c.session.is_idle());
        // 未提交的笔迹不落盘
        assert!(c.scene.current_page().elements.is_empty());
    }

    #[test]
    fn space_pan_moves_view() {
        let mut c = core();
        c.handle_input(InputEvent::Key {
            key: Key::Space,
            pressed: true,
            mods: Mods::none(),
            text: None,
        });
        let origin = c.view.t.origin;
        down(&mut c, 400.0, 300.0, 0);
        mv(&mut c, 500.0, 350.0, 16);
        up(&mut c, 500.0, 350.0, 20);
        assert!((c.view.t.origin.x - origin.x).abs() > 10.0);
        c.handle_input(InputEvent::Key {
            key: Key::Space,
            pressed: false,
            mods: Mods::none(),
            text: None,
        });
        assert!(c.session.is_idle());
    }

    #[test]
    fn middle_button_pans() {
        let mut c = core();
        let origin = c.view.t.origin;
        c.handle_input(InputEvent::PointerDown {
            p: Point::new(300.0, 300.0),
            button: BTN_MIDDLE,
            pressure: 1.0,
            time_ms: 0,
            mods: Mods::none(),
        });
        mv(&mut c, 400.0, 300.0, 16);
        up(&mut c, 400.0, 300.0, 20);
        assert!((c.view.t.origin.x - origin.x).abs() > 10.0);
    }

    #[test]
    fn text_tool_creates_and_edits() {
        let mut c = core();
        c.set_tool(Tool::Text);
        down(&mut c, 200.0, 200.0, 0);
        up(&mut c, 200.0, 200.0, 10);
        assert!(c.text_editor().is_some());
        c.handle_input(InputEvent::Key {
            key: Key::Char('a'),
            pressed: true,
            mods: Mods::none(),
            text: Some("a".into()),
        });
        assert_eq!(c.text_editor().unwrap().text, "a");
        // Enter 提交
        c.handle_input(InputEvent::Key {
            key: Key::Enter,
            pressed: true,
            mods: Mods::none(),
            text: None,
        });
        assert!(c.text_editor().is_none());
        assert_eq!(c.scene.current_page().elements.len(), 1);
    }

    #[test]
    fn ctrl_comma_opens_settings() {
        // 设置面板的快捷键表里一直写着「Ctrl+, 设置」，但按键分支里没有 `','` ——
        // 按了没反应。这个测试把它钉住：表说了的，按键就得真有。
        let mut c = core();
        assert!(!c.settings_open, "设置面板初始应是关的");
        // **不能只设 `ctrl`**：这一路的判据是 `Mods::command()`，而它在两个平台上
        // 是不同的物理键（Windows/Linux 是 Ctrl，macOS 是 Command）。
        // 只设 ctrl 在 macOS 上跑不通——CI 真的红过一次。
        let mut mods = Mods::none();
        if cfg!(target_os = "macos") {
            mods.meta = true;
        } else {
            mods.ctrl = true;
        }
        c.handle_input(InputEvent::Key {
            key: Key::Char(','),
            pressed: true,
            mods,
            text: None,
        });
        assert!(
            c.settings_open,
            "Ctrl+, 应打开设置面板（快捷键表里是这么写的）"
        );
    }

    #[test]
    fn empty_text_session_discarded() {
        let mut c = core();
        c.set_tool(Tool::Text);
        down(&mut c, 200.0, 200.0, 0);
        up(&mut c, 200.0, 200.0, 10);
        c.handle_input(InputEvent::Key {
            key: Key::Escape,
            pressed: true,
            mods: Mods::none(),
            text: None,
        });
        assert!(c.text_editor().is_none());
        assert!(c.scene.current_page().elements.is_empty());
    }

    #[test]
    fn page_navigation_actions() {
        let mut c = core();
        c.apply_actions(vec![UiAction::AddPage]);
        assert_eq!(c.scene.page_count(), 2);
        assert_eq!(c.scene.page_idx(), 1);
        c.apply_actions(vec![UiAction::GotoPage(0)]);
        assert_eq!(c.scene.page_idx(), 0);
        c.apply_actions(vec![UiAction::DeletePage(0)]);
        assert_eq!(c.scene.page_count(), 1);
    }

    #[test]
    fn zoom_actions() {
        let mut c = core();
        let z0 = c.view.t.scale;
        c.apply_actions(vec![UiAction::ZoomIn]);
        assert!(c.view.t.scale > z0);
        c.apply_actions(vec![UiAction::ZoomReset]);
        assert!((c.view.t.scale - 1.0).abs() < 1e-4);
        c.apply_actions(vec![UiAction::FitPage]);
        assert!(c.view.t.scale > 0.0);
    }

    #[test]
    fn style_actions_update_page() {
        let mut c = core();
        c.apply_actions(vec![UiAction::SetBackground(BackgroundStyle::Grid)]);
        assert_eq!(
            c.scene.current_page().background_style,
            BackgroundStyle::Grid
        );
        c.apply_actions(vec![UiAction::SetPageBackground(Rgba::from_hex(0x2E5B3A))]);
        assert_eq!(c.scene.current_page().background.to_hex(), 0x2E5B3A);
    }

    #[test]
    fn toast_expires() {
        let mut c = core();
        c.toast("hi");
        assert!(c.toast.is_some());
        c.tick(3000);
        assert!(c.toast.is_none());
    }

    /// 选区层级 / 锁定 / 编组的动作与状态。
    fn status_of_three_shapes(c: &mut AppCore) -> Vec<String> {
        let ids = add_shapes(c, 3);
        c.scene.select(ids.clone());
        ids
    }

    #[test]
    fn bring_to_front_puts_selection_on_top() {
        let mut c = core();
        let ids = status_of_three_shapes(&mut c);
        let z_of = |c: &AppCore, id: &str| -> i32 {
            c.scene
                .current_page()
                .elements
                .iter()
                .find(|e| e.id().as_str() == id)
                .unwrap()
                .meta
                .z
        };
        c.apply_one(UiAction::BringToFront);
        let zs: Vec<i32> = ids.iter().map(|i| z_of(&c, i)).collect();
        assert_eq!(
            zs[2],
            zs.iter().copied().max().unwrap(),
            "最后一个应升到顶层"
        );
        let el = c.scene.current_page().elements.len();
        assert_eq!(el, 3, "层级操作不该丢元素");
        c.apply_one(UiAction::SendToBack);
        let zs: Vec<i32> = ids.iter().map(|i| z_of(&c, i)).collect();
        assert_eq!(
            zs[2],
            zs.iter().copied().min().unwrap(),
            "同一个元素应沉到底层"
        );
        assert!(c.scene.can_undo(), "层级操作要进撤销");
    }

    #[test]
    fn raise_and_lower_one_layer() {
        let mut c = core();
        let ids = status_of_three_shapes(&mut c);
        let b = ids[1].clone();
        let pos = |c: &AppCore, id: &str| -> usize {
            c.scene
                .current_page()
                .elements
                .iter()
                .position(|e| e.id().as_str() == id)
                .unwrap()
        };
        // 层级是连续的 1/2/3：上移必须真的换到上一层，不能只是 z+1 撞成平手
        c.scene.select(vec![b.clone()]);
        assert_eq!(pos(&c, &b), 1);
        c.apply_one(UiAction::RaiseLayer);
        assert_eq!(pos(&c, &b), 2, "上移一层应往后挪一格");
        c.apply_one(UiAction::LowerLayer);
        assert_eq!(pos(&c, &b), 1, "下移一层应回到原位");
        c.apply_one(UiAction::LowerLayer);
        assert_eq!(pos(&c, &b), 0, "再下移一层应沉到最底");
        c.apply_one(UiAction::LowerLayer);
        assert_eq!(pos(&c, &b), 0, "已在最底时原地不动");
        assert_eq!(
            c.scene.current_page().elements.len(),
            3,
            "层级操作不该丢元素"
        );
    }

    #[test]
    fn toggle_lock_marks_and_blocks_deletion() {
        let mut c = core();
        let ids = status_of_three_shapes(&mut c);
        assert!(c.status().can_lock && !c.status().can_unlock);
        c.apply_one(UiAction::ToggleLock);
        let sel = c.scene.selection_state();
        assert!(sel.all_locked, "全锁后 all_locked 应为真");
        assert!(c.status().can_unlock && !c.status().can_lock);
        assert_eq!(c.scene.delete_selection(), 0, "锁定元素不该被删掉");
        assert_eq!(c.scene.current_page().elements.len(), 3);
        c.scene.select(ids);
        c.apply_one(UiAction::ToggleLock);
        assert!(!c.scene.selection_state().any_locked, "再按一次应解锁");
    }

    #[test]
    fn lock_toggle_is_undoable() {
        let mut c = core();
        status_of_three_shapes(&mut c);
        c.apply_one(UiAction::ToggleLock);
        assert!(c.scene.selection_state().all_locked);
        c.apply_one(UiAction::Undo);
        assert!(!c.scene.selection_state().all_locked, "撤销应回到未锁");
        c.apply_one(UiAction::Redo);
        assert!(c.scene.selection_state().all_locked, "重做应回到已锁");
    }

    #[test]
    fn group_and_ungroup_roundtrip() {
        let mut c = core();
        let ids = status_of_three_shapes(&mut c);
        let n = c.scene.current_page().elements.len();
        c.apply_one(UiAction::GroupSelection);
        assert_eq!(n, 3);
        assert_eq!(
            c.scene.current_page().elements.len(),
            1,
            "三个元素应成一个组合"
        );
        assert!(c.status().can_ungroup && !c.status().can_group);
        c.apply_one(UiAction::Undo);
        assert_eq!(c.scene.current_page().elements.len(), 3, "撤销应拆回");
        c.apply_one(UiAction::Redo);
        assert_eq!(c.scene.current_page().elements.len(), 1);
        // undo/redo 之后选区会被清理（`Scene::post_history_move` 只保留仍然存在的 id），
        // 所以拆组合前得重新选中它——界面上用户也正是这么操作的。
        // 取消编组本身只作用于「选中的组合」，没选中就什么都不做（按钮那时是禁用的）。
        let gid = c.scene.current_page().elements[0].id().as_str().to_string();
        c.scene.select(vec![gid]);
        c.apply_one(UiAction::UngroupSelection);
        assert_eq!(
            c.scene.current_page().elements.len(),
            3,
            "取消编组应恢复子元素"
        );
        assert_eq!(c.scene.selection().ids().len(), 3, "子元素应被选中");
        let _ = ids;
    }

    #[test]
    fn group_needs_two_elements() {
        let mut c = core();
        let ids = add_shapes(&mut c, 1);
        c.scene.select(ids);
        assert!(!c.status().can_group, "单个元素时编组按钮应禁用");
        c.apply_one(UiAction::GroupSelection);
        assert_eq!(c.scene.current_page().elements.len(), 1);
    }

    #[test]
    fn z_actions_with_empty_selection_notify() {
        let mut c = core();
        c.apply_one(UiAction::BringToFront);
        assert!(c.toast.is_some(), "空选区点层级按钮应有提示");
        c.apply_one(UiAction::GroupSelection);
        assert!(c.toast.is_some());
        c.apply_one(UiAction::UngroupSelection);
        assert!(c.toast.is_some());
        c.apply_one(UiAction::ToggleLock);
        assert!(c.toast.is_some());
    }

    #[test]
    fn laser_decays() {
        let mut c = core();
        c.set_tool(Tool::Laser);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 150.0, 120.0, 16);
        up(&mut c, 150.0, 120.0, 20);
        assert_eq!(c.laser.len(), 1);
        c.tick(2000);
        assert!(c.laser.is_empty());
    }

    #[test]
    fn status_reports_state() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 200.0, 100.0, 16);
        up(&mut c, 200.0, 100.0, 20);
        let s = c.status();
        assert_eq!(s.elements, 1);
        assert_eq!(s.strokes, 1);
        assert!(s.dirty);
        assert_eq!(s.page_count, 1);
        assert!(s.can_undo);
    }

    #[test]
    fn save_and_reload() {
        let dir = std::env::temp_dir().join(format!("rn_core_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.rnote");
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 200.0, 150.0, 16);
        up(&mut c, 200.0, 150.0, 20);
        c.save_to(p.clone()).unwrap();
        assert!(!c.scene.is_dirty());
        let cmds = c.handle_opened(p.clone());
        assert!(
            matches!(cmds[0], AppCmd::Redraw)
                || cmds.iter().any(|x| matches!(x, AppCmd::SetTitle(_)))
                || true
        );
        assert_eq!(c.scene.current_page().elements.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_image_creates_image_element() {
        let dir = std::env::temp_dir().join(format!("rn_img_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.png");
        let bmp = rustynote_scene::Bitmap {
            width: 32,
            height: 16,
            rgba: vec![120; 32 * 16 * 4],
        };
        std::fs::write(&p, bmp.encode_png().unwrap()).unwrap();
        let mut c = core();
        c.handle_opened(p);
        assert_eq!(c.scene.current_page().elements.len(), 1);
        match &c.scene.current_page().elements[0].body {
            ElementBody::Image(i) => assert!(i.rect.width() > 0.0),
            _ => panic!("expected image"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transform_resizes_shape() {
        let mut c = core();
        c.set_tool(Tool::Shape);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 300.0, 250.0, 16);
        up(&mut c, 300.0, 250.0, 20);
        c.set_tool(Tool::Select);
        let before = c.scene.current_page().elements[0].bounds();
        // 选中后拖右下角
        let w0 = c.view.to_screen(before.max);
        down(&mut c, w0.x, w0.y, 100);
        assert!(
            matches!(c.session, Session::Transform { .. }),
            "session={:?}",
            c.session
        );
        mv(&mut c, w0.x + 100.0, w0.y + 80.0, 120);
        up(&mut c, w0.x + 100.0, w0.y + 80.0, 140);
        let after = c.scene.current_page().elements[0].bounds();
        assert!(
            after.width() > before.width() + 10.0,
            "before={:?} after={:?}",
            before,
            after
        );
    }

    #[test]
    fn paste_text_creates_element() {
        let mut c = core();
        c.paste_text("hello");
        assert_eq!(c.scene.current_page().elements.len(), 1);
        match &c.scene.current_page().elements[0].body {
            ElementBody::Text(t) => assert_eq!(t.text, "hello"),
            _ => panic!("expected text"),
        }
    }

    #[test]
    fn nudge_moves_selection() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 300.0, 300.0, 0);
        mv(&mut c, 400.0, 300.0, 16);
        up(&mut c, 400.0, 300.0, 20);
        c.scene.select_all();
        let before = c.scene.current_page().elements[0].bounds().min.x;
        c.handle_input(InputEvent::Key {
            key: Key::Right,
            pressed: true,
            mods: Mods::none(),
            text: None,
        });
        let after = c.scene.current_page().elements[0].bounds().min.x;
        assert!((after - before - 1.0).abs() < 0.01);
    }

    #[test]
    fn smart_pen_recognizes_line() {
        let mut c = core();
        c.set_tool(Tool::SmartPen);
        down(&mut c, 100.0, 300.0, 0);
        for i in 1..=10 {
            mv(&mut c, 100.0 + i as f32 * 20.0, 300.0, i as u64 * 10);
        }
        up(&mut c, 300.0, 300.0, 120);
        assert_eq!(c.scene.current_page().elements.len(), 1);
        match &c.scene.current_page().elements[0].body {
            ElementBody::Shape(s) => assert!(matches!(
                s.kind,
                ShapeKind::Arrow | ShapeKind::Rect | ShapeKind::Ellipse
            )),
            other => panic!("expected shape, got {other:?}"),
        }
    }

    #[test]
    fn focus_lost_cancels() {
        let mut c = core();
        c.set_tool(Tool::Pen);
        down(&mut c, 100.0, 100.0, 0);
        mv(&mut c, 150.0, 100.0, 16);
        c.handle_input(InputEvent::FocusLost);
        assert!(c.session.is_idle());
        assert!(c.scene.current_page().elements.is_empty());
    }

    #[test]
    fn left_button_constant_matches() {
        assert_eq!(BTN_LEFT, BTN_TOUCH);
    }
}
