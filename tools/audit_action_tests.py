"""列出 UiAction 的每个变体，以及它是否在测试代码里出现过。

零散补测试容易漏；这个脚本一次给出全貌。判定很粗（只看符号有没有出现在
`#[cfg(test)]` 之后），但足以找出**完全没测过**的那些。
"""
import pathlib
import re

ROOT = pathlib.Path(".")
ACTION = pathlib.Path("crates/ui/src/action.rs")

# 抓 enum UiAction 的变体名（`Foo,` 或 `Foo(...)` 或 `Foo { .. }`）
text = ACTION.read_text(encoding="utf-8")
m = re.search(r"pub enum UiAction\s*\{(.*?)\n\}", text, re.S)
if not m:
    raise SystemExit("找不到 enum UiAction")
body = m.group(1)
variants = re.findall(r"^\s{4}([A-Z][A-Za-z0-9_]*)\s*(?:[,(]|\{|\s*$)", body, re.M)
variants = sorted(set(variants))

# 收集所有测试区文本
test_text = []
for f in ROOT.glob("crates/**/*.rs"):
    try:
        s = f.read_text(encoding="utf-8", errors="replace")
    except OSError:
        continue
    idx = s.find("#[cfg(test)]")
    if idx >= 0:
        test_text.append(s[idx:])
    # 集成测试（tests/ 目录）整体算测试
    if "/tests/" in str(f).replace("\\", "/"):
        test_text.append(s)
blob = "\n".join(test_text)

print(f"UiAction 变体共 {len(variants)} 个\n")
untested = []
for v in variants:
    if f"UiAction::{v}" in blob or f"::{v}" in blob:
        continue
    untested.append(v)

print(f"**从未在测试里出现**的：{len(untested)} 个")
for v in untested:
    print("  ", v)
