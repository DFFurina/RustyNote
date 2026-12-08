import struct, sys, os
sys.path.insert(0, r'D:\RustyNote\tools')
def streams_of(path):
    data = open(path,'rb').read()
    pe = struct.unpack_from('<I', data, 0x3C)[0]
    coff = pe+4
    nsec, = struct.unpack_from('<H', data, coff+2)
    optsz, = struct.unpack_from('<H', data, coff+16)
    opt = coff+20
    magic, = struct.unpack_from('<H', data, opt)
    ddir = opt + (0x70 if magic==0x20b else 0x60)
    sof = opt + optsz
    secs=[]
    for i in range(nsec):
        o=sof+i*40
        vsize,va,rsize,rptr = struct.unpack_from('<IIII', data, o+8)
        secs.append((va,vsize,rptr,rsize))
    def r2o(rva):
        for (va,vs,rp,rs) in secs:
            if va<=rva<va+max(vs,rs): return rp+(rva-va)
    cli, = struct.unpack_from('<I', data, ddir+14*8)
    co = r2o(cli)
    md, = struct.unpack_from('<I', data, co+8)
    mo = r2o(md)
    vl, = struct.unpack_from('<I', data, mo+12)
    p = mo+16+vl+2
    n, = struct.unpack_from('<H', data, p); p+=2
    st={}
    for i in range(n):
        off,size = struct.unpack_from('<II', data, p); p+=8
        nm = data[p:data.find(b'\x00',p)].decode('latin1')
        p += (len(nm)+1+3)&~3
        st[nm]=(mo+off,size)
    return data, st

for path in ['D:/RustyNote/extracted/EasiNote5_5.2.4.12240/Main/EasiNote.Mirror.Communication.dll',
             'D:/RustyNote/extracted/EasiNote5_5.2.4.12240/Main/EasiNote.Mirror.dll']:
    data, st = streams_of(path)
    print("=====", os.path.basename(path))
    uo, us = st['#US']
    ub = data[uo:uo+min(us,400)]
    print("first 120 bytes hex:", ub[:120].hex())
    print("as utf16:", ub[:120].decode('utf-16-le','replace'))
    print("as utf8 :", ub[:120].decode('utf-8','replace'))
    uo2, us2 = st['#US']
    ub2 = data[uo2:uo2+min(us2,800)]
    # 打印前若干条
    i = 1
    cnt=0
    while i < len(ub2) and cnt < 12:
        b0 = ub2[i]
        if b0 & 0x80 == 0: ln, hdr = b0, 1
        elif b0 & 0xC0 == 0x80: ln, hdr = ((b0 & 0x3F)<<8)|ub2[i+1], 2
        else: ln, hdr = ((b0 & 0x1F)<<24)|(ub2[i+1]<<16)|(ub2[i+2]<<8)|ub2[i+3], 4
        s = ub2[i+hdr:i+hdr+ln]
        print(f"  [{i}] len={ln} hdr={hdr} -> {s[:60]!r} utf16={s[1:].decode('utf-16-le','replace') if ln>1 else ''!r}")
        i += hdr + ln
        cnt += 1
