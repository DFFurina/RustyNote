"""按 09 文档的表格行自动统计各段落的「已实现 / 部分实现 / 未实现」。

手算不可靠：我上次改 §7 时把 17 行算成了 14 项。这个脚本直接数行。
段落边界按 `##`/`###` 标题切，并且**在遇到 `---` 或「小计」行时收束**——
早先的版本不设边界，把整段之后的表格全算进来了（`5.5` 竟报 67 项）。
"""
import pathlib
import re

DOC = pathlib.Path("docs/analysis/09-功能覆盖对照.md")
ROW = re.compile(r"^\|(.+?)\|(.+?)\|(.*)\|$")
H2 = re.compile(r"^#{2,3} (.+)$")


def classify(status: str) -> str | None:
    s = status.replace("*", "")
    if "已实现" in s:
        return "done"
    if "部分实现" in s:
        return "part"
    if "未实现" in s or "未接线" in s or "不可达" in s:
        return "todo"
    return None


def main() -> None:
    cur: str | None = None
    counts: dict[str, list[int]] = {}
    order: list[str] = []

    for line in DOC.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        m = H2.match(stripped)
        if m:
            cur = m.group(1).strip()
            counts.setdefault(cur, [0, 0, 0])
            order.append(cur)
            continue
        # 收束：分隔线 / 小计行结束当前段
        if stripped in ("---", "***") or (stripped.startswith("**") and "小计" in stripped):
            cur = None
            continue
        if cur is None:
            continue
        r = ROW.match(stripped)
        if not r:
            continue
        kind = classify(r.group(2))
        if kind is None:
            continue
        counts[cur][{"done": 0, "part": 1, "todo": 2}[kind]] += 1

    print(f"{'段落':34s} {'项数':>4s} {'已实现':>6s} {'部分':>5s} {'未实现':>6s}")
    td = tp = tt = 0
    for name in order:
        d, p, t = counts[name]
        if d + p + t == 0:
            continue
        print(f"{name[:34]:34s} {d + p + t:>4d} {d:>6d} {p:>5d} {t:>6d}")
        td += d
        tp += p
        tt += t
    print(f"{'== 合计':34s} {td + tp + tt:>4d} {td:>6d} {tp:>5d} {tt:>6d}")


if __name__ == "__main__":
    main()
