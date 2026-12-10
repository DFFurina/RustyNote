"""从反编译产物里抽出内容 XML 的 schema 骨架。

`07` 把「内容 XML 的 schema」列为最后一条未确定，理由是「需要真实课件样本」。
但 `Cvte.Paint.Framework` / `Cvte.Storage` 里的 `[SaveInfoContract]` / `[SaveInfoMember]`
标注**带名字与中文描述**，schema 骨架可以完整推出。

输出：各契约类的成员清单（名字 / 是否必需 / 描述 / C# 类型）。
"""
import pathlib
import re
from collections import OrderedDict

SRC = [
    pathlib.Path("decompiled/asm/Cvte.Paint.Framework/Cvte.Paint.Framework.decompiled.cs"),
]

# 也把其它产物一起扫（契约类可能分散）
for p in pathlib.Path("decompiled").rglob("*.cs"):
    if p not in SRC:
        SRC.append(p)


def scan(path: pathlib.Path) -> dict[str, list[tuple[str, str, str]]]:
    """返回 {契约类名: [(成员名, 是否必需, 描述)]}"""
    out: dict[str, list[tuple[str, str, str]]] = OrderedDict()
    text = path.read_text(encoding="utf-8", errors="replace")
    # 实际形态：`[SaveInfoContract("Board")]` + 换行 + `public class BoardSaveInfo`
    # 第一版漏了 `public`，于是一个契约类都没抽到。
    for m in re.finditer(
        r'\[SaveInfoContract\("([^"]+)"\)\]\s*(?:\[[^\]]*\]\s*)*(?:public\s+|internal\s+)?class\s+(\w+)',
        text,
    ):
        contract, cls = m.group(1), m.group(2)
        # 取该类到下一个 [SaveInfoContract 或文件末尾
        rest = text[m.end():]
        nxt = rest.find("[SaveInfoContract(")
        body = rest[:nxt] if nxt > 0 else rest
        members = []
        for mm in re.finditer(
            r'\[SaveInfoMember\("([^"]+)"([^\]]*)\]\s*(?:\[[^\]]*\]\s*)*public\s+([\w<>.\[\]? ]+?)\s+(\w+)',
            body,
        ):
            name, attrs, typ, prop = mm.group(1), mm.group(2), mm.group(3), mm.group(4)
            req = "必需" if "IsRequired = true" in attrs or "true" in attrs.split(",")[1:2].__str__().lower() and "false" not in attrs.lower() else ""
            desc = re.search(r'Description\s*=\s*"([^"]*)"', attrs)
            members.append((f"{name} ({prop})", req, desc.group(1) if desc else ""))
        if members:
            out[f'{cls}  →  XML 节点 "{contract}"'] = members
    return out


allc: dict[str, list[tuple[str, str, str]]] = OrderedDict()
for p in SRC:
    try:
        for k, v in scan(p).items():
            if k not in allc:
                allc[k] = v
    except OSError:
        continue

if not allc:
    raise SystemExit("没抽到契约类")

print(f"抽到 {len(allc)} 个契约类\n")
for cls, members in allc.items():
    print(f"=== {cls}  ({len(members)} 个成员) ===")
    for name, req, desc in members[:24]:
        print(f"   {name:34s} {req:4s} {desc}")
    if len(members) > 24:
        print(f"   … 还有 {len(members) - 24} 个")
    print()
