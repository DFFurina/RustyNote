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

### 1.1 CI 三平台矩阵

`.github/workflows/ci.yml` 在 ubuntu / macos / windows 三个 runner 上跑
「fmt 硬校验 → clippy `-D warnings` → 全量测试 → release 构建」。
它同时是本项目**唯一能验证 mac/linux 真实编译**的手段：本地只有 Windows，
跨平台 `cargo check` 会在 `khronos-egl` / `wayland-sys` 的 build.rs 处
卡住（那些脚本要用 Linux 的系统库）。

这条流水线抓到的问题（全部已修，记录在此备查）：

| 现象 | 根因 | 修法 |
| --- | --- | --- |
| `khronos-egl` build.rs 退出 101 | apt 缺 EGL 开发包 | 清单加 `libegl1-mesa-dev` 等 |
| `E: Unable to locate package libwayland-egl1-mesa-dev` | 包名在当前 Ubuntu 版本不存在 | 去掉，可选包单独一条并允许失败 |
| `rust-lld: unable to find library -lgbm` | 链接期缺 Mesa GBM | 清单加 `libgbm-dev` / `libdrm-dev` |
| `error[E0609]: no field data on spa_pod_builder` | xcap 0.7 锁死 pipewire 0.8，与新版 libspa 头文件不匹配 | 升到 xcap 0.9（pipewire 0.10） |
| `no method named set_reuse_port` | socket2 0.6 不提供该方法，且调用写在 `#[cfg(unix)]` 里，Windows 编译不到所以本地没暴露 | 删掉该调用（`SO_REUSEADDR` 已足够） |
| `config_path_is_absolute` 断言失败 | 断言把 Windows 的目录名 `RustyNote` 写死，Linux 用小写 `rustynote` | 改为大小写无关，并比对平台层 `config_dir()` |
| `measure_latin_and_cjk` 断言失败 | 断言「中文一定比拉丁宽」，各平台回退字体度量不同 | 改为校验正宽度、全角下限与换行行为 |

`libspa` / `set_reuse_port` 这两个是典型陷阱：出错代码都在 `#[cfg(unix)]` 或
非 Windows 分支里，本机 Windows 永远编译不到，只有 CI 能发现。

最终结果（run `48064009161`，commit `dadf3c93`）：

| runner | 结论 | 耗时 | 通过步骤 |
| --- | --- | --- | --- |
| ubuntu-latest | success | 10.4 min | 格式 / clippy / 测试 / release 构建 |
| macos-latest | success | 3.0 min | 格式 / clippy / 测试 / release 构建 |
| windows-latest | success | 3.5 min | 格式 / clippy / 测试 / release 构建 |

即：三平台的**编译、零警告 clippy、418 个测试、release 构建**都已真实跑通，
不再只是"本机能编"。

## 2. 冷启动

```powershell
$env:RUSTYNOTE_LOG='info'
python tools\bench_startup.py        # 连跑 5 次取样，自带中位数
```

单次日志形态：

```text
INFO  rustynote] 使用适配器：Microsoft Basic Render Driver
INFO  rustynote] 窗口与 GPU 就绪，用时 210.1120ms
INFO  rustynote] 首帧上屏，启动总耗时 252.6498ms
```

5 次取样（每次都启动新进程并 `--open` 一个 3 页课件）：

| 次数 | 窗口 + GPU + egui 就绪 | 首帧上屏 |
| --- | --- | --- |
| 1 | 210 ms | 253 ms |
| 2 | 205 ms | 229 ms |
| 3 | 224 ms | 251 ms |
| 4 | 223 ms | 251 ms |
| 5 | 244 ms | 274 ms |

| 指标 | 最小 / 中位 / 最大 |
| --- | --- |
| 进程启动 → 窗口 + GPU + egui 就绪 | 205 / 223 / 244 ms |
| 进程启动 → 首帧上屏（含打开课件） | **229 / 251 / 274 ms** |

注意：这是``软件光栅化器``（D3D12 WARP）上的数字，真机有独显/集显时不会更慢。
刚跑完 release 构建、页缓存全冷时见过 523 ms 的单次离群值，故以 5 次取样为准。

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

## 6. 尚未在真机验证的部分

下面的项**没有**被真机交互式验证过，不要当成已完成：

| 项 | 现状 | 说明 |
| --- | --- | --- |
| macOS / Linux 的编译与测试 | **已由 CI 验证**（见 §1.1） | 三平台 runner 上格式、clippy、418 测试、release 构建全绿 |
| macOS / Linux 的**运行期行为** | 未验证 | 没有真机，只验证了能编译、测试通过；窗口、输入、字体渲染需实机确认 |
| 真实屏幕抓取 | 未验证 | 本会话无交互桌面（DXGI 句柄无效）；代码路径与 `rnote doctor` 的显示器枚举一致，媒体链路用 `--source test` 验证 |
| 热点开启/关闭 | 未验证 | 需要管理员权限与支持 AP 模式的无线网卡；`rnote hotspot status` 只读了能力位 |
| 硬件编码 | 未验证 | 当前只有 openh264 软编与自研帧内无损，未接 NVENC/QSV/VideoToolbox |
| 反向控制（按键 + 指针手势） | **已接线并有测试**（2026-12） | 走的是**语义按键**而非系统输入注入：对端只发「做什么」（翻页/退出/撤销/切笔，以及归一化的指针坐标），本机自己映射成本地动作。`on_remote_input` → `on_down/on_move/on_up`，与手动画一笔走同一条逻辑。**所以「系统注入」这条从来不是需要的缺口**——早先把它记成缺口是判定写反了。 |
| GPU 渲染管线 | WARP 上用 `#[ignore]` 用例跑通 | 软件光栅化通过；真实显卡/驱动差异未覆盖 |
| 录制产物可播放性 | **已由独立工具验证**（2026-12） | 产出的是 MP4（openh264 → Annex-B → AVCC → 自带封装）。CI 的 `gui-smoke` 里跑 `--record-selftest` 后用 **ffprobe** 读它：`codec_name=h264` / 宽高 / 帧数都对得上——**不是我们的测试自己验自己**。 |
| 与原软件的课件互转 | 未实现 | 原软件用 `Cvte.Storage` 复合文档，本项目用自己的 `.rnote`；分析见 `docs/analysis/05` |

### 6.0 静默失败审计（2026-12）

用户最初那句「点截图没反应」属于一类专项问题：**失败被吞掉，而界面不给任何提示**。
做了一次专项审计，结论是**没有这种地方**：

| 形态 | 结果 |
| --- | --- |
| `Err(_) => {}`（显式吞错误） | **0 处**（正则命中 `main.rs:715` 是误报——那是 `with_decorations(false)` 的 cfg 块） |
| 显式 `Err(_) =>` 分支 | 6 处，**全部有明确意图**：通道关闭退出循环 / 配对码错回 `BadPin` / 命令失败回退备用命令 / 解析失败给 toast |
| `Result::ok()` 丢弃 | 2 处，都是刻意忽略（清空错误列表、GUI 自测里建目录） |
| `let _ = tx.send(...)` | 合理——通道关闭时必然失败，忽略是对的 |

**判据**：`Err(_) =>` 本身不是罪，**吞掉之后什么都不做**才是。这 6 处要么转成了别的
动作，要么给用户说了话。


### 6.0.1 网络输入能撑大的集合（内存耗尽面）—— 2026-12 审计

**起因**：在 `frag::Reassembler::slots` 上找到一个真问题 —— 它用
`slots.entry(frame_id).or_insert_with(...)` 建槽而**没有上限**，对端持续发不同
`frame_id` 的不完整分片就能让内存涨到数百 MB（每个槽的 `parts` 最长约 437 KB）。
**已修**：加 `MAX_PENDING_FRAMES = 64`，且**只对"要新建槽"生效**（避免上限把正在
传输的那一帧也饿死）。

修完顺手把同类面扫了一遍：**所有由网络输入驱动、由代码插入的集合**，逐个看它靠什么受限。

| 集合 | 位置 | 靠什么受限 |
| --- | --- | --- |
| `slots` | `cast/src/frag.rs` | **本轮新加** `MAX_PENDING_FRAMES = 64` |
| `map` | `cast/src/device.rs` | `DEVICE_TTL_MS = 6000` 过期淘汰 |
| `buf` | `cast/src/wire.rs` | 单行上限 4 MB |
| `devices` | `app/src/cast_bridge.rs` | `retain(is_alive(now))`（561 行）+ 断开时 `clear()` |
| `stats` | `app/src/cast_bridge.rs` | **只对 `snap.connected` 那一个 id 插入** → 最多一条 |
| `recent` | `app/src/config.rs` | `prune_recent` |
| `laser` | `app/src/core.rs` | `laser_ttl_ms = 900` 过期 |
| `cmds` | `app/src/core.rs` | 每帧取走并清空 |
| `map` / `page_version` | `app/src/thumbs.rs` | 每页一条 |
| `lines` | `app/src/main.rs` | 命令行参数，量级为个位数 |

**结论（2026-12 更正）：原来的结论是「除 `frag::slots` 外没有第二处」——**
**那句话已经被推翻。**

`media_loop`（`host.rs:709-710`）里还有两张**按源地址建、从不删除**的表：

```rust
let mut reasm: HashMap<SocketAddr, Reassembler> = HashMap::new();
let mut decs: HashMap<SocketAddr, (IntraDecoder, Option<H264Dec>)> = HashMap::new();
```

而媒体走 **UDP、源地址可伪造**。**已修**：加 `MAX_PEERS = 8`，新源到来且已满时整体
清空重建（两者都无状态，清空只丢正在拼的那一帧）。

**为什么上一版的审计没抓到 —— 这是方法缺陷，不是漏看**：
`audit_unbounded.py` 用 `Field = re.compile(r"^\s*...(\w+)\s*:\s*(HashMap|Vec|...)")`
**只扫结构体字段**，而 `reasm` / `decs` 是 `media_loop` 的**局部变量**，它看不见。

**所以那张表的"结论"要降级**：它证明的是"**结构体字段里没有第二处**"，
**不是**"整个 crate 里没有第二处"。

### 关于这次审计的脚本：**没挂进 CI，因为它的判定不够可靠**

写了 `tools/audit_unbounded.py`（找集合字段 + 插入点 + 有没有上限迹象），
但**它的"有没有上限"是看整个文件里是否存在 `MAX_*` / `retain` / `.len() >=`** ——
**这会把 `frag.rs` 在我修之前也判成"有"**（因为那文件里有 `MAX_FRAME_BYTES`）。

**假阴性，抓不到真问题。** 所以它**不挂 CI**：挂了只是多一个绿灯，
而**让人误以为这一面被守住了，比没有检查更糟**。

上面的表是**手工逐个核**出来的 —— 只有 11 个，核得动。



### 6.0.1.1 用「覆盖局部集合」的方法重扫（2026-12）

上一版的方法只扫**结构体字段**，所以漏掉了 `media_loop` 里的两个**局部**表。
这一版连带扫 `let mut x: HashMap<...> = HashMap::new();` 这种局部声明，
覆盖 `cast` / `app` / `ui` / `render` / `scene` 五个 crate。

**结果**：56 个"由代码插入"的集合，其中 31 个在插入点附近**没有**上限迹象。
**逐个看过之后，属于"网络输入驱动"的只有一处**：

| 集合 | 情况 |
| --- | --- |
| `device::map`（发现到的设备表） | **有 `DEVICE_TTL_MS = 6000` 过期淘汰** —— 我的 40 行窗口没扫到它，属**误报** |

其余候选都是**本机操作**驱动的，不是网络输入：
`scene::scene` 的形状/单元/子节点集合、`render::gpu` 的资源表、
`render::text` 的字形缓存、`core::cmds` 的命令队列、`main::ops` 等 ——
它们的大小由**本机文档的内容**决定，而文档是用户自己画的。

### 这次覆盖到什么、**不覆盖什么**（写清楚，免得又越界）

| 覆盖 | 不覆盖 |
| --- | --- |
| 结构体字段（`name: HashMap<…>`） | **闭包捕获的变量** |
| **函数局部**（`let mut name: HashMap<…>`） | **`static` / `thread_local`** |
| 插入点（`.insert` / `.entry` / `.push` / `.extend`） | **间接插入**（`&mut` 传给别的函数去填） |

**所以这次的结论应读作**：「在"结构体字段 + 函数局部"这两个位置上、
按上述插入方式、且插入点前后 40 行内没有出现 `MAX_*` / `.len() >=` / `retain` / `.clear()`
/ `prune` / `expire` 的集合里，网络输入驱动的只有 `device::map`（且它其实有 TTL）。」

—— **不是**「全项目都没有了」。

### 脚本仍不挂 CI

`tools/audit_unbounded2.py` 的判据是「插入点前后 40 行内有没有上限字样」，
**`device::map` 这个有 TTL 的都被判成候选** —— 说明它**假阳性也不低**。
挂进 CI 会天天红，然后被忽略；而放宽到"不红"就没有信息量。

**这类检查的价值在"逼人逐个看"，不在自动化判定。** 所以它留在 `tools/` 里，
跑一次、人工核一遍、把结论写下来（就是本节）。

### 6.0.2 网络包解析的边界（2026-12 审计）

上一节修了 `frag::slots` 的槽数上限后，顺势把**网络包解析**这条路逐层查了一遍 ——
这是最容易出越界/panic 的地方。

**`frag`（UDP 媒体分片）—— 四道检查都在，严密**：

| 检查 | 位置 | 作用 |
| --- | --- | --- |
| `b.len() < FRAG_HDR_LEN` | `frag.rs:74` | 头不足 17 字节直接拒绝 |
| `body.len() != hdr.payload_len` | `frag.rs:216` | **严格相等** —— 不是"够长就行"，声明与实际不一致就丢弃 |
| `frag_total == 0 \|\| frag_idx >= frag_total` | `frag.rs:225` | 非法分片序号（**这就是我一度以为缺失、实际早有的那处**） |
| `frag_total * MAX_PAYLOAD > max_frame_bytes + MAX_PAYLOAD` | `frag.rs:230` | 由 `frag_total` 反推的帧大小上限，防"声明一个巨大帧" |
| `MAX_PENDING_FRAMES` | `frag.rs:239` | **本次新增**：在拼帧数上限 |

**结论：`frag` 除槽数上限外是干净的。**

### 其余解析入口（同样逐一看过）

| 入口 | 情况 |
| --- | --- |
| `wire::parse_line`（TCP 信令，行分隔 JSON） | 返回 `Result`，失败即 `Err`；读侧有单行上限 4 MB |
| `DeviceInfo::from_packet`（发现包 → 设备） | 输入是**已解析的结构体**（`DiscoverPacket`，由 serde 从 JSON 得到），没有裸字节切片操作 |
| `hotspot::parse_hostednetwork` / `parse_nmcli_hotspot` | 纯字符串解析，且有"垃圾输入"单测（`parse_hostednetwork_garbage`） |
| `wire.rs` 的行累积缓冲 | 有上限（见上表 `wire` 一行） |

**共同点：凡是要按"包里的长度字段"切数据的，都做了"实长与声明必须一致"的校验** ——
而不是"够长就切"。这一条是最关键的区别。


### 6.0.3 发布流程里已知的环境问题：macOS arm64 runner 排队

**GitHub 自己会在 job 上说这句话：**

```
- Due to capacity constraints, jobs targeting macOS arm64 runners
  may experience longer queue times.
```

**表现**：`ubuntu` 与 `windows` 的 package 五六分钟就完成，而 `macos-latest / package`
会长时间停在排队。整条 Release 因此远超预期时长（正常 ~8 分钟，卡住时十几分钟）。

**已经发生过一次真实的失败**：`v0.1.0-test53` 的 macOS package **排队 15 分钟被超时杀掉**，
于是只有 1 zip + 1 tar.gz。**而"确认产物齐全"那一步正确地拒绝了发布**
（而不是发布一个残缺版本），日志里给的重跑提示是 `gh run rerun <run-id> --failed` ——
重跑后 5m18s 完成、三平台齐全。

**所以遇到这种情况的正确动作是**：

1. **不要**去改 workflow —— 这不是配置问题
2. `gh run rerun <run-id> --failed`（只重跑失败的 job，其余复用）
3. 如果 `macos` 又排队超时，**再重跑**；这是容量问题，重试是唯一手段

**顺带一条**：因为存在这个不确定性，`release.yml` 里那句"确认产物齐全"的断言是必要的 ——
**它把"runner 排队失败"和"真的少了一个平台"这两种情况都挡住，不让残缺版本流出去。**

### 6.1 本机的其它环境事实

- 无交互式桌面会话，所以任何依赖桌面 API 的路径（DXGI 抓屏、GDI、系统输入注入）都无法在本地实测。
- GPU 适配器是 `Microsoft Basic Render Driver`（D3D12 WARP 软件光栅化），所以渲染性能数字不代表真实显卡。
- 磁盘：构建缓存已放到 `D:\RustyNote\target`（不占系统盘）；`.git` 约 0.8 MB。


## 7. 复现脚本清单

| 脚本 | 用途 |
| --- | --- |
| `tools/test_loopback.py` | 两进程离线投屏回环，自动读配对码，产出 `out/loopback_result.txt` |
| `tools/bench_startup.py` | 冷启动采样 5 次，打印最小值/中位数/最大值 |
| `tools/test_gui_startup.py` | 冷启动单次计时，产出 `out/gui.err` |
| `tools/check_encoding.py` | 全仓编码体检（非法 UTF-8 / GBK 往返乱码 / 丢字节） |
| `tools/check_staged.py` | 提交前检查（大文件、被忽略目录泄漏） |
| `tools/verify_remote.py` | 校验 GitHub 远端提交、作者、文件树 |
| `tools/ci_log.py` | 取 CI 失败作业日志并提取错误上下文（`python tools/ci_log.py [run-id] [平台]`） |
| `tools/asm_meta.py` / `meta_report.py` / `us_extract.py` | 原软件程序集元数据与字符串提取（分析用） |
