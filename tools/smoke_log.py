# 取 GUI Smoke 作业日志（含被卡住运行的已有输出）
import json
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


out, err, rc = gh(['run', 'list', '--repo', REPO, '--workflow', 'gui-smoke.yml',
                   '--limit', '5', '--json', 'databaseId,status,conclusion,headSha'])
runs = json.loads(out) if rc == 0 else []
print('=== GUI Smoke 运行 ===')
for r in runs:
    print(f"  {r['databaseId']}  {r['status']:<12} {r['conclusion'] or '-'}  {r['headSha'][:8]}")

if not runs:
    sys.exit(0)

# 取最早那个（跑最久）的作业详情
rid = str(runs[-1]['databaseId'])
out, err, rc = gh(['run', 'view', rid, '--repo', REPO, '--json', 'jobs'])
if rc == 0:
    for j in json.loads(out)['jobs']:
        print(f"\n作业 {j['name']}  status={j['status']} conclusion={j.get('conclusion')}")
        for s in j.get('steps', []):
            print(f"  [{s.get('conclusion') or '进行中'}] {s['name']}  ({s.get('startedAt')} → {s.get('completedAt')})")

# 抓日志
for jid in [j['databaseId'] for j in json.loads(out).get('jobs', [])]:
    o2, e2, rc2 = gh(['api', '--allow-escape-sequences',
                      f'repos/{REPO}/actions/jobs/{jid}/logs'])
    if rc2 != 0:
        print(f'\n作业 {jid} 日志暂不可取：{e2[:120]}')
        continue
    lines = [re.sub(r'^\d{4}-\d{2}-\d{2}T\S+Z\s*', '', l) for l in o2.split('\n')]
    keep = [l for l in lines if l.strip() and not l.startswith('##[group]')]
    print(f'\n=== 作业 {jid} 日志（末尾 40 行） ===')
    for l in keep[-40:]:
        print('  ' + l[:200])
