//! 主题令牌：颜色 + 尺寸。
//!
//! 全部用 `Color32` 直接存，绘制代码只读令牌，不写字面量颜色。
//! 「浅色 / 深色」两套值，`apply` 把令牌写回 egui 的 Visuals / Style。

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Vec2};

/// 界面主题令牌。
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// 是否深色。
    pub dark: bool,

    // ---- 颜色 ----
    /// 窗口底色。
    pub bg: Color32,
    /// 栏 / 面板底色。
    pub panel: Color32,
    /// 次级面板底（浮层、卡片）。
    pub panel_alt: Color32,
    /// 分隔线。
    pub border: Color32,
    /// 主文字。
    pub fg: Color32,
    /// 次要文字。
    pub fg_dim: Color32,
    /// 强调色（选中、投屏中）。
    pub accent: Color32,
    /// 强调色的浅底（按下态背景）。
    pub accent_soft: Color32,
    /// 悬停底色。
    pub hover: Color32,
    /// 危险色（关闭、删除）。
    pub danger: Color32,
    /// 正常状态色。
    pub ok: Color32,
    /// 警告状态色。
    pub warn: Color32,
    /// 画布区底色（无 GPU 画布时的兜底）。
    pub canvas: Color32,
    /// 提示气泡底。
    pub toast_bg: Color32,

    // ---- 尺寸（逻辑点） ----
    /// 顶部标题栏高。
    pub topbar_h: f32,
    /// 底部工具栏高。
    pub toolbar_h: f32,
    /// 右侧页面栏宽。
    pub rail_w: f32,
    /// 右侧页面栏窄版宽。
    pub rail_narrow_w: f32,
    /// 页面缩略图宽。
    pub thumb_w: f32,
    /// 页面缩略图高。
    pub thumb_h: f32,
    /// 投屏面板宽。
    pub mirror_w: f32,
    /// 窄窗口下投屏面板改成底部抽屉时的高度。
    pub mirror_drawer_h: f32,
    /// 窗口宽度小于它即视为窄窗口。
    pub narrow_w: f32,
    /// 通用内边距。
    pub pad: f32,
    /// 控件间距。
    pub gap: f32,
    /// 圆角。
    pub radius: f32,
    /// 图标边长。
    pub icon: f32,
    /// 工具按钮边长。
    pub button: f32,
    /// 行高。
    pub row_h: f32,
    /// 小字号。
    pub font_small: f32,
    /// 常规字号。
    pub font: f32,
    /// 大字号。
    pub font_large: f32,
    /// 标题字号。
    pub font_title: f32,
    /// 配对码字号。
    pub font_pin: f32,
}

impl Default for Theme {
    fn default() -> Self {
        Self::light()
    }
}

impl Theme {
    pub fn light() -> Self {
        Self {
            dark: false,
            bg: Color32::from_rgb(0xF4, 0xF5, 0xF7),
            panel: Color32::from_rgb(0xFA, 0xFB, 0xFC),
            panel_alt: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            border: Color32::from_rgb(0xDC, 0xDF, 0xE4),
            fg: Color32::from_rgb(0x1E, 0x22, 0x28),
            fg_dim: Color32::from_rgb(0x6B, 0x72, 0x7C),
            accent: Color32::from_rgb(0x1E, 0x7B, 0xE0),
            accent_soft: Color32::from_rgb(0xDC, 0xEA, 0xFB),
            hover: Color32::from_rgb(0xEC, 0xEF, 0xF3),
            danger: Color32::from_rgb(0xD1, 0x3A, 0x3A),
            ok: Color32::from_rgb(0x1F, 0xA8, 0x4D),
            warn: Color32::from_rgb(0xF5, 0xA6, 0x23),
            canvas: Color32::from_rgb(0xE8, 0xEA, 0xEE),
            toast_bg: Color32::from_rgb(0x2B, 0x30, 0x38),

            topbar_h: 34.0,
            toolbar_h: 52.0,
            rail_w: 132.0,
            rail_narrow_w: 104.0,
            thumb_w: 96.0,
            thumb_h: 54.0,
            mirror_w: 344.0,
            mirror_drawer_h: 300.0,
            narrow_w: 900.0,
            pad: 8.0,
            gap: 6.0,
            radius: 6.0,
            icon: 18.0,
            button: 36.0,
            row_h: 26.0,
            font_small: 11.5,
            font: 13.0,
            font_large: 16.0,
            font_title: 15.0,
            font_pin: 26.0,
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: Color32::from_rgb(0x17, 0x19, 0x1C),
            panel: Color32::from_rgb(0x1F, 0x22, 0x26),
            panel_alt: Color32::from_rgb(0x28, 0x2C, 0x31),
            border: Color32::from_rgb(0x35, 0x3A, 0x41),
            fg: Color32::from_rgb(0xE6, 0xE9, 0xED),
            fg_dim: Color32::from_rgb(0x9A, 0xA2, 0xAC),
            accent: Color32::from_rgb(0x4C, 0x9A, 0xF0),
            accent_soft: Color32::from_rgb(0x24, 0x3A, 0x54),
            hover: Color32::from_rgb(0x2C, 0x31, 0x37),
            danger: Color32::from_rgb(0xE0, 0x5A, 0x5A),
            ok: Color32::from_rgb(0x47, 0xC2, 0x74),
            warn: Color32::from_rgb(0xF0, 0xB0, 0x44),
            canvas: Color32::from_rgb(0x10, 0x12, 0x14),
            toast_bg: Color32::from_rgb(0x33, 0x38, 0x40),

            ..Self::light()
        }
    }

    /// 尺寸问题列表；空即合法。
    pub fn sanity_check(&self) -> Vec<String> {
        let mut bad = Vec::new();
        let colors = [
            ("bg", self.bg),
            ("panel", self.panel),
            ("panel_alt", self.panel_alt),
            ("border", self.border),
            ("fg", self.fg),
            ("fg_dim", self.fg_dim),
            ("accent", self.accent),
            ("accent_soft", self.accent_soft),
            ("hover", self.hover),
            ("danger", self.danger),
            ("ok", self.ok),
            ("warn", self.warn),
            ("canvas", self.canvas),
            ("toast_bg", self.toast_bg),
        ];
        for (name, c) in colors {
            // Color32 的 alpha 是 u8，天然落在 0..=255，这里检查不透明且分量收敛。
            if c.a() == 0 {
                bad.push(format!("颜色 {name} 全透明"));
            }
        }
        let sizes = [
            ("topbar_h", self.topbar_h),
            ("toolbar_h", self.toolbar_h),
            ("rail_w", self.rail_w),
            ("rail_narrow_w", self.rail_narrow_w),
            ("thumb_w", self.thumb_w),
            ("thumb_h", self.thumb_h),
            ("mirror_w", self.mirror_w),
            ("mirror_drawer_h", self.mirror_drawer_h),
            ("narrow_w", self.narrow_w),
            ("pad", self.pad),
            ("gap", self.gap),
            ("radius", self.radius),
            ("icon", self.icon),
            ("button", self.button),
            ("row_h", self.row_h),
            ("font_small", self.font_small),
            ("font", self.font),
            ("font_large", self.font_large),
            ("font_title", self.font_title),
            ("font_pin", self.font_pin),
        ];
        for (name, v) in sizes {
            if !(v.is_finite() && v > 0.0) {
                bad.push(format!("尺寸 {name} 非法: {v}"));
            }
        }
        bad
    }

    pub fn corner(&self) -> CornerRadius {
        CornerRadius::same(self.radius as u8)
    }

    pub fn stroke(&self) -> Stroke {
        Stroke::new(1.0_f32, self.border)
    }

    /// 把令牌写进 egui 的全局样式。每帧调用开销很小，但只在主题变化时调用即可。
    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = self.panel;
        visuals.window_fill = self.panel_alt;
        visuals.window_stroke = Stroke::new(1.0_f32, self.border);
        visuals.extreme_bg_color = self.bg;
        visuals.override_text_color = Some(self.fg);
        visuals.selection.bg_fill = self.accent_soft;
        ctx.set_visuals(visuals);

        ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(self.gap, self.gap);
            s.spacing.button_padding = Vec2::new(self.gap, 3.0);
            s.spacing.interact_size = Vec2::new(self.row_h, self.row_h);
            s.spacing.text_edit_width = 120.0;
            s.spacing.indent = self.font;
            s.text_styles.insert(
                egui::TextStyle::Body,
                FontId::new(self.font, FontFamily::Proportional),
            );
            s.text_styles.insert(
                egui::TextStyle::Button,
                FontId::new(self.font, FontFamily::Proportional),
            );
            s.text_styles.insert(
                egui::TextStyle::Small,
                FontId::new(self.font_small, FontFamily::Proportional),
            );
            s.text_styles.insert(
                egui::TextStyle::Heading,
                FontId::new(self.font_title, FontFamily::Proportional),
            );
            s.visuals.window_corner_radius = self.corner();
            s.visuals.menu_corner_radius = self.corner();
            s.visuals.window_shadow = egui::epaint::Shadow {
                offset: [0, 4],
                blur: 12,
                spread: 0,
                color: Color32::from_black_alpha(60),
            };
        });
    }
}

/// 系统 CJK 字体候选（按优先级）。只读系统字体文件，不打包资源。
const CJK_FONT_CANDIDATES: [&str; 6] = [
    "C:/Windows/Fonts/msyh.ttc",
    "C:/Windows/Fonts/msyh.ttf",
    "C:/Windows/Fonts/simhei.ttf",
    "C:/Windows/Fonts/Deng.ttf",
    "C:/Windows/Fonts/simsun.ttc",
    "/System/Library/Fonts/PingFang.ttc",
];

/// 读一个系统字体，返回 (字体名, 字节)。
fn load_system_font() -> Option<(&'static str, Vec<u8>)> {
    for path in CJK_FONT_CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                return Some((path, bytes));
            }
        }
    }
    None
}

/// 安装 CJK 字体：每个 `egui::Context` 只做一次（用 ctx 临时数据打标记）。
///
/// 默认字体没有汉字，若不注入会整屏豆腐块。找不到系统字体就静默跳过。
pub fn install_fonts_once(ctx: &egui::Context) {
    let id = egui::Id::new("rustynote_ui_fonts_installed");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, true));

    let Some((path, bytes)) = load_system_font() else {
        log::warn!("未找到系统 CJK 字体，界面将使用 egui 内置字体");
        return;
    };
    let name = "rustynote-cjk".to_string();
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        name.clone(),
        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, name.clone());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push(name);
    ctx.set_fonts(fonts);
    log::debug!("已注入系统字体: {path}");
}

/// 过渡用的浮层底色（跟随主题）。
pub fn float_fill(t: &Theme) -> Color32 {
    t.panel_alt
}

/// 卡片用边框内边距。
pub fn card_margin(t: &Theme) -> Margin {
    Margin::symmetric(t.pad as i8, (t.pad * 0.75) as i8)
}
