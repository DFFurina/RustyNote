# Roadmap

三档清单。**已具备**只写代码里确实存在的部分；**下一版计划**写协议或依赖已经留位、但尚未接线的能力；**暂不做**逐条给出理由。

## 已具备

### foundation

- 几何 / 颜色 / 元素模型 / 工具与样式枚举 / ID / 进程级限值（`limits`：页面默认 1600×900，缩放 0.10–12.0，单笔最多 20000 点，简化容差 0.35）。
- 完整投屏协议 `cast_proto`：消息 action（`Master_Message` / `Mobile_Message` / `RustyNote_Discover` / `RustyNote_Announce`）、消息 ID 表（0–52、701–726、1000–1009）、统一信封 `MessageBase`、发现包 `DiscoverPacket`、能力位图 `Capabilities`（8 位）、握手结构 `ConnectionRequest` / `ConnectionReply`、错误码（0 / -1 / -2 / -3 / -4 / -5）、画质 5 档 `QualityPreset` + `QualityProfile`、信令结构（`StartMirrorRequest` / `StartMirrorReply` / `MirrorLifespan` / `IceConfig` / `CandidateSet`）、反向控制（`PointerEvent` / `KeyEvent` / `RemoteInput`）、统计 `StatsReport`、状态机 `MirrorState`（8 态）。协议版本 `PROTOCOL_VERSION = 1`。

### scene

- `Scene` 文档状态机：多页增删拷贝移动、切页、页面命名与尺寸、页面底色与背景样式（8 种）、选区（单选 / 切换 / 全选 / 交叉与包含框选）、z 序（置顶 / 置底 / 相对重排）、元素提交（手写笔 / 荧光笔 / 19 种图形 / 文字 / 图片字节与文件）、按对象与按轨迹擦除、位置平移与变换、元素合并、页面清空、资源回收 `gc_assets`。
- 撤销重做 `History`：整页快照 + 元素差分混合，按页维护，`MAX_SNAPSHOT_ELEMS` = 400，`MAX_HISTORY` = 200，含内存估算与裁剪。
- 资源库 `AssetStore`：内容哈希键（sha256 前 12 字节 + 扩展名）、原始字节常驻、解码位图 512 MB 像素预算 LRU、扩展名探测。
- `.rnote` 读写：zip 容器、`rnote.json` 清单（格式名 `rustynote-deck`、版本 1、页数 / 元素数 / 资源数 / 标题 / 作者 / 时间戳 / deck 的 sha256）、`deck.json.zst`、assets 原样存储，写盘走 `.rnote.tmp` + rename。
- 导出：`export_png`（单页 / 全部页）、`export_pdf`（多页，JPEG 或无损 RGB，可设 DPI），`ExportOptions`（缩放、裁剪内容包围盒、边距、背景、透明背景、跳过锁定元素）。
- 自写编码器：基线 JPEG（零依赖，DCT + 标准量化表与 Huffman 表）、最小 PDF 写出器（FlateDecode 内容流 + DCTDecode / 无损 RGB 图像 XObject + 信息字典）。
- CPU 软渲染导出路径：`render_page_cpu` / `render_all_pages_cpu`（tiny-skia），与 GPU 几何公式共用。

### render

- wgpu 渲染器：`Renderer` 批次绘制、字形缓存（`GlyphSlot`、`CacheStats`）、画布尺寸变换、页面元素绘制、叠加层绘制（选区 / 框选 / 吸附线 / 激光笔）。
- 纯几何模块（可单测）：`mesh`（笔迹顶点）、`shape`（19 种图形路径三角化）、`bg`（8 种背景样式几何，`MAX_LINES` = 40000）、`overlay`（叠加层几何、选中与吸附配色、`LASER_TTL` = 1500 ms）。
- 文本：fontdb 系统字体 + cosmic-text 排版 + 字形位图缓存，`LINE_SPACING` = 1.25，16 项 CJK 字体偏好表。
- CPU 软渲染回退 `soft`（`MAX_SIDE` = 8192），与 GPU 路径共用几何公式，文字按最终像素尺寸重新排版。

### cast

- 发现 `disc`：UDP 组播 `239.255.71.10` + 有限广播双通道，`INTERVAL_MS` = 900、`POLL_MS` = 60、`EXPIRE_MS` = 500，组播被禁时靠广播兜底，设备表 TTL `DEVICE_TTL_MS` = 6000。
- 接收端 `host`：广播自身、握手校验（配对码 / 协议版本 / 能力交集）、会话表、`HEARTBEAT` 保活、`STATS_REPORT` 解析、`QUALITY_REQUEST` 下发、媒体接收与重组、解码（H.264 与帧内无损双解码路径）、按需关键帧。
- 发送端 `client`：发现接收端、握手、抓屏编码推流、画质响应、关键帧请求、统计上报、`REMOTE_INPUT` 投递。
- 抓屏 `capture`：主屏 / 指定显示器 / 虚拟桌面任意矩形；RGBA8 帧结构；变化区域检测（`DiffState` / `DirtyRect`）。
- 编码 `enc`：`VideoEncoder` 抽象 + openh264 实时 H.264（`H264Encoder`，速率上限 20 Mbps）+ 自研帧内无损（`IntraLosslessEncoder`，魔数 `RNI1`，42 字节头，关键帧 / 变化区 / 缩放位，lz4 与 zstd 两种压缩）；不可用时自动回退帧内无损。
- 分片 `frag`：17 字节大端头，payload ≤ 1200，单帧上限 32 MB，容错乱序与丢片的重组器。
- 控制面 `wire`：TCP 行分隔 JSON，`TCP_NODELAY`，200 ms 读超时，单行上限 4 MB。
- 画质自适应 `quality`：延迟 / 丢包 / 编码耗时三路样本，升档需连续 6 个好样本（`DEFAULT_UP_NEED`），降档首个坏样本生效；阈值 140 ms / 25‰ / 22000 µs 与 60 ms / 4‰ / 9000 µs。
- 事件 `event`：事件总线与 `CastEvent` / `DecodedFrame` / `BACKLOG_MAX` = 256。
- 诊断 `net`：网卡清单、可投屏 IPv4、组播可用性、主机名与机器码（失败时派生）。
- 热点 `hotspot`：Windows `netsh` 承载网络、macOS Internet Sharing、Linux `nmcli`，三平台能力探测与开关。

### platform

- 三平台实现齐备：显示器与 DPI、光标位置、剪贴板（文本 / 图片，单图上限 256 MB）、文件对话框（打开 / 多选 / 保存 + 过滤）、标准目录、开机自启、休眠抑制、系统字体目录与中文字体候选、本机标识（主机名 / 机器码 / 网卡地址 / CPU 数 / 内存 / 架构 / 系统名）、位图载体（`MAX_PIXELS` = 1 亿）、平台命令输出解析（纯函数，带单测）、未支持系统的兜底实现。

### ui

- egui 界面：工具栏（工具组 / 颜色盘 / 线宽 / 动作）、顶栏（无边框自绘窗口按钮）、页面栏（缩略图列表 / 拖拽排序 / 右键菜单）、投屏面板（状态 / 配对码与二维码 / 设备列表 / 画质 / 实时统计 / 离线热点 / 预览）、设置（语言 / 主题 / 数据目录 / 启动项 / 快捷键 / 关于）、右下角提示、图标（全矢量自绘、零外部图片）、主题令牌、中英双语文案、界面动作与状态。
- 模块已在 `lib.rs` 全部声明并对外导出 `UiAction` / `UiOutput` / `Lang` / `UiState` / `UiCtx` / `MirrorPanelState` / `Theme` / `pairing_qr` 等；每帧由 app 构造 `UiCtx` 调 `UiState::show`，再执行返回的 `UiAction`。
- 二维码为纯函数小工具（`pairing_content` / `pairing_qr` / `sort_devices`），渲染成 RGBA8 位图供 egui 贴。

### app

- 主程序入口 `crates/app/src/main.rs` 已落地：winit 事件循环、无边框窗口、GPU 画布 + egui 两趟渲染（画布趟与界面趟共用同一个 surface）、录制帧抓取、缩略图按需生成、配置读写、快捷键分发。
- `core`：应用核心状态机，不依赖窗口系统与 GPU，只依赖 foundation / scene / cast / platform，因此工具交互、快捷键与投屏状态机可用单测覆盖。
- `input`：输入事件抽象（指针 / 键盘 / 滚轮 / 修饰键）；`tools`：工具会话状态机 + 智能笔图形识别（`recognize_shape`）与吸附；`view`：视口控制（平移 / 缩放 / 适配页面 / 区域居中）。
- `cast_bridge`：投屏桥接，懒启动——`CastBridge::new` 不绑端口、不建线程，只有用户点「开始投屏」才启动 `CastHost` / `CastClient`，并把手机会话状态压成界面消费的快照（含设备列表、统计、弱网降级提示）。
- `config`：语言、主题、最近文件、窗口状态、投屏偏好持久化为一个小 JSON；`recorder`：**录制为 MP4**（openh264 → Annex-B → AVCC → 自写 ISO/IEC 14496-12 封装，`recording.mp4`），写盘与编码在独立线程 `rnote-record`；帧率**可配**（`set_fps`，白板默认 10、投屏流 20）；`thumbs`：页面缩略图缓存，按需 + 限速（每帧最多生成一页，离当前页越近优先级越高）。
- **2026-12 补的接线**（原文档未反映）：设置面板的「最近打开」列表与「启动时恢复上次课件」开关、开机自启（`platform::set_autostart`，真相源是系统状态）、数据目录真的调用文件管理器、克隆（`Scene::clone_selection`，入口在更多菜单）、表格增删行列、投屏的**指针手势遥控**与**隐私开关**（在网络层拒绝，不是收下来再丢）、**投屏流录制**（独立录制器，不和白板录制抢）、画面**铺到白板**批注。

### cli

- `rnote` 已实现 8 个子命令：`doctor`（环境/网络/字体/热点诊断）、`demo`（生成覆盖全部元素类型的演示课件）、`info`（只读课件清单）、`export`（每页 PNG + 整本 PDF）、`to-png`、`cast-host`（无界面接收端）、`cast-client`（无界面发送端，`--first` 连第一台、`--source test` 用合成测试图）、`hotspot`（离线热点开关）。
- 全部命令已在本地实跑并通过，输出见 [verification.md](verification.md)。尚未做的是：`--json` 结构化输出、批量转换目录、以及把 `convert`（原软件的课件格式）独立成子命令。

### 工程

- 工作区依赖统一锁在 `[workspace.dependencies]`，MSRV Rust 1.82，edition 2021。
- release profile：`opt-level = 3`、`lto = "thin"`、`codegen-units = 1`、`strip = true`、`panic = "abort"`；dev 下第三方依赖 `opt-level = 2`。
- CI：三平台矩阵（ubuntu / macos / windows）跑 clippy（`-D warnings`）、测试与 release 构建；格式检查作为不阻塞的提示项。
- Release：打 `v*` tag 触发，三平台各自打包（Windows `.zip` 含 `rustynote.exe` + `rnote.exe`，macOS / Linux `.tar.gz`）并上传 Release。
- 构建脚本 `scripts/build.ps1`（Windows）与 `scripts/build.sh`（macOS / Linux）：`debug|release` 模式、独立 `CARGO_TARGET_DIR`（`target-<mode>` 或 `RUSTYNOTE_TARGET_DIR`）、产物收进 `dist/<os>-<arch>/`、失败非零退出、`-Help` / `--help` 打印用法。
- 工程元文件：`README.md`、`LICENSE`（MIT）、`CONTRIBUTING.md`、`.gitignore`（含 `target*`、`target-*`、原软件逆向产物）、`.gitattributes`、`docs/architecture.md`、本文件。

## 下一版计划

> **重核 2026-12**：原列 14 条中，第 1、2、14 条**已完成**，第 6、8 条**描述有误**，
> 已就地更正。这份文件上次更新是 12-08，之后的工作它完全没有反映。

**真正卡住「还能做什么」的不再是工程量，而是产品决策**（见每条的「需要」一列）。

### 做完的（从计划里移除）

- ~~实现 `rnote` 五个子命令~~ —— 已有 8 个（见上节），且 doctor 的「编码能力」
  已从硬编码改成真检测。
- ~~投屏反向控制落地~~ —— **按键 + 指针手势都已接线**。原计划里的「系统输入注入
  （三平台各自实现）」**根本不需要**：反向控制走的是**语义按键**（对端只发「做什么」，
  本机自己映射成本地动作），比往系统里注入按键可靠，也不需要任何平台权限。
  早先把它写成待办，是把手段当成了目标。
- ~~性能基准~~ —— `--bench-startup` / `--bench-interaction` 已落地，`gui-smoke`
  工作流每次跑并输出实测数字。

### 真未做的（按性质分组）

**需要产品决策才能定「做不做」：**

| # | 项 | 为什么需要你决定 |
| --- | --- | --- |
| 1 | 音频通道 | macOS 不允许无虚拟设备抓系统音频；做一半会破坏"三平台一致" |
| 2 | H.264 硬件编码（MF / VideoToolbox / VAAPI） | 收益是 CPU 占用与画质，成本是三套平台原生代码 + 探测矩阵 |
| 3 | 多屏分别投屏 | 能力位已改成 `false`（诚实：现在只有投屏选屏）；要做需每屏一条流 |
| 4 | 录制回放 | 录制已是 MP4（ffprobe 验过）；"回放"是指应用内播放还是转码导出，取决于用法 |
| 5 | AV1 | 能力位是 `false`；需先解决编码速度与三平台可用性 |

**工程量明确、不需要决策的（谁都能接着做）：**

| # | 项 | 现状 |
| --- | --- | --- |
| 6 | 缩略图后台化 | `app::thumbs` 按需限速（每帧最多一页、主线程软渲染）；够用但占主线程 |
| 7 | 场景增量同步 | `SCENE_DELTA(1004)` 等常量已定义，**无收发方**；用于离线协同批注与激光笔 |
| 8 | iOS / Android 端 | 协议保留了 `Mobile_Message`、7xx 段与 `orientation` 字段 |
| 9 | Wayland 抓屏加固 | X11 走 xrandr、Wayland 退 sysfs；需覆盖主流合成器的端口协议差异 |
| 10 | SDP / 候选交换的中继场景 | 字段留空；局域网直连用不到，跨子网中继才启用 |

**已澄清为「不需要做」的：**

- ~~mDNS 服务名~~ —— 原文写「`mdns-sd` 已是 cast 的依赖」，**那是错的**：全仓没有
  任何 crate 引用它（见 `docs/analysis/09` 的更正）。设备发现实际是 UDP 组播 +
  广播，而**组播被关掉的网络有 `--host <IP>` 直连兜住**。所以这不是缺口。

## 暂不做及理由

| 项 | 理由 |
| --- | --- |
| 云课件 / 云端资源库 | 与本项目的核心承诺冲突：离线可用、零云依赖。任何云资源都会重新引入账号、网络与失效链路，并让「断网也能上课」这条退化为有条件成立 |
| 账号体系 / 登录 | 没有云端状态需要归属；本地数据自持（`.rnote` + 本地资源目录）就够了。引入账号意味着隐私面、服务端运维与合规成本，收益接近于零 |
| OCR 学科识别 / 智能组卷 | 需要模型权重与训练数据，体积与启动开销都会破坏启动预算；且准确率不足时的错误比没有该功能更糟。归类为独立产品而不是本工具的能力 |
| 腾讯 TRTC / 第三方直播服务 | 与「全离线、局域网直连」的设计目标直接冲突；直播还需要公网带宽与厂商 SDK，会让三平台构建矩阵重新引入私有原生库 |
| U 盾 / 硬件授权（加密狗、卡密） | 本项目 MIT 开源、无授权门槛。硬件授权只服务于商业授权模型，且要在三平台各自接驱动，与零依赖目标矛盾 |
| 崩溃上报 / 遥测 | 与本项目的离线承诺冲突，任何上报都要联网、要有服务端、要处理隐私。排错改为本地日志与 `rnote doctor` 输出，由用户自行决定是否提供 |

---

## 投屏专项状态（2026-12）

投屏是这个项目的重心（objective 明写"重点优化投屏功能"），所以单独列一份账。
`casts` 层共 **4440 行 / 16 个模块**（`capture` 472 · `client` 603 · `host` 801 ·
`disc` 530 · `frag` 356 · `hotspot` 439 · `enc/h264` 451 · `enc/intra` 496 · 其余）。

### 已做（附验证方式）

| 能力 | 验证方式 |
| --- | --- |
| **离线直连**：UDP 组播 `239.255.71.10` + 有限广播双通道发现 | `disc` 单测 + 回环 e2e |
| **组播被关的网络有兜底**：`--host <IP>` 直连，完全不启动发现 | `cast_loopback.py --direct` 在 CI 跑 |
| **配对码 + 协议版本 + 能力交集**握手 | `wire` 单测 + e2e |
| **双编码路径**：openh264 实时 H.264 + 自研帧内无损（`RNI1`），不可用自动回退 | `enc/*` 单测 + e2e |
| **画质自适应**：延迟 / 丢包 / 编码耗时三路样本，升档需连续 6 个好样本 | `quality` 单测 |
| **反向控制**：语义按键（翻页/退出/撤销/切笔）+ **指针手势**（归一化坐标，复用本机落笔逻辑） | `core` 单测（含指针真画出一笔） |
| **隐私开关**：关掉时在网络层直接回绝对端，不是收下来再丢 | `host` 单测 |
| **画面铺到白板批注** | 单测 + GUI 自测 |
| **投屏流录制**（独立录制器，20fps，不和白板录制抢） | e2e + ffprobe |
| **性能基线**（`[cast-bench] sent/dropped/bytes/enc_us/cap_us/lat_ms/quality`） | `cast-e2e` 里 `--nocapture` 输出 |

**能力位的诚实值**（`Capabilities::lan_default`）：`video_h264 ✓` · `video_lossless ✓` ·
`remote_input ✓` · `record ✓` · `video_av1 ✗` · `audio ✗` · `scene_sync ✗` · `multi_display ✗`。

### 没做的，以及**障碍的性质**（这三类不能混为一谈）

**一、平台限制 —— 不是工程量问题**

- **`audio`（音频通道）**：macOS **不允许**在没有虚拟设备的情况下抓系统音频。
  做一半会破坏"三平台一致"这个前提，所以宁可不做。

**二、纯工程量 —— 能做，只是大**

- **`scene_sync`（场景增量同步）**：`SCENE_DELTA(1004)` 等常量已定义、**无收发方**。
  要做需要完整的状态机（增量生成 / 应用 / 冲突处理 / 快照回退）。
- **`multi_display`（多显示器分别投屏）**：需要每显示器一条媒体流与独立画质档。
  **附带障碍**：我只有单屏环境，**写完也无法验证多屏行为**。

**三、我能做，但无法验证 —— 这一类要特别说明**

- **独立全屏输出窗口**：我此前把它描述为"另一个量级的重构"，**那个说法偏保守**。
  技术上它就是 winit 第二窗口 + 第二个 wgpu surface，**中等工程**。

  **真正的障碍是验证**：CI 上没有第二显示器、也无法断言"窗口真的全屏显示在副屏上"。
  **做一个我无法证明做对了的东西，比不做更糟** —— 所以它停在这里，而不是因为难。

  当前的替代路径是「把投屏画面铺到白板批注」，那条**是可验证的**，已经在用。

### 已知的、不值得动的

- **`grab → encode → send` 串行**：看着像流水线能优化的点，但改它要引线程 + 通道 +
  缓冲管理，**而没有真机数据证明收益**（CI 是软件渲染，数字不代表真机）。
- **帧率节流**：查过，**本来就有**（`budget = 1_000_000 / q.fps`），不必动。

**这两条记在这里，是为了下次有人（包括我）再看到"串行""没限速"时不用重新查一遍。**

---

## 启动路径分析（2026-12）

objective 里"**启动迅速**"是明写的。已有的数字（`--bench-startup`，进程启动 → 首帧）：
**Linux llvmpipe ~115–166 ms · Windows 软件光栅化 ~200–255 ms**（CI runner 无 GPU，
所以这是**上界**）。

这一节记的是：**启动路径里哪一段不可推迟、有没有重活**。

### 阶段顺序

```
main() 开头：process_start = Instant::now()      ← 计时起点（注释里写明它包含全部）
  ├─ env_logger 初始化                            ← 微秒级
  ├─ 命令行解析                                   ← 微秒级
  ├─ Config::load()          ← 读一个 JSON
  ├─ Scene::new()（或 --open 时从文件加载）
  ├─ AppCore::new(cfg, scene)
  ├─ EventLoop::new()
  └─ 首帧
```

### 查过：**从设计上就避开了重活**

| 阶段 | 情况 |
| --- | --- |
| `Config::load()` | 读一个小 JSON。**不可推迟** —— 它决定窗口尺寸 / 是否全屏 / 语言 / 主题，全都影响首帧 |
| `Scene::new()` | 空场景，快 |
| **`AppCore::new()`** | **纯构造** —— 逐个字段初始化，**没有**同步生成缩略图（`ThumbCache::new()` 只建空缓存）、**没有**编码器初始化、`Recorder::new()` 是空的 |
| `CastBridge::new()` | **懒启动**：不绑端口、不建线程、不碰网络，只有用户点"开始投屏"才起 |
| `EventLoop::new()` | 平台相关，不可推迟 |

**结论：启动路径上是干净的** —— 没有"可以推迟却被提前做了"的重活。

### 唯一剩下的候选（也是唯一可能慢的地方）

**`--open <课件>` 时的课件加载是同步的。** 空场景快，但**打开一个大课件**会把
加载时间加进首帧。

**候选改进**：先把窗口显示出来，再后台加载课件（配加载态 UI）。

**为什么现在不做**：
- 它是**中等工程**（异步加载 + 加载态 + 失败处理 + 与缩略图/撤销栈的时序）
- **它的收益只体现在"打开大文件"这一种用法**，而普通启动（空场景）不受影响
- 我**无法在本地验证**（网络阻断期间 CI 也跑不了），而**未验证的改动不该累积**

**记在这里，而不是"待做清单"里** —— 因为它是**有前提的**优化（前提是有真实的大课件
来测），不是"什么时候做都行"的活。
