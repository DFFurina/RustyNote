# 生成更干净的程序集摘要：跳过编译器生成类型
import json, sys, os, re, collections

def clean_types(d):
    out = collections.defaultdict(list)
    for t in d.get('types', []):
        n = t['name']
        if n.startswith('<') or n.startswith('<>') or 'AnonymousType' in n:
            continue
        if n in ('EmbeddedAttribute', 'NullableAttribute', 'NullableContextAttribute', 'RefSafetyRulesAttribute'):
            continue
        out[t['ns'] or '<global>'].append(t)
    return out

def report(path):
    d = json.load(open(path, encoding='utf-8'))
    print("=" * 78)
    print("ASM:", d.get('assembly', {}).get('name'), "| types:", d.get('type_count'), "| literals:", len(d.get('strings', [])))
    cl = clean_types(d)
    total = sum(len(v) for v in cl.values())
    print("clean types:", total)
    for ns in sorted(cl):
        print(f"\n[{ns}]")
        for t in cl[ns]:
            m = t.get('methods', [])
            # 过滤编译器生成的访问器
            user = [x for x in m if not x.startswith(('<', 'get_', 'set_', 'add_', 'remove_', 'System.', 'MoveNext', 'SetStateMachine')) or x.startswith('get_MessageID')]
            print(f"  {t['name']} ({len(user)} user-methods)")
            if user:
                print("     " + ", ".join(user[:24]))
    return d

if __name__ == '__main__':
    for p in sys.argv[1:]:
        report(p)
