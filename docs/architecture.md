# 架构

本文件描述 RustyNote 的分层、职责边界、关键设计取舍、性能预算、线程模型与三平台差异。协议常量的唯一来源是 `crates/foundation/src/cast_proto.rs`，本文件只做引用与解释，不另立数值。

## 分层与依赖方向

箭头指向被依赖方：`A --> B` 表示 A 依赖 B。跨层依赖只允许向下，禁止反向引用。

```mermaid
graph TD
    F[rustynote-foundation]
    S[rustynote-scene]
    R[rustynote-render]
    C[rustynote-cast]
    P[rustynote-platform]
    U[rustynote-ui]
    A[rustynote-app]
    L[rustynote-cli]

    R --> S
    S --> F
    C --> F
    C --> P
    P --> F
    U --> F
    U --> S
    U --> C
    U --> P
    A --> F
    A --> S
    A --> R
    A --> C
    A --> P
    A --> U
    L --> F
    L --> S
    L --> C
    L --> P
```

外部依赖只在最靠近使用点的层出现：`wgpu` / `fontdb` / `cosmic-text` 在 render，`xcap` / `openh264` / 套接字库在 cast，`egui` 在 ui，`winit` / `egui-wgpu` 在 app，`arboard` / `rfd` / `windows` / `objc2` / `core-graphics` 在 platform。

依赖方向的三条硬约束：

- `foundation` 不依赖任何其他内部 crate，也不引入渲染、窗口、网络库。
- `scene` / `render` / `cast` / `platform` 之间不互相依赖（`cast` 只额外依赖 `platform`）。
- `app` 是唯一的编排者，它拥有窗口、事件循环与所有共享状态；`cli` 走另一条无界面路径。

## 每个 crate 的职责边界

| crate | 该放这里 | 不放这里 |
| --- | --- | --- |
| `rustynote-foundation` | 几何（`Point`/`Size`/`Rect`/`ViewTransform`）、颜色（`Rgba`/`Palette`）、元素模型（`Element`/`ElementBody`/`Page`/`Deck`/`BackgroundStyle`）、工具与样式枚举（`Tool`/`ShapeKind`/`PenStyle`/`TextStyle`）、ID（`Id`/`DeviceId`）、进程级限值（`limits`）、投屏协议（`cast_proto`：消息 ID、结构体、能力位图、画质档） | 任何 I/O、任何渲染后端句柄、任何平台 API、任何状态机 |
| `rustynote-scene` | 文档状态机 `Scene`（页增删改、选区、元素提交、吸附与简化）、撤销重做 `History`、资源库 `AssetStore`（内容哈希键 + 像素预算 LRU）、`.rnote` 读写（zip + zstd + 清单校验）、导出（`export_png` / `export_pdf`、`render_page_cpu`）、自写 JPEG 编码器与最小 PDF 写出器 | 窗口与事件、GPU 句柄、网络、平台 API；渲染用到的几何公式应放在 `render` 的共享模块 |
| `rustynote-render` | wgpu 后端（`Renderer`：批次、纹理、字形缓存）、CPU 软渲染回退（`soft`，tiny-skia）、纯几何计算（`mesh`/`shape`/`bg`/`overlay`）、文本排版与栅格化（`text`，fontdb + cosmic-text）、渲染选项与叠加层数据结构（`RenderOptions`/`OverlayData`） | 文档状态变更（只读消费 `Page`/`Element`）、文件读写、网络、平台窗口创建 |
| `rustynote-cast` | 设备发现（`disc`）、接收端会话（`host`）、发送端（`client`）、抓屏与变化检测（`capture`）、编码器抽象与两条实现（`enc`）、分片与重组（`frag`）、控制面 TCP 行分隔 JSON（`wire`）、设备表（`device`）、事件总线（`event`）、画质自适应（`quality`）、网络诊断（`net`）、热点控制（`hotspot`） | 界面绘制、文件格式、元素模型定义；不直接创建窗口，不直接写系统输入（只抛 `CastEvent::RemoteInput`） |
| `rustynote-platform` | 显示器枚举与光标位置、DPI 与缩放、剪贴板、文件对话框、路径与标准目录、开机自启、休眠抑制、系统字体目录与中文字体候选、本机标识（主机名 / 机器码 / 网卡地址）、位图载体 `Bitmap`、平台命令输出解析（`parse`）、三平台实现分派（`sys`） | 界面文案与布局、投屏协议、文档状态；任何「只在一个平台成立」的行为都必须收敛在 `sys/<os>.rs` |
| `rustynote-ui` | egui 绘制：工具栏、顶栏、页面栏、投屏面板、设置、提示、图标（全矢量自绘）、主题令牌、中英双语文案、界面动作（`UiAction`/`UiOutput`）、界面状态（`state`） | 业务规则的实现（应调用 `scene` / `cast` 的 API）、平台 API 直连（走 `platform`）、文件格式细节 |
| `rustynote-app` | 主程序 `rustynote`：窗口与事件循环、输入分发、工具会话状态机（手写 / 擦除 / 框选 / 移动 / 图形 / 平移 / 激光 / 文字）、视口控制、投屏桥接（懒启动，不点开始就不碰网络）、配置持久化、录制写盘、缩略图缓存，把 `scene`/`render`/`ui`/`cast` 串成一条时序；`core` 不依赖窗口与 GPU，便于单测 | 可复用的领域逻辑（应下沉到对应 crate）、协议定义、平台细节、可跨端复用的几何公式 |
| `rustynote-cli` | `rnote` 命令行：无界面投屏收发、课件与位图转换导出、`info` 清单打印、`doctor` 诊断输出 | 界面绘制、需要窗口的渲染路径 |

## 关键设计决策

| 决策 | 方案 | 替代方案 | 为什么这么选 |
| --- | --- | --- | --- |
| 媒体通道 | 自有分片通道：UDP `47111` + 17 字节 `FragHdr`（frame_id / ts_ms / flags / frag_idx / frag_total / payload_len）+ 单分片 payload ≤ 1200 字节 + 单帧上限 32 MB；控制面复用的一条 TCP 连接 | 引入 WebRTC 库（`webrtc`-rs / libwebrtc）走标准 RTP/ICE | 局域网链路可预期，不需要 ICE/STUN/TURN 与完整拥塞控制栈；自有头部能把延迟与丢包恢复做成确定行为（`REQUEST_KEYFRAME(1009)` 直接要关键帧）；零 C++ 依赖，三平台构建矩阵不引额外原生库；消息 ID 沿用原软件分段，便于用同一套抓包工具对照 |
| 界面与课件渲染 | 单进程 Rust：`winit` + `egui` + `wgpu` | CEF / CefSharp 多进程，或 `wry` / WebView2 内嵌网页 | 启动路径上不初始化 Web 运行时（冷启动目标见下），进程数由 1 起跳而非多进程树；渲染统一在 GPU 批次上，导出复用同一套几何公式；避免三平台各自的 Web 运行时版本差异进入构建矩阵 |
| 导出与缩略图 | CPU 软渲染回退：`render/soft.rs`（tiny-skia）与 `scene/png.rs`，与 GPU 路径共用 `mesh`/`shape`/`bg` 几何公式 | 只保留 GPU 路径，导出时创建离屏上下文 | 导出、PDF、缩略图不应依赖 GPU 上下文（无头环境、驱动异常、Wayland 离屏纹理差异都可能直接失败）；共用几何公式保证「导出 == 屏幕」；文字按最终像素尺寸重新排版与栅格化，因此导出比屏幕更清晰 |
| 撤销重做 | 整页快照 + 元素级差分混合：元素数 ≤ `MAX_SNAPSHOT_ELEMS`（400）存整页克隆，超过则只存受影响元素的 before/after；历史按页维护，每页上限 `MAX_HISTORY`（200）步 | 纯命令日志（每种操作实现逆操作），或纯快照 | 纯快照在大页上一笔就克隆上千元素，内存与延迟不可接受；纯命令日志要为每种元素与每种变换定义逆操作，正确性风险与维护成本高；混合策略在小页买到简单与绝对正确，在大页只付受影响元素的代价。按页维护栈，切页不丢历史，撤销只影响该页 |
| 资源去重 | 内容键 = sha256 前 12 字节十六进制 + 扩展名（`content_key`）；解码后位图走 512 MB 像素预算的 LRU（`DEFAULT_PIXEL_BUDGET`） | 按文件名或插入顺序做键 | 同一图片反复粘贴、跨页复用时只存一份；`gc_assets` 可安全回收无引用资源；`.rnote` 里天然按内容哈希命名，读取即完成去重，不需要额外索引 |
| 课件容器 | zip：`rnote.json`（人类可读清单 + 格式版本 + deck 的 sha256）+ `deck.json.zst`（zstd 压缩的整份文档）+ `assets/<内容哈希>.<ext>`（原始字节） | 单一私有二进制格式；或 zip 内置 deflate 压全包 | zip 提供现成的目录结构与随机读取，排查问题时清单可直接读；zstd 对 JSON 的压缩率与速度都优于 deflate，因此 deck 单独用 zstd 而不是 zip 内压；资源原样存储避免二次编码损失与解压耗时；deck 单独做 sha256 完整性校验 |
| 配对与版本协商 | 4 位配对码 + 显式 `PROTOCOL_VERSION`（= 1）：`ConnectionRequest.pin` 参与握手，版本不匹配直接回 `PROTOCOL_MISMATCH(-3)` | 无鉴权直接连；或做公钥交换 | 教室同网段常有多台设备与多个投屏实例，配对码挡住误连；版本不匹配直接回 `PROTOCOL_MISMATCH(-3)` 而不是静默降级，避免两端对同一消息 ID 有不同语义时产生难查的错帧 |

## 性能预算

全部为**目标值**，当前**尚未做基准测试**（`rustynote` 入口已落地，端到端指标具备可测条件；`rnote` 命令行入口仍是占位）。下表用于约束实现取向，不作为已达成结论。

| 指标 | 目标 | 测量口径 | 现状 |
| --- | --- | --- | --- |
| 冷启动到窗口可见 | < 400 ms | release 构建，Windows，SSD，无课件，进程启动到首帧窗口可交互 | 目标，未测 |
| 冷启动到首帧可绘制 | < 800 ms | 同上，到第一帧内容上屏 | 目标，未测 |
| 投屏首帧上屏 | < 120 ms | 1080p60，千兆局域网直连，从 `START_MIRROR` 发出到接收端解码出首帧（协议中 `MirrorLifespan.first_frame` 就是为此保留的归因位） | 目标，未测 |
| 媒体端到端延迟 | < 80 ms | 同网段直连：抓屏 + 编码 + 网络 + 重组 + 解码 + 上屏 | 目标，未测 |
| 信令往返 | < 60 ms | 同网段，发现到握手完成（含配对码校验） | 目标，未测 |
| 空闲内存 | < 180 MB | 单窗口，无课件，投屏未启动 | 目标，未测 |
| 1080p60 H.264 编码 CPU | < 12% | 单核折算，openh264，1920×1080@60，12 Mbps | 目标，未测 |
| 1080p60 帧内无损编码 CPU | < 45% | 单核折算，变化区 + lz4/zstd，1920×1080@60 | 目标，未测 |
| 撤销栈内存 | < 120 MB | 5 分钟手写约 2000 笔迹后，全部页的历史栈合计 | 目标，未测 |
| 发现恢复时间 | ≤ 1 s | 设备从消失到列表中移除：`DEVICE_TTL_MS`（6000）与广播周期（900）共同决定 | 由常量约束，未实测 |

## 线程模型

线程名取自代码里 `thread::Builder::name` 的实际取值（`cast/disc.rs`、`cast/host.rs`、`cast/client.rs`、`app/recorder.rs`）。

| 线程 | 名称 | 职责 | 归属 | 状态 |
| --- | --- | --- | --- | --- |
| 主线程 | 进程主线程 | winit 事件循环、egui 每帧构建、wgpu 两趟渲染（画布趟 + 界面趟）、输入分发、工具会话状态机、视口控制、缩略图按需生成 | `app::main` / `app::core` | 已落地 |
| 发现收发 | `cast-disc` | UDP `47112` 组播 + 广播收发，维护设备表并抛设备变更事件；周期 `INTERVAL_MS`=900 ms，套接字读超时 `POLL_MS`=60 ms，清理周期 `EXPIRE_MS`=500 ms | `cast::disc` | 已实现 |
| 接收端接入 | `cast-host-accept` | 监听 TCP `47110`，接受连接并登记会话 | `cast::host` | 已实现 |
| 接收端会话 | `cast-host-sess` | 单会话控制面收发：握手校验、`HEARTBEAT` 保活、`QUALITY_REQUEST` 下发、`REMOTE_INPUT` 解析为事件 | `cast::host` | 已实现 |
| 接收端媒体 | `cast-host-media` | UDP `47111` 收包、`Reassembler` 重组、解码（H.264 / 帧内无损）、抛 `DecodedFrame` | `cast::host` | 已实现 |
| 发送端控制面 | `cast-conn` | 与接收端的控制面连接：握手、保活、接收画质指令与关键帧请求 | `cast::client` | 已实现 |
| 发送端推流 | `cast-stream` | 抓屏 -> 变化区检测 -> 编码 -> 分片 -> UDP 推送，并周期性上报 `STATS_REPORT` | `cast::client` | 已实现 |
| 缩略图 | 无独立线程 | 按需 + 限速缓存（`app::thumbs`）：主循环每帧最多问一次 `due()` 并只生成一页，离当前页越近优先级越高，避免一次生成几十页卡住首帧 | `app::thumbs` | 已落地；后续可后台化，见 [roadmap.md](roadmap.md) |
| 录制写盘 | `rnote-record` | 画布帧序列写 PNG 序列 + 索引清单，主线程只做一次 `push_frame`（拷贝一帧像素），写盘在独立线程 | `app::recorder` | 已落地 |

线程间通信只用以下原语，工程内**不使用** crossbeam 通道，也**不引入 async 运行时**（无 tokio / async-std），以保持线程数量与调度行为可控：

- `std::sync::mpsc::channel::<MessageBase>`：控制面出站队列。`host` / `client` 的会话结构都持有 `Sender<MessageBase>`，由持有 `Wire` 的一侧串行写出，避免多线程直接写同一套接字。
- `EventBus`（`cast/event.rs`）：订阅式事件总线，内部是 `parking_lot::Mutex<Vec<mpsc::Sender<CastEvent>>>`；订阅方拿到 `mpsc::Receiver<CastEvent>`，超过 `BACKLOG_MAX`（256）积压只保留最新事件。
- `parking_lot::RwLock` / `Mutex`：共享状态，例如接收端会话表、发现设备表、当前画质档、连接句柄。
- `Arc<AtomicBool>`：停止与请求标志（推流停止位、关键帧请求位），用于让循环以毫秒级粒度退出。
- 共享不可变数据用 `Arc`（事件总线、设备表、抓屏源、发现上下文）。

## 三平台差异清单

差异只允许出现在 `crates/platform/src/sys/{win,mac,linux,other}.rs` 与 `crates/cast/src/hotspot.rs` 的平台分支；`other.rs` 是未专门支持的系统的兜底，一律降级为空结果或空操作，不 panic。

| 关注点 | Windows | macOS | Linux |
| --- | --- | --- | --- |
| 显示器枚举 | `EnumDisplayMonitors` + `GetMonitorInfoW`；DPI 用 `GetDpiForMonitor`，取不到退注册表 `LogPixels`，再兜底 `GetSystemMetrics` | core-graphics `CGDisplay`：几何、物理像素、刷新率；缩放系数 = 物理宽 / 逻辑宽 | 优先 `xrandr --query`，失败（Wayland / 无 X）读 `/sys/class/drm/<连接器>/modes`；缩放系数取 `GDK_SCALE` |
| 光标位置 | `GetCursorPos` | `CGEvent::location` | `xdotool` 子进程，工具缺失时返回 None 并降级 |
| 屏幕抓取权限 | 无额外授权（xcap） | 需要系统设置中的屏幕录制权限，未授权时枚举与抓屏失败 | X11 直读即可；Wayland 受合成器限制，抓屏能力取决于会话与合成器（xcap） |
| 休眠抑制 | `SetThreadExecutionState` | `caffeinate` 子进程（objc2 无 IOKit 绑定） | `systemd-inhibit` 子进程 |
| 热点控制 | `netsh wlan set hostednetwork mode=allow` + `netsh wlan start/stop hostednetwork` | `sudo -n` 改 NAT 配置（`/usr/libexec/PlistBuddy`）+ `launchctl stop/start com.apple.InternetSharing` | `nmcli device wifi hotspot` / `nmcli connection down` |
| 开机自启 | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，经 `reg` 读写 | `~/Library/LaunchAgents/com.dffurina.rustynote.plist` | `~/.config/autostart/*.desktop` |
| 字体目录 | `%WINDIR%\Fonts`、`C:\Windows\Fonts`、`%LOCALAPPDATA%\Microsoft\Windows\Fonts` | `/System/Library/Fonts`、`/System/Library/Fonts/Supplemental`、`/Library/Fonts`、`~/Library/Fonts` | `/usr/share/fonts`、`/usr/local/share/fonts`、`/usr/share/fonts/truetype`、`~/.local/share/fonts`、`~/.fonts`，再用 `fc-match` 兜底 |
| 本机 IPv4 | `GetAdaptersInfo`（`IP_ADAPTER_INFO`，不需要 WinSock feature） | 解析 `/sbin/ifconfig -a` 输出（无 libc 依赖） | `libc::getifaddrs` |
| 配置 / 数据目录 | `RustyNote`（`directories` + 平台惯例） | `RustyNote` | 遵循小写惯例 `rustynote` |

原软件投屏链路的逐条对照分析见 [docs/analysis/03-投屏链路剖析.md](analysis/03-投屏链路剖析.md)（独立分支产出）。
