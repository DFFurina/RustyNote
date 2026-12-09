# 查看 Release 工作流状态与产物
import json
import subprocess
import sys
import time

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


out, err, rc = gh(['run', 'list', '--repo', REPO, '--limit', '5',
                   '--json', 'databaseId,workflowName,status,conclusion,headBranch,event,createdAt'])
if rc != 0:
    print('gh 失败:', err[:300])
    sys.exit(1)
runs = json.loads(out)
print('=== 运行列表 ===')
for r in runs:
    print(f"  {r['databaseId']}  {r['workflowName']:<9} {r['event']:<9} {r['headBranch'] or '-':<14} "
          f"{r['status']:<12} {r['conclusion'] or '-'}")

# 找 Release 工作流
rel = [r for r in runs if r['workflowName'] == 'Release']
if not rel:
    print('\nRelease 工作流尚未出现在列表里')
    sys.exit(0)

rid = rel[0]['databaseId']
print(f'\n=== Release 运行 {rid} 的作业 ===')
out, err, rc = gh(['run', 'view', str(rid), '--repo', REPO, '--json', 'jobs'])
if rc == 0:
    for j in json.loads(out)['jobs']:
        print(f"  {j['name']:<28} {j['status']:<12} {j.get('conclusion') or '-'}")
        for s in j.get('steps', []):
            mark = {'success': 'OK ', 'failure': 'FAIL', 'skipped': 'SKIP', 'cancelled': 'CANC'}.get(
                s.get('conclusion'), '--  ')
            print(f"      {mark} {s['name']}")

# Release 是否已创建、有哪些资产
print('\n=== Release 资产 ===')
out, err, rc = gh(['release', 'view', 'v0.1.0-test1', '--repo', REPO, '--json',
                   'name,tagName,isDraft,isPrerelease,url,assets'])
if rc != 0:
    print('  （还没创建）', err[:200])
else:
    d = json.loads(out)
    print(f"  名称: {d.get('name')}  tag: {d.get('tagName')}  "
          f"draft={d.get('isDraft')} prerelease={d.get('isPrerelease')}")
    print(f"  地址: {d.get('url')}")
    for a in d.get('assets', []):
        print(f"    {a['name']}  {a['size'] / 1024 / 1024:.2f} MB")
