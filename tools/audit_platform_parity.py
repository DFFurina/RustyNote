"""对比 platform/sys 下三个平台各实现了哪些函数。

objective 要求"三平台均可"，而这一层最容易含糊过去：能编译 ≠ 能用。
某个平台少一个函数、或某个函数在原处是空实现，用户就会在那一台上撞墙。
"""
import pathlib
import re

D = pathlib.Path("crates/platform/src/sys")
FILES = {"win": D / "win.rs", "mac": D / "mac.rs", "linux": D / "linux.rs"}


def fns(p: pathlib.Path) -> set[str]:
    """三平台文件里的函数名。

    注意是 **`pub(crate) fn`**，不是 `pub fn` —— `sys/mod.rs` 用
    `pub(crate) use imp::*;` 把它们提到 crate 内可见。第一版只找 `pub fn`，
    于是三个文件都算出 0 个函数，还得出「三平台完全一致」的假结论。
    """
    t = p.read_text(encoding="utf-8", errors="replace")
    return set(re.findall(r"^\s*pub(?:\(crate\))?\s+fn\s+(\w+)", t, re.M))


sets = {k: fns(v) for k, v in FILES.items() if v.exists()}
names = [k for k in ("win", "mac", "linux") if k in sets]
common = set.intersection(*sets.values()) if sets else set()

print("各平台 pub fn 数：", {k: len(v) for k, v in sets.items()})
print(f"\n三平台都有：{len(common)} 个")

diff = set.union(*sets.values()) - common
print(f"\n=== 不全的（{len(diff)} 个） ===")
if not diff:
    print("（没有——三平台函数集完全一致）")
for f in sorted(diff):
    who = [k for k in names if f in sets.get(k, set())]
    missing = [k for k in names if f not in sets.get(k, set())]
    print(f"  {f:32s} 有={','.join(who):16s} 缺={','.join(missing)}")
