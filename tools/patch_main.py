# 修 main.rs 的若干 API 对齐（用编辑方式，不做编码转换）
import sys

sys.stdout.reconfigure(encoding='utf-8')
p = 'D:/RustyNote/crates/app/src/main.rs'
s = open(p, encoding='utf-8-sig').read()
orig_len = len(s)

reps = [
    # 1) UiState.thumbnails 是公开字段
    ('self.ui.set_thumbnails(self.thumb_handles.clone());', 'self.ui.thumbnails = self.thumb_handles.clone();'),
    ('self.ui.set_thumbnails(Vec::new());', 'self.ui.thumbnails.clear();'),
    # 2) wgpu 27：PollType::Wait 是结构体变体
    (
        'gpu.device.poll(wgpu::PollType::Wait)',
        'gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None })',
    ),
    # 3) ev 被 move：先记录指针位置
    (
        """        if let Some(ev) = self.translate(&event) {
            let cmds = self.core.handle_input(ev);
            self.run_cmds(cmds);
            // 指针位置也要更新（CursorMoved 已被 translate 消费前读取）
            if let InputEvent::PointerMove { p, .. } = ev {
                self.cursor = p;
            }
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }""",
        """        if let Some(ev) = self.translate(&event) {
            // 先记录指针位置，再交给核心（handle_input 按值消费事件）
            if let InputEvent::PointerMove { p, .. } = &ev {
                self.cursor = *p;
            }
            let cmds = self.core.handle_input(ev);
            self.run_cmds(cmds);
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }""",
    ),
    # 4) 标题栏拖动
    (
        """        let full_output = ctx.run(raw_input, |ctx| {
            let out = ui_state.show(ctx, &ui_ctx);
            pending.extend(out.actions);
            let _ = out.wants_pointer_capture;
        });""",
        """        let mut wants_drag = false;
        let full_output = ctx.run(raw_input, |ctx| {
            let out = ui_state.show(ctx, &ui_ctx);
            pending.extend(out.actions);
            wants_drag = out.wants_drag;
        });
        if wants_drag {
            let _ = window.drag_window();
        }""",
    ),
]

for old, new in reps:
    if old not in s:
        print('MISS:', old.splitlines()[0][:70])
    else:
        s = s.replace(old, new)
        print('OK  :', old.splitlines()[0][:70])

open(p, 'w', encoding='utf-8', newline='\n').write(s)
print(f'patched main.rs {orig_len} -> {len(s)}')
