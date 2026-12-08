# .NET 程序集高信号分析器
# 1) 解析 PE/CLI 元数据：#~ 表流（TypeDef/MethodDef/Field/MemberRef/Param），TypeRef 全量
# 2) 抽取 #US 用户字符串堆（字符串字面量）
# 3) 抽取 ImplMap（P/Invoke）
# 4) CLI 头：运行时版本、入口点、目标框架特性
# 输出 JSON + 可读摘要，用于功能与协议摸底
import struct, sys, json, os, io
from collections import OrderedDict

class R:
    def __init__(self, b, i=0):
        self.b = b; self.i = i
    def u8(self):
        v = self.b[self.i]; self.i += 1; return v
    def u16(self):
        v = struct.unpack_from('<H', self.b, self.i)[0]; self.i += 2; return v
    def u32(self):
        v = struct.unpack_from('<I', self.b, self.i)[0]; self.i += 4; return v
    def i32(self):
        v = struct.unpack_from('<i', self.b, self.i)[0]; self.i += 4; return v
    def u64(self):
        v = struct.unpack_from('<Q', self.b, self.i)[0]; self.i += 8; return v
    def peek_u8(self):
        return self.b[self.i]
    def skip(self, n):
        self.i += n

def compress_uint(rd):
    b0 = rd.u8()
    if b0 & 0x80 == 0:
        return b0
    if b0 & 0xC0 == 0x80:
        return ((b0 & 0x3F) << 8) | rd.u8()
    if b0 & 0xE0 == 0xC0:
        return ((b0 & 0x1F) << 24) | (rd.u8() << 16) | (rd.u8() << 8) | rd.u8()
    return b0

def compress_int(rd):
    b0 = rd.peek_u8()
    if b0 & 0x80 == 0:
        v = compress_uint(rd)
        return v
    if b0 & 0xC0 == 0x80:
        v = compress_uint(rd)
        return v - 0x4000 if v >= 0x2000 else v
    if b0 & 0xE0 == 0xC0:
        v = compress_uint(rd)
        return v - 0x20000000 if v >= 0x10000000 else v
    v = compress_uint(rd)
    return v - 0x4000000000000000 if v >= 0x2000000000000000 else v

def read_cstr(b, off):
    e = b.find(b'\x00', off)
    return b[off:e].decode('utf-8', 'replace')

TABLES = [
 ('Module',1),('TypeRef',1),('TypeDef',1),('FieldPtr',1),('Field',1),('MethodPtr',1),
 ('MethodDef',1),('ParamPtr',1),('Param',1),('InterfaceImpl',1),('MemberRef',1),
 ('Constant',1),('CustomAttribute',1),('FieldMarshal',1),('DeclSecurity',1),
 ('ClassLayout',1),('FieldLayout',1),('StandAloneSig',1),('EventMap',1),('EventPtr',1),
 ('Event',1),('PropertyMap',1),('PropertyPtr',1),('Property',1),('MethodSemantics',1),
 ('MethodImpl',1),('ModuleRef',1),('TypeSpec',1),('ImplMap',1),('FieldRVA',1),
 ('ENCLog',1),('ENCMap',1),('Assembly',1),('AssemblyProcessor',1),('AssemblyOS',1),
 ('AssemblyRef',1),('AssemblyRefProcessor',1),('AssemblyRefOS',1),('File',1),
 ('ExportedType',1),('ManifestResource',1),('NestedClass',1),('GenericParam',1),
 ('MethodSpec',1),('GenericParamConstraint',1),
 ('Reserved46',1),('Reserved47',1),('Reserved48',1),('Reserved49',1),('Reserved50',1),
 ('Reserved51',1),('Reserved52',1),('Reserved53',1),('Reserved54',1),
 ('Document',1),('MethodDebugInformation',1),('LocalScope',1),('LocalVariable',1),
 ('LocalConstant',1),('ImportScope',1),('StateMachineMethod',1),('CustomDebugInformation',1),
 ('Reserved64',1),('Reserved65',1),('Reserved66',1),('Reserved67',1),('Reserved68',1),
 ('Reserved69',1),('Reserved70',1),
]
DEBUG_TABLES = {55,56,57,58,59,60,61,62}  # Document..CustomDebugInformation (portable PDB in same stream)

def parse(path):
    data = open(path,'rb').read()
    out = {'file': path, 'size': len(data)}
    if data[:2] != b'MZ':
        out['error'] = 'not PE'; return out
    pe = struct.unpack_from('<I', data, 0x3C)[0]
    if data[pe:pe+4] != b'PE\x00\x00':
        out['error'] = 'bad PE sig'; return out
    coff = pe + 4
    nsec, = struct.unpack_from('<H', data, coff + 2)
    optsz, = struct.unpack_from('<H', data, coff + 16)
    opt = coff + 20
    magic, = struct.unpack_from('<H', data, opt)
    pe32plus = (magic == 0x20b)
    ddir = opt + (0x70 if pe32plus else 0x60)
    n_ddir = struct.unpack_from('<I', data, opt + (0x6C if pe32plus else 0x5C))[0]
    sections = []
    sof = opt + optsz
    for i in range(nsec):
        o = sof + i*40
        name = data[o:o+8].rstrip(b'\x00').decode('latin1')
        vsize, va, rawsize, rawptr = struct.unpack_from('<IIII', data, o + 8)
        sections.append((name, va, vsize, rawptr, rawsize))
    def rva2off(rva):
        for (n, va, vs, rp, rs) in sections:
            if va <= rva < va + max(vs, rs):
                return rp + (rva - va)
        return None
    def rva2len(rva):
        for (n, va, vs, rp, rs) in sections:
            if va <= rva < va + max(vs, rs):
                return max(vs, rs) - (rva - va)
        return None

    cli_rva, cli_size = struct.unpack_from('<II', data, ddir + 14*8)
    if cli_rva == 0:
        out['error'] = 'no CLI header'; return out
    cli_off = rva2off(cli_rva)
    cb, major, minor = struct.unpack_from('<IHH', data, cli_off)
    md_rva, md_size = struct.unpack_from('<II', data, cli_off + 8)
    flags, = struct.unpack_from('<I', data, cli_off + 16)
    ep_tok, = struct.unpack_from('<I', data, cli_off + 20)
    out['cli'] = {'flags': hex(flags), 'entrypoint_token': hex(ep_tok), 'runtime': f'{major}.{minor}'}
    md_off = rva2off(md_rva)
    if md_off is None:
        out['error'] = 'no metadata'; return out
    if data[md_off:md_off+4] != b'BSJB':
        out['error'] = 'bad metadata sig'; return out
    ver_len, = struct.unpack_from('<I', data, md_off + 12)
    ver = data[md_off+16:md_off+16+ver_len].rstrip(b'\x00').decode('latin1')
    out['runtime_version'] = ver
    p = md_off + 16 + ver_len
    p += 2  # flags
    nstreams, = struct.unpack_from('<H', data, p); p += 2
    streams = {}
    for i in range(nstreams):
        off, size = struct.unpack_from('<II', data, p); p += 8
        name = read_cstr(data, p)
        p += (len(name.encode('utf-8')) + 1 + 3) & ~3
        streams[name] = (md_off + off, size)
    out['streams'] = {k: v[1] for k, v in streams.items()}

    # ---- strings heap
    strings_heap = None
    if '#Strings' in streams:
        so, ss = streams['#Strings']
        strings_heap = (so, ss)
        sa = data[so:so+ss]
        def str_at(idx):
            if idx >= len(sa):
                return None
            e = sa.find(b'\x00', idx)
            return sa[idx:e].decode('utf-8', 'replace')
    else:
        def str_at(idx): return None
    # ---- US heap
    us_literals = []
    if '#US' in streams:
        uo, us = streams['#US']
        ub = data[uo:uo+us]
        r = R(ub, 1)
        try:
            while r.i < len(ub):
                ln = compress_uint(r)
                if ln == 0: continue
                blob = ub[r.i:r.i+ln]
                r.i += ln
                if len(blob) > 1:
                    try:
                        s = blob[:-1].decode('utf-16-le', 'replace')
                    except Exception:
                        s = ''
                    if s.strip():
                        us_literals.append(s)
        except Exception as e:
            pass
    # ---- blob heap (for CustomAttribute framework targets)
    def blob_at(idx):
        if '#Blob' not in streams: return None
        bo, bs = streams['#Blob']
        bb = data[bo:bo+bs]
        r = R(bb, idx)
        # 读取压缩长度
        b0 = bb[idx]
        if b0 & 0x80 == 0:
            ln = b0; hdr = 1
        elif b0 & 0xC0 == 0x80:
            ln = ((b0 & 0x3F) << 8) | bb[idx+1]; hdr = 2
        else:
            ln = ((b0 & 0x1F) << 24) | (bb[idx+1] << 16) | (bb[idx+2] << 8) | bb[idx+3]; hdr = 4
        return bb[idx+hdr: idx+hdr+ln]

    if '#~' in streams:
        to, ts = streams['#~']
    elif '#-' in streams:
        to, ts = streams['#-']
    else:
        out['error'] = 'no table stream'; return out
    rd = R(data, to)
    reserved = rd.u32(); majorv = rd.u8(); minorv = rd.u8(); heapsizes = rd.u8(); rd.u8()
    valid = rd.u64(); sorted_mask = rd.u64()
    str_idx = 4 if heapsizes & 0x01 else 2
    guid_idx = 4 if heapsizes & 0x02 else 2
    blob_idx = 4 if heapsizes & 0x04 else 2
    out['heap_index_sizes'] = {'strings': str_idx, 'guid': guid_idx, 'blob': blob_idx, 'valid': hex(valid)}
    rows = {}
    counts = {}
    present = []
    for i in range(64):
        if valid & (1 << i):
            n = rd.u32()
            counts[i] = n
            present.append(i)
    # 表行数索引函数
    def table_index_size(tid):
        if tid not in counts:
            return 2
        return 4 if counts[tid] >= 65536 else 2

    def coded_index_size(tables, bits):
        maxrows = 0
        for t in tables:
            maxrows = max(maxrows, counts.get(t, 0))
        return 4 if maxrows >= (1 << (16 - bits)) else 2

    TypeDefOrRef = coded_index_size([2,1,27], 2)
    HasConstant = coded_index_size([4,8,23], 2)
    HasCustomAttribute = coded_index_size([6,4,1,2,8,9,10,0,14,23,20,17,26,27,32,35,38,39,40,42,44,43], 5)
    HasFieldMarshal = coded_index_size([4,8], 1)
    HasDeclSecurity = coded_index_size([2,6,32], 2)
    MemberRefParent = coded_index_size([2,1,26,6,27], 3)
    HasSemantics = coded_index_size([20,23], 1)
    MethodDefOrRef = coded_index_size([6,10], 1)
    MemberForwarded = coded_index_size([4,6], 1)
    Implementation = coded_index_size([38,35,39], 2)
    CustomAttributeType = coded_index_size([6,10], 3)
    ResolutionScope = coded_index_size([0,26,35,1], 2)
    TypeOrMethodDef = coded_index_size([2,6], 1)

    layouts = {
      0x00: [('Generation',2),('Name',str_idx),('Mvid',guid_idx),('EncId',guid_idx),('EncBaseId',guid_idx)],
      0x01: [('ResolutionScope',ResolutionScope),('Name',str_idx),('Namespace',str_idx)],
      0x02: [('Flags',4),('Name',str_idx),('Namespace',str_idx),('Extends',TypeDefOrRef),('FieldList',table_index_size(4)),('MethodList',table_index_size(6))],
      0x03: [], 0x04: [('Flags',2),('Name',str_idx),('Signature',blob_idx)],
      0x05: [], 0x06: [('RVA',4),('ImplFlags',2),('Flags',2),('Name',str_idx),('Signature',blob_idx),('ParamList',table_index_size(8))],
      0x07: [], 0x08: [('Flags',2),('Sequence',2),('Name',str_idx)],
      0x09: [('Class',TypeDefOrRef),('Interface',TypeDefOrRef)],
      0x0A: [('Class',MemberRefParent),('Name',str_idx),('Signature',blob_idx)],
      0x0B: [('Type',TypeDefOrRef),('Parent',HasConstant),('Value',blob_idx)],
      0x0C: [('Parent',HasCustomAttribute),('Type',CustomAttributeType),('Value',blob_idx)],
      0x0D: [('Parent',HasFieldMarshal),('NativeType',blob_idx)],
      0x0E: [('Action',2),('Parent',HasDeclSecurity),('PermissionSet',blob_idx)],
      0x0F: [('PackingSize',2),('ClassSize',4),('Parent',table_index_size(2))],
      0x10: [('Offset',4),('Field',table_index_size(4))],
      0x11: [('Signature',blob_idx)],
      0x12: [('Parent',table_index_size(2)),('EventList',table_index_size(20))],
      0x13: [], 0x14: [('EventFlags',2),('Name',str_idx),('EventType',TypeDefOrRef)],
      0x15: [('Parent',table_index_size(2)),('PropertyList',table_index_size(23))],
      0x16: [], 0x17: [('Flags',2),('Name',str_idx),('Type',blob_idx)],
      0x18: [('Semantics',2),('Method',table_index_size(6)),('Association',HasSemantics)],
      0x19: [('Class',TypeDefOrRef),('MethodBody',MethodDefOrRef),('MethodDeclaration',MethodDefOrRef)],
      0x1A: [('Name',str_idx)],
      0x1B: [('Signature',blob_idx)],
      0x1C: [('MappingFlags',2),('MemberForwarded',MemberForwarded),('ImportName',str_idx),('ImportScope',table_index_size(0x1A))],
      0x1D: [('RVA',4),('Field',table_index_size(4))],
      0x1E: [], 0x1F: [],
      0x20: [('HashAlgId',4),('MajorVersion',2),('MinorVersion',2),('BuildNumber',2),('RevisionNumber',2),('Flags',4),('PublicKey',blob_idx),('Name',str_idx),('Culture',str_idx)],
      0x21: [], 0x22: [],
      0x23: [('MajorVersion',2),('MinorVersion',2),('BuildNumber',2),('RevisionNumber',2),('Flags',4),('PublicKeyOrToken',blob_idx),('Name',str_idx),('Culture',str_idx),('HashValue',blob_idx)],
      0x24: [], 0x25: [], 0x26: [],
      0x27: [('Flags',4),('Name',str_idx),('HashValue',blob_idx)],
      0x28: [('Namespace',str_idx),('Name',str_idx),('Implementation',Implementation)],
      0x29: [('Offset',4),('Flags',4),('Name',str_idx),('Implementation',Implementation)],
      0x2A: [('NestedClass',table_index_size(2)),('EnclosingClass',table_index_size(2))],
      0x2B: [('Number',2),('Flags',2),('Owner',TypeOrMethodDef),('Name',str_idx)],
      0x2C: [('Method',MethodDefOrRef),('Instantiation',blob_idx)],
      0x2D: [('Owner',table_index_size(0x2B)),('Constraint',TypeDefOrRef)],
    }
    def row_size(tid):
        return sum(sz for _, sz in layouts.get(tid, []))

    # 解析所有出现的表
    tables = {}
    rd.i = rd.i  # already after row counts
    for tid in present:
        if tid >= 0x37 and tid not in layouts:
            # 未知表：跳过（记录）
            continue
        n = counts[tid]
        sz = row_size(tid)
        beg = rd.i
        rows[tid] = (beg, n, sz)
        rd.i = beg + n * sz

    def get_rows(tid, limit=None):
        if tid not in rows: return []
        beg, n, sz = rows[tid]
        res = []
        for i in range(n if limit is None else min(n, limit)):
            o = beg + i * sz
            pos = o
            vals = OrderedDict()
            for (nm, s) in layouts.get(tid, []):
                if s == 1:
                    vals[nm] = data[pos]
                elif s == 2:
                    vals[nm] = struct.unpack_from('<H', data, pos)[0]
                elif s == 4:
                    vals[nm] = struct.unpack_from('<I', data, pos)[0]
                elif s == 8:
                    vals[nm] = struct.unpack_from('<Q', data, pos)[0]
                pos += s
            res.append((i + 1, vals))
        return res

    types = []
    td_rows = get_rows(0x02)
    md_rows = get_rows(0x06)
    # 计算 TypeDef 的 method/field 范围
    for idx, (rid, v) in enumerate(td_rows):
        name = str_at(v['Name']); ns = str_at(v['Namespace'])
        fstart = v['FieldList']; mstart = v['MethodList']
        fend = td_rows[idx+1][1]['FieldList'] if idx + 1 < len(td_rows) else len(get_rows(0x04)) + 1
        mend = td_rows[idx+1][1]['MethodList'] if idx + 1 < len(td_rows) else len(md_rows) + 1
        types.append({'rid': rid, 'ns': ns, 'name': name, 'flags': hex(v['Flags']),
                      'field_range': [fstart, fend], 'method_range': [mstart, mend]})
    # MethodDef 名称
    methods = []
    for rid, v in md_rows:
        methods.append({'rid': rid, 'name': str_at(v['Name']), 'flags': hex(v['Flags']), 'rva': v['RVA']})
    # 归入类型
    for t in types:
        a, b = t['method_range']
        t['methods'] = [methods[i-1]['name'] for i in range(a, min(b, len(methods)+1)) if 1 <= i <= len(methods)]
    # TypeRef
    typerefs = []
    for rid, v in get_rows(0x01):
        typerefs.append(f"{str_at(v['Namespace'])}.{str_at(v['Name'])}")
    # MemberRef：名字 + 所属类（粗略）
    memberrefs = []
    for rid, v in get_rows(0x0A):
        memberrefs.append(str_at(v['Name']))
    # ImplMap
    implmap = []
    modref = {r: str_at(v['Name']) for r, v in get_rows(0x1A)}
    for rid, v in get_rows(0x1C):
        implmap.append({'import': str_at(v['ImportName']), 'module': modref.get(v['ImportScope'], '?'),
                        'flags': hex(v['MappingFlags'])})
    # AssemblyRef
    asmrefs = []
    for rid, v in get_rows(0x23):
        asmrefs.append({'name': str_at(v['Name']), 'ver': f"{v['MajorVersion']}.{v['MinorVersion']}.{v['BuildNumber']}.{v['RevisionNumber']}"})
    # Assembly 自身
    asmname = None
    for rid, v in get_rows(0x20):
        asmname = str_at(v['Name'])
    out['assembly'] = {'name': asmname, 'refs': asmrefs}
    out['type_count'] = len(types)
    out['types'] = types
    out['typerefs'] = sorted({x for x in typerefs if x})
    out['memberrefs'] = sorted({x for x in memberrefs if x})
    out['implmap'] = implmap
    out['strings'] = us_literals
    return out

if __name__ == '__main__':
    src = sys.argv[1]
    dst = sys.argv[2] if len(sys.argv) > 2 else None
    r = parse(src)
    if dst:
        with open(dst, 'w', encoding='utf-8') as f:
            json.dump(r, f, ensure_ascii=False, indent=1)
        print('written', dst)
    else:
        print(json.dumps(r, ensure_ascii=False, indent=1)[:4000])
