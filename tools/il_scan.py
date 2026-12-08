# 方法 IL 扫描：解析 ldc.i4 / ldstr / 字段存储，用于还原常量与枚举值
# 复用 asm_meta 的元数据解析，直接返回内存中的句柄
import struct, sys, os, json
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import importlib.util
spec = importlib.util.spec_from_file_location("am", os.path.join(os.path.dirname(os.path.abspath(__file__)), "asm_meta.py"))
am = importlib.util.module_from_spec(spec)
# 阻止其 __main__ 分支
spec.loader.exec_module(am)

# 带句柄的解析（复制 asm_meta.parse 的核心，返回额外句柄）
def parse_full(path):
    data = open(path, 'rb').read()
    pe = struct.unpack_from('<I', data, 0x3C)[0]
    coff = pe + 4
    nsec, = struct.unpack_from('<H', data, coff + 2)
    optsz, = struct.unpack_from('<H', data, coff + 16)
    opt = coff + 20
    magic, = struct.unpack_from('<H', data, opt)
    pe32plus = (magic == 0x20b)
    ddir = opt + (0x70 if pe32plus else 0x60)
    sections = []
    sof = opt + optsz
    for i in range(nsec):
        o = sof + i * 40
        name = data[o:o+8].rstrip(b'\x00').decode('latin1')
        vsize, va, rawsize, rawptr = struct.unpack_from('<IIII', data, o + 8)
        sections.append((name, va, vsize, rawptr, rawsize))
    def rva2off(rva):
        for (n, va, vs, rp, rs) in sections:
            if va <= rva < va + max(vs, rs):
                return rp + (rva - va)
        return None
    cli_rva, cli_size = struct.unpack_from('<II', data, ddir + 14 * 8)
    cli_off = rva2off(cli_rva)
    md_rva, md_size = struct.unpack_from('<II', data, cli_off + 8)
    md_off = rva2off(md_rva)
    ver_len, = struct.unpack_from('<I', data, md_off + 12)
    p = md_off + 16 + ver_len + 2
    nstreams, = struct.unpack_from('<H', data, p); p += 2
    streams = {}
    for i in range(nstreams):
        off, size = struct.unpack_from('<II', data, p); p += 8
        nm = data[p:data.find(b'\x00', p)].decode('latin1')
        p += (len(nm) + 1 + 3) & ~3
        streams[nm] = (md_off + off, size)
    return data, streams, rva2off

def str_at(data, streams, idx):
    so, ss = streams['#Strings']
    sa = data[so:so + ss]
    e = sa.find(b'\x00', idx)
    return sa[idx:e].decode('utf-8', 'replace')

def blob_at(data, streams, idx):
    bo, bs = streams['#Blob']
    bb = data[bo:bo + bs]
    b0 = bb[idx]
    if b0 & 0x80 == 0:
        ln, hdr = b0, 1
    elif b0 & 0xC0 == 0x80:
        ln, hdr = ((b0 & 0x3F) << 8) | bb[idx + 1], 2
    else:
        ln, hdr = ((b0 & 0x1F) << 24) | (bb[idx + 1] << 16) | (bb[idx + 2] << 8) | bb[idx + 3], 4
    return bb[idx + hdr: idx + hdr + ln]

def read_compressed(bb, i):
    b0 = bb[i]
    if b0 & 0x80 == 0:
        return b0, i + 1
    if b0 & 0xC0 == 0x80:
        return ((b0 & 0x3F) << 8) | bb[i + 1], i + 2
    return ((b0 & 0x1F) << 24) | (bb[i + 1] << 16) | (bb[i + 2] << 8) | bb[i + 3], i + 4

def main(path):
    data, streams, rva2off = parse_full(path)
    to, ts = streams.get('#~', streams.get('#-'))
    i = to
    i += 4 + 2
    heapsizes = data[i]; i += 2
    valid, = struct.unpack_from('<Q', data, i); i += 8
    i += 8
    counts = {}
    present = []
    for t in range(64):
        if valid & (1 << t):
            n, = struct.unpack_from('<I', data, i); i += 4
            counts[t] = n; present.append(t)
    # MethodDef 行：RVA(4) ImplFlags(2) Flags(2) Name(str) Sig(blob)
    strsz = 4 if heapsizes & 1 else 2
    blobsz = 4 if heapsizes & 4 else 2
    def tisz(t):
        return 4 if counts.get(t, 0) >= 65536 else 2
    # 按出现顺序累积偏移
    rowsz = {}
    from asm_meta import parse as _p
    out = _p(path)
    # 手工定位 MethodDef 表起始
    # 重新遍历，累加每张已知表的行长度
    off = i
    table_off = {}
    for t in present:
        table_off[t] = off
        n = counts[t]
        sz = guess_row_size(t, data, streams, heapsizes, counts, off, n)
        off += n * sz
    md_off_tbl = table_off.get(6)
    if md_off_tbl is None:
        print("no MethodDef"); return
    msz = guess_row_size(6, data, streams, heapsizes, counts, md_off_tbl, counts[6])
    results = []
    for k in range(counts[6]):
        o = md_off_tbl + k * msz
        rva, = struct.unpack_from('<I', data, o)
        nameidx, = struct.unpack_from('<I', data, o + 8) if strsz == 4 else struct.unpack_from('<H', data, o + 8)
        name = str_at(data, streams, nameidx)
        if rva == 0:
            continue
        il = read_il(data, rva2off, rva)
        if il is None:
            continue
        lits = scan_il(il, data, streams)
        if lits:
            results.append({'method': name, 'literals': lits})
    return results

def guess_row_size(t, data, streams, heapsizes, counts, tbl_off, n):
    # 通过相邻表偏移差反推不可行；改用保守的已知布局表
    strsz = 4 if heapsizes & 1 else 2
    blobsz = 4 if heapsizes & 4 else 2
    def ti(t2):
        return 4 if counts.get(t2, 0) >= 65536 else 2
    def ci(tables, bits):
        mx = max([counts.get(x, 0) for x in tables] or [0])
        return 4 if mx >= (1 << (16 - bits)) else 2
    TDR = ci([2, 1, 27], 2)
    HC = ci([6, 4, 1, 2, 8, 9, 10, 0, 14, 23, 20, 17, 26, 27, 32, 35, 38, 39, 40, 42, 44, 43], 5)
    HFM = ci([4, 8], 1)
    HDS = ci([2, 6, 32], 2)
    MRP = ci([2, 1, 26, 6, 27], 3)
    HS = ci([20, 23], 1)
    MDOR = ci([6, 10], 1)
    MF = ci([4, 6], 1)
    IMPL = ci([38, 35, 39], 2)
    CAT = ci([6, 10], 3)
    RS = ci([0, 26, 35, 1], 2)
    TOMD = ci([2, 6], 1)
    L = {
        0x00: [2, strsz, 2, 2, 2], 0x01: [RS, strsz, strsz],
        0x02: [4, strsz, strsz, TDR, ti(4), ti(6)], 0x03: [], 0x04: [2, strsz, blobsz],
        0x05: [], 0x06: [4, 2, 2, strsz, blobsz, ti(8)], 0x07: [], 0x08: [2, 2, strsz],
        0x09: [TDR, TDR], 0x0A: [MRP, strsz, blobsz], 0x0B: [TDR, HC, blobsz],
        0x0C: [HC, CAT, blobsz], 0x0D: [HFM, blobsz], 0x0E: [2, HDS, blobsz],
        0x0F: [2, 4, ti(2)], 0x10: [4, ti(4)], 0x11: [blobsz],
        0x12: [ti(2), ti(20)], 0x13: [], 0x14: [2, strsz, TDR],
        0x15: [ti(2), ti(23)], 0x16: [], 0x17: [2, strsz, blobsz],
        0x18: [2, ti(6), HS], 0x19: [TDR, MDOR, MDOR], 0x1A: [strsz],
        0x1B: [blobsz], 0x1C: [2, MF, strsz, ti(0x1A)], 0x1D: [4, ti(4)],
        0x20: [4, 2, 2, 2, 2, 4, blobsz, strsz, strsz], 0x21: [], 0x22: [],
        0x23: [2, 2, 2, 2, 4, blobsz, strsz, strsz, blobsz], 0x24: [], 0x25: [], 0x26: [],
        0x27: [4, strsz, blobsz], 0x28: [strsz, strsz, IMPL],
        0x29: [4, 4, strsz, IMPL], 0x2A: [ti(2), ti(2)],
        0x2B: [2, 2, TOMD, strsz], 0x2C: [MDOR, blobsz], 0x2D: [ti(0x2B), TDR],
    }
    return sum(L.get(t, []))

def read_il(data, rva2off, rva):
    o = rva2off(rva)
    if o is None:
        return None
    b0 = data[o]
    if b0 & 0x03 == 0x02:  # tiny
        size = b0 >> 2
        return data[o + 1:o + 1 + size]
    if b0 & 0x03 == 0x03:  # fat
        flags, = struct.unpack_from('<H', data, o)
        hdrsize = (flags >> 12) * 4
        codesize, = struct.unpack_from('<I', data, o + 4)
        return data[o + hdrsize:o + hdrsize + codesize]
    return None

def read_ush(data, streams, off):
    uo, us = streams['#US']
    ub = data[uo:uo + us]
    ln, i = read_compressed(ub, off)
    blob = ub[i:i + ln]
    if len(blob) <= 1:
        return ''
    return blob[1:].decode('utf-16-le', 'replace')

def scan_il(il, data, streams):
    lits = []
    i = 0
    while i < len(il):
        op = il[i]
        i += 1
        if op == 0xFE:
            op2 = il[i]; i += 1
            i += 4 if op2 in (0x06, 0x07, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x1C, 0x1D) else 0
            continue
        if 0x16 <= op <= 0x1E:
            lits.append(op - 0x16)
        elif op == 0x15:
            lits.append(-1)
        elif op == 0x1F:
            lits.append(struct.unpack_from('<b', il, i)[0]); i += 1
        elif op == 0x20:
            lits.append(struct.unpack_from('<i', il, i)[0]); i += 4
        elif op == 0x21:
            lits.append(struct.unpack_from('<q', il, i)[0]); i += 8
        elif op == 0x22:
            lits.append(struct.unpack_from('<f', il, i)[0]); i += 4
        elif op == 0x23:
            lits.append(struct.unpack_from('<d', il, i)[0]); i += 8
        elif op == 0x72:
            tok, = struct.unpack_from('<I', il, i); i += 4
            lits.append(read_ush(data, streams, tok & 0xFFFFFF))
        else:
            i += operand_len(op)
    return lits

OPERAND_LEN = {}
for _op in [0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37,
            0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44,
            0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51,
            0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E,
            0x5F, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B,
            0x6C, 0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79,
            0x7A, 0x7B, 0x7C, 0x7D, 0x7E, 0x7F, 0x80, 0x81, 0x82, 0x83, 0x84, 0x86, 0x87,
            0x88, 0x89, 0x8A, 0x8B, 0x8C, 0x8D, 0x8E, 0x8F, 0x90, 0x91, 0x92, 0x93, 0x94,
            0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E]:
    OPERAND_LEN[_op] = 0
for _op in [0x0E, 0x10, 0x11, 0x12, 0x13, 0x1F, 0x2A, 0x72, 0x73, 0x74, 0x75, 0x79,
            0x7B, 0x7C, 0x7D, 0x7E, 0x7F, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x8C,
            0x8D, 0x8E, 0x8F, 0x90, 0x96, 0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB5, 0xB8, 0xC2, 0xC3, 0xC6, 0xD0, 0xDD, 0xDE, 0xDF, 0xE0]:
    OPERAND_LEN[_op] = 4
for _op in [0x0F, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x70, 0x71, 0x76, 0x77, 0x78, 0x7A, 0x8A, 0x8B, 0x8E, 0x8F, 0x95, 0xB6, 0xB7, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xC1, 0xC4, 0xC5, 0xD1, 0xD2, 0xE1]:
    OPERAND_LEN.setdefault(_op, 1)
for _op in [0x21]:
    OPERAND_LEN[_op] = 8
for _op in [0x22, 0x23, 0x27, 0x29]:
    OPERAND_LEN[_op] = 8 if _op in (0x23,) else 4
for _op in [0x26, 0x25, 0x24]:
    OPERAND_LEN[_op] = 8 if _op == 0x23 else 4
OPERAND_LEN[0x20] = 4
OPERAND_LEN[0x1F] = 1
for _op in [0x8D, 0xA5]:
    OPERAND_LEN[_op] = 4

def operand_len(op):
    if op in OPERAND_LEN:
        return OPERAND_LEN[op]
    # 默认：无操作数
    return 0

if __name__ == '__main__':
    res = main(sys.argv[1])
    for r in res or []:
        print(r['method'], '->', r['literals'])
