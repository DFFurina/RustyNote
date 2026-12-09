# 依次查看各 workflow 的最近运行与作业结论
import json
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


out, err, rc = gh(['run', 'list', '--repo', REPO, '--limit', '8',
                   '--json', 'databaseId,workflowName,status,conclusion,headSha,headBranch,event'])
if rc != 0:
    print('gh 失败:', err[:300])
    sys.exit(1)
runs = json.loads(out)
print('=== 最近运行 ===')
for r in runs:
    print(f"  {r['databaseId']}  {r['workflowName']:<12} {r['event']:<9} "
          f"{r['headBranch'] or '-':<14} {r['status']:<12} {r['conclusion'] or '-'}")

for r in runs[:4]:
    if r['status'] != 'completed':
        continue
    rid = r['databaseId']
    print(f"\n=== {r['workflowName']} {rid} 作业 ===")
    o2, e2, rc2 = gh(['run', 'view', str(rid), '--repo', REPO, '--json', 'jobs'])
    if rc2 != 0:
        print('  取作业失败')
        continue
    for j in json.loads(o2)['jobs']:
        print(f"  {j['name']:<30} {j['status']:<12} {j.get('conclusion') or '-'}")
        for s in j.get('steps', []):
            c = s.get('conclusion')
            if c == 'failure':
                print(f"      FAIL  {s['name']}")
            elif c == 'success' and '自测' in s['name']:
                print(f"      OK    {s['name']}")
