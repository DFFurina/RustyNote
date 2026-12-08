# 校验 GitHub 远端仓库状态：提交、作者、文件树、关键文件是否到位
import json, subprocess, sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'


def gh_json(args):
    r = subprocess.run(['gh'] + args, capture_output=True, text=True, encoding='utf-8', errors='replace')
    if r.returncode != 0:
        print('gh 失败:', r.stderr[:400])
        return None
    return json.loads(r.stdout)


print('=== 仓库信息 ===')
info = gh_json(['repo', 'view', REPO, '--json', 'name,url,visibility,defaultBranchRef,pushedAt'])
if info:
    print('名称:', info['name'])
    print('可见性:', info['visibility'])
    print('默认分支:', info['defaultBranchRef']['name'])
    print('地址:', info['url'])

print('\n=== 提交 ===')
commits = gh_json(['api', f'repos/{REPO}/commits'])
if commits:
    print('提交数:', len(commits))
    for c in commits[:3]:
        a = c['commit']['author']
        print(f"  {c['sha'][:8]}  {c['commit']['message'].splitlines()[0]}")
        print(f"          作者 {a['name']} <{a['email']}>  {a['date']}")

print('\n=== 文件树 ===')
tree = gh_json(['api', f'repos/{REPO}/git/trees/main?recursive=1'])
if tree:
    blobs = [t for t in tree['tree'] if t['type'] == 'blob']
    print('远端文件数:', len(blobs))
    print('远端总字节: {:,}'.format(sum(t.get('size', 0) for t in blobs)))
    tops = {}
    for t in blobs:
        top = t['path'].split('/')[0]
        tops[top] = tops.get(top, 0) + 1
    print('顶层分布:')
    for k, v in sorted(tops.items(), key=lambda x: -x[1]):
        print(f'  {k:<16} {v}')
    must = [
        'Cargo.toml', 'Cargo.lock', 'README.md', 'LICENSE', 'CONTRIBUTING.md',
        '.gitignore', '.gitattributes',
        '.github/workflows/ci.yml', '.github/workflows/release.yml',
        'crates/foundation/src/lib.rs', 'crates/foundation/src/cast_proto.rs',
        'crates/scene/src/lib.rs', 'crates/render/src/lib.rs',
        'crates/cast/src/lib.rs', 'crates/platform/src/lib.rs',
        'crates/ui/src/lib.rs', 'crates/app/src/main.rs', 'crates/cli/src/main.rs',
        'docs/architecture.md', 'docs/roadmap.md',
        'docs/analysis/03-投屏链路剖析.md', 'scripts/build.ps1', 'scripts/build.sh',
    ]
    paths = {t['path'] for t in blobs}
    print('\n关键文件检查:')
    missing = [m for m in must if m not in paths]
    for m in must:
        print(f"  {'OK ' if m in paths else 'MISS'} {m}")
    print('\n结论：', '全部到位' if not missing else f'缺失 {missing}')

print('\n=== 远端文件是否含被忽略的目录 ===')
if tree:
    leaked = [t['path'] for t in tree['tree'] if t['path'].split('/')[0] in ('extracted', 'decompiled', 'analysis', 'crack', 'target', 'out')]
    print('泄漏:', leaked if leaked else '无')
