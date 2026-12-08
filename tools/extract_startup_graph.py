# 从全量反编译产物提取启动任务依赖图（按「唯一 程序集+任务类」计）
#
# 为什么不用特性出现次数：同一个类可能有多个 [StartupTask] 槽位（266 次出现 / 259 个唯一任务）。
# 生成：docs/analysis/08-启动任务依赖图全表.md
import collections
import os
import re
import sys

sys.stdout.reconfigure(encoding='utf-8')

ROOT = r'D:\RustyNote\decompiled\asm'
OUT = r'D:\RustyNote\docs\analysis\08-启动任务依赖图全表.md'

ATTR = re.compile(r'\[StartupTask\((.*?)\)\]', re.S)
KV = re.compile(r'(\w+)\s*=\s*("([^"]*)"|[\w.]+)')


def short(v, prefix):
    """`StartupScheduler.UIOnly` -> `UIOnly`；空 -> ``"""
    if not v:
        return ''
    return v.split('.')[-1] if v.startswith(prefix) else v


seen = {}
occ = 0
for dirpath, dirnames, filenames in os.walk(ROOT):
    for fn in filenames:
        if not fn.endswith('.cs'):
            continue
        p = os.path.join(dirpath, fn)
        try:
            s = open(p, encoding='utf-8', errors='replace').read()
        except OSError:
            continue
        for m in ATTR.finditer(s):
            occ += 1
            d = {}
            for k, v, q in KV.findall(m.group(1)):
                d[k] = q if q else v
            tail = s[m.end():m.end() + 600]
            cm = re.search(r'(?:sealed\s+|abstract\s+|internal\s+|public\s+|partial\s+)*class\s+(\w+)', tail)
            cls = cm.group(1) if cm else '(未识别)'
            asm = os.path.relpath(dirpath, ROOT).split(os.sep)[0]
            seen[(asm, cls)] = d

rows = []
for (asm, cls), d in seen.items():
    after = d.get('AfterTasks', '')
    before = d.get('BeforeTasks', '')
    rows.append({
        'asm': asm, 'cls': cls,
        'cat': short(d.get('Categories', ''), 'StartupCategory'),
        'sched': short(d.get('Scheduler', ''), 'StartupScheduler'),
        # 展示时把 "A;B" 写成 "A / B" 便于阅读，但统计边必须用原始值
        'after': after.replace(';', ' / ') if after else '',
        'before': before.replace(';', ' / ') if before else '',
        'after_raw': after,
        'crit': short(d.get('CriticalLevel', ''), 'StartupCriticalLevel'),
    })
rows.sort(key=lambda r: (r['asm'], r['cls']))

dep_cnt = sum(1 for r in rows if r['after'] or r['before'])
edges = collections.Counter()
for r in rows:
    for t in re.split(r'[,;|]', r['after_raw']):
        if t.strip():
            edges[t.strip()] += 1

L = []
L.append('# 08 启动任务依赖图全表\n')
L.append('> 数据来源：`decompiled/asm/`（93 个程序集全量反编译）中扫描每个 `[StartupTask(...)]` 特性。')
L.append('> 生成脚本：`tools/extract_startup_graph.py`（可重跑）。')
L.append('> 框架定义：`EasiNote.Api.decompiled.cs:38380`（`StartupNodes` 常量表）、`:38436`（`StartupScheduler`）、`:38441`（`StartupTask` 基类）。')
L.append('> 两个注册点：`Cvte.EasiNote.Shell/Program.cs:57`（Shell 模式）、`Cvte.EasiNote.Cloud/Program.cs:168`（Cloud 模式）。\n')

L.append('## 0. 怎么读这张表\n')
L.append('- `AfterTasks` = 必须在这几个节点**之后**启动；`BeforeTasks` = 必须在这几个节点**之前**完成。两者合起来就是启动图的边。')
L.append('- 节点名可以是另一个任务的类名（如 `ENApiStartup`），也可以是框架级里程碑')
L.append('  （`Foundation` / `CoreUI` / `UI` / `MainWindow` / `AppReady` / `StartupCompleted`，定义在 `StartupNodes` 常量表里）。')
L.append('- `Scheduler` = `UIOnly` 表示该任务必须跑在 UI 线程；空 = 用默认调度（可在线程池）。')
L.append('- `CriticalLevel`：`Critical` 属关键路径，`Extension` 属扩展能力，`Normal` 一般任务。')
L.append('- `Categories` 是 `[Flags]`：`Cloud=1` / `Display=2` / `Edit=4` / `Shell=6`（= `Display|Edit`） / `All=7`。\n')

L.append('## 1. 汇总\n')
L.append('| 维度 | 分布 |')
L.append('| --- | --- |')
L.append(f'| 唯一任务（程序集+类） | **{len(rows)}** |')
L.append(f'| `[StartupTask]` 特性出现次数 | {occ}（同一个类可能有多个槽位） |')
L.append(f'| 有显式依赖的任务 | {dep_cnt} / {len(rows)} |')
for label, key in [('Scheduler', 'sched'), ('CriticalLevel', 'crit'), ('Categories', 'cat')]:
    c = collections.Counter(r[key] or '(未指定)' for r in rows)
    L.append(f'| {label} | ' + ' / '.join(f'`{k}` {v}' for k, v in c.most_common()) + ' |')
L.append('\n**关键路径**（被依赖最多者在前；括号内是被多少任务声明为前置）：\n')
L.append('```text')
L.append('Foundation ──▶ CoreUI ──▶ UI ──▶ MainWindow ──▶ AppReady ──▶ StartupCompleted')
L.append('   (%d)         (%d)     (%d)      (%d)           (%d)' % (
    edges['Foundation'], edges['CoreUI'], edges['UI'], edges['MainWindow'], edges['AppReady']))
L.append('```\n')
L.append('Shell 模式额外把「当前模式」的任务插到 `UI → MainWindow` 之间（关键路径），')
L.append('把「另一模式」的任务推到 `MainWindow → StartupCompleted` 之间（窗口可见之后才加载）。')
L.append('详见 [04-启动与性能剖析.md](04-启动与性能剖析.md) §2.3。\n')
L.append('被引用最多的节点：' + ' / '.join(f'`{k}` {v}' for k, v in edges.most_common(10)) + '\n')
L.append('## 2. 全表\n')
L.append('| 程序集 | 任务类 | Categories | Scheduler | AfterTasks | BeforeTasks | CriticalLevel |')
L.append('| --- | --- | --- | --- | --- | --- | --- |')
for r in rows:
    L.append(f"| {r['asm']} | `{r['cls']}` | {r['cat']} | {r['sched']} | {r['after']} | {r['before']} | {r['crit']} |")

open(OUT, 'w', encoding='utf-8', newline='\n').write('\n'.join(L) + '\n')
print(f'唯一任务 {len(rows)}（特性出现 {occ}），有依赖 {dep_cnt}')
print(f'被依赖最多: ' + ' / '.join(f'{k}={v}' for k, v in edges.most_common(6)))
print(f'已写出 {OUT}')
