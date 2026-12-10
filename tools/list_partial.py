"""列出 09 文档里所有「部分实现」条目及其缺口描述，便于逐条核对是否过时。

表里写着旧缺口、实际已经补上，读的人就会以为没做 —— 和 test37 的能力位、
test40 的假 CI 检查同源：**名字（或描述）和实际对不上**。
"""
import pathlib
import re

DOC = pathlib.Path("docs/analysis/09-功能覆盖对照.md")
ROW = re.compile(r"^\|(.+?)\|(.+?)\|(.*)\|$")


def main() -> None:
    rows = []
    for i, line in enumerate(DOC.read_text(encoding="utf-8").splitlines(), 1):
        m = ROW.match(line.strip())
        if not m:
            continue
        name, status = m.group(1).strip(), m.group(2).strip()
        if "部分实现" not in status:
            continue
        rows.append((i, name, status))

    print(f"共 {len(rows)} 条「部分实现」\n")
    for i, name, status in rows:
        print(f"{i:>4}  {name}")
        print(f"      {status}")


if __name__ == "__main__":
    main()
