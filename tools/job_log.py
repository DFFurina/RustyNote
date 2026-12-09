# 取指定 run 某个平台 job 的日志并打印 smoke 相关行（按 run id / 平台过滤）
import json
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'
rid = sys.argv[1]
plat = sys.argv[2] if len(sys.argv) > 2 else 'ubuntu'


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


o, e, rc = gh(['api', f'repos/{REPO}/actions/runs/{rid}/jobs'])
if rc != 0:
    print('取 jobs 失败:', e[:200])
    sys.exit(1)
jobs = json.loads(o)['jobs']
print(f'run {rid} 的作业：')
for j in jobs:
    # runs/{id}/jobs 返回的是 REST 结构，主键字段叫 id（不是 gh 的 databaseId）
    print(f"  {j.get('id')}  {j['name']:<32} {j.get('conclusion')}")

target = [j for j in jobs if plat in j['name']]
if not target:
    print('没找到平台', plat)
    sys.exit(1)
jid = target[0].get('id')
log, err, rc = gh(['api', '--allow-escape-sequences', f'repos/{REPO}/actions/jobs/{jid}/logs'])
if rc != 0:
    print('取日志失败:', err[:200])
    sys.exit(1)
log = re.sub(r'\x1b\[[0-9;]*m', '', log)
lines = [re.sub(r'^\d{4}-\d{2}-\d{2}T\S+Z\s*', '', l).rstrip() for l in log.split('\n')]
key = sys.argv[3].lower() if len(sys.argv) > 3 else 'smoke'
print(f'\n=== {target[0]["name"]} · 含「{key}」的行 ===')
for l in lines:
    if key in l.lower() and l.strip():
        print('  ' + l[:190])
