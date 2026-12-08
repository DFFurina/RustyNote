# 大文件签名扫描：一次 read 整块 bytes，用 bytes.find，避免 str 转换开销
import sys, re

path = sys.argv[1]
pats = [p.encode() for p in sys.argv[2:]]
step = 32 * 1024 * 1024
found = {}
overlap = 64
with open(path, "rb") as f:
    off = 0
    prev = b""
    while True:
        buf = f.read(step)
        if not buf:
            break
        data = prev + buf
        base = off - len(prev)
        for p in pats:
            if p in found:
                continue
            i = data.find(p)
            if i >= 0:
                found[p] = base + i
        prev = data[-overlap:]
        off += len(buf)
for p in pats:
    print(f"{p.decode(errors='replace'):40s} {found.get(p, 'NOT FOUND')}")
