# 列出原软件三套工具栏的全部按钮项（还原界面的依据）
import collections
import os
import re
import sys

sys.stdout.reconfigure(encoding='utf-8')

ROOT = r'D:\RustyNote\decompiled\asm'
groups = collections.defaultdict(list)
pat = re.compile(r'class\s+(\w*(HeadToolBarItem|DisplayToolBarItem|DesktopToolBarItem|ToolBarItem))\b')

for dirpath, dirnames, filenames in os.walk(ROOT):
    for fn in filenames:
        if not fn.endswith('.cs'):
            continue
        p = os.path.join(dirpath, fn)
        try:
            s = open(p, encoding='utf-8', errors='replace').read()
        except OSError:
            continue
        for m in pat.finditer(s):
            cls = m.group(1)
            if cls.endswith('HeadToolBarItem'):
                g = '备课模式·顶部(Head)'
            elif cls.endswith('DisplayToolBarItem'):
                g = '授课模式·工具条(Display)'
            elif cls.endswith('DesktopToolBarItem'):
                g = '桌面工具条(Desktop)'
            else:
                g = '其它 ToolBarItem'
            groups[g].append(cls)

for gname in sorted(groups):
    items = sorted(set(groups[gname]))
    print(f'\n=== {gname}：{len(items)} 项 ===')
    # 一行 3 个，便于读
    for i in range(0, len(items), 3):
        print('  ' + '  '.join(f'{x:<40}' for x in items[i:i + 3]))

tot = sum(len(set(v)) for v in groups.values())
print(f'\n合计 {tot} 个 ToolBarItem 类')

# 同时看 4 个控制器/数据类揭示的字段
print('\n=== HeadToolBarItemEntryData 字段（工具栏项的属性） ===')
f = os.path.join(ROOT, 'EasiNote.UI', 'Cvte.EasiNote.UI', 'HeadToolBarItemEntryData.cs')
if not os.path.isfile(f):
    cands = []
    for dirpath, dirnames, filenames in os.walk(ROOT):
        for fn in filenames:
            if fn == 'HeadToolBarItemEntryData.cs':
                cands.append(os.path.join(dirpath, fn))
    f = cands[0] if cands else None
if f:
    s = open(f, encoding='utf-8', errors='replace').read()
    for m in re.finditer(r'public\s+(\S+)\s+(\w+)\s*\{', s):
        print(f'  {m.group(1):<28} {m.group(2)}')
