"""核对「设置面板里那张快捷键表」和「core 里真正的按键分支」是否一致。

这张表是**对外说的**，按键分支是**实际做的**。两者漂移过一次：表里写着 `Ctrl+,`
打开设置，而 `core.rs` 的 Ctrl 分支里根本没有 `','` —— 用户按了没反应。同一轮还
发现反向的漂移：`Ctrl+E` / `Ctrl+P` 一直绑着，表里没写。

**这类漂移没法靠"代码里只有一处定义"消除**（一边是给用户看的显示名，一边是
按键字符），所以只能靠这个脚本定期核。

退出码：发现漂移返回 1（CI 里就是红）。
"""
import pathlib
import re
import sys

SETTINGS = pathlib.Path("crates/ui/src/settings.rs")
CORE = pathlib.Path("crates/app/src/core.rs")

# 显示名 → core 里 Ctrl 分支的字符。人写一次，机器每轮核。
CTRL_MAP = {
    "Ctrl+N": "n",
    "Ctrl+O": "o",
    "Ctrl+S": "s",
    "Ctrl+Z": "z",
    "Ctrl+Y": "y",
    "Ctrl+C": "c",
    "Ctrl+V": "v",
    "Ctrl+X": "x",
    "Ctrl+A": "a",
    "Ctrl+E": "e",
    "Ctrl+P": "p",
    "Ctrl+=": "=",
    "Ctrl+-": "-",
    "Ctrl+0": "0",
    "Ctrl+1": "1",
    "Ctrl+,": ",",
}

# 不在 Ctrl 分支里的（走 Key:: 或 Key::Function）
OTHER_MAP = {
    "Del": "Key::Delete",
    "Esc": "Key::Escape",
    "F5": "5 =>",
    "F11": "11 =>",
}


def listed_keys() -> list[str]:
    t = SETTINGS.read_text(encoding="utf-8")
    m = re.search(r"fn shortlist\(.*?\n\}", t, re.S)
    if not m:
        raise SystemExit("找不到 shortlist()")
    return re.findall(r'\("([^"]+)"', m.group(0))


def ctrl_chars() -> set[str]:
    t = CORE.read_text(encoding="utf-8")
    # **必须用括号配平**，不能用正则的非贪婪 `.*?`：Ctrl 分支里有嵌套的
    # `'z' => self.apply_one(if mods.shift { … })`，非贪婪会在第一个 `}` 就截断，
    # 于是只看见前两个 arm，报出 15 处**假**漂移。
    m = re.search(r"if cmd \{\s*match c\.to_ascii_lowercase\(\) \{", t)
    if not m:
        raise SystemExit("找不到 Ctrl 分支")
    start = t.index("{", m.end() - 1)
    depth = 0
    for k in range(start, len(t)):
        if t[k] == "{":
            depth += 1
        elif t[k] == "}":
            depth -= 1
            if depth == 0:
                body = t[start : k + 1]
                break
    else:
        raise SystemExit("Ctrl 分支的大括号没配平")

    flat = set()
    for a, b in re.findall(r"^\s*'(.+?)'(?:\s*\|\s*'(.+?)')?\s*=>", body, re.M):
        flat.add(a)
        if b:
            flat.add(b)
    return flat


def main() -> int:
    t = CORE.read_text(encoding="utf-8")
    listed = listed_keys()
    have = ctrl_chars()
    bad = 0

    print(f"表里列了 {len(listed)} 个键\n")

    print("=== 表里有 → 实际也绑了吗 ===")
    for k in listed:
        if k in CTRL_MAP:
            ok = CTRL_MAP[k] in have
            print(f"  {'OK ' if ok else '!! '} {k:10s} → Ctrl 分支 '{CTRL_MAP[k]}'")
            bad += 0 if ok else 1
        elif k in OTHER_MAP:
            ok = OTHER_MAP[k] in t
            print(f"  {'OK ' if ok else '!! '} {k:10s} → {OTHER_MAP[k]}")
            bad += 0 if ok else 1
        else:
            print(f"  ??  {k:10s} → 脚本里没有它的映射，请补 CTLR_MAP/OTHER_MAP")
            bad += 1

    print("\n=== 实际绑了 → 表里有吗 ===")
    shown = {CTRL_MAP[k] for k in listed if k in CTRL_MAP}
    # `'+'` 和 `'='` 是**同一个 arm**（`'+' | '=' => ZoomIn`）——物理上按 Shift+= 就是 +。
    # 表里写 `Ctrl+=` 已经覆盖它，不算漏。
    ALIAS = {"+": "="}
    # `'d'`（复制当前页）是有意的隐藏绑定，不上表
    HIDDEN = {"d"}
    for c in sorted(have):
        if c in ALIAS and ALIAS[c] in shown:
            continue
        if c not in shown and c not in HIDDEN:
            print(f"  !!  Ctrl+{c} 绑了但表里没有")
            bad += 1

    print()
    if bad:
        print(f"发现 {bad} 处漂移")
        return 1
    print("一致：表里每一个都绑了，绑的每一个都在表里（'d' 是刻意隐藏的）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
