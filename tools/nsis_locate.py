# 定位 NSIS 结构：sig 位置、DEADBEEF 头、首头偏移
import re, sys, struct

path = sys.argv[1]
data = open(path, "rb").read()
print("size", len(data))

for pat in [b"Nullsoft", b"\xef\xbe\xad\xde", b"\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00"]:
    offs = [m.start() for m in re.finditer(re.escape(pat), data)]
    print(pat, "count", len(offs), offs[:20])

# NSIS 首头签名位于文件末尾附近：0xDEADBEEF + "NullsoftInst"
idx = data.rfind(b"\xef\xbe\xad\xdeNullsoft")
print("last DEADBEEF+Nullsoft at", idx)
if idx >= 0:
    fh = idx - 0x0C
    print("firstheader offset (estimate):", fh)
    print("bytes:", data[fh:fh + 32].hex())
    t = struct.unpack_from("<I", data, fh)[0]
    print("firstheader uint32 @fh:", t, hex(t))
    found = False
    for cand in range(idx - 0x40, idx + 4):
        if 0 < cand < len(data):
            val = struct.unpack_from("<i", data, cand)[0]
            if val == cand:
                print("self-pointer @", cand, "== value", val, "  => NSIS 首头")
                found = True
    if not found:
        print("no self-pointer in range")
