# 定位并修补被 GBK 往返破坏的 UTF-8 序列（形如 E3 80 3F，即原字符末字节被替换成 '?'）
import sys

sys.stdout.reconfigure(encoding='utf-8')

path = sys.argv[1]
d = open(path, 'rb').read()

# 逐个字节扫描，找出不合法的 UTF-8 起始位置及上下文
bad = []
i = 0
n = len(d)
while i < n:
    b = d[i]
    if b < 0x80:
        i += 1
        continue
    # 期望的多字节长度
    if 0xC2 <= b <= 0xDF:
        need = 2
    elif 0xE0 <= b <= 0xEF:
        need = 3
    elif 0xF0 <= b <= 0xF4:
        need = 4
    else:
        bad.append((i, 'invalid lead byte'))
        i += 1
        continue
    seq = d[i:i + need]
    ok = len(seq) == need and all(0x80 <= x <= 0xBF for x in seq[1:])
    if not ok:
        bad.append((i, f'broken seq {seq.hex()}'))
        # 跳到该序列的末尾之后
        j = i + 1
        while j < n and j < i + need and (d[j] == 0x3F or 0x80 <= d[j] <= 0xBF or d[j] < 0x80):
            if d[j] == 0x3F or 0x80 <= d[j] <= 0xBF:
                j += 1
            else:
                break
        i = max(j, i + 1)
    else:
        i += need

print(f'total broken sequences: {len(bad)}')
for off, why in bad:
    s = max(0, off - 40)
    e = min(n, off + 40)
    ctx = d[s:e].decode('utf-8', 'replace')
    print(f'  @{off} {why}')
    print(f'      ctx: {ctx!r}')
    print(f'      hex: {d[s:e].hex()}')
