#!/usr/bin/env python3
"""离线投屏回环：两个真进程完成「发现 → 配对 → 编码 → 传输 → 解码」。

为什么值得单独跑一个 workflow：`crates/cast` 有 95 个单元测试覆盖协议各层，
`tests/e2e.rs` 覆盖同进程端到端；但「真实 UDP 多播发现 + TCP 信令 + 分片媒体
通道 + openh264 编解码」这一整条链路，只有跑两个真进程才验证得到。

整条链路都在局域网内（多播 239.255.71.10 + 广播发现、TCP 47110 信令、
UDP 47111 媒体），**不依赖外网**——这正是「离线 / 热点直连」要保证的性质。

发送端用 `--source test`（合成图），所以不需要桌面会话，CI 可直接跑。

失败即非零退出：
  1. 发送端没拿到配对码
  2. 接收端一帧都没收到
  3. openh264 有告警

用法：
    python tools/cast_loopback.py --exe <rnote 可执行文件路径> [--out 目录]
"""

import argparse
import os
import re
import subprocess
import sys
import time

sys.stdout.reconfigure(encoding="utf-8")


def default_exe() -> str:
    """按平台猜构建产物路径。"""
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    name = "rnote.exe" if os.name == "nt" else "rnote"
    return os.path.join(root, "target", "release", name)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=default_exe(), help="rnote 可执行文件")
    ap.add_argument("--out", default="cast-loopback-out", help="日志输出目录")
    ap.add_argument("--host-seconds", type=int, default=45, help="接收端运行秒数")
    ap.add_argument("--client-seconds", type=int, default=15, help="发送端运行秒数")
    ap.add_argument("--min-frames", type=int, default=10, help="至少应收到的帧数")
    ap.add_argument("--direct", action="store_true",
                    help="用 --host 直连，完全不启动设备发现（验证多播/广播被禁也能投屏）")
    ap.add_argument("--host-ip", default="127.0.0.1", help="--direct 时的目标地址")
    args = ap.parse_args()

    if not os.path.isfile(args.exe):
        print(f"[FAIL] 找不到可执行文件：{args.exe}")
        return 1
    os.makedirs(args.out, exist_ok=True)
    host_log = os.path.join(args.out, "host.log")
    host_err = os.path.join(args.out, "host.err")

    env = dict(os.environ)
    env["RUSTYNOTE_LOG"] = "info"

    # ---- 接收端：起 cast-host，等它打印配对码 ----
    with open(host_log, "w", encoding="utf-8") as hf, open(
        host_err, "w", encoding="utf-8"
    ) as he:
        hp = subprocess.Popen(
            [args.exe, "cast-host", "--seconds", str(args.host_seconds), "--quality", "high"],
            stdout=hf,
            stderr=he,
            env=env,
        )
        pin = None
        for _ in range(80):
            time.sleep(0.25)
            txt = open(host_log, encoding="utf-8", errors="replace").read()
            m = re.search(r"配对码\s+(\d+)", txt) or re.search(r"pin\s*[:=]\s*(\d+)", txt, re.I)
            if m:
                pin = m.group(1)
                break
        print(f"host pin = {pin}")

        # ---- 发送端：合成图，不需要桌面 ----
        # 直连模式完全不启动发现：多播/广播被禁的网络（教室 WiFi 常见）里
        # 自动发现一台设备都收不到，只有手输对方地址能连上。
        if args.direct:
            target_args = ["--host", args.host_ip]
            print(f"直连模式：--host {args.host_ip}（跳过设备发现）")
        else:
            target_args = ["--first"]
        res = subprocess.run(
            [
                args.exe,
                "cast-client",
                *target_args,
                "--pin",
                pin or "",
                "--seconds",
                str(args.client_seconds),
                "--quality",
                "medium",
                "--source",
                "test",
            ],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=env,
            timeout=args.client_seconds + 90,
        )
        print("===== 发送端 stdout =====")
        print(res.stdout)
        if res.stderr.strip():
            print("--- 发送端 stderr（截断 800 字符） ---")
            print(res.stderr.strip()[:800])
        print(f"client exit = {res.returncode}")

        time.sleep(1)
        hp.terminate()
        try:
            hp.wait(timeout=5)
        except subprocess.TimeoutExpired:
            hp.kill()

    txt = open(host_log, encoding="utf-8", errors="replace").read()
    print("===== 接收端日志 =====")
    print(txt)

    frames = len(re.findall(r"收到帧", txt))
    openh264_warn = len(re.findall(r"OpenH264", txt)) + len(re.findall(r"ParamValidation", txt))
    # 直连模式下接收端不会出现「发现设备」，成功判据只有帧数
    discovered = "直连" if args.direct else ("OK" if ("已连接" in txt or "发现设备" in txt) else "NO")

    # ---- 断言 ----
    fails = []
    if pin is None:
        fails.append("发送端没拿到配对码（发现/信令没起来）")
    if frames < args.min_frames:
        fails.append(f"收到帧数 {frames} < 期望 {args.min_frames}")
    if openh264_warn > 0:
        fails.append(f"openh264 告警 {openh264_warn} 条")

    summary = (
        f"模式={'直连（跳过发现）' if args.direct else '设备发现'}\n"
        f"发现并连接={discovered}\n"
        f"收到帧={frames}\n"
        f"openh264告警={openh264_warn}\n"
        f"client退出码={res.returncode}\n"
    )
    with open(os.path.join(args.out, "loopback_result.txt"), "w", encoding="utf-8") as f:
        f.write(summary)
        f.write("\n===== host 完整日志 =====\n")
        f.write(txt)
        f.write("\n===== client stdout =====\n")
        f.write(res.stdout)

    print("===== SUMMARY =====")
    print(summary.rstrip())
    if fails:
        for x in fails:
            print(f"[FAIL] {x}")
        return 1
    print("[PASS] 离线投屏回环：发现 → 配对 → 编码 → 传输 → 解码 全通")
    return 0


if __name__ == "__main__":
    sys.exit(main())
