//! 界面输出：本帧产生的动作。

use crate::i18n::Lang;
use rustynote_foundation::{BackgroundStyle, QualityPreset, Rgba, ShapeKind, TextAlign, Tool};

/// 界面产生的动作，app 层据此执行。
#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    SetTool(Tool),
    SetPenColor(Rgba),
    SetPenWidth(f32),
    SetShape(ShapeKind),
    /// 页面尺寸（宽, 高）。`Scene::set_page_size` 早就有，但全仓无调用方
    /// —— 换纸大小这件事一直没法做。
    SetPageSize(f32, f32),
    /// 表格增删行列。表格在模型层就是一排列齐的矩形（没有 Table 元素类型），
    /// 所以这几个动作靠**几何推断网格**找到行列，再整表重画。
    AddTableRow,
    RemoveTableRow,
    AddTableCol,
    RemoveTableCol,
    /// 形状填充色（None = 只描边）。同时落到默认值与选中的形状。
    SetShapeFill(Option<Rgba>),
    /// 图片水平 / 垂直翻转。渲染早就支持 `ImageElement.flip_h/flip_v`，
    /// 之前只是没有任何入口。
    FlipHorizontal,
    FlipVertical,
    /// 文字样式。改的是 `core.text_style`（下一次新建文字的样式）**并且**会
    /// 同步改掉选中的文字元素——只改前者会让「选中一段字调字号却没变化」。
    SetTextSize(f32),
    ToggleBold,
    ToggleItalic,
    ToggleUnderline,
    SetTextAlign(TextAlign),
    SetBackground(BackgroundStyle),
    SetPageBackground(Rgba),
    Undo,
    Redo,
    DeleteSelection,
    SelectAll,
    ClearPage,
    ClearDeck,
    AddPage,
    DeletePage(usize),
    DuplicatePage(usize),
    GotoPage(usize),
    MovePage(usize, usize),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FitPage,
    ToggleFullscreen,
    TogglePresent,
    ToggleWhiteboard,
    NewDeck,
    OpenDeck,
    SaveDeck,
    SaveDeckAs,
    ExportPng,
    ExportPdf,
    ImportFile,
    /// 插入表格（行, 列）。
    InsertTable(u32, u32),
    /// 插入思维导图（分支数）。
    InsertMindMap(u32),
    /// 置顶（选区）。
    BringToFront,
    /// 置底（选区）。
    SendToBack,
    /// 上移一层（选区）。
    RaiseLayer,
    /// 下移一层（选区）。
    LowerLayer,
    /// 锁定 / 解锁（选区）。
    ToggleLock,
    /// 编组（选区）。
    GroupSelection,
    /// 取消编组（选区）。
    UngroupSelection,
    /// 投屏抓哪个显示器（None = 主显示器）。抓屏层早支持多显示器，
    /// 但启动投屏那处写死了主屏，接了投影仪的副屏没法选。
    CastSetDisplay(Option<u32>),
    CastStart,
    CastStop,
    /// device_id, pin
    CastConnect(String, String),
    CastSetQuality(QualityPreset),
    CastToggleRemoteInput(bool),
    CastToggleHotspot(bool),
    CastRefreshDevices,
    /// 录制投屏流（收到的那一帧，屏幕上真看到的画面）。
    CastToggleStreamRecord(bool),
    OpenSettings,
    CloseSettings,
    SetLang(Lang),
    /// true = 深色
    SetTheme(bool),
    SetLangSwap,
    /// 用系统文件管理器打开数据目录。
    ///
    /// 早先设置面板里这个按钮只做 `copy_text(路径)`——注释写着「UiAction 无
    /// 打开目录项」，而平台层 `shell::open_in_file_manager` 一直存在却无调用方。
    /// 让用户自己复制路径再去粘贴，不能算「打开」。
    OpenDataDir,
    /// 打开「最近打开」里的第 idx 项（索引对应当前列表顺序）。
    ///
    /// 配置里一直存着 `recent: Vec<PathBuf>`（上限 12），但 `crates/ui` 里
    /// 搜不到 `recent`——存了没人看。这里把它接上。
    OpenRecent(usize),
    /// 启动时是否恢复上次课件（设置面板的开关）。
    SetRestoreLast(bool),
    /// 克隆当前选区（带一点偏移，不叠在原处）。
    Clone,
    /// 把投屏收到的最新一帧铺到当前白板上，便于直接批注。
    ///
    /// 原软件的投屏有独立全屏窗口；我们没有第二窗口，但「把画面搬上白板」
    /// 反而更贴近课堂用法——老师要的是能在画面上圈画。
    InsertCastFrame,
    /// 开机自启（写系统态：注册表 / LaunchAgent）。
    ///
    /// 真相源是**系统状态**而不是配置，所以这里没有对应的 cfg 字段；
    /// 面板上那个开关的值由 app 每帧从 `autostart_enabled()` 同步下来。
    SetStartOnBoot(bool),
    ToggleBackground,
    ImportImage,
    Screenshot,
    RecordStart,
    RecordStop,
    About,
    Exit,
    Copy,
    Cut,
    Paste,
    Nothing,
}

/// 一帧界面输出。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UiOutput {
    /// 本帧产生的全部动作，按产生顺序排列。
    pub actions: Vec<UiAction>,
    /// 指针落在界面控件上，app 不应把该事件继续喂给画布。
    pub wants_pointer_capture: bool,
    /// 指针形状由界面指定（app 用 `ctx.output().cursor_icon` 即可，这里冗余上报）。
    pub cursor_changed: bool,
    /// 标题栏拖动区被按下，app 应调用窗口拖动（如 `ViewportCommand::StartDrag`）。
    pub wants_drag: bool,
}

impl UiOutput {
    /// 取走动作（保留其余标记位）。
    pub fn take(&mut self) -> Vec<UiAction> {
        std::mem::take(&mut self.actions)
    }

    /// 取走全部输出（标记位复位）。
    pub fn take_all(&mut self) -> UiOutput {
        let out = UiOutput {
            actions: std::mem::take(&mut self.actions),
            wants_pointer_capture: self.wants_pointer_capture,
            cursor_changed: self.cursor_changed,
            wants_drag: self.wants_drag,
        };
        self.wants_pointer_capture = false;
        self.cursor_changed = false;
        self.wants_drag = false;
        out
    }

    pub fn push(&mut self, a: UiAction) {
        self.actions.push(a);
    }

    /// 只在不是 Nothing 时入队，避免噪声动作。
    pub fn push_if(&mut self, a: UiAction) {
        if a != UiAction::Nothing {
            self.actions.push(a);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
            && !self.wants_pointer_capture
            && !self.cursor_changed
            && !self.wants_drag
    }
}
