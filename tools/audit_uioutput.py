"""审计 `UiOutput`：ui → app 的第二条通道。

前几轮查了 5 个派发通道（`UiAction` / `AppCmd` / `CastEvent` / `BridgeEvent` /
`InputEvent`），**唯独漏了 `UiOutput`** —— 它有字段没人读就是死字段（"看着有、
实际不通"的另一种形态）。
"""
import pathlib
import re

state = pathlib.Path("crates/ui/src/state.rs")
action = pathlib.Path("crates/ui/src/action.rs")

# UiOutput 定义在哪儿
cand = [state, action]
src = None
for p in cand:
    t = p.read_text(encoding="utf-8")
    if re.search(r"pub struct UiOutput", t):
        src = p
        break
if src is None:
    # 全仓找
    for p in pathlib.Path("crates/ui/src").rglob("*.rs"):
        t = p.read_text(encoding="utf-8")
        if re.search(r"pub struct UiOutput", t):
            src = p
            break
if src is None:
    raise SystemExit("找不到 UiOutput 定义")
print(f"UiOutput 定义在: {src}")

text = src.read_text(encoding="utf-8")
m = re.search(r"pub struct UiOutput\s*\{(.*?)\n\}", text, re.S)
if not m:
    raise SystemExit("UiOutput 结构体解析失败")
fields = re.findall(r"^\s*pub (\w+)\s*:", m.group(1), re.M)
print(f"字段 {len(fields)} 个: {', '.join(fields)}\n")

# 统计每个字段在全仓的出现次数（排除定义处）
all_text = {}
for p in pathlib.Path("crates").rglob("*.rs"):
    all_text[p] = p.read_text(encoding="utf-8", errors="replace")

print(f"{'字段':28s} {'定义文件':>8s} {'其它文件':>8s}  判定")
for f in fields:
    defs = 0
    others = []
    for p, t in all_text.items():
        n = len(re.findall(rf"\b{f}\b", t))
        if n == 0:
            continue
        if p == src:
            defs += n
        else:
            others.append((p, n))
    verdict = "只在本文件出现 → **可疑（没有消费方）**" if not others else ""
    print(f"{f:28s} {defs:>8d} {len(others):>8d}  {verdict}")
    for p, n in others[:3]:
        print(f"      {p.as_posix().replace('crates/', '')}: {n} 次")
