import json
import subprocess
import sys

sys.stdout.reconfigure(encoding='utf-8')
REPO = 'DFFurina/RustyNote'
tag = sys.argv[1] if len(sys.argv) > 1 else 'v0.1.0-test2'

r = subprocess.run(['gh', 'release', 'view', tag, '--repo', REPO, '--json',
                    'name,tagName,isDraft,isPrerelease,url,assets'],
                   capture_output=True, text=True, encoding='utf-8', errors='replace')
if r.returncode != 0:
    print('取 release 失败:', r.stderr[:300])
    sys.exit(1)
d = json.loads(r.stdout)
print('Release:', d['name'])
print('tag    :', d['tagName'])
print('draft  :', d['isDraft'], ' prerelease:', d['isPrerelease'])
print('页面   :', d['url'])
print('\n资产：')
for a in d['assets']:
    print(f"  {a['name']:<48} {a['size'] / 1024 / 1024:6.2f} MB")
    print(f"      {a['url']}")
