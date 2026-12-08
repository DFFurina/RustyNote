# 验证记录（实测）

> 本文只记录**实际跑出来的结果**，每条都给出可复现命令。
> 未在真机验证的项目在文末单独列出，不与结论混在一起。

## 0. 环境

| 项 | 值 |
| --- | --- |
| 系统 | Windows 10（非交互式会话，无桌面 / 无 GPU） |
| CPU | 8 核 |
| 内存 | 8192 MB |
| GPU 适配器 | `Microsoft Basic Render Driver`（D3D12 WARP 软件光栅化） |
| Rust | rustc 1.99.1 / cargo 1.99.1（stable-x86_64-pc-windows-msvc） |
| 构建目录 | `CARGO_TARGET_DIR=D:\RustyNote\target`（构建缓存不放系统盘） |
| 环境变量 | `RUST_MIN_STACK=33554432`（共享 target 下 rustc 优化线程偶发栈溢出） |

说明：本机没有真实桌面会话，**屏幕抓取（DXGI/GDI）不可用**，报 `句柄无效 (0x80070006)`。
因此投屏的媒体链路用内置的**合成测试图抓屏源**（`CaptureSource::TestPattern`）验证，
它不走桌面 API，任何机器（含 CI）都能跑。

## 1. 质量门

```powershell
$env:CARGO_TARGET_DIR='D:\RustyNote\target'; $env:RUST_MIN_STACK='33554432'
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --check` | exit 0（无差异） |
| `cargo clippy --workspace --all-targets` | **0 warning / 0 error** |
| `cargo test --workspace` | **418 passed / 0 failed**（另有 2 个 GPU 用例按需 `#[ignore]`） |
| `cargo build --release --workspace` | 成功，`rustynote.exe` 14.0 MB / `rnote.exe` 4.7 MB |

测试分布：

| crate | 用例数 |
| --- | --- |
| foundation | 27 |
| scene | 88 |
| render | 56（+1 忽略，需真 GPU） |
| cast | 89 + 4（集成 e2e） |
| platform | 34 |
| ui | 25 |
| app | 95 |
| cli | 0（靠集成脚本覆盖） |

## 2. 冷启动

```powershell
$env:RUSTYNOTE_LOG='info'
D:\RustyNote\target\release\rustynote.exe --open out\demo.rnote
```

日志实测：

```text
INFO  rustynote] 使用适配器：Microsoft Basic Render Driver
INFO  rustynote] 窗口与 GPU 就绪，用时 192.5491ms
INFO  rustynote] 首帧上屏，启动总耗时 224.5458ms
```

| 指标 | 实测 |
| --- | --- |
| 进程启动 → 窗口 + GPU + egui 就绪 | **192 ms** |
| 进程启动 → 首帧上屏（含打开 3 页课件） | **225 – 246 ms** |

这是在**软件光栅化器**上的数字。真机有独显/集显时不会更慢。
对照原软件：启动链路是多进程（`swenlauncher` → `EasiNote.exe` → `Mirror.exe` → CEF），
分析结论见 `docs/analysis/04-启动与性能剖析.md`。

## 3. 课件流水线（无界面）

```powershell
$rnote = 'D:\RustyNote\target\release\rnote.exe'
& $rnote demo  out\demo.rnote                     # 生成覆盖全部元素类型的演示课件
& $rnote info  out\demo.rnote                     # 只读清单
& $rnote export out\demo.rnote out\exp            # 每页 PNG + 整本 PDF
& $rnote to-png out\demo.rnote out\p1.png
```

实测输出：

```text
已生成 out\demo.rnote
  页数 3 / 元素 11 / 资源 1
  大小 46911 字节
文件        out\demo.rnote
格式        rustynote-deck v1
作者        DFFurina
页数        3
元素数      11
资源数      1
内容哈希    382c71654194d19f6a8ef9606a09d92e208873019c4ec738280c754335fc3948
  已导出 out\exp\demo-p001.png       203.8 KB
  已导出 out\exp\demo-p002.png       543.2 KB   ← 含内嵌图片，说明资源解码与绘制生效
  已导出 out\exp\demo-p003.png       237.8 KB
  已导出 out\exp\demo.pdf            447.1 KB
完成：3 页，用时 3.51s
```

PDF 用自研**基线 JPEG 编码器**（无第三方依赖）压缩页面位图，`rnote info` 里的
`内容哈希` 用于打开时校验容器完整性（哈希不符会明确报错，见
`crates/scene/src/rnote_file.rs` 的 `sha_mismatch_detected` 用例）。

## 4. 离线投屏端到端（两进程回环）

```powershell
# 终端 A：接收端（教师机）
$env:RUSTYNOTE_LOG='info'
& $rnote cast-host --seconds 40 --quality high
# 终端 B：发送端（被投屏的设备），--source test 用合成测试图，无需桌面
& $rnote cast-client --first --pin <终端 A 打印的配对码> --seconds 15 --quality medium --source test
```

也可以一条命令跑完（脚本自己读配对码）：

```powershell
python tools\test_loopback.py --test-source
```

实测结果（`out/loopback_result.txt` 存完整日志）：

```text
frames=206 stats=14 openh264_warnings=0
discover_connect=OK
media_frames=OK
```

接收端日志片段：

```text
接收端已启动
  设备名   ser968835047108
  本机 IP  10.0.129.2
  信令端口 47110
  配对码   446062
状态：等待设备
状态：握手中
已连接 ser968835047108，档位 高清
状态：投屏中
  收到帧 1280x720 keyframe=true  ts=1416685047ms
  收到帧 1280x720 keyframe=false ts=1416685146ms
  ...
状态：已断开
```

发送端日志片段：

```text
正在搜索设备（3 秒）……
发现 1 台设备：
  ser968835047108  id=rn-host-4d69406e @ 10.0.129.2:47110
连接到 ser968835047108 …
使用合成测试图作为抓屏源（无需桌面会话）
已开始投屏，档位 流畅
统计 延迟≈86ms 抓屏6549µs 编码46639µs 已发 19 帧 / 5212 字节
```

逐环节确认：

| 环节 | 实测 |
| --- | --- |
| UDP 局域网自发现 | 通过（客户端发现到 `10.0.129.2:47110`） |
| TCP 信令连接（47110） | 通过 |
| PIN 配对 | 通过（错配对码会被拒，见 `loopback_pin_reject_then_accept_and_stream`） |
| 画质协商 | 通过（请求 `medium`，接收端报 `高清` 档） |
| H.264 编码（openh264，屏幕内容模式） | 通过，`openh264_warnings=0` |
| 17 字节分片头 + UDP 传输 + 乱序重组 | 通过 |
| H.264 解码 | 通过 |
| 会话统计双向上报 | 14 次 |
| 断开与清理 | 通过（`状态：已断开`，接收端会话归零） |

`延迟≈86–158ms` 是发送端按「抓屏 + 编码耗时 + 一个帧周期」估算的**处理延迟**，
不是网络 RTT（离线场景没有回声测量）；`抓屏6.5–10ms` / `编码47–65ms` 是
1280×720 在**软件光栅化 + 无硬件编码**条件下的真实开销。

同一链路的自动化测试也在 `crates/cast/tests/e2e.rs` 里：4 个用例覆盖
握手鉴权、协议版本不匹配拒绝、intra 无损逐像素一致、H.264 通路。

## 5. 环境诊断

```powershell
& $rnote doctor
```

实测输出（节选）：

```text
协议版本        1
系统            windows / x86_64
CPU             8 核
内存            8192 MB
本机 IPv4       10.0.129.2
默认出口 IP     10.0.129.2
-- 显示器 --
  #0 \\.\DISPLAY1   1920x1080 @1.00x32Hz (主)
-- 投屏端口 --
  信令 TCP   47110
  媒体 UDP   47111
  发现 UDP   47112
  组播组     239.255.71.10
-- 网络诊断 --
  组播可用   是
-- 离线热点 --
  可用       是
-- 中文字体 --
  C:\Windows\Fonts\msyh.ttc
  ...
```

## 6. 未在真机验证的部分

以下仅为静态审核（API 签名核对 + 语法校验），需要在对应平台的 CI 上跑一次真实编译：

| 项 | 现状 | 风险 |
| --- | --- | --- |
| macOS 编译与运行 | 未编译 | core-graphics 调用签名 |
| Linux 编译与运行 | 未编译 | `libc::getifaddrs`、pipewire/xcb 链接 |
| 真实屏幕抓取 | 未验证 | 本会话无桌面；代码路径与 `rnote doctor` 枚举一致 |
| 热点开启/关闭 | 未验证 | 需要管理员权限与无线网卡 AP 模式 |
| 硬件编码 | 未验证 | 当前只有 openh264 软编与自研帧内无损 |
| 反向控制注入到真实系统 | 未验证 | 协议与队列已实现，未接系统输入注入 |
| GPU 渲染管线 | 用 `#[ignore]` 用例在 WARP 上跑通 | 真实显卡的驱动差异 |

## 7. 复现脚本清单

| 脚本 | 用途 |
| --- | --- |
| `tools/test_loopback.py` | 两进程离线投屏回环，自动读配对码，产出 `out/loopback_result.txt` |
| `tools/test_gui_startup.py` | 冷启动计时，产出 `out/gui.err` |
| `tools/check_encoding.py` | 全仓编码体检（非法 UTF-8 / GBK 往返乱码 / 丢字节） |
| `tools/check_staged.py` | 提交前检查（大文件、被忽略目录泄漏） |
| `tools/verify_remote.py` | 校验 GitHub 远端提交、作者、文件树 |
| `tools/asm_meta.py` / `meta_report.py` / `us_extract.py` | 原软件程序集元数据与字符串提取（分析用） |
