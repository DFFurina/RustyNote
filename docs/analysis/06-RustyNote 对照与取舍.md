# 06 RustyNote 对照与取舍（原能力 → 做/不做/降级做）

> 对照基线：`crates\` 八个 crate（`foundation` / `scene` / `render` / `cast` / `platform` / `ui` / `app` / `cli`）与 `Cargo.toml` 中已声明的依赖（wgpu 27 + egui 0.33 + cosmic-text + tiny-skia / rusqlite / zip+zstd / mdns-sd + if-addrs / openh264 + xcap / qrcode / socket2）。
> 「理由」一栏优先给**技术理由**（依赖面、体积、离线可用性、可维护性），其次才是产品理由。

---

## 1. 总表：原软件能力 → RustyNote 决策

### 1.1 白板内核

| 原软件能力 | 原实现（程序集/类型） | 决策 | 落在哪个 crate | 理由 |
| --- | --- | --- | --- | --- |
| 硬笔/软笔书写 + 压感 | `Cvte.Paint.Shell` `HardPenMode`/`SoftPenMode` | **做** | `scene` + `render` | 核心差异点；一套参数化笔锋模型替代两套类层次 |
| 笔锋/压感曲线 | `SoftPenPressureFactorByGeometryWritingMode` | **做** | `scene` | 用曲线函数而非"按几何信息算因子"的硬编码 |
| 笔迹预测（低延迟） | `inkprediction_win_pinvoke.dll` + `*InkPredictor*` 系列 | **做** | `scene` | 延迟是白板第一指标，Rust 侧实现平滑外推 |
| 荧光笔 | `HighlighterPenMode` | **做** | `scene` | 叠加不加深，需 blend 策略 |
| 激光笔 | 未见独立类型 | **做** | `scene` | 轨迹 + 定时淡出 |
| 智能笔/形状笔 | `MagicPenMode`/`SmartPenPressureFilter` | **做** | `scene` | 手绘 → 几何拟合 + 吸附 |
| 文字识别笔 | `Inks.InkRecognizerWinRT` | **降级做** | `scene`（后续） | 首版可挂系统识别；不引入 WinRT 依赖 |
| 艺术笔/书法 | `ArtPenWritingMode` | **不做** | — | 长尾功能，维护成本高 |
| 四面红外黑板 | `Inks.FourSidesInfraredBlackboard` | **不做** | — | 硬件专用 |
| 高精度双笔/私有触摸 SDK | `TouchSDKDll.dll`、`IFPD.TouchLatency32.dll`、`RawTouchEngine` | **不做**（改用系统输入） | `platform` | 走 `winit` + Windows `WM_POINTER`/`WM_TABLET`，避免私有 SDK 与驱动 |
| 橡皮（对象/笔画/套索/手势） | `EraserMode`/`LassoEraserMode`/`EraserGestureFilter` | **做**（对象+笔画+套索）；**不做**手势 | `scene` | 手势依赖硬件特性 |
| 高精度区域擦 | `HighPrecisionEraserMode` + `CircleErasing` 族 | **降级做** | `scene` | 实现"按笔画分段擦除"即可 |
| 元素模型与选择/变形 | `Cvte.Paint.Framework.Elements` + `SelectionBoxs` + `Transformation.Manipulation` | **做** | `scene` | 必须自建，但用 ECS 风格而非深继承 |
| 图形（10+ 种） | `PresetGeometry`/`CustomGeometry` | **做**（收敛到 10–14 种） | `scene` | 原软件图形种类多且与学科绑定 |
| 富文本 | `Cvte.Windows.TextEditorPlus`(1.46 MB) + `PaintTextEditor` | **降级做** | `ui`（`cosmic-text`） | 首版：字体/字号/颜色/加粗斜体下划线/对齐 |
| 公式 | `Cvte.Windows.MathEditor` + `CommonMathFormula.json` | **做**（LaTeX 子集） | `scene` + `render`(tiny-skia) | 保留公式模板库思路（26 KB 的 `CommonMathFormula.json` 可参考结构） |
| 表格 | `Cvte.Paint.Table` | **做** | `scene` | 课堂高频 |
| 图表 | `Cvte.Paint.Chart` + `WPFVisifire.Charts` | **降级做**（柱/折/饼自绘） | `scene`+`render` | 不引入第三方图表引擎 |
| 图片 | `Cvte.Paint.Images` | **做** | `scene`+`render` | 已有 `image` crate |
| 音视频 | `WPFMediaKit`+`DirectShowLib`+LAV | **降级做**（先图后音视频） | `platform` | 不注册系统级 DirectShow 过滤器 |
| 思维导图 | `Cvte.Mindly` | **降级做**（静态树） | `scene` | 交互复杂度高 |
| 备注 | `Cvte.Paint.Remark` | **做** | `scene` | 简单 |
| 动画/转场/粒子 | `Cvte.Paint.Animation.*` | **不做** | — | 首版价值低 |
| 元素锁定/图层排序 | `ElementLockedActions` | **做** | `scene` | 低成本 |

### 1.2 页面与课件

| 原软件能力 | 原实现 | 决策 | 理由 |
| --- | --- | --- | --- |
| 多页 + 缩略图导航 | `Features.Controls.Navigation` | **做** | 白板基本盘 |
| 页面背景（田字格/四线格等） | `ISlideBackgroundInfo` | **做** | 与 K12 场景强相关，成本低 |
| 版式 | `.packages\Layout\*.xml` | **做** | 5 个 XML 版式，可参考 |
| 课件格式 | `Cvte.Storage` 复合文档（zip + SaveInfo + 引用表） | **做**（自研 `.rnote`，见文档 05 §8） | 必须自有格式，但砍掉整套 parser 基础设施，用 serde + zip |
| 内容寻址资源 | MD5 命名 + Uri 家族 | **做**（BLAKE3） | 去重/完整性校验的收益明确 |
| 导入 PPT/Word/Excel | `NetOffice` + `OfficeApi`/`WordApi`/`ExcelApi` + Office COM | **不做** | 依赖本机 Office + COM 注册，与"离线极简"目标冲突 |
| 导入 PDF | `PdfiumViewer` + `pdfium.dll` + `PdfSharp` | **降级做**（PDF→页面图片） | 可用纯 Rust/轻量解码，不做 PDF 编辑 |
| 导出 PPTX | `EnbxToPptxConvertContext` 链 | **不做** | 反向工程成本高 |
| 导出图片/PDF | `Lang.Export` | **做** | 已有 PNG 渲染管线 |
| 云课件/云盘/分享/回收站云端 | `EasiNote.CoursewareService`/`Account` | **不做** | 离线产品的定义 |
| 本地回收站/最近打开 | LiteDB | **做**（最近打开）/ **不做**（回收站） | 最近打开落一个小 JSON；回收站按「删除即删」处理，见 06 表下注 |
| 集体备课/协作 | `CrossUI` + `Lizhi.Live.*` | **不做** | 需要服务端 |
| 课件打印 | 打印链 | **降级做**（导出 PDF 后打印） | 避免打印栈 |

### 1.3 课堂互动

| 原软件能力 | 原实现 | 决策 | 理由 |
| --- | --- | --- | --- |
| 课堂活动（选择/判断/填空/分类/连线…） | `EasiNote.Activity` + `.packages\Activities`(697 文件) | **降级做**（选择/判断/填空） | 活动引擎是最复杂的业务模块之一；先做三种高频 |
| 答题器硬件 | `SunVote.dll`/`Interop.SunVote`/`AnswersCollection` | **不做**（改为软件作答） | 硬件无关化 |
| 随机选人 | `EasiNote.Activity` 名单 | **做** | 成本低、课堂刚需 |
| 分组/小组竞争 | `.packages\Activities\GroupCompetition` | **降级做** | 复用分组数据结构 |
| 计时器 | `EasiNote.InstrumentTool` | **做** | 成本低 |
| 班级/学校/账号/绑手机 | `EasiNote.Account`、`BindSchool` | **不做** | 账号体系剥离 |
| 移动授课（手机反控课件） | `EasiNote.MobileLessons.MobileMessage` + 8xx 指令族 | **做** | RustyNote 核心卖点（见文档 03 §2.3） |
| 学生平板/双屏 | `EasiNote.DoubleScreen` | **不做** | 需要配套客户端 |
| 课堂观察/听课评课 | `EasiObservation` IPC | **不做** | 校园业务系统耦合 |
| 消息中心 | `Cvte.InstantMessaging` | **不做** | 服务端依赖 |

### 1.4 投屏与直播

| 原软件能力 | 原实现 | 决策 | 理由 |
| --- | --- | --- | --- |
| 手机投屏（WebRTC 接收） | `EasiNote.Mirror`（CEF 承载 RTC 网页） | **做**（原生实现，不引入浏览器） | 去掉进程税、去掉字符串信令、可控编解码 |
| 扫码连接 | `MirrorQrCodeHelper` + 公网短链 `r302.cc` | **降级做**（本地生成二维码） | `qrcode` crate 本地生成，内容为 `IP:Port + 一次性 token`；不依赖任何公网服务 |
| 热点直连 | `Cvte.Hotspot` / `Win10Hotspot` / `NetcomHelper` | **做**（离线直连，RustyNote 新增） | 教室无网/内网隔离是真实场景 |
| 局域网自动发现 | **原软件没有**（只有扫码） | **做**（RustyNote 新增，**UDP 组播 + 有限广播**） | 免扫码体验；失败再回退扫码 |
| ↳ 更正（2026-12） | **原写「`mdns-sd`」，但实际没用它**：`Cargo.toml` 里声明过 `mdns-sd = "0.15"`，而**没有任何 crate 引用**（源码 0 命中）——该声明已删除。发现走的是组播 `239.255.71.10` + 广播双通道，**组播被关的网络用 `--host <IP>` 直连兜住** | 见 `crates/cast/src/disc.rs` |
| 动态/静态双端口监听 | `MirrorTcpCombineServer` | **做**（改为三个固定端口 47110 信令 / 47111 媒体 / 47112 发现） | 保留"入口稳定"的设计，去掉防火墙反复弹窗 |
| ↳ 更正（2026-12） | **原写「固定端口区间 47800-47810」是错的**，代码是 `cast_proto.rs:17-21` 的三个常量 | 端口固定才好写防火墙规则 |
| APK/手机端协议兼容 | `MasterMessageID`/`MobileMessageID` | **降级做**（不复刻原手机 APP 协议，只定义 RustyNote 自己的协议） | 复刻原协议需要逐条对齐且被 8xx 未定义指令卡住；RustyNote 双端自研 |
| 接收侧码率自适应 | **原软件没有** | **做**（RustyNote 新增） | 用 `openh264` 侧控制 + 反馈通道 |
| 硬件编解码 | **被主动禁用**（`disable-webrtc-hw-decoding`） | **做**（新增，硬解优先） | 延迟与功耗 |
| 无损/高质量档 | **原软件没有** | **做**（新增） | 局域网带宽富余场景 |
| 录制/回放 | 原软件走「微课/课堂观察」云链路 | **做**（新增，本地录制） | `xcap` 采集 + 本地落盘，无云 |
| 腾讯 TRTC 混合直播 | `liteav.dll` + `HybridClass.TRTCScreenLive.exe` | **不做** | 云直播业务，与离线目标冲突 |
| 质量打点 `grail.cvte.com` | RTC 网页每 5 秒上报 | **不做**（改本地诊断） | 见下方 §3 |

### 1.5 系统与运维

| 原软件能力 | 原实现 | 决策 | 理由 |
| --- | --- | --- | --- |
| 多显示器/副屏 | `SplitScreen` | **部分做**（投屏**选屏**已做；**独立副屏输出窗口未做**） | `winit` 多窗口是另一个量级的重构；当前替代路径是「把投屏画面铺到白板批注」 |
| 崩溃上报 | `Sentry` + `CrashSDK.dll` + `CrashRpt.exe` | **不做**（改本地 panic 日志 + 可选导出） | 三套并存是明显的技术债 |
| 自动更新 | `Updater.dll`/`LibEasiUpdate`/`EasiUpdate3Setup.exe`/`EasiAgent` | **不做** | 离线分发 |
| U 盾/加密狗授权 | `USBKeySDK`/`SWCoreSharp`/`CH9326DLL`/`VBIDEApi` | **不做** | 无授权体系 |
| 防火墙修复/网络修复工具 | `EasiNote.FirewallRepair.exe`、`NetworkRepair.exe` | **不做**（改设计：固定端口 + 安装期规则） | 工具是补丁，不是方案 |
| 多语言（14 语种卫星程序集） | `cs/de/es/fr/it/ja/ko/nl/pl/pt-BR/ru/tr/zh-Hans/zh-Hant` | **降级做**（首版 zh-CN + en） | 体积与维护 |
| 日志（7 天，按连接建目录） | `MarkdownLogger` | **未实现**（2026-12 核：只有 `env_logger` 打 stderr，**无文件目标**） | 原写「做（单文件滚动）」与代码不符；排错目前靠 `rnote doctor` 输出 + 终端日志 |
| 遥测/APM | `grail`/`apm.gz.cvte.cn`/`Cvte.DotNet.DataCollection`/`JetBrains.Profiler.Api` | **不做** | 离线 |
| AI 助手（OpenAI/自研） | `Microsoft.Agents.AI*` + `OpenAI.dll` + `SeewoAiServiceClient` + `EasiNote.McpServer` | **不做** | 需网络与服务端 |
| 插件体系 | `manifest.coin` + MEF + Telescope | **降级做**（静态注册表，无 MEF） | 需要扩展性但不需要 86 任务+反射 |
| 3D/WebGL 课件 | `Silk.NET.*` + `WebSolarSystem`(41 MB) | **不做** | 体积/收益比 |
| 打印栈 | `Lang.Printing` | **降级做** | 走导出 PDF |
| 钢琴/语音 | `Cvte.Windows.MidiCore` + `System.Speech` | **不做** | 长尾 |
| 护眼/主题 | `Lang.Theme` | **做**（浅色/深色/黑板） | 成本低 |

---

## 2. 明确不做（附理由，一条一句）

| 不做的东西 | 原实现证据 | 不做的理由 |
| --- | --- | --- |
| 云服务（云课件、云盘、云活动、云课堂） | `EasiNote.CoursewareService`、`CloudStorageStartup`、`CloudClassroomStartup` | 离线产品定义要求零服务端依赖 |
| 账号与身份（登录、扫码登录、绑定手机/学校） | `EasiNote.Account`(1.05 MB)、`AccountServiceStartup`、`Lang.Login`(190) | 无服务端即无意义，且引入隐私面 |
| U 盾/加密狗授权 | `USBKeySDK.dll`、`SWCoreSharp*.dll`、`CH9326DLL.dll` | 商业授权机制，与开源项目定位冲突 |
| 腾讯 TRTC 混合直播/微课 | `HybridLive.0.0.18.zip`（`liteav.dll`、`ManageLiteAV.dll`、`HybridClass.TRTCScreenLive.exe`） | 云直播 SDK + 账号，与"离线投屏"是两件事 |
| OCR/学科识别（英语批改、智能识别、口语测评） | `Esp.DocumentPerception.dll`、`.packages\EnglishCorrection`、`IntelligentRecognition`、`OralEnglishTesting` | 需要模型或云服务；离线包体积不可控 |
| 崩溃上报（Sentry/CrashSDK/CrashRpt） | `Sentry.dll`、`CrashSDK.dll`、`CrashRpt.exe` | 三套并存且都要联网；本地日志足够 |
| 遥测/APM 打点（grail、apm.gz.cvte.cn、category3） | `extracted\rtc\js\main.js:29-36`、`EasiNote.Business.txt:1574/1588/3295` | 只服务厂商看板，投屏功能不依赖 |
| 自动更新与运维代理（EasiAgent/EasiUpdate） | `Updater.dll`、`LibEasiUpdate.dll`、`EasiAgentSetup.exe` | 离线分发；自动更新会带来网络依赖与权限问题 |
| Office COM 导入（PPT/Word/Excel） | `NetOffice` + 四套 Api dll + `office.dll` | 依赖本机 Office 安装与 COM 注册，不可控 |
| 3D/WebGL 课件运行时（Silk.NET + 41 MB 课件） | `Extensions\CoursewareImplementations\Silk.NET*.dll`、`WebSolarSystem` | 体积与维护成本远超收益 |
| 硬件答题器（SunVote） | `SunVote.dll`、`Interop.SunVote.dll`、`AnswersCollection.dll` | 硬件私有协议；软件作答可替代 |
| 私有触摸/大屏 SDK | `TouchSDKDll.dll`、`IFPD.TouchLatency32.dll` | 用系统输入栈即可，避免驱动依赖 |
| 学生平板双屏 | `EasiNote.DoubleScreen.dll` | 需要配套客户端与服务端协调 |
| 课堂观察/评课/消息中心 | `EasiObservation` IPC、`Cvte.InstantMessaging.dll` | 校园业务系统耦合 |
| AI 助手/MCP 服务 | `Microsoft.Agents.AI*`、`OpenAI.dll`、`EasiNote.McpServer.dll` | 网络 + 服务端 + 模型许可 |
| 钢琴、艺术笔、抛掷动画、太阳系等长尾素材工具 | `.packages\{Sounds except Dictation, ArtText, ThrowElement, SolarSystem}` | 长尾功能，资源可后补 |
| 14 语种本地化 | 各卫星程序集 | 首版两语种足够 |
| 插件 MEF 容器 | `System.Composition.*`(6 dll) + `manifest.coin` + Telescope | 用静态注册表更简单、启动更快 |

---

## 3. RustyNote 要新增的（原软件没有或做得不对的）

| 新增项 | 原软件状态 | 实现路径（已具备的依赖/设计） |
| --- | --- | --- |
| **离线热点直连** | 有热点尝试（`ExceedShareHotSpotHelper`/`Win10HotspotHelper`/`NetcomHelper`）但作为回退，且判定复杂 | `platform`：优先"检测无可用 LAN → 提示开热点/或使用系统 API"；不实现私有分享热点；给明确的失败提示而非"投屏环境异常" |
| **局域网自动发现** | **完全没有**（只能扫码，`MirrorQrCodeHelper`） | `mdns-sd 0.15` + `if-addrs`/`local-ip-address`：广播 `_rustynote._tcp.local`，同一网段手机/平板可直接列出主机；发现失败回退二维码（`qrcode 0.14` 本地生成） |
| **反向控制** | 有（8xx 指令族），但指令族未在协议程序集定义、靠转发，语义不透明 | 一份 IDL 定义双向指令：翻页/上一页/下一页/黑屏/批注/鼠标；手机端与 PC 端共用生成代码 |
| **无损/高质量档** | 无（只有"改 SDP level 到 5.0"这一招） | `openh264` 提供质量档位；局域网时走高码率/近无损（或直接传 PNG 差异帧）；显式能力协商而非改 SDP |
| **接收侧码率自适应** | 无（`getStats` 只用于打点） | `cast`：收包统计 → 反馈通道 → 发送端码率调整；丢包/抖动阈值触发降档 |
| **硬件编解码** | 被 `disable-webrtc-hw-decoding` 主动关闭 | `platform`：优先平台硬解（Media Foundation / VideoToolbox / VAAPI），失败降级软解并记日志 |
| **多接收端** | 单客户端（`MobileManager._client` 单变量） | `cast`：会话表 `sessionId → Session`，支持多设备同时观看（教学演示常见） |
| **断线重连** | 无（断开即结束，必须重新扫码） | 会话保留 + ICE restart + 15 秒重连窗口（复用原软件的静态端口思想） |
| **本地录制/回放** | 走云链路（微课/课堂观察） | `xcap 0.7` + 本地编码落盘；录制文件与课件同目录，离线可用 |
| **多屏输出** | 有 `SplitScreen`，但与教学业务耦合 | `winit` 多窗口：白板窗口 + 输出窗口（投影/副屏），互不干扰 |
| **诊断包（替代 grail）** | 每 5 秒上报到 `grail.cvte.com` | 本地环形日志 + 一键导出 zip（含系统信息、投屏各阶段 UTC 毫秒时间戳、编解码统计），用户主动发送 |
| **协议鉴权与加密** | 明文 TCP，`sessionId` 仅去重 | 二维码/发现响应里带一次性 token（短 TTL）+ CHAP 式握手 + AES-GCM 加密载荷 |
| **开放文件格式** | 自研复合文档，无公开规范 | `.rnote`：zip + JSON（或 MessagePack）+ 内容寻址资源，附格式说明文档 |
| **无启动图快速启动** | 86 个 StartupTask + 启动图 | 首帧优先的 4 步启动（文档 04 §6） |

---

## 4. 与 `crates\` 落位的对应表

| crate | 承接的原软件对应物 | 关键点 |
| --- | --- | --- |
| `foundation` | `Cvte.Core`/`Cvte.Escort.MVVM`/`Cvte.Storage`（部分） | 几何/颜色/序列化基础、日志、配置 |
| `scene` | `Cvte.Paint.Framework` + `Cvte.Paint.Shell`（元素/笔/橡皮/元素模型） | 元素模型、墨迹管线、撤销栈、选择与变形 |
| `render` | WPF 视觉树 + `Cvte.Paint.Ink.HardwareAccelaratedInks` + `tiny-skia`/`wgpu` | 用 wgpu 绘制元素层 + 静态层缓存；文字用 `cosmic-text` |
| `cast` | `EasiNote.Mirror` + `EasiNote.Mirror.Communication`（协议/IPC/TCP/WebRTC） | 会话表、协议 IDL、编解码（`openh264`）、发现（`mdns-sd`）、二维码（`qrcode`） |
| `platform` | `TouchSDKDll`/`IFPD.TouchLatency32`/`CrashSDK`/`Updater` 的系统集成面 | 输入（笔/触摸）、多显示器、电源、开机自启（如需） |
| `ui` | `EasiNote.UI` + `Cvte.EasiUI` + `Cvte.GurnetUI` | egui 工具栏/面板；工具栏按钮可直接对照 `DisplayToolBar.*` 键族（文档 02） |
| `app` | `EasiNote.exe` + `StartupTask` 图 | 4 步启动、命令分发、生命周期 |
| `cli` | 无对应（原软件没有 CLI） | 转换/导出/诊断自动化（如 `rustynote convert in.enbx out.pdf`） |

---

## 5. 取舍原则（供后续决策复用）

1. **凡"原软件的慢"来自实现方式（进程/浏览器/COM/反射/云）而不是来自功能本身，一律重做。** 投屏链路是最大受益者。
2. **凡"功能正确但基础设施过重"的（`Cvte.Storage` 的七类节点 parser、MEF 插件、14 语种），保功能、砍基础设施。**
3. **凡"依赖外部账号/硬件/云"的，一律不做**，并在 UI 上给出可理解的替代路径（例如：没有云盘 → 用本地文件夹 + 回收站）。
4. **凡"原软件用补丁工具兜设计缺陷"的（FirewallRepair/NetworkRepair/固定+动态双端口乱试），改设计而不是移植工具。**
5. **原软件做得对的、要继承的**：内容寻址资源、静态+动态双端口、动态 candidate 逐条上报、分阶段时间戳度量、`FallbackArray` 式容错、`manifest.coin` 式显式版本门禁。

---

## 6. 分期路线（建议）

| 阶段 | 交付内容 | 验收标准 | 依赖 |
| --- | --- | --- | --- |
| **P0-1 骨架** | `app`/`ui`/`render`/`platform` 打通：窗口 + egui 工具栏 + wgpu 画布；单进程；无网络 | 冷启动 ≤ 400 ms；断网可启动；进程数 1 | 现有 `Cargo.toml` 依赖即可 |
| **P0-2 白板** | 硬笔/软笔/荧光笔、橡皮、基础图形、图片、选择变形、撤销重做、多页 | 连续书写 30 分钟不掉帧、无内存增长泄漏；撤销 200 步正确 | `scene` + `render` |
| **P0-3 课件** | `.rnote` 格式读写、最近打开（小 JSON）、版本号与容错 | 存/读往返无损（含未知字段保留） | `foundation` + `zip`/`zstd`/`sha2` |
| **P0-4 投屏** | TCP 协议 + 握手鉴权 + 原生 WebRTC 接收 + 本地二维码 + 固定端口 | 断网局域网内 1080p30 首帧 ≤ 1 s；10 分钟无卡死 | `cast` + `openh264`/`qrcode` |
| **P1-1 发现与反向控制** | mDNS 发现 + 手机端反向控制（翻页/黑屏/批注） | 同网段 3 秒内被列出；指令往返 ≤ 100 ms | `mdns-sd` |
| **P1-2 课堂** | 表格、公式（LaTeX 子集）、思维导图（静态）、图表、三种课堂活动、随机选人、计时器 | 每项可用且有测试 | — |
| **P1-3 导出** | PNG/PDF 导出、PDF 导入为页面图 | 导出结果与画布像素一致（容差内） | `tiny-skia`/`image` |
| **P2** | 录屏回放、无损档、多屏输出、主题、插件静态注册表、本地诊断包 | — | `xcap` |

---

## 7. 风险与反悔条件（什么时候必须改方案）

| 风险 | 触发信号 | 应对 / 反悔条件 |
| --- | --- | --- |
| 墨迹延迟达不到目标 | 首笔延迟 > 150 ms，或 60 Hz 下掉帧 | 先上"预测笔迹 + 静态层缓存"，仍不达标则引入 GPU 计算着色器渲染笔迹；**反悔线**：连续两个迭代无改善则重做工线 |
| 自研 WebRTC 成本超预期 | P0-4 迭代 2 轮仍无稳定首帧 | 退到"只做 RTP 收流 + 硬件解码 + 自有极简信令"（不做完整 ICE/DTLS 完整性），或改用成熟 Rust WebRTC 库 |
| 格式设计返工 | 出现"必须新增字段才能表达已有功能"≥3 次 | 在 `.rnote` 头部加入 `extensions` 区块（先落地扩展机制，再补字段） |
| egui 不适合复杂白板 UI | 工具栏/面板出现明显性能或定制瓶颈 | 只把 egui 用于面板与对话框，画布完全自绘；**反悔线**：若需重构 UI 超过 2 周，则换 UI 方案 |
| 跨平台一致性 | Windows 之外的输入/解码路径不齐 | `platform` 里对 Win/mac/Linux 分别做能力探测与降级，绝不假设统一 |
| 单进程假设被打破 | 出现必须在独立进程做的功能（如第三方 DLL 崩溃隔离） | 允许"可选子进程"（例如仅 Office 转换），但核心投屏与白板保持单进程 |
| 功能蔓延 | 又出现"要不要做云/账号/AI"的讨论 | 回到 `06` §2 的「明确不做」列表，除非有明确的离线实现路径 |

---

## 8. 「不做」对应的用户可感知替代路径

| 原软件功能 | RustyNote 的替代 | 用户感受 |
| --- | --- | --- |
| 云课件/云盘 | 本地"课件文件夹" + 最近打开 + 回收站 | 少一个云图标，多一个"打开文件夹"按钮 |
| 账号/扫码登录 | 无账号 | 打开即用；不再有登录弹窗与冲突下线 |
| 云分享/分享码 | 导出 `.rnote` 文件 + 局域网投屏分享 | 分享变成"传文件/连屏" |
| 自动更新/EasiAgent | 手动下载新版本 | 无后台服务与更新提示 |
| U 盾授权 | 无授权（MIT） | 不需要插加密狗 |
| 崩溃上报/遥测 | 本地日志 + 一键导出诊断包 | 崩溃时给一个"导出诊断包"按钮 |
| 腾讯 TRTC 直播 | 局域网投屏（多接收端） | 同一网段可见；跨网不可见（明确告知） |
| AI 助手 | 无 | 工具栏少一个入口 |
| Office 导入 | 只导入 PDF/图片 | 需先把 PPT 另存为 PDF |
| 14 语种 | zh-CN + en，可扩展语言包 | 首版仅两种界面语言 |
| 硬件答题器 | 软件作答（手机/平板扫码进入） | 无需采购硬件 |
| 3D/WebGL 课件 | 不支持 | 该类课件打不开（明确提示） |

---

## 9. 取舍原则的落地检查（PR 自检清单）

新增功能前逐条问：

1. 它是否引入了**网络**？（若是 → 拒绝或改为离线实现）
2. 它是否引入了**新进程**？（若是 → 说明为什么不能同进程）
3. 它是否引入了**新服务端/账号/授权**？（若是 → 拒绝）
4. 它是否要求**运行期下载**？（若是 → 拒绝，安装包必须自足）
5. 它是否让**启动路径**多一步同步 I/O？（若是 → 改为懒加载）
6. 它是否复用了原软件的**补丁式设计**（防火墙修复、双端口乱试、崩溃重试）？（若是 → 改设计）
7. 它是否有对应的**回归测试或可量化指标**？（若否 → 先补测试）

---

## 10. 把 §9 的清单**对 RustyNote 自己**跑一遍（2026-12）

§9 那份清单是"新增功能前逐条问"的。它此前**没被对自己用过** —— 只说"要问"，
没说"问过了、答案是什么"。这一节把七条逐条问完。

| # | 问题 | RustyNote 的答案 |
| --- | --- | --- |
| 1 | 引入**网络**？ | **是，但只在局域网内**（UDP 组播/广播 + TCP + UDP，全部离线直连）。符合"改为离线实现"这一支；**没有任何公网依赖**，`rnote doctor` 会打出组播可用性，被关时有 `--host <IP>` 直连兜底 |
| 2 | 引入**新进程**？ | **不常驻，但确实会调外部命令**：`caffeinate`（macOS 休眠抑制）· `systemd-inhibit`（Linux 同）· `netsh` / `networksetup` / `nmcli`（热点）· `xdotool`（读光标）· `reg`（Windows 自启）。**清单要求"说明为什么不能同进程"——本节就是那个说明**，理由见下 |
| 3 | 引入**新服务端 / 账号 / 授权**？ | **没有**。无账号体系、无服务端、无授权门槛（MIT）。`User.db` 那种账号缓存是原软件的东西，我们没有对应实现 |
| 4 | 要求**运行期下载**？ | **没有**。安装包自足 —— 这正是"不做 CEF 投屏、不做手机 App"的代价与收益（原软件的移动授课环境是**运行期从云端下载**的，见 `07` 第 13 条） |
| 5 | 让**启动路径**多一步**同步 I/O**？ | **没有**。启动路径逐段核过（见 `roadmap.md` 的「启动路径分析」）：`Config::load()` 不可推迟（它决定窗口尺寸/全屏/语言），其余全是构造；**`CastBridge` 懒启动**（不绑端口、不建线程）；**没有同步缩略图生成、没有编码器初始化** |
| 6 | 复用**补丁式设计**？ | **没有**。原软件的 `FirewallRepair.exe` / `NetworkRepair.exe` / 动态端口乱试，都没有移植；改成**三个固定端口**（47110/47111/47112）而不是"每次新端口"。**但**：`06` §1.5 写的"固定端口 **+ 安装期规则**"只做到了前一半，而"安装期"这个前提不存在（RustyNote 解压即用、没有安装器）—— 见 README 的「关于防火墙」 |
| 7 | 有对应的**回归测试或可量化指标**？ | **现在有了**，而且这一条是最近才真正落实的。当前 CI 里的可重跑检查：派发覆盖 6 条通道 · 按钮入口（空 click 块）· 快捷键表 ↔ 实际绑定 · 三平台接口对等 · 文档路径 · 文档反证。指标方面：`--bench-startup`（启动）、`--bench-interaction`（交互）、`[cast-bench]`（投屏编码/抓屏/延迟）。**在建立这些之前，"有测试"这句话没法自证** |

### 关于第 2 条：为什么是外部命令而不是同进程

| 用途 | 命令 | 为什么不自己实现 |
| --- | --- | --- |
| 休眠抑制 | `caffeinate` / `systemd-inhibit` | 两者都是**系统级**的抑制接口，自己实现要长期持有平台特定的句柄/文件锁，而它们是**幂等且随进程退出自动释放**的 |
| 热点 | `netsh` / `networksetup` / `nmcli` | 相同的功能在 Windows 上是 WinRT `NetworkOperatorTetheringManager`（手写 WinRT ABI 的成本高于收益 —— 这一点代码注释里写了）、macOS 上是 `Internet Sharing` 偏好域、Linux 上是 NetworkManager D-Bus。**三套原生接口，一个命令就够了** |
| 读光标 | `xdotool` | 只在一个**可选**能力上用（缺了返回 `None` 并降级），不值得为它链一个 X11 绑定 |
| 自启 | `reg` | 写 `HKCU\...\Run` 一个键；引 Win32 注册表 API 只为这一处不划算 |

**共同点**：这些命令**都不是常驻进程**，调完即退；而且**失败都被降级处理**（缺命令时
返回 `None` / 打 warn），不会让主流程挂掉。**真正的"新进程"（有生命周期、要管理）

我们没有引入。**
