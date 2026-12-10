# RustyNote

用 Rust 重写希沃白板（EasiNote）核心流程的跨平台离线互动白板 + 投屏工具：单进程、零账号、局域网直连。

An offline-first interactive whiteboard and screen-casting tool for Windows, macOS and Linux, rewritten in Rust.

[![CI](https://img.shields.io/badge/CI-GitHub%20Actions-2088FF)](.github/workflows/ci.yml)
[![Release](https://img.shields.io/badge/release-v0.1.0-2EA043)](https://github.com/DFFurina/RustyNote/releases)
[![License](https://img.shields.io/badge/license-MIT-green)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.82%2B-orange)](Cargo.toml)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)](docs/architecture.md)

## 为什么有这个项目

原软件（希沃白板 EasiNote5）在教室里确实好用，但工程形态上有几个绕不过去的问题，RustyNote 逐条给出对应做法：

| 原软件的问题 | RustyNote 的做法 |
| --- | --- |
| 联网依赖重：账号、云课件、云信令构成必须打通的链路 | 全本地。无账号体系、无云服务、无 STUN/TURN；发现与信令都在局域网内完成，热点下完全离线可用 |
| CefSharp + 多进程：界面与课件渲染跑在 .NET/CEF 的多进程树里，启动与内存代价高 | 单进程 Rust：`winit` 窗口 + `egui` 界面 + `wgpu` 渲染，启动路径上不初始化任何 Web 运行时 |
| 启动慢：冷启动要等运行时、插件与云连接就绪 | 启动路径只做必要的目录/字体探测；release profile 开 `lto = "thin"`、`codegen-units = 1`、`strip = true`、`panic = "abort"` |
| 只有 Windows：课件与投屏能力绑死在 Win32/.NET | 三平台同一套 crate 分层，Windows / macOS / Linux 都能编译运行，平台差异全部收敛在 `crates/platform` |
| 投屏依赖公网打点：走云信令 + STUN/TURN，学校网一断就投不了 | 局域网直连：UDP 组播 + 广播自动发现、TCP 行分隔 JSON 信令、自有分片媒体通道；一台设备开热点、另一台连上即可投屏 |

## 核心特性

### 白板

- 工具集（`foundation::Tool`）：选择 / 手写笔 / 荧光笔 / 智能笔 / 橡皮（按对象、按轨迹）/ 文字 / 图形 / 直线箭头 / 图片 / 文档页 / 截图到手写页 / 激光笔 / 手型拖动 / 放大镜，共 15 项。
- 图形（`foundation::ShapeKind`）共 19 种：矩形、圆角矩形、椭圆、三角形、直角三角形、菱形、五边形、六边形、五角星、心形、箭头、双向箭头、括号、圆柱、平行四边形、梯形、十字、对勾、云。
- 智能笔：按包围盒填充率与直线度判定，把手写轨迹吸附成标准图形。
- 页面与文档：多页、页面栏缩略图、复制/删除/移动页、页面尺寸（默认 1600×900）、页面命名。
- 背景样式（`foundation::BackgroundStyle`）共 8 种：纯色、方格纸、点阵、田字格、拼音四线格、英语四线格、五线谱、横线纸，可配底色。
- 撤销重做：每页独立历史栈，深度上限 200 步；小页存整页快照，超过 400 个元素自动切换为元素级差分。
- 导出：PNG（单页 / 多页，可选裁剪内容包围盒、透明背景、缩放倍率）与 PDF（自写 PDF 写出器，逐页嵌入 JPEG 或无损 RGB）。
- 课件格式 `.rnote`：zip 容器 = `rnote.json` 清单 + `deck.json.zst`（zstd 压缩的整份文档）+ `assets/<内容哈希>.<ext>` 原样资源，带 deck 的 sha256 完整性校验。
- 资源按内容哈希去重（sha256 前 12 字节十六进制 + 扩展名），解码后位图走 512 MB 像素预算的 LRU 淘汰。

### 投屏

- 自动发现：UDP 组播 `239.255.71.10:47112` + 有限广播双通道，广播周期 900 ms，设备 6 s 无心跳即离线；组播被禁用的热点环境自动靠广播兜住。
- 离线握手：TCP `47110` 行分隔 JSON（`MessageBase`），显式协议版本 `PROTOCOL_VERSION = 1` 与能力位图交集协商。
- 配对码：接收端展示配对码（`ConnectionRequest.pin`），错误码区分 `BAD_PIN(-2)`、`PROTOCOL_MISMATCH(-3)`、`BUSY(-4)`、`REJECTED(-5)`。
- 媒体通道：UDP `47111`，17 字节分片头，单分片 payload ≤ 1200 字节（避免 IP 层再分片），单帧上限 32 MB。
- 画质档（`QualityPreset`）5 档：极速（无损）/高清/流畅/省流/极省流 = 2560×1440@60 不限码率 / 1920×1080@60 12 Mbps / 1920×1080@30 6 Mbps / 1280×720@30 2.5 Mbps / 960×540@12 800 kbps。
- 编码双路径：openh264 实时 H.264（带宽优先），初始化失败或不可用时回退自研帧内无损（变化区 + lz4/zstd，延迟优先，魔数 `RNI1`）。
- 画质自适应：接收端 `QUALITY_REQUEST` 换档；发送端按延迟 / 丢包 / 编码耗时升降档——升档需连续 6 个好样本，降档首个坏样本立即生效。
- 反向控制：`REMOTE_INPUT` 传指针（含压力、滚轮、双击）、键盘、整段手势轨迹，弱网下按时间重放比逐点更稳。
- 多屏：能力位支持多显示器分别投屏；抓屏源支持主屏、指定显示器、虚拟桌面任意矩形区域。
- 热点离线：`HotspotController` 在 Windows 用 `netsh wlan hostednetwork`、macOS 用 Internet Sharing、Linux 用 `nmcli` 控制，全过程不访问公网。
- 统计：`STATS_REPORT` 上报帧数 / 丢帧 / 字节数 / 抓屏与编码耗时 / 端到端延迟估计，UI 侧可直接展示；`diagnose()` 输出网卡清单、可用投屏地址与组播可用性。

### 跨平台 / 离线 / 启动速度

- 三平台：Windows、macOS、Linux 同一套 crate 边界，CI 三平台矩阵编译 + 测试。
- 离线：不引入任何外部服务，没有云信令、没有遥测、没有账号；热点场景只需两台设备处于同一链路。
- 启动速度与流畅度是硬指标：release 构建开 LTO 与单 codegen unit（见 `Cargo.toml`），渲染走 wgpu 增量批次，导出与缩略图走 CPU 软渲染，不阻塞窗口。
- 实测（Windows 10 / D3D12 WARP 软件光栅化 / 8 核）：冷启动到首帧 **229–274 ms**（5 次取样，窗口与 GPU 就绪 205–244 ms）；两进程离线投屏回环一次会话收到 **207 帧** 1280×720；418 个测试在 Windows / macOS / Linux 三个平台全绿。完整数据与复现命令见 [docs/verification.md](docs/verification.md)。

## 快速开始

```bash
# 克隆与构建
git clone https://github.com/DFFurina/RustyNote.git
cd RustyNote
cargo build --release

# 启动图形主程序
cargo run -p rustynote-app --release

# 或用构建脚本（会设置独立的 CARGO_TARGET_DIR 并把二进制收进 dist/）
powershell -File scripts/build.ps1 -Mode release   # Windows（PowerShell 7+ 可直接用 pwsh scripts/build.ps1）
bash scripts/build.sh release                      # macOS / Linux
```

命令行工具 `rnote`（`crates/cli`，无界面场景：服务器端投屏收发、批量导出、环境诊断）：

| 命令 | 用途 | 主要参数 |
| --- | --- | --- |
| `rnote doctor` | 打印环境与网络诊断：系统/机器码/本机 IP、显示器枚举、投屏端口、组播可用性、热点能力、中文字体、编码能力 | 无 |
| `rnote demo [out.rnote]` | 生成一个覆盖各类元素的演示课件，用于验证渲染与导出链路 | 输出路径（默认 `demo.rnote`） |
| `rnote info <file.rnote>` | 只读清单：格式版本、页数、元素数、资源数、标题、作者、deck 校验值 | 无 |
| `rnote export <file.rnote> <dir>` | 导出每页 PNG 与整本 PDF（PDF 内嵌自研 JPEG） | 输出目录 |
| `rnote to-png <file.rnote> <out.png>` | 只导出第一页 PNG | 输出文件 |
| `rnote cast-host` | 作为接收端起一个无界面投屏服务（广播自身、校验配对码、收媒体并解码） | `--no-pin`、`--quality <档>`、`--seconds N` |
| `rnote cast-client <设备ID\|--first>` | 作为发送端投屏到指定设备；`--first` 连第一台发现到的设备 | `--pin <配对码>`、`--quality <档>`、`--seconds N`、`--source test`、**`--host <IP>`（直连，见下）** |
| `rnote hotspot <on\|off\|status>` | 离线热点开关（Windows netsh / macOS 共享 / Linux nmcli） | `--ssid S`、`--pass P` |

**`--host <IP>` 是离线投屏的最后一道保险。** 走它时**完全不启动设备发现**——教室 WiFi 常把多播/广播关掉，那种网络里设备列表是空的，但**只要知道对方 IP 就能直连**（信令与媒体端口是协议固定的，所以一个地址就够）。`rnote doctor` 会打印组播是否可用；**组播不可用不代表投屏不可用，只是必须手输 IP**。

```bash
# 例：先确认网络是否支持组播、热点是否可用
rnote doctor

# 例：生成演示课件并导出
rnote demo out/demo.rnote
rnote export out/demo.rnote out/exp        # out/exp/demo-p001.png … out/exp/demo.pdf

# 例：接收端待机，另一台设备用配对码连上投屏（两个进程，全离线）
rnote cast-host --quality high --seconds 40
rnote cast-client --first --pin <上一条打印的配对码> --seconds 15 --source test
```

`--source test` 用内置合成测试图代替抓屏，因此在没有桌面会话的机器（CI、无人值守主机）上也能验证整条媒体链路。两进程回环的实测数据见 [docs/verification.md](docs/verification.md)。

`cargo fmt --all -- --check` 已全量通过，CI 里是硬校验项（见 [CONTRIBUTING.md](CONTRIBUTING.md)）。

实现状态（2026-12-08 核对）：`crates/app` 的 `rustynote` 入口与 `crates/cli` 的 `rnote` 入口都已落地，上表命令全部可用，并已在本地逐条跑通（演示课件生成 / 导出 PNG+PDF / 两进程离线投屏回环 / 冷启动计时），实测数据见 [docs/verification.md](docs/verification.md)；后续计划见 [docs/roadmap.md](docs/roadmap.md)。

提交前本地跑一遍：

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI 里这三项都是硬校验（零警告、全绿），详见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 三平台说明

### Windows

- 工具链：`rustup` 默认的 `stable-x86_64-pc-windows-msvc`，需要 MSVC 构建工具（Visual Studio Build Tools / C++ 生成工具）。
- 运行：**Release 产物用静态 CRT 链接**（`RUSTFLAGS=-C target-feature=+crt-static`），解压即用，不需要装 VC++ 运行库。自己 `cargo build --release` 时若不加这条，就需要目标机器上有 vcruntime140.dll。
- 渲染走系统图形驱动（wgpu 自动选择后端），抓屏用 xcap，无需额外授权。
- 显示器与 DPI：`EnumDisplayMonitors` + `GetMonitorInfoW` + `GetDpiForMonitor`（取不到 DPI 时退到注册表 `LogPixels`，再兜底 `GetSystemMetrics`）。
- 自启动：写 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`（经 `reg` 命令读写）。
- 热点：`netsh wlan set hostednetwork mode=allow ssid=... key=...` + `netsh wlan start hostednetwork`，需要无线网卡驱动仍支持承载网络（部分新驱动已移除该能力）。

### macOS

**产物是 `macos-arm64`（Apple Silicon）。Intel Mac 需要自己从源码构建** ——
本机 `cargo build --release` 出来的就是 x86_64 产物。

原因：**GitHub Actions 已退役 Intel 的 macOS runner**（最后的 `macos-13` 也在退场），
CI 里产不出 x86_64 的 mac 包。这是环境限制，不是漏了 —— 但**不写出来就是误导**：
文件名里的架构来自 `uname -m`，所以它不会说谎，可下载页不会替你解释这件事。

- 工具链：`rustup` stable。
- **未做代码签名与公证**，从 Release 下载后需要去掉隔离标记：`xattr -dr com.apple.quarantine ./rustynote ./rnote`。
- 生成的应用需要 **屏幕录制权限**（系统设置 → 隐私与安全性 → 屏幕录制），否则枚举显示器与抓屏会失败。
- 显示器与 DPI：core-graphics 的 `CGDisplay` 取几何、物理像素与刷新率，缩放系数 = 物理宽 / 逻辑宽。
- 休眠抑制：`caffeinate` 子进程；自启动：`~/Library/LaunchAgents/com.dffurina.rustynote.plist`。
- 热点：需要人工在「共享 - 互联网共享」中开启，脚本侧经 `sudo -n` 改 NAT 配置并重启 `com.apple.InternetSharing`。

### Linux

- 会话：X11 或 Wayland 都要能跑。显示器枚举优先 `xrandr --query`，失败时读 `/sys/class/drm/<连接器>/modes`；缩放系数取 `GDK_SCALE`。
- 构建期系统依赖（wgpu / winit / xcap / openh264 需要，CI 里装的就是这组）：

  ```bash
  sudo apt-get install -y libxkbcommon-dev libwayland-dev libx11-dev \
    libxrandr-dev libxi-dev libxcursor-dev libssl-dev libasound2-dev \
    libudev-dev pkg-config libxcb1-dev libxcb-randr0-dev libxcb-shm0-dev \
    libpipewire-0.3-dev libspa-0.2-dev nasm \
    libegl1-mesa-dev libgl1-mesa-dev libgles2-mesa-dev libxkbcommon-x11-dev \
    libgbm-dev libdrm-dev
  ```

  说明：`xcap 0.9` 在 Linux 会编译 PipeWire 绑定，其 build.rs 用 pkg-config 找 `libpipewire-0.3`；`openh264-sys2` 在 x86_64 上需要 `nasm`；`wgpu` 依赖 `khronos-egl`（找 `egl.pc`，来自 `libegl1-mesa-dev`），链接期还需要 `libgbm`。
- 运行期还需图形栈的共享库（`libegl1`、`libgbm1`、`libgl1`、`libgles2`、`libxkbcommon0`、`libxcb*`、`libwayland-client0`），多数桌面发行版自带。
- **产物的 glibc 基线**：CI 在 `ubuntu-latest`（当前是 24.04 系）上构建，所以二进制
  **链接的是较新的 glibc**。在更旧的发行版上可能报 `GLIBC_2.xx not found`；
  **非 glibc 的发行版（Alpine 等 musl 系）不能直接跑**。这两种情况都请**从源码构建**
  （`cargo build --release`），那是针对本机 libc 原生链接的。
  （这里不写具体 glibc 版本号：那要跑 `ldd --version` 才知道，而我不在没有验证的情况下
  写死一个数字。）
- 自启动：`~/.config/autostart/rustynote.desktop`；休眠抑制：`systemd-inhibit`。
- 热点：`nmcli`（需要 `NetworkManager` 与支持 AP 模式网卡）。

- 运行期可选外部工具：`xdotool`（读光标位置，缺失时返回 None 并降级）、`systemd-inhibit`（休眠抑制）、`nmcli`（NetworkManager 控制热点）。
- 自启动：`~/.config/autostart/*.desktop`；配置 / 缓存 / 数据目录遵循 XDG 与 `directories`，Linux 下应用目录名遵循小写惯例 `rustynote`。
- 本项目不带托盘 / appindicator，因此不需要 `libayatana-appindicator` 之类的依赖。

## 关于防火墙（**首次运行会弹窗，必须允许**）

投屏走三个固定端口：**UDP 47112**（发现）· **TCP 47110**（信令）· **UDP 47111**（媒体）。

**Windows 首次监听这些端口时，系统防火墙会弹窗询问**；**macOS 也会为入站连接弹一次**。
**必须允许**，否则被发现/信令/媒体中的某一环会被静默拦掉 —— 表现是"设备列表空"或
"连上但没画面"，而**不会**有任何错误提示。

### 一个没兑现的设计意图，说清楚比较好

分析文档里写着（`06-RustyNote 对照与取舍.md`）：

> 防火墙修复工具 | **不做**（改设计：**固定端口 + 安装期规则**） | 工具是补丁，不是方案

**"固定端口"做到了**（三个常量，不是随机端口 —— 这确实避免了原软件"动态端口反复弹窗"
的问题）。**但"安装期规则"没有实现**，而且**它没有实现的前提**：

> **RustyNote 是 zip / tar.gz 解压即用，根本没有安装器。**

所以没有"安装期"可以写规则。结果就是：**用户第一次投屏要自己点一次"允许"** ——
这不是缺陷，但**是必须在文档里说清的事**，否则用户遇到"设备列表是空的"时，
会以为是网络或热点的问题（而 `rnote doctor` 也检查不到防火墙状态）。

**要连这一步都省掉**，需要的是安装器或首次运行时提权写规则 —— 那是另一个决定，
不是这一版能顺手带上的。

## 离线投屏原理

全链路不依赖任何公网服务，`crates/foundation/src/cast_proto.rs` 是唯一的协议来源。一次投屏的时间线：

1. **发现**（UDP `47112`，周期 900 ms）：接收端（Host）周期广播 `RustyNote_Announce`（`DiscoverPacket`：device / name / port / media_port / protocol / caps / need_pin / busy）；发送端（Client）周期广播 `RustyNote_Discover`。组播地址 `239.255.71.10`，组播不可用时回退 `255.255.255.255` 有限广播；Host 收到 `RustyNote_Discover` 后立即单播回 `RustyNote_Announce`。设备表 TTL 6 s，每 500 ms 清理一次。
2. **握手**（TCP `47110`，行分隔 JSON）：Client 建连后发 `EXCHANGE_CONNECTION(701)`（`ConnectionRequest`：name / uid / version / protocol / session_id / pin / caps），Host 校验配对码与协议版本，回 `EXCHANGE_CONNECTION_REPLY(702)`（`ConnectionReply`：code / reason / caps / quality / screen）。连接建立即双方能力位取交集。
3. **SDP / 候选交换**：局域网直连场景下 Client 直接连 Host 的媒体端口（`47111`），`START_MIRROR(11)` 携带 `StartMirrorRequest`（`quality` 生效，`offer` / `candidates` 留空）。带 `offer` / `answer` 的 `START_MIRROR_REQUEST(711)` / `START_MIRROR_REPLY(712)` 与 `RECEIVE_CANDIDATES(51)` / `SEND_CANDIDATES(52)`、`RECEIVE_CANDIDATES_REQ(713)` / `SEND_CANDIDATES_REQ(714)` 全部保留给中继与兼容场景，此时只走主机候选（`IceConfig.host_only`）。
4. **媒体帧**（UDP `47111`）：抓屏（xcap，RGBA8）-> 变化区域检测 -> 编码（openh264 H.264 或自研帧内无损）-> 17 字节分片头切片 -> 接收端重组 -> 解码 -> 预览 / 上屏。
5. **反向控制与质量反馈**（同一条 TCP 控制面）：`REMOTE_INPUT(1000)` 投递指针 / 键盘 / 手势；`QUALITY_REQUEST(1002)` 换档；`STATS_REPORT(1003)` 上报统计；`HEARTBEAT(0)` 双向保活；`REQUEST_KEYFRAME(1009)` 丢包恢复；`DISCONNECT_REQUEST(30)` 断开。

```mermaid
sequenceDiagram
    autonumber
    participant H as 教师端 Host · 接收端
    participant C as 学生端 Client · 被投屏端

    Note over H,C: 阶段 1 发现 · UDP 47112 · 组播 239.255.71.10 + 255.255.255.255 广播兜底
    H-->>C: action=RustyNote_Announce · DiscoverPacket
    C-->>H: action=RustyNote_Discover
    H->>C: action=RustyNote_Announce · 单播应答

    Note over H,C: 阶段 2 握手 · TCP 47110 · 行分隔 JSON MessageBase
    C->>H: id=701 EXCHANGE_CONNECTION · ConnectionRequest pin+caps+protocol
    H->>C: id=702 EXCHANGE_CONNECTION_REPLY · ConnectionReply code+caps+quality

    Note over H,C: 阶段 3 SDP 与候选交换 · 局域网直连时 offer/answer 留空
    C->>H: id=711 START_MIRROR_REQUEST · StartMirrorRequest
    H->>C: id=712 START_MIRROR_REPLY · StartMirrorReply
    C->>H: id=713 RECEIVE_CANDIDATES_REQ
    H->>C: id=714 SEND_CANDIDATES_REQ
    C->>H: id=11 START_MIRROR · quality=QualityRequest

    Note over H,C: 阶段 4 媒体帧 · UDP 47111 · 17 字节 FragHdr · payload ≤ 1200 字节
    C->>H: frame_id ts_ms flags frag_idx frag_total payload_len + payload
    H-->>C: id=1009 REQUEST_KEYFRAME · 丢包恢复

    Note over H,C: 阶段 5 反向控制与质量反馈 · 同一条 TCP 控制面
    C->>H: id=1000 REMOTE_INPUT · PointerEvent / KeyEvent / Gesture
    H->>C: id=1002 QUALITY_REQUEST · QualityRequest
    C->>H: id=1003 STATS_REPORT · StatsReport
    C->>H: id=0 HEARTBEAT
    C->>H: id=30 DISCONNECT_REQUEST
```

投屏前的抓包对照分析见 [docs/analysis/03-投屏链路剖析.md](docs/analysis/03-投屏链路剖析.md)（独立分支产出，与原软件链路逐条比对）。

## 仓库结构

```
RustyNote/
├─ crates/
│  ├─ foundation/   基础类型与投屏协议：几何 / 颜色 / 元素模型 / 工具枚举 / cast_proto
│  ├─ scene/        文档状态、撤销重做、资源库、.rnote 读写、PNG + PDF 导出
│  ├─ render/       wgpu 轨迹 / 图形 / 文字绘制，字形缓存，CPU 软渲染回退
│  ├─ cast/         局域网发现、离线握手、抓屏编码、低延迟媒体通道、热点控制
│  ├─ platform/     显示器 / DPI / 剪贴板 / 文件对话框 / 启动项 / 系统字体（三平台实现）
│  ├─ ui/           egui 界面：工具栏、顶栏、页面栏、投屏面板、设置、主题、国际化
│  ├─ app/          主程序 rustynote：窗口事件循环、输入分发、工具会话、视口控制
│  └─ cli/          命令行 rnote：投屏收发、格式转换、诊断
├─ scripts/         build.ps1（Windows）/ build.sh（macOS、Linux）
├─ docs/            architecture.md、verification.md、roadmap.md、analysis/（原软件链路分析）
├─ .github/         workflows/ci.yml、workflows/release.yml
├─ Cargo.toml       工作区成员、依赖锁定（[workspace.dependencies]）、release profile
└─ LICENSE          MIT
```

各 crate 的职责边界、依赖方向、性能预算与线程模型见 [docs/architecture.md](docs/architecture.md)。

## 构建 / 测试

```bash
# 全工作区构建
cargo build --release --workspace

# 单元测试（含 foundation / scene / render / cast / platform 的模块级测试）
cargo test --workspace

# 静态检查，CI 与本地都以零警告为准
cargo clippy --workspace --all-targets -- -D warnings

# 格式化（提交前必跑）
cargo fmt --all
```

最低支持版本（MSRV）为 Rust 1.82，edition 2021。

## 现在能用什么

**这些是 CI 上验证过的**（不是"写了代码"）：

| 能力 | 怎么验的 |
| --- | --- |
| 写字 / 画图形 / 橡皮 / 撤销重做 | 单元测试 + GUI 自测 |
| 页面增删改、复制、拖拽排序、缩放平移、演示全屏 | 单元测试 |
| 表格**增删行列**、思维导图、形状批量样式、文字样式、翻转、克隆 | 单元测试 |
| `.rnote` 存读、PNG / PDF 导出 | 单元测试 + GUI 自测里真导一次 |
| **录制 MP4** | **CI 里用 `ffprobe` 独立验证**（`codec_name=h264`、宽高、帧数） |
| 投屏：离线直连、自适应画质、按键遥控、**指针手势遥控**、**画面铺到白板批注**、**录制投屏流** | cast 的回路测试 + GUI 自测 |
| 读希沃课件容器（`--probe-enbx`）、解出素材（`--extract-enbx`） | 单元测试（**自造 OPC 包**，不需要真样本） |
| 设置窗口 / 截图 / 开机自启 / 数据目录 / 最近打开 | 单元测试 |
| 三平台打包 | Release 工作流产出 Windows zip / macOS tar.gz / Linux tar.gz |

**启动耗时**：CI 软件渲染下 Linux 约 130ms、Windows 约 250ms（`--bench-startup`）。
**交互耗时**：建形状 ~7µs、撤销 ~2µs（`--bench-interaction`）。都是趋势参考，
共享 runner 抖得厉害，不代表真机。

## 已知问题

- **屏幕抓取依赖真实桌面会话**：无交互桌面的环境（服务会话、CI）会报 `句柄无效
  (0x80070006)`。CI 里用 `--source test` 的合成测试图验证媒体链路。
- **「开机启动」的显示值只在启动时同步一次**。用户在系统设置里手改，面板不会
  立刻反映（要重开面板或重启）。不每帧读是因为那是查注册表 / 写文件。
- **「窗口标题」里的脏标记永远不出现**。`main.rs` 会按 `is_dirty()` 加 `*`，
  但标题的唯一来源（`BridgeEvent::Title`）**cast 侧从不发**。消费点有了、无人发。
- **投屏的隐私开关在网络层生效**，但「允许反向控制」关掉后，对端会收到
  `{accepted:false}`；**旧版对端可能不认识这条**（`REMOTE_INPUT_REPLY`
  以前从没人发过）。
- **macOS / Linux 的热点开启与真实抓屏没在真机验过**，只有 API 级核对与 CI 编译
  （清单见 [docs/verification.md](docs/verification.md)）。
- 渲染层文字在放大视图下按世界字号栅格化（放大是插值）；导出时才按倍率重新排版。
  要放大也锐利需把 `view.scale` 并入字形缓存键（会显著增大缓存）。

## 明确没做的，以及为什么

**这三件事都需要产品决策，不是工程能力问题：**

| 没做 | 为什么 |
| --- | --- |
| **音频通道** | macOS 不允许在没有虚拟设备的情况下抓系统音频。做了一半就破坏"三平台一致"这个前提。 |
| **多媒体播放**（音视频） | 要引视频解码器，安装包从 9MB 涨到几十 MB。**值不值由你定。** |
| **学科工具**（§8 那 10 项 + §2.3 那 22 项） | 要先知道**做哪科**、做哪几个。全套做完是几个月的量。 |

**这两件是工程量大，不是不肯做：**

| 没做 | 量级 |
| --- | --- |
| 投屏的**独立全屏窗口** | 需要第二窗口 + 独立渲染目标，是另一个量级的重构。（变通做法「画面铺到白板批注」已经能用。） |
| 场景增量同步 / 远端窗口控制 | 协议常量在，但没有收发方；要做完整的状态机。 |

**其余缺口**：`09-功能覆盖对照.md` 里逐条列着，**而且那份表现在是脚本数的**（`tools/recount_coverage.py`），不是手算的。当前 **56 已实现 / 15 部分 / 116 未实现（187 项，30%）**。

### 这个数字值得说明

这个数**只能由脚本给出**：`tools/recount_coverage.py` 是唯一来源（此前的表写过 38 / 21 / 130，后来重核成 51 / 18 / 118，现在是 54 / 15 / 118）—— **手写这个数字必然漂移**，`check_coverage_numbers.py` 会在 CI 里检查文档里的数与脚本数是否一致（`verify_coverage.py` 管的是另一件事：文档判「未实现」的条目，代码里是不是已经有命中了）。
**差别不是这期间做完了多少功能** —— 是原表本身写错了：把已接线的写成未实现、
把有实现的写成空 arm、把伪缺口当真缺口。**我把那个假数字纠正过来了。**

## 下一步

主线上剩下三件事，**每一件都会显著改变产品形态，所以我不替你决定**：

1. **要不要引视频解码器**（体积 9MB → 几十 MB）
2. **先做哪科的教学工具**（语文 / 数学 / 英语各是一套）
3. **保不保 Win7 / 32 位**（当前需要 Win10+；保它要动架构，前面全部要重验）

完整三档清单（已具备 / 下一版计划 / 暂不做及理由）见 [docs/roadmap.md](docs/roadmap.md)。

## 致谢

参考与依赖的开源项目：

- [wgpu](https://github.com/gfx-rs/wgpu)：跨平台 GPU 抽象，本项目渲染层的主要后端
- [egui](https://github.com/emilk/egui)：即时模式界面，工具栏 / 页面栏 / 投屏面板
- [winit](https://github.com/rust-windowing/winit)：窗口与输入事件
- [xcap](https://github.com/nashaofu/xcap)：三平台屏幕抓取
- [openh264](https://github.com/cisco/openh264)：实时 H.264 编码
- [zstd](https://github.com/facebook/zstd)：课件与帧内编码压缩
- [tiny-skia](https://github.com/RazrFalcon/tiny-skia)：软件光栅化，PNG / PDF 导出路径
- [cosmic-text](https://github.com/pop-os/cosmic-text)：文本排版；[fontdb](https://github.com/RazrFalcon/fontdb) 系统字体枚举
- [image](https://github.com/image-rs/image)、[png](https://github.com/image-rs/image-png)：位图解码与 PNG 编码
- [arboard](https://github.com/1Password/arboard)、[rfd](https://github.com/PolyMeilex/rfd)、[directories](https://github.com/dirs-dev/directories-rs)：剪贴板、文件对话框、标准目录
- [socket2](https://github.com/rust-lang/socket2)、[if-addrs](https://github.com/onur/if-addrs)、[netdev](https://github.com/shellrow/netdev)、[mdns-sd](https://github.com/keepsimple1/mdns-sd)：底层套接字、网卡枚举与服务发现预留
- [serde](https://github.com/serde-rs/serde)、[uuid](https://github.com/uuid-rs/uuid)、[sha2](https://github.com/RustCrypto/hashes)、[parking_lot](https://github.com/Amanieu/parking_lot)、[anyhow](https://github.com/dtolnay/anyhow)、[thiserror](https://github.com/dtolnay/thiserror)：序列化、标识与并发原语
- [zip](https://github.com/zip-rs/zip2)、[flate2](https://github.com/rust-lang/flate2)、[lz4_flex](https://github.com/PSeitz/lz4_flex)：容器与压缩

该软件 EasiNote（希沃白板）是广州视睿电子科技（Seewo / CVTE）的产品。RustyNote 是独立的重新实现，未使用其代码或资源；本仓库不包含任何原软件二进制，相关逆向取出的中间产物（`extracted/`、`decompiled/`、`analysis/`）已在 [.gitignore](.gitignore) 中排除。

作者：**DFFurina** · 许可证：MIT（见 [LICENSE](LICENSE)） · 仓库：https://github.com/DFFurina/RustyNote
