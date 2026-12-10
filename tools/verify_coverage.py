"""反证 09 文档里判「未实现」的关键词，报出**可能已经过时**的条目。

09 文档对每条「未实现」都配了**可复核的关键词**（§14 反证表）。它的口径是
「三层齐全才算已实现」（L1 有 + L2 有真影响 + L3 有界面入口），所以
「关键词从 0 命中变成有命中」不**证明**已经实现——但**足以说明该重核**。
文档就是在这里过时的：几年前判未实现，后来有人把线接上了，句子却没人改。

用法：
    python tools/verify_coverage.py            # 只报疑似的（默认）
    python tools/verify_coverage.py --all      # 连还确认为未实现的一起列

只搜 `crates/`：文档自己也在讲这些关键词，搜全仓会自己命中自己。
"""
import pathlib
import re
import subprocess
import sys

DOC = pathlib.Path("docs/analysis/09-功能覆盖对照.md")
CODE_DIR = "crates"

# 已知会误命中的词：它们在别处有**正当用途**，命中不等于那个功能做了。
#
# §14 用的是**裸关键词**（宽泛、好复核），所以必然有这类词。与其让脚本每次
# 都报同样的假阳性（报了三次就没人看报告了），不如把解释记在这里。
KNOWN_FALSE_POSITIVE = {
    "pinyin": "命中的是 `BackgroundStyle::PinyinFourLine`（拼音四线格，一种页面背景样式），不是「拼音卡」工具",
}

# 反证表的一行：| `key` / `key2` | 0 | 结论 |
ROW = re.compile(r"^\|\s*(.+?)\s*\|\s*(.*?)\s*\|\s*(.*?)\s*\|$")


def parse_backtable(text: str):
    """取出 §14 反证表里「命中为 0」的那些关键词。"""
    for line in text.splitlines():
        m = ROW.match(line.strip())
        if not m:
            continue
        keys, hits, _concl = m.group(1), m.group(2), m.group(3)
        # 只看「命中」列是**纯 0** 的行。
        #
        # 早先这里写的是 `if "0" not in hits`，结果把「命中=有（`scene.rs:1111/1303`）」
        # 也算进来了——因为那串行号里含字符 `0`。文档本来就为这些行写了说明
        # （「只有模型字段与渲染分支」），它们不是过时，是我们已经核过的。
        if hits.strip().strip("*").strip() != "0":
            continue
        if "`" not in keys:
            continue
        # `chart` / `Chart` → chart, Chart
        words = [w.strip() for w in keys.split("/")]
        words = [w.strip("`").strip() for w in words]
        words = [w for w in words if w and not w.startswith("ENO") and w.isascii()]
        if words:
            yield words


def count(word: str) -> int:
    """统计 `crates/` 下该关键词命中的 **Rust 文件数**。

    不用 ripgrep：这台机器没有 rg，而且这个脚本要在任意环境跑得起来。
    目标目录是几百个 `.rs`，纯 Python 遍历够快。
    """
    needle = word.lower()
    n = 0
    for f in pathlib.Path(CODE_DIR).rglob("*.rs"):
        try:
            if needle in f.read_text(encoding="utf-8", errors="replace").lower():
                n += 1
        except OSError:
            continue
    return n


def main() -> int:
    show_all = "--all" in sys.argv
    text = DOC.read_text(encoding="utf-8")
    stale, still = [], []
    for words in parse_backtable(text):
        files = sum(max(0, count(w)) for w in words)
        if files == 0:
            still.append(" / ".join(words))
        else:
            stale.append((" / ".join(words), files))

    print(f"反证关键词：{len(stale) + len(still)} 组")
    if stale:
        print(f"\n!! 疑似过时（关键词已从 0 命中变成有命中，文档该重核）：{len(stale)} 组")
        for k, n in stale:
            note = KNOWN_FALSE_POSITIVE.get(k)
            print(f"   {k:34s} 命中 {n} 个文件")
            if note:
                # 用纯 ASCII 前缀：Windows 控制台在 cp936 下打不出箭头符号
                print(f"      known-false-positive: {note}")
    if show_all and still:
        print(f"\n仍为 0 命中（未实现看起来成立）：{len(still)} 组")
        for k in still:
            print(f"   {k}")
    # 只有**没有解释**的疑似过时才值得报错退出
    unexplained = [k for k, _ in stale if k not in KNOWN_FALSE_POSITIVE]
    if not unexplained:
        print("\n没有需要重核的条目。")
    return 1 if unexplained else 0


if __name__ == "__main__":
    raise SystemExit(main())
