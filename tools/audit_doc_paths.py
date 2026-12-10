"""核对文档里 markdown 链接指向的本地路径是否真存在。

写错或改名后不同步的话，用户点开就是 404 —— 而且**没人会发现**，因为没有任何
机制会因此报错。这和 test37 的能力位、test40 的假 CI 检查、test41 的假 doctor
是同一类病：名字和内容对不上，且不会报错。

## 两个坑（第一版都踩了，报了 83 处假阳性）

1. **只查 markdown 链接 `[x](path)`**。第一版还扫了反引号里的裸文件名，
   于是把 `main.rs`、`core.rs`、`rnote.json` 全算成"不存在的路径"——
   那些是正文里指代文件的名字，不是链接；`rnote.json` 更是 `.rnote` 包内的
   条目名，从来不是仓库文件。
2. **相对路径要按文档所在目录解析**。`docs/architecture.md` 里写
   `[x](roadmap.md)` 指的是 `docs/roadmap.md`；第一版从仓库根解析，
   于是全部报错。

排除：外链、纯锚点、带占位符的路径、URL 编码需解码。
"""
import pathlib
import re
import sys
from urllib.parse import unquote

DOCS = ["README.md", "CONTRIBUTING.md"]
DOCS += [str(p) for p in sorted(pathlib.Path("docs").glob("*.md"))]
DOCS += [str(p) for p in sorted(pathlib.Path("docs/analysis").glob("*.md"))]

LINK = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
# 反引号里的路径：**只认以仓库顶级目录开头的完整路径**。
#
# 文档里有大量**缩写式引用**（`render/soft.rs` 指 `crates/render/src/soft.rs`、
# `ui/src/settings.rs` 指 `crates/ui/src/settings.rs`），那是可读的惯例，不是错误 ——
# 第一版把它们全算成"不存在"，报了 83 处假阳性。
#
# 限定成完整路径后，剩下的才可能是真错引用。
TICK = re.compile(
    r"`((?:crates|tools|docs|scripts|\.github)/[A-Za-z0-9_./-]+\.(?:rs|py|ps1|sh|md|toml|yml|json))`"
)
SKIP = ("http://", "https://", "mailto:", "#", "/", "file://")
PLACEHOLDER = re.compile(r"[<>{}]|\.\.\.|\*")


NEGATED = re.compile(r"不存在|没有|无此|已删除|已移除|不再")


def candidates(text: str):
    """产出 (原始引用, 是否按文档目录解析)。

    **按行排除"否定句"**：文档里会有「`crates/cast/src/media.rs` 不存在」这种
    **纠正错误认知**的句子（09 文档里真有一句）。自动检查分不清"引用"和
    "在说某路径不存在"，会把它当成坏引用报出来 —— 这一版就踩了。
    这是自动检查的固有局限：**涉及语义的判定，脚本只能保守跳过**。
    """
    for line in text.splitlines():
        if NEGATED.search(line):
            continue
        for m in LINK.finditer(line):
            yield m.group(1), True
        for m in TICK.finditer(line):
            yield m.group(1), False


def main() -> int:
    missing, checked, skipped = [], 0, 0
    for name in DOCS:
        p = pathlib.Path(name)
        if not p.exists():
            continue
        base = p.parent
        for raw0, relative_to_doc in candidates(p.read_text(encoding="utf-8")):
            raw = unquote(raw0.split("#")[0].strip())
            if not raw or raw.startswith(SKIP) or PLACEHOLDER.search(raw):
                skipped += 1
                continue
            checked += 1
            target = (base / raw) if relative_to_doc else pathlib.Path(raw)
            if not target.exists():
                missing.append((name, raw))

    print(f"检查了 {checked} 处文档间链接（跳过外链/锚点/占位符 {skipped} 处）\n")
    if missing:
        print(f"!! {len(missing)} 处指向不存在的路径：")
        for doc, c in missing:
            print(f"   {doc}  →  {c}")
        return 1
    print("全部存在")
    return 0


if __name__ == "__main__":
    sys.exit(main())
