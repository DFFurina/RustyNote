"""从本地化字符串表里提取 `Lang.DisplayToolBar.*` 的键结构。

第 8 条未确定项说「`DisplayToolBar` 中表格/图表/思维导图/随机选人的具体按钮键」
需要 XAML 或截图才能确认。但**键名本身就是标识**——本地化表里有全部 UI 字符串键，
按前缀分组就能看出按钮族。
"""
import pathlib
import re
from collections import defaultdict

CAND = list(pathlib.Path("analysis").rglob("EasiNote.cs")) + list(
    pathlib.Path("decompiled").rglob("EasiNote.cs")
)
CAND = [p for p in CAND if p.is_file()]
if not CAND:
    raise SystemExit("找不到本地化表 EasiNote.cs")
# 取最大的那个（完整表）
p = max(CAND, key=lambda x: x.stat().st_size)
print(f"源文件: {p}  ({p.stat().st_size} 字节)\n")

text = p.read_text(encoding="utf-8", errors="replace")
keys = re.findall(r'"([A-Za-z][\w.]*\.[\w.]+)"', text)
bar = sorted({k for k in keys if k.startswith("Lang.DisplayToolBar")})
print(f"Lang.DisplayToolBar.* 共 {len(bar)} 个键\n")

# 按第三段（按钮族）分组
groups: dict[str, list[str]] = defaultdict(list)
for k in bar:
    parts = k.split(".")
    if len(parts) >= 4:
        groups[parts[2]].append(".".join(parts[3:]))
    else:
        groups["(直接子项)"].append(".".join(parts[2:]))

for g in sorted(groups, key=lambda x: (-len(groups[x]), x)):
    items = sorted(set(groups[g]))
    print(f"--- {g}  ({len(items)} 项) ---")
    for it in items[:12]:
        print("   ", it)
    if len(items) > 12:
        print(f"    … 还有 {len(items) - 12} 项")
    print()
