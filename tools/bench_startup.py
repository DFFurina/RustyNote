# 冷启动多次取样：报最小值、中位数与最大值（首次运行磁盘缓存冷，偏慢）
import re
import subprocess
import sys
import time
import os

sys.stdout.reconfigure(encoding='utf-8')
EXE = r'D:\RustyNote\target\release\rustynote.exe'
OUT = r'D:\RustyNote\out'
env = dict(os.environ)
env['RUSTYNOTE_LOG'] = 'info'

samples = []
for i in range(5):
    logp = os.path.join(OUT, 'gui.err')
    with open(logp, 'w', encoding='utf-8') as ef:
        p = subprocess.Popen([EXE, '--open', os.path.join(OUT, 'demo.rnote')],
                             stdout=subprocess.DEVNULL, stderr=ef, env=env)
        total = None
        ready = None
        t0 = time.time()
        while time.time() - t0 < 25:
            time.sleep(0.15)
            try:
                t = open(logp, encoding='utf-8', errors='replace').read()
            except Exception:
                continue
            m = re.search(r'首帧上屏，启动总耗时 ([\d.]+)ms', t)
            if m:
                total = float(m.group(1))
            m2 = re.search(r'窗口与 GPU 就绪，用时 ([\d.]+)ms', t)
            if m2:
                ready = float(m2.group(1))
            if total is not None:
                break
        try:
            p.terminate()
            p.wait(timeout=5)
        except Exception:
            p.kill()
    samples.append((ready, total))
    print(f'  第 {i+1} 次: GPU就绪={ready} ms  首帧={total} ms')

tot = [s[1] for s in samples if s[1] is not None]
if tot:
    tot_sorted = sorted(tot)
    print(f'\n冷启动首帧：最小 {min(tot):.0f} ms / 中位 {tot_sorted[len(tot_sorted)//2]:.0f} ms / 最大 {max(tot):.0f} ms')
