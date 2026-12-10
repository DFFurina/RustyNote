"""抽查三平台关键函数的实现体，看有没有"接口在、实现是空壳"。

接口集合一致（上一版已证）不等于实现有内容。某个平台上 `prevent_sleep` 只写
`Ok(())`，用户就会遇到"投屏时电脑照样休眠"。
"""
import pathlib
import re

D = pathlib.Path("crates/platform/src/sys")
CHECK = [
    "prevent_sleep",
    "allow_sleep",
    "set_autostart",
    "autostart_enabled",
    "open_in_file_manager",
    "cursor_position",
    "local_ipv4_list",
]

EMPTYISH = {"}", "Ok(())", "Ok(()) }", "Ok(vec![])", "Vec::new()", "None"}


def body_of(t: str, name: str) -> str | None:
    m = re.search(rf"pub\(crate\)\s+fn\s+{name}\(", t)
    if not m:
        return None
    j = t.index("{", m.end())
    depth = 0
    for k in range(j, len(t)):
        if t[k] == "{":
            depth += 1
        elif t[k] == "}":
            depth -= 1
            if depth == 0:
                return t[j : k + 1]
    return None


print(f"{'函数':24s} {'win':>6s} {'mac':>6s} {'linux':>6s}   （数字=实体行数，0 表示空壳）")
for name in CHECK:
    row = []
    for f in ("win.rs", "mac.rs", "linux.rs"):
        t = (D / f).read_text(encoding="utf-8", errors="replace")
        b = body_of(t, name)
        if b is None:
            row.append("缺")
            continue
        lines = [
            l.strip()
            for l in b.splitlines()[1:]
            if l.strip() and not l.strip().startswith("//")
        ]
        real = [l for l in lines if l not in EMPTYISH]
        row.append(str(len(real)))
    print(f"{name:24s} {row[0]:>6s} {row[1]:>6s} {row[2]:>6s}")
