"""查"网络输入能撑大的集合" —— 无上限的 HashMap / Vec 就是内存耗尽。

上一轮在 `frag::Reassembler::slots` 上找到一处（无上限，每个槽约 437 KB）。
这里系统扫一遍：找出**由网络输入驱动、且没有上限/淘汰**的集合。
"""
import pathlib
import re

# 关注这些 crate：它们的输入来自网络或外部
DIRS = ["crates/cast/src", "crates/app/src"]

INSERT = re.compile(r"(\w+)\.(insert|entry|push|extend)\s*[\(<]")
FIELD = re.compile(r"^\s*(?:pub(?:\(crate\))?\s+)?(\w+)\s*:\s*(?:HashMap|BTreeMap|Vec|HashSet|VecDeque)<")

# 淘汰/上限的迹象
LIMIT = re.compile(r"MAX_\w+|\.len\(\)\s*>=|\.len\(\)\s*>|retain|prune|expire|TTL|evict|cap\b")

rows = []
for d in DIRS:
    for p in pathlib.Path(d).rglob("*.rs"):
        text = p.read_text(encoding="utf-8", errors="replace")
        cut = text.find("#[cfg(test)]")
        head = text[:cut] if cut > 0 else text
        lines = head.splitlines()
        # 这一文件里出现过哪些集合字段
        fields = {}
        for i, line in enumerate(lines, 1):
            m = FIELD.match(line)
            if m:
                kind = re.search(r":\s*(HashMap|BTreeMap|Vec|HashSet|VecDeque)", line).group(1)
                fields[m.group(1)] = (i, kind)
        if not fields:
            continue
        # 该文件里有没有任何上限迹象
        has_limit = any(LIMIT.search(l) for l in lines)
        for name, (ln, kind) in fields.items():
            # 找该集合的插入点
            ins = [(i, l.strip()) for i, l in enumerate(lines, 1)
                   if re.search(rf"self\.{name}\.(insert|entry|push|extend)", l)]
            if not ins:
                continue
            rows.append((p, name, kind, ln, ins[0][0], has_limit))

print(f"{'文件':44s} {'集合':16s} {'类型':10s} 上限迹象")
for p, name, kind, decl, ins, has_limit in rows:
    flag = "有" if has_limit else "**无**"
    print(f"{p.as_posix():44s} {name:16s} {kind:10s} {flag}")
print()
no_limit = [r for r in rows if not r[5]]
print(f"共 {len(rows)} 个由代码插入的集合，其中 {len(no_limit)} 个所在文件**没有任何上限迹象**：")
for p, name, kind, decl, ins, _ in no_limit:
    print(f"  {p.as_posix()}:{decl}  {name}: {kind}  （首次插入在第 {ins} 行）")
