# 补齐 app 层的功能接线与清理警告
import sys

sys.stdout.reconfigure(encoding='utf-8')

# ---------------- core.rs ----------------
p = 'D:/RustyNote/crates/app/src/core.rs'
s = open(p, encoding='utf-8-sig').read()

reps_core = [
    # 1) 新增：文字插入符的矩形（供叠加层画）
    (
        """    /// 屏幕光标（文字编辑时的插入符）世界坐标。
    pub fn caret_world(&self) -> Option<Point> {""",
        """    /// 文字插入符的世界坐标矩形（细长竖条），供叠加层绘制。
    pub fn caret_world_rect(&self) -> Option<Rect> {
        let Session::Text { editor } = &self.session else { return None };
        let (line, col) = editor.caret_line_col();
        let lh = editor.style.size * editor.style.line_spacing.max(1.0);
        let x = editor.origin.x + col as f32 * editor.style.size * 0.58;
        let y = editor.origin.y + line as f32 * lh;
        Some(Rect::new(x, y, (editor.style.size * 0.08).max(1.0), editor.style.size * 1.05))
    }

    /// 屏幕光标（文字编辑时的插入符）世界坐标。
    pub fn caret_world(&self) -> Option<Point> {""",
    ),
    # 2) 删除未使用的字段
    ("""    /// 进入「手」或临时平移前的工具（松开修饰键后恢复）。
    tool_before_temp: Option<Tool>,
""", ""),
    ("""            tool: Tool::Pen,
            tool_before_temp: None,
""", """            tool: Tool::Pen,
"""),
    # 3) 剪贴板粘贴改为独立命令（外壳读剪贴板内容）
    (
        """            A::Paste => {
                // 剪贴板内容由外壳读取后通过 `paste_text` / `paste_image` 注入
                self.cmds.push(AppCmd::CopyToClipboard(String::new()));
            }""",
        """            A::Paste => {
                // 剪贴板内容由外壳读取后通过 `paste_text` / `paste_image` 注入
                self.cmds.push(AppCmd::PasteFromClipboard);
            }""",
    ),
    # 4) 新增命令变体
    (
        """    /// 剪贴板。
    CopyToClipboard(String),""",
        """    /// 剪贴板。
    CopyToClipboard(String),
    /// 从系统剪贴板粘贴（外壳负责读取文本或图片后回灌）。
    PasteFromClipboard,""",
    ),
    # 5) Ctrl+V 走同一条路
    (
        """                        'v' => self.apply_one(UiAction::Paste),""",
        """                        'v' => self.apply_one(UiAction::Paste),""",
    ),
]
for old, new in reps_core:
    if old not in s:
        print('MISS(core):', old.splitlines()[0][:70])
    else:
        s = s.replace(old, new)
        print('OK  (core):', old.splitlines()[0][:70])
open(p, 'w', encoding='utf-8', newline='\n').write(s)

# ---------------- main.rs ----------------
p2 = 'D:/RustyNote/crates/app/src/main.rs'
s2 = open(p2, encoding='utf-8-sig').read()
reps_main = [
    # 叠加层补 live_shape / caret
    (
        """fn build_overlay(core: &AppCore) -> rustynote_render::OverlayData {
    rustynote_render::OverlayData {
        live_stroke: core.live_stroke(),
        selection: core.selection_boxes(),
        marquee: core.marquee(),
        laser: core.laser.clone(),
        snapping: None,
    }
}""",
        """fn build_overlay(core: &AppCore) -> rustynote_render::OverlayData {
    rustynote_render::OverlayData {
        live_stroke: core.live_stroke(),
        live_shape: core.shape_preview(),
        selection: core.selection_boxes(),
        marquee: core.marquee(),
        laser: core.laser.clone(),
        snapping: None,
        caret: core.caret_world_rect(),
    }
}""",
    ),
    # 处理粘贴命令
    (
        """                AppCmd::CopyToClipboard(s) => {
                    if !s.is_empty() {
                        if let Err(e) = rustynote_platform::clipboard_set_text(&s) {
                            log::warn!("写剪贴板失败：{e}");
                        }
                    }
                }""",
        """                AppCmd::CopyToClipboard(s) => {
                    if !s.is_empty() {
                        if let Err(e) = rustynote_platform::clipboard_set_text(&s) {
                            log::warn!("写剪贴板失败：{e}");
                        }
                    }
                }
                AppCmd::PasteFromClipboard => {
                    // 优先文本，其次图片
                    match rustynote_platform::clipboard_get_text() {
                        Ok(t) if !t.is_empty() => self.core.paste_text(&t),
                        _ => match rustynote_platform::clipboard_get_image() {
                            Ok(Some((w, h, rgba))) => self.core.paste_image(w, h, &rgba),
                            Ok(None) => self.core.toast("剪贴板里没有可粘贴的内容"),
                            Err(e) => log::warn!("读剪贴板失败：{e}"),
                        },
                    }
                }""",
    ),
]
for old, new in reps_main:
    if old not in s2:
        print('MISS(main):', old.splitlines()[0][:70])
    else:
        s2 = s2.replace(old, new)
        print('OK  (main):', old.splitlines()[0][:70])
open(p2, 'w', encoding='utf-8', newline='\n').write(s2)
print('done')
