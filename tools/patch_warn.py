# 清理剩余警告：删无用导入 + 对刻意保留的 API 面加模块级 allow
import sys, re

sys.stdout.reconfigure(encoding='utf-8')

ROOT = 'D:/RustyNote/crates/app/src/'

# 1) 删除确定的未使用导入
edits = {
    'cast_bridge.rs': [
        (
            'use rustynote_foundation::{Capabilities, MirrorState, QualityPreset, QualityProfile, QualityRequest, StatsReport};',
            'use rustynote_foundation::{Capabilities, MirrorState, QualityPreset, QualityRequest, StatsReport};',
        ),
    ],
    'core.rs': [
        (
            '    hit_handle, recognize_shape, reference_rects, resize_rect, snap_rect, smart_to_element, Handle, Session, SmartShape,',
            '    hit_handle, recognize_shape, reference_rects, resize_rect, snap_rect, smart_to_element, Handle, Session,',
        ),
        (
            '    BackgroundStyle, Element, ElementBody, LaserTrace, Page, PenStyle, Point, Rect, Rgba, ShapeElement, ShapeKind, Size,',
            '    BackgroundStyle, Element, ElementBody, LaserTrace, Page, PenStyle, Point, Rect, Rgba, ShapeKind, Size,',
        ),
        (
            '    Stroke, StrokePt, TextElement, TextStyle, Tool,',
            '    Stroke, StrokePt, TextStyle, Tool,',
        ),
    ],
    'tools.rs': [
        ('use crate::input::GestureDetector;\n', ''),
    ],
}

for f, reps in edits.items():
    p = ROOT + f
    s = open(p, encoding='utf-8-sig').read()
    for old, new in reps:
        if old in s:
            s = s.replace(old, new)
            print(f'OK   {f}: {old.strip()[:60]}')
        else:
            print(f'MISS {f}: {old.strip()[:60]}')
    open(p, 'w', encoding='utf-8', newline='\n').write(s)

# 2) 未使用变量 msg
p = ROOT + 'core.rs'
s = open(p, encoding='utf-8-sig').read()
s = s.replace('if let Some((msg, ttl)) = &mut self.toast {', 'if let Some((_msg, ttl)) = &mut self.toast {')
open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('OK   core.rs: _msg')

# 3) 对刻意保留的 API 面加模块级 allow（这些模块的公开项供外壳/测试/后续功能使用）
MODS = {
    'input.rs': '//! 平台层（winit）把原始事件归一化成这里的类型，`AppCore` 只处理归一化事件，',
    'tools.rs': '//! 这里放不依赖窗口系统的纯逻辑：当前会话状态、选择框手柄命中、缩放/旋转数学、',
    'thumbs.rs': '//! 缩略图走 CPU 软渲染，单页成本约几毫秒，但如果一次生成几十页会卡住首帧。',
    'recorder.rs': '//! 为什么不是 MP4：H.264 封装需要 muxer（本项目不引 FFmpeg），而 PNG 序列',
    'cast_bridge.rs': '//! 关键设计：**懒启动**。`CastBridge::new` 不绑定任何端口、不创建线程，',
    'view.rs': '//! 视口控制：平移、缩放、适配页面、区域居中。',
}
allow = '#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）\n'
for f, anchor in MODS.items():
    p = ROOT + f
    s = open(p, encoding='utf-8-sig').read()
    if '#![allow(dead_code)]' in s:
        print(f'SKIP {f}')
        continue
    # 找到模块文档块结束（第一段连续的 //! 之后）插入
    lines = s.split('\n')
    idx = 0
    for i, l in enumerate(lines):
        if l.startswith('//!'):
            idx = i
        elif l.strip() == '' and idx > 0:
            break
        elif not l.startswith('//!') and idx > 0 and l.strip() != '':
            idx = i - 1
            break
    lines.insert(idx + 1, allow.rstrip('\n'))
    open(p, 'w', encoding='utf-8', newline='\n').write('\n'.join(lines))
    print(f'OK   {f}: 插入 allow')
print('done')
