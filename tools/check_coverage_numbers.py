"""检查 README 与 09 里的覆盖率数字，是否与 recount_coverage.py 的权威输出一致。

起因：同一个数字在两处不一致（README 写 51/18/118，`09` 写 54/15/118，脚本是 54/15/118）。
这类"两处说同一件事、数字不同"的漂移，`verify_coverage.py` 抓不到 —— 它检查的是
「文档提到某功能但代码里没有」的反证关键词。

用法：python tools/check_coverage_numbers.py   # 不一致时退出码 1
"""
import pathlib
import re
import subprocess
import sys

# 1) 取权威数字：跑 recount_coverage.py，解析合计行
out = subprocess.run(
    [sys.executable, "tools/recount_coverage.py"],
    capture_output=True, text=True, encoding="utf-8", errors="replace",
)
res = None
for line in out.stdout.splitlines():
    if "合计" in line:
        nums = re.findall(r"\d+", line)
        if len(nums) >= 4:
            res = tuple(int(x) for x in nums[-4:])  # 总 / 已实现 / 部分 / 未实现
            break
if res is None:
    print("!! 解析不出 recount_coverage.py 的合计行")
    # 用 ascii 化输出：直印可能在 GBK 控制台撞 UnicodeEncodeError，
    # 那样"出错时脚本自己崩"，反而看不到原因。
    print(out.stdout[-800:].encode("ascii", "replace").decode("ascii"))
    sys.exit(1)

total, done, part, todo = res
print(f"权威数字（recount_coverage.py）：总 {total} · 已实现 {done} · 部分 {part} · 未实现 {todo}")

# 2) 文档里应出现的形态
DOCS = {
    "README.md": [
        rf"{done} 已实现 / {part} 部分 / {todo} 未实现",
    ],
    "docs/analysis/09-功能覆盖对照.md": [
        rf"\|\s*\*\*合计\*\*\s*\|\s*\*\*{total}\*\*\s*\|\s*\*\*{done}\*\*\s*\|\s*\*\*{part}\*\*\s*\|\s*\*\*{todo}\*\*",
        rf"{done} / {total} ≈ {round(done * 100 / total)}%",
    ],
}

bad = 0
for path, pats in DOCS.items():
    p = pathlib.Path(path)
    if not p.exists():
        print(f"!! 缺文件 {path}")
        bad += 1
        continue
    text = p.read_text(encoding="utf-8")
    for pat in pats:
        if not re.search(pat, text):
            print(f"!! {path}：没找到与权威数字一致的写法 {pat}")
            bad += 1

# 3) 顺带报出文档里"看起来是覆盖率数字但和权威不一致"的写法（先查最常见的错法）
STALE = re.compile(r"\*\*(\d+) 已实现 / (\d+) 部分 / (\d+) 未实现")
for path in ("README.md", "docs/analysis/09-功能覆盖对照.md"):
    p = pathlib.Path(path)
    if not p.exists():
        continue
    for m in STALE.finditer(p.read_text(encoding="utf-8")):
        got = (int(m.group(1)), int(m.group(2)), int(m.group(3)))
        if got != (done, part, todo):
            line = p.read_text(encoding="utf-8")[: m.start()].count("\n") + 1
            print(f"!! {path}:{line} 写的是 {got}，权威是 {(done, part, todo)}")
            bad += 1

if bad:
    print(f"\n!! 有 {bad} 处不一致 —— 数字只能由 tools/recount_coverage.py 给出")
    sys.exit(1)
print("\n数字一致 ✓")
