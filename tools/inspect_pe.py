# 概览安装包 PE 结构：节区、资源、签名、overlay 起点
import pefile, sys, os, hashlib

path = sys.argv[1]
pe = pefile.PE(path, fast_load=True)
pe.parse_data_directories()

print("Machine:", hex(pe.FILE_HEADER.Machine))
print("Subsystem:", pe.OPTIONAL_HEADER.Subsystem)
print("TimeDateStamp:", pe.FILE_HEADER.TimeDateStamp)
print("SizeOfImage:", hex(pe.OPTIONAL_HEADER.SizeOfImage))
print("EntryPoint:", hex(pe.OPTIONAL_HEADER.AddressOfEntryPoint))
print("--- sections ---")
for s in pe.sections:
    name = s.Name.rstrip(b"\x00").decode("latin1")
    print(f"{name:10s} va={hex(s.VirtualAddress):>10s} vsize={s.Misc_VirtualSize:>12d} raw={s.SizeOfRawData:>12d} ptr={s.PointerToRawData:>12d}")

print("--- data directories ---")
for d in pe.OPTIONAL_HEADER.DATA_DIRECTORY:
    if d.VirtualAddress or d.Size:
        print(f"{d.name:30s} rva={hex(d.VirtualAddress):>12s} size={d.Size}")

print("--- version info ---")
try:
    for fi in pe.FileInfo:
        for e in fi:
            if e.Key == b"StringFileInfo":
                for st in e.StringTable:
                    for k, v in st.entries.items():
                        print("  ", k.decode(errors="replace"), "=", v.decode(errors="replace"))
except Exception as e:
    print("  none:", e)

# overlay
try:
    overlay_off = pe.get_overlay_data_start_offset()
    print("overlay start:", overlay_off, "of", os.path.getsize(path), "size", os.path.getsize(path) - (overlay_off or 0))
except Exception as e:
    print("overlay err", e)

print("--- resources (top level) ---")
if hasattr(pe, "DIRECTORY_ENTRY_RESOURCE"):
    for r in pe.DIRECTORY_ENTRY_RESOURCE.entries:
        nm = r.name if r.name else pefile.RESOURCE_TYPE.get(r.struct.Id, r.struct.Id)
        n = len(r.directory.entries) if r.directory else 0
        print("  ", nm, "entries:", n)
pe.close()
