# 取 CI 失败作业的日志并提取关键行（cargo 的下载/编译噪音不打印）
#
#   python tools/ci_log.py                 # 自动取最近一次运行
#   python tools/ci_log.py <run-id>        # 指定运行
#   python tools/ci_log.py <run-id> <os>   # 指定平台（ubuntu / macos / windows）
#
# 产出：out/ci_<jobid>.log 原始日志；终端打印去噪后的错误上下文。
import json
import re
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'

NOISE = ('Downloaded', 'Downloading', 'Updating', 'Compiling', 'Checking', 'Fresh',
         'Finished', 'Blocking', 'Locking', 'Adding', 'Preparing', 'Extracting')


def gh(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True,
                       encoding='utf-8', errors='replace')
    return r.stdout, r.stderr, r.returncode


def clean(line):
    line = re.sub(r'\x1b\[[0-9;]*m', '', line)
    return re.sub(r'^\d{4}-\d{2}-\d{2}T\S+Z\s*', '', line).rstrip()


def main():
    rid = sys.argv[1] if len(sys.argv) > 1 else None
    want_os = sys.argv[2] if len(sys.argv) > 2 else None

    if not rid:
        out, err, rc = gh(['run', 'list', '--repo', REPO, '--limit', '4',
                           '--json', 'databaseId,headSha,status,conclusion'])
        if rc != 0:
            print('gh 失败：', err[:300])
            return 1
        runs = json.loads(out)
        for r in runs:
            print(f"  {r['databaseId']}  {r['status']:<12} {r['conclusion'] or '-':<12} {r['headSha'][:8]}")
        if not runs:
            print('没有运行记录')
            return 1
        rid = str(runs[0]['databaseId'])

    out, err, rc = gh(['run', 'view', rid, '--repo', REPO, '--json', 'jobs'])
    if rc != 0:
        print('取作业失败：', err[:300])
        return 1
    jobs = json.loads(out).get('jobs', [])

    print(f'\n=== 运行 {rid} 作业 ===')
    for j in jobs:
        print(f"  {j['name']:<26} {j['status']:<12} {j.get('conclusion') or '-'}")

    target = None
    for j in jobs:
        if j.get('conclusion') == 'failure' and (want_os is None or want_os in j['name']):
            target = j
            break
    if target is None:
        print('\n没有匹配的失败作业')
        return 0

    log, err, rc = gh(['api', '--allow-escape-sequences',
                       f'repos/{REPO}/actions/jobs/{target["databaseId"]}/logs'])
    if rc != 0:
        print('取日志失败：', err[:200])
        return 1
    path = rf'D:\RustyNote\out\ci_{target["databaseId"]}.log'
    with open(path, 'w', encoding='utf-8') as f:
        f.write(log)
    lines = log.split('\n')
    print(f'\n失败作业：{target["name"]}')
    print(f'原始日志：{path}（{len(lines)} 行）')

    print('\n=== 错误上下文 ===')
    shown = 0
    for i, raw in enumerate(lines):
        s = clean(raw)
        if not s.strip() or any(n in s for n in NOISE):
            continue
        if s.lstrip().startswith('error') or 'error: ' in s or 'error[' in s:
            shown += 1
            print(f'\n[{i}] {s[:380]}')
            for k in range(i + 1, min(i + 14, len(lines))):
                c = clean(lines[k])
                if c.strip() and not any(n in c for n in NOISE):
                    print(f'      {c[:260]}')
            if shown >= 8:
                break
    if shown == 0:
        print('（没找到 error 行，请看原始日志末尾）')
        for raw in lines[-40:]:
            s = clean(raw)
            if s.strip() and not any(n in s for n in NOISE):
                print(s[:300])
    return 0


sys.exit(main())
