# 提交前检查：暂存区里有没有不该进仓库的大文件
import subprocess, sys, os

sys.stdout.reconfigure(encoding='utf-8')
os.chdir(r'D:\RustyNote')

out = subprocess.run(['git', 'ls-files'], capture_output=True, text=True, encoding='utf-8', errors='replace')
files = [l for l in out.stdout.split('\n') if l.strip()]
print(f'staged files: {len(files)}')

big = []
total = 0
for f in files:
    if os.path.isfile(f):
        n = os.path.getsize(f)
        total += n
        if n > 512 * 1024:
            big.append((n, f))

print(f'total size: {total/1024/1024:.2f} MB')
if big:
    print('files > 512KB:')
    for n, f in sorted(big, reverse=True):
        print(f'  {n/1024/1024:8.2f} MB  {f}')
else:
    print('no file exceeds 512KB')

# 检查是否漏进了被忽略目录
bad_prefix = ('extracted/', 'decompiled/', 'analysis/', 'crack/', 'target/', 'out/', 'tools/bin/', 'tools/dotnet/', 'tools/ilspy/')
leaked = [f for f in files if f.replace('\\', '/').startswith(bad_prefix)]
print('leaked ignored paths:', leaked[:10] if leaked else 'none')
