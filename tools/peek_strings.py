import json, sys, io
sys.stdout.reconfigure(encoding='utf-8')
d = json.load(open('analysis/easinote_main.json', encoding='utf-8'))
strs = [s for s in d['strings'] if any('\u4e00' <= c <= '\u9fff' for c in s)]
seen = set(); uniq = []
for s in strs:
    if s in seen: continue
    seen.add(s); uniq.append(s)
print("zh count:", len(uniq))
# 只打印短的、像 UI 文案的
short = [s for s in uniq if 2 <= len(s) <= 16 and not s.startswith(('{', '%', 'http'))]
print("short:", len(short))
for i, s in enumerate(short[:300]):
    print(repr(s))
