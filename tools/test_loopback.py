# 两进程离线投屏回环测试（用合成测试图，无需桌面会话）
import subprocess, sys, time, re, os

sys.stdout.reconfigure(encoding='utf-8')
EXE = r'D:\RustyNote\target\release\rnote.exe'
OUT = r'D:\RustyNote\out'
os.makedirs(OUT, exist_ok=True)
host_log = os.path.join(OUT, 'host.log')
host_err = os.path.join(OUT, 'host.err')

env = dict(os.environ)
env['RUSTYNOTE_LOG'] = 'info'

use_test_source = '--test-source' in sys.argv

with open(host_log, 'w', encoding='utf-8') as hf, open(host_err, 'w', encoding='utf-8') as he:
    hp = subprocess.Popen([EXE, 'cast-host', '--seconds', '40', '--quality', 'high'],
                          stdout=hf, stderr=he, env=env)
    pin = None
    for _ in range(80):
        time.sleep(0.25)
        txt = open(host_log, encoding='utf-8', errors='replace').read()
        m = re.search(r'配对码\s+(\d+)', txt)
        if m:
            pin = m.group(1)
            break
    print(f'host pin = {pin}')

    args = [EXE, 'cast-client', '--first', '--pin', pin or '', '--seconds', '15', '--quality', 'medium']
    if use_test_source:
        args += ['--source', 'test']
    res = subprocess.run(args, capture_output=True, text=True, encoding='utf-8',
                         errors='replace', env=env, timeout=90)
    print('===== 发送端输出 =====')
    print(res.stdout)
    err = res.stderr.strip()
    if err:
        # 只打印前 800 字符，抓屏失败会大量刷屏
        print('--- stderr(前 800 字符) ---')
        print(err[:800])
    print(f'client exit = {res.returncode}')

    time.sleep(1)
    hp.terminate()
    try:
        hp.wait(timeout=5)
    except Exception:
        hp.kill()

print('===== 接收端输出 =====')
txt = open(host_log, encoding='utf-8', errors='replace').read()
print(txt)
print('===== 接收端 stderr =====')
print(open(host_err, encoding='utf-8', errors='replace').read()[:2000])

frames = len(re.findall(r'收到帧', txt))
stats = len(re.findall(r'统计', txt))
openh264_warn = len(re.findall(r'OpenH264', txt)) + len(re.findall(r'ParamValidation', txt))

# 结果同时写入 UTF-8 文件，避免控制台编码把中文变成乱码后无法核对
summary = (
    f'收到帧次数={frames}\n'
    f'统计次数={stats}\n'
    f'OpenH264告警数={openh264_warn}\n'
    f'发现连接={"OK" if ("已连接" in txt or "发现设备" in txt) else "NO"}\n'
    f'媒体帧={"OK" if frames > 0 else "NO"}\n'
)
with open(os.path.join(OUT, 'loopback_result.txt'), 'w', encoding='utf-8') as f:
    f.write(summary)
    f.write('\n===== host 完整日志 =====\n')
    f.write(txt)
    f.write('\n===== client 输出 =====\n')
    f.write(res.stdout)

print('===== SUMMARY (ascii) =====')
print(f'frames={frames} stats={stats} openh264_warnings={openh264_warn}')
print(f'discover_connect={"OK" if ("已连接" in txt or "发现设备" in txt) else "NO"}')
print(f'media_frames={"OK" if frames > 0 else "NO"}')
print('detail file: out/loopback_result.txt')

