# 精准抓编译错误：取某个 run 的 job log，只留 error/E0xxx 上下文
import json
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'
rid = sys.argv[1] if len(sys.argv) > 1 else None
want = sys.argv[2] if len(sys.argv) > 2 else 'ubuntu'


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


if not rid:
    o, e, rc = gh(['run', 'list', '--repo', REPO, '--limit', '3',
                   '--json', 'databaseId,workflowName,status,conclusion'])
    d = json.loads(o)
    for x in d:
        print(f"  {x['databaseId']} {x['workflowName']} {x['status']} {x['conclusion'] or '-'}")
    rid = str([x for x in d if x['conclusion'] == 'failure'][0]['databaseId'])

o, e, rc = gh(['run', 'view', str(rid), '--repo', REPO, '--json', 'jobs'])
jobs = json.loads(o)['jobs']
target = None
for j in jobs:
    if want in j['name'] and j.get('conclusion') == 'failure':
        target = j
if target is None:
    print('没找到失败的作业：', [f"{j['name']}={j.get('conclusion')}" for j in jobs])
    sys.exit(1)

print(f"作业 {target['name']} ({target['databaseId']})")
log, err, rc = gh(['api', '--allow-escape-sequences',
                   f'repos/{REPO}/actions/jobs/{target["databaseId"]}/logs'])
if rc != 0:
    print('取日志失败:', err[:200])
    sys.exit(1)

lines = [re.sub(r'^\d{4}-\d{2}-\d{2}T\S+Z\s*', '', l) for l in log.split('\n')]
lines = [re.sub(r'\x1b\[[0-9;]*m', '', l).rstrip() for l in lines]

# 只留 rustc 错误块
out = []
i = 0
while i < len(lines):
    l = lines[i]
    if l.lstrip().startswith('error') or 'error[E' in l:
        blk = [l]
        for k in range(i + 1, min(i + 16, len(lines))):
            nxt = lines[k]
            if nxt.strip() == '' or nxt.lstrip().startswith(('warning', 'error')):
                break
            blk.append(nxt)
        out.append('\n'.join('  ' + x[:190] for x in blk))
        i += len(blk)
        if len(out) >= 6:
            break
    i += 1

if out:
    print('\n'.join(out))
else:
    print('没有 rustc 错误块，打印末尾 30 行：')
    for l in lines[-30:]:
        if l.strip():
            print('  ' + l[:190])
