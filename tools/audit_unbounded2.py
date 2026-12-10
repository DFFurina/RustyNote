"""重扫"网络输入能撑大的集合"，这次**把函数局部集合也纳入**。

上一版的盲区：`audit_unbounded.py` 只匹配结构体字段（`^\\s*(\\w+)\\s*:\\s*(HashMap|Vec|...)`），
于是 `media_loop` 里的 `reasm` / `decs`（局部变量）被漏掉 —— 直到 test78 才被读代码发现。

这一版连带扫 `let mut x: HashMap<...> = HashMap::new();` 这种**局部**声明。
判定仍保守：只报"该集合的插入点附近没有任何上限检查"的候选，供人工核。
"""
import pathlib
import re

# 结构体字段：    name: HashMap<  /  Vec<
FIELD = re.compile(r"^\s*(?:pub(?:\(crate\))?\s+)?(\w+)\s*:\s*(HashMap|BTreeMap|Vec|HashSet|VecDeque)<")
# 局部 let：      let mut name: HashMap<  = HashMap::new();
LOCAL = re.compile(r"\blet\s+(?:mut\s+)?(\w+)\s*:\s*(HashMap|BTreeMap|Vec|HashSet|VecDeque)<")

DIRS = ["crates/cast/src", "crates/app/src", "crates/ui/src", "crates/render/src", "crates/scene/src"]

rows = []
for d in DIRS:
    for p in sorted(pathlib.Path(d).rglob("*.rs")):
        text = p.read_text(encoding="utf-8", errors="replace")
        cut = text.find("#[cfg(test)]")
        head = text[:cut] if cut > 0 else text
        lines = head.splitlines()
        decls = {}
        for i, line in enumerate(lines, 1):
            m = FIELD.match(line) or LOCAL.search(line)
            if m:
                decls.setdefault(m.group(1), (i, m.group(2), "字段" if FIELD.match(line) else "局部"))
        for name, (ln, kind, where) in decls.items():
            ins = [i for i, l in enumerate(lines, 1)
                   if re.search(rf"\b{name}\.(insert|entry|push|extend)\b", l)]
            if not ins:
                continue
            # 该集合**自己**附近有没有上限检查（前后 40 行内出现 MAX_ / len() >= / retain / clear）
            lo, hi = max(0, ins[0] - 40), min(len(lines), ins[0] + 40)
            near = lines[lo:hi]
            guard = any(re.search(rf"MAX_\w+|\.len\(\)\s*>=|retain|\.clear\(\)|prune|expire", l) for l in near)
            rows.append((p, name, kind, where, ln, ins[0], guard))

print(f"共 {len(rows)} 个由代码插入的集合\n")
bad = [r for r in rows if not r[6]]
print(f"=== 插入点附近**没有**上限迹象的 {len(bad)} 个（人工核）===")
for p, name, kind, where, decl, ins, _ in bad:
    print(f"  {p.as_posix():40s} {name:12s} {kind:10s} 声明@{decl} 插入@{ins}  [{where}]")
if not bad:
    print("  （无）")

print(f"\n=== 有上限迹象的 {len(rows) - len(bad)} 个 ===")
for p, name, kind, where, decl, ins, _ in rows:
    if r := None:
        pass
for r in [x for x in rows if x[6]]:
    p, name, kind, where, decl, ins, _ = r
    print(f"  {p.as_posix():40s} {name:12s} {kind:10s} [{where}]")
