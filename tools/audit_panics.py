"""查**生产路径**里的 `unwrap` / `expect` —— 它们会 panic，而 panic 直接打断"流畅"。

clippy 的 `-D warnings` 默认**不报** `unwrap_used`（那属 pedantic），所以这类地方
不会被现有门禁拦住。

排除：
* `#[cfg(test)]` 之后的部分（测试里 unwrap 是正常的）
* `crates/*/tests/` 与 `benches/`（集成测试同理）
* 形如 `.unwrap_or(...)` / `.unwrap_or_else(...)` / `.unwrap_or_default()`（不是 panic 点）

输出按「是否在 `#[cfg(test)]` 之前」分列，**只看前者**。
"""
import pathlib
import re

PANIC = re.compile(r"\.(unwrap|expect)\s*\(")
SAFE = re.compile(r"\.unwrap_or(_else|_default)?\s*\(")


def scan(p: pathlib.Path) -> list[tuple[int, str]]:
    text = p.read_text(encoding="utf-8", errors="replace")
    # 测试区起点
    cut = text.find("#[cfg(test)]")
    head = text[:cut] if cut > 0 else text
    out = []
    for i, line in enumerate(head.splitlines(), 1):
        if SAFE.search(line):
            continue
        if PANIC.search(line):
            out.append((i, line.strip()))
    return out


files = [p for p in pathlib.Path("crates").rglob("*.rs")
         if "/tests/" not in p.as_posix() and p.name != "build.rs"]

rows = []
for p in files:
    for line_no, line in scan(p):
        rows.append((p, line_no, line))

print(f"扫了 {len(files)} 个生产源文件，`#[cfg(test)]` 之前共 {len(rows)} 处 unwrap/expect\n")
by_crate: dict[str, int] = {}
for p, _, _ in rows:
    crate = p.as_posix().split("/")[1]
    by_crate[crate] = by_crate.get(crate, 0) + 1
print("按 crate 分布：")
for k, v in sorted(by_crate.items(), key=lambda x: -x[1]):
    print(f"  {k:14s} {v}")

print("\n=== 明细（前 40 条） ===")
for p, line_no, line in rows[:40]:
    print(f"  {p.as_posix():44s}:{line_no:<5d} {line[:78]}")
if len(rows) > 40:
    print(f"  … 还有 {len(rows) - 40} 条")
