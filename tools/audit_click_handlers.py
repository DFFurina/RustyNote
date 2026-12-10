"""找 UI 里「点了按钮但什么都不做」的地方。

`audit_dispatch.py` 证明 `UiAction` 84 个变体全部被处理 —— 那是**出口**侧。
这里是**入口**侧：`if ...clicked() { ... }` 的块里如果只有 `{}` 或什么都不推，
按钮就是死的。

误报防护：`widgets::` 里有些控件返回 bool 只是为了**状态**（比如 toggle 已经把值
写进了 `&mut` 变量），不需要推 action。所以这里只报**完全空**的块与
**只含注释**的块，并把上下文打出来供人工判断。
"""
import pathlib
import re

UI = pathlib.Path("crates/ui/src")

CLICK = re.compile(r"if\s+[^;{]*?\.clicked\(\)\s*\{", re.S)

files = sorted(UI.rglob("*.rs"))
hits = []

for p in files:
    text = p.read_text(encoding="utf-8", errors="replace")
    for m in CLICK.finditer(text):
        # 取该 if 的块体（大括号配平）
        j = m.end() - 1
        depth = 0
        for k in range(j, len(text)):
            if text[k] == "{":
                depth += 1
            elif text[k] == "}":
                depth -= 1
                if depth == 0:
                    body = text[j + 1 : k]
                    line = text[: m.start()].count("\n") + 1
                    # 去掉注释与空白
                    stripped = re.sub(r"//[^\n]*", "", body).strip()
                    if not stripped:
                        hits.append((p, line, "完全空块", body.strip()[:80]))
                    else:
                        hits.append((p, line, "有内容", stripped[:80].replace("\n", " ⏎ ")))
                    break

print(f"扫了 {len(files)} 个 UI 文件，找到 {len(hits)} 处 `.clicked()`\n")
empty = [h for h in hits if h[2] == "完全空块"]
print(f"=== 完全空块：{len(empty)} 处（这才可疑） ===")
for p, line, kind, body in empty:
    print(f"  {p.as_posix().replace('crates/ui/src/', '')}:{line}   {body!r}")

print(f"\n=== 有内容的 {len(hits) - len(empty)} 处（只看有没有推 action） ===")
nopush = []
for p, line, kind, body in hits:
    if kind == "完全空块":
        continue
    if "out.push" not in body and "UiAction" not in body:
        nopush.append((p, line, body))
for p, line, body in nopush:
    print(f"  {p.as_posix().replace('crates/ui/src/', '')}:{line}   {body[:70]}")
if not nopush:
    print("  （全部至少推了一个 action 或直接改了状态）")
