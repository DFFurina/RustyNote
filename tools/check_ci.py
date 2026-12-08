# 查看 GitHub Actions 运行与作业结果
import json, subprocess, sys, time

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True, encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


out, err, rc = gh(['run', 'list', '--repo', REPO, '--limit', '4', '--json',
                   'databaseId,name,status,conclusion,headSha,createdAt,workflowName'])
if rc != 0:
    print('gh run list 失败:', err[:300])
    sys.exit(1)
runs = json.loads(out)
print('=== 运行列表 ===')
for r in runs:
    print(f"  {r['databaseId']}  {r['workflowName']}  {r['status']:<12} {r['conclusion'] or '-':<12} {r['headSha'][:8]}  {r['createdAt']}")

# 取最新一次运行的每个作业
if runs:
    rid = runs[0]['databaseId']
    print(f"\n=== 运行 {rid} 的作业 ===")
    o2, e2, rc2 = gh(['run', 'view', str(rid), '--repo', REPO, '--json', 'jobs'])
    if rc2 == 0:
        jobs = json.loads(o2).get('jobs', [])
        for j in jobs:
            print(f"  {j['name']:<24} {j['status']:<12} {j['conclusion'] or '-'}")
            for s in j.get('steps', []):
                mark = {'success': 'OK ', 'failure': 'FAIL', 'skipped': 'SKIP', 'cancelled': 'CANC', None: '--  '}.get(s.get('conclusion'), '?   ')
                print(f"      {mark} {s['name']}")
    else:
        print('获取作业失败:', e2[:200])
