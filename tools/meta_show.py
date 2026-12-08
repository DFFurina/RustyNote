# 阅读 asm_meta.py 生成的 JSON，输出摘要
import json, sys, os

def summarize(path, show_types=True, show_strings=True, max_types=400, max_str=200):
    d = json.load(open(path, encoding='utf-8'))
    print("=" * 78)
    print("ASSEMBLY:", d.get('assembly', {}).get('name'), "|", os.path.basename(d['file']))
    print("runtime:", d.get('runtime_version'), "| types:", d.get('type_count'), "| strings:", len(d.get('strings', [])))
    print("-- refs --")
    for r in d.get('assembly', {}).get('refs', [])[:40]:
        print("   ", r['name'], r['ver'])
    if d.get('implmap'):
        print("-- P/Invoke --")
        for m in d['implmap'][:200]:
            print("   ", m['module'], '!', m['import'])
    nsmap = {}
    for t in d.get('types', []):
        nsmap.setdefault(t['ns'] or '<global>', []).append(t)
    if show_types:
        print("-- types by namespace --")
        for ns in sorted(nsmap):
            print(f"[{ns}]  ({len(nsmap[ns])})")
            for t in nsmap[ns][:max_types]:
                fl = t['flags']
                print(f"    {t['name']}  (flags={fl}, methods={len(t.get('methods',[]))})")
                if t.get('methods'):
                    ms = ', '.join(t['methods'][:40])
                    print(f"        -> {ms}")
    if show_strings:
        print("-- string literals --")
        for s in d.get('strings', [])[:max_str]:
            print("   ", repr(s))

if __name__ == '__main__':
    summarize(sys.argv[1], show_types='-t' in sys.argv, show_strings='-s' in sys.argv)
