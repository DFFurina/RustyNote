# 冷启动实测：启动 rustynote.exe，收集日志里的启动耗时；无桌面会话时应优雅失败而不是崩
import subprocess, sys, time, os, re

sys.stdout.reconfigure(encoding='utf-8')
EXE = r'D:\RustyNote\target\release\rustynote.exe'
OUT = r'D:\RustyNote\out'
os.makedirs(OUT, exist_ok=True)
log = os.path.join(OUT, 'gui.log')
err = os.path.join(OUT, 'gui.err')

env = dict(os.environ)
env['RUSTYNOTE_LOG'] = 'info'

with open(log, 'w', encoding='utf-8') as lf, open(err, 'w', encoding='utf-8') as ef:
    p = subprocess.Popen([EXE, '--open', os.path.join(OUT, 'demo.rnote')], stdout=lf, stderr=ef, env=env)
    # 等窗口/GPU 初始化日志出现（最多 20 秒）
    t0 = time.time()
    first_ms = None
    deadline = t0 + 20
    while time.time() < deadline:
        time.sleep(0.2)
        if p.poll() is not None:
            break
        try:
            # env_logger 输出到 stderr，两个流都要看
            t = open(log, encoding='utf-8', errors='replace').read() + open(err, encoding='utf-8', errors='replace').read()
        except Exception:
            continue
        if '首帧上屏' in t or '窗口与 GPU 就绪' in t:
            first_ms = int((time.time() - t0) * 1000)
            break
    alive = p.poll() is None
    if alive:
        time.sleep(2)
        p.terminate()
        try:
            p.wait(timeout=5)
        except Exception:
            p.kill()

print('===== GUI 日志 =====')
print(open(log, encoding='utf-8', errors='replace').read())
print('===== GUI stderr =====')
print(open(err, encoding='utf-8', errors='replace').read()[:3000])
print(f'\n进程是否成功存活到出首帧: {"是" if first_ms is not None else "否"}')
print(f'启动到首帧耗时(秒) ~ {first_ms/1000 if first_ms else "n/a"}')
print(f'退出码 = {p.returncode}')
