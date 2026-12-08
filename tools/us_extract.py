import struct, sys, os, json
sys.stdout.reconfigure(encoding='utf-8')

def streams_of(path):
    data = open(path, 'rb').read()
    pe = struct.unpack_from('<I', data, 0x3C)[0]
    coff = pe + 4
    nsec, = struct.unpack_from('<H', data, coff + 2)
    optsz, = struct.unpack_from('<H', data, coff + 16)
    opt = coff + 20
    magic, = struct.unpack_from('<H', data, opt)
    ddir = opt + (0x70 if magic == 0x20b else 0x60)
    sof = opt + optsz
    secs = []
    for i in range(nsec):
        o = sof + i * 40
        vsize, va, rsize, rptr = struct.unpack_from('<IIII', data, o + 8)
        secs.append((va, vsize, rptr, rsize))
    def r2o(rva):
        for (va, vs, rp, rs) in secs:
            if va <= rva < va + max(vs, rs):
                return rp + (rva - va)
        return None
    cli, = struct.unpack_from('<I', data, ddir + 14 * 8)
    co = r2o(cli)
    md, = struct.unpack_from('<I', data, co + 8)
    mo = r2o(md)
    vl, = struct.unpack_from('<I', data, mo + 12)
    p = mo + 16 + vl + 2
    n, = struct.unpack_from('<H', data, p); p += 2
    st = {}
    for i in range(n):
        off, size = struct.unpack_from('<II', data, p); p += 8
        nm = data[p:data.find(b'\x00', p)].decode('latin1')
        p += (len(nm) + 1 + 3) & ~3
        st[nm] = (mo + off, size)
    return data, st

def extract_us(path):
    data, st = streams_of(path)
    if '#US' not in st:
        return []
    uo, us = st['#US']
    ub = data[uo:uo + us]
    out = []
    i = 1
    while i < len(ub):
        b0 = ub[i]
        if b0 & 0x80 == 0:
            ln, hdr = b0, 1
        elif b0 & 0xC0 == 0x80:
            ln, hdr = ((b0 & 0x3F) << 8) | ub[i + 1], 2
        elif b0 & 0xE0 == 0xC0:
            ln, hdr = ((b0 & 0x1F) << 24) | (ub[i + 1] << 16) | (ub[i + 2] << 8) | ub[i + 3], 4
        else:
            break
        if ln == 0:
            i += hdr
            continue
        blob = ub[i + hdr:i + hdr + ln]
        i += hdr + ln
        if len(blob) <= 1:
            continue
        try:
            s = blob[:-1].decode('utf-16-le')
        except Exception:
            continue
        if s:
            out.append(s)
    return out

if __name__ == '__main__':
    src = sys.argv[1]
    dst = sys.argv[2] if len(sys.argv) > 2 else None
    us = extract_us(src)
    print("literals:", len(us))
    if dst:
        json.dump(us, open(dst, 'w', encoding='utf-8'), ensure_ascii=False, indent=0)
        print("written", dst)
    else:
        for s in us[:80]:
            print(repr(s))
