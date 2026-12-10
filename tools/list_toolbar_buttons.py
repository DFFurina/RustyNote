"""列出 `Lang.DisplayToolBar.*` 的全部按钮标识（第 8 条未确定项的答案）。

注意键的层级：`Lang.DisplayToolBar.X` 是**两个点**（不是三个），
`Lang.DisplayToolBar.PenName.X` 是三个点。第一版按 `count('.') == 3` 取直接子项，
于是只捞到 10 个嵌套键、漏了 82 个按钮标识。
"""
import pathlib
import re

p = pathlib.Path("decompiled/asm/EasiNote/Cvte.EasiNote.Localizations.zh_CHS/EasiNote.cs")
text = p.read_text(encoding="utf-8", errors="replace")
bar = sorted({k for k in re.findall(r'"(Lang\.DisplayToolBar\.[\w.]+)"', text)})

direct = sorted({k.split(".")[2] for k in bar if k.count(".") == 2})
nested = sorted(k.replace("Lang.DisplayToolBar.", "", 1) for k in bar if k.count(".") > 2)

print(f"总计 {len(bar)} 个键：按钮标识 {len(direct)} + 嵌套 {len(nested)}\n")
print("=== 按钮 / 功能标识 ===")
for i, d in enumerate(direct, 1):
    print(f"  {i:2d}. {d}")
print("\n=== 嵌套键 ===")
for n in nested:
    print("   ", n)
