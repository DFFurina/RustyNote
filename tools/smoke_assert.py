# 取指定 run 的 GUI Smoke 日志，抽出 smoke 断言行
import json
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'
rid = sys.argv[1] if len(sys.argv) > 1 else None


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


if not rid:
    o, e, rc = gh(['run', 'list', '--repo', REPO, '--workflow', 'gui-smoke.yml',
                   '--limit', '1', '--json', 'databaseId,status,conclusion,headSha'])
    d = json.loads(o)
    print('最新:', d[0]['databaseId'], d[0]['status'], d[0]['conclusion'])
    rid = str(d[0]['databaseId'])

o, e, rc = gh(['run', 'view', rid, '--repo', REPO, '--json', 'jobs'])
if rc != 0:
    print('取作业失败', e[:200])
    sys.exit(1)
jobs = json.loads(o)['jobs']

for j in jobs:
    print(f"\n=== {j['name']}  {j['status']} / {j.get('conclusion')} ===")
    for s in j.get('steps', []):
        if s.get('conclusion') == 'failure':
            print(f"  FAIL: {s['name']}")

for j in jobs:
    o2, e2, rc2 = gh(['api', '--allow-escape-sequences',
                      f'repos/{REPO}/actions/jobs/{j["databaseId"]}/logs'])
    if rc2 != 0:
        print(f"\n{j['name']}: 日志不可取 {e2[:100]}")
        continue
    lines = [re.sub(r'^\d{4}-\d{2}-\d{2}T\S+Z\s*', '', l).rstrip() for l in o2.split('\n')]
    smoke = [l for l in lines if 'smoke' in l.lower() and ('PASS' in l or 'FAIL' in l or '结果' in l
             or '画布' in l or '脚本' in l or 'exit code' in l or '超时' in l)]
    print(f"\n=== {j['name']} · smoke 输出 ===")
    if smoke:
        for l in smoke:
            print('  ' + l[:200])
    else:
        # 没抓到就打印跑自测那步附近的原始行
        idx = [i for i, l in enumerate(lines) if 'rustynote --smoke' in l or 'rustynote.exe --smoke' in l]
        if idx:
            for l in lines[idx[0]:idx[0] + 40]:
                if l.strip():
                    print('  ' + l[:200])
        else:
            print('  （没找到自测步骤输出）')
