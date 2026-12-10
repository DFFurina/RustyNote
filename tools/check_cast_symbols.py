"""核对 CLI 里用到的 cast 符号是否有**可见路径**。

起因：同一天犯了两次同类错 ——
  1. 锚点匹配到错的结构体（CastBridge vs CastSnapshot）
  2. 用了 `CaptureSource::test_pattern`（它是模块级函数）、`IntraLosslessEncoder::encode`
     （是 trait 方法，trait 没导入）
两者都是「局部看对了、整体看漏了」。这个脚本只做一件纯文本的事：
列出 CLI 引用的每个 cast 符号，并标出它在 lib.rs 的导出表里是「顶层重导出」
还是「只能走完整模块路径」，以及「是不是 trait 方法」。

用法：python tools/check_cast_symbols.py    # 有可疑处退出码 1
"""
import pathlib
import re
import sys

cli = pathlib.Path("crates/cli/src/main.rs").read_text(encoding="utf-8")
lib = pathlib.Path("crates/cast/src/lib.rs").read_text(encoding="utf-8")

# 1) 从 lib.rs 的 `pub use ...{ ... };` 收集顶层重导出名
reexported = set()
for m in re.finditer(r"pub use [\w:]*\{([^}]*)\}", lib, re.S):
    for part in m.group(1).split(","):
        name = part.strip().split("::")[-1].strip()
        if name and name.isidentifier():
            reexported.add(name)

# 2) 顶层 `pub fn` / `pub const` / `pub struct` / `pub enum` 也算可见
for m in re.finditer(r"pub (?:fn|const|struct|enum|trait) (\w+)", lib):
    reexported.add(m.group(1))

# 3) trait 名（需要 use 才能调方法）
traits = {"VideoEncoder", "VideoEncoderPref"}
for m in re.finditer(r"pub trait (\w+)", pathlib.Path("crates/cast/src/enc/mod.rs").read_text(encoding="utf-8")):
    traits.add(m.group(1))

# 4) CLI 里 cast 的 use 列表
def parse_use_block(text: str, crate: str) -> set[str]:
    """解析 `use crate::{a, b, // 注释, c};` —— **先剥注释**，再按逗号切。

    第一版忘剥注释，于是块中间的注释行和它后面的名字被当成同一个 token，
    把一个已知为真的事实（VideoEncoder 已在 use 块里）报成了问题。
    """
    m = re.search(rf"use {crate}::\{{([^}}]*)\}}", text, re.S)
    if not m:
        return set()
    body = re.sub(r"//[^\n]*", "", m.group(1))  # 剥掉行注释
    out = set()
    for part in body.split(","):
        name = part.strip().split("::")[-1].strip()
        if name and name.isidentifier():
            out.add(name)
    return out


used = parse_use_block(cli, "rustynote_cast")

print("CLI 从 rustynote_cast 导入：", ", ".join(sorted(used)) or "（无）")
print()

bad = 0
missing = sorted(n for n in used if n not in reexported)
if missing:
    print(f"!! 导入了但 lib.rs 顶层没有的符号：{missing}")
    bad += 1
else:
    print("导入的符号都能在 lib.rs 顶层找到 ✓")

# 5) trait 方法调用：用了 `.encode(` / `.name(` 就必须导入对应 trait
if re.search(r"\.encode\(", cli) or re.search(r"\.name\(\)", cli):
    if "VideoEncoder" in used:
        print("调用 trait 方法且已导入 VideoEncoder ✓")
    else:
        print("!! 调用了 VideoEncoder 的 trait 方法，但没导入该 trait")
        bad += 1

# 6) 通过完整模块路径调用的（foo::bar::Baz）—— 逐个核模块是否 pub
for m in re.finditer(r"rustynote_cast::(\w+)::(\w+)", cli):
    mod, item = m.group(1), m.group(2)
    if f"pub mod {mod}" not in lib:
        print(f"!! rustynote_cast::{mod} 不是 pub mod")
        bad += 1

if bad:
    print(f"\n!! 有 {bad} 处可疑")
    sys.exit(1)
print("\n符号路径检查通过 ✓")
