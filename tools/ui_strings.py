# 从 #US 字符串堆里筛出“像 UI/功能名”的字符串，用于功能清单
import json, sys, re

path = sys.argv[1]
d = json.load(open(path, encoding='utf-8'))
strs = d.get('strings', [])
print("total literals:", len(strs))

def interesting(s):
    if not s or len(s) < 2:
        return False
    # 去掉纯 path/url/格式串
    if s.startswith(('http', 'C:\\', '\\\\', '%', '{')) and len(s) > 8:
        return False
    if re.fullmatch(r'[\x00-\x1f]+', s):
        return False
    # 含汉字 → UI 文案
    if re.search(r'[\u4e00-\u9fff]', s):
        return True
    return False

zh = [s for s in strs if interesting(s)]
# 去重保序
seen = set()
uniq = []
for s in zh:
    if s in seen:
        continue
    seen.add(s)
    uniq.append(s)
print("zh literals:", len(uniq))
out = sys.argv[2] if len(sys.argv) > 2 else None
if out:
    with open(out, 'w', encoding='utf-8') as f:
        f.write("\n".join(uniq))
    print("written", out)
else:
    for s in uniq[:400]:
        print(s)
