# RustyNote 测试版说明

> 这份文本会作为 GitHub Release 的正文，下载页面上直接能看到。
> 只写「怎么开始」「能测什么」「还没接线什么」，不写路线图。

## 这一版（test3）新增

**顶栏按原软件「备课模式」重排**：左侧文件动作、中间插入项、右侧视图与窗口按钮，
分组之间有分隔线。原先那一行是我自己排的，跟希沃不是一回事。

**插入表格**：顶栏加了「表格」，默认插 3×3。整张表只占**一步撤销**——
按一次 Ctrl+Z 整张消失，一次 Ctrl+Y 整张回来。每格是一个普通矩形元素，
所以选择、移动、改色、删单格都照常用；单元格文字用文字工具双击填入。

**修掉「文字没反应」**：文字是「输入中」状态，只有结束会话（切走工具或点别处）
才会提交成元素。自测里原来没走这一步，所以一直看不出来。现在这条被断言覆盖了。

自测结论（每次提交由 GitHub Actions 在两平台跑，构造真实鼠标事件走完整输入链路）：

```text
[PASS] 笔画落纸 — strokes=1 points=24
[PASS] 元素数增加 — 0 → 12
[PASS] 撤销生效 — 文字后 3 → 撤销后 2
[PASS] 重做生效 — 重做后 3，期望 3
[PASS] 加页生效 — 1 → 2
[PASS] 插入表格（3×3 应多 9 个格子）— 重做后 3 → 表格后 12
[PASS] 导出 PNG — 72692 字节
[PASS] 存盘读回一致 — 存前 2页/12元素，读回 2页/12元素
smoke 结果：8 项检查，0 失败
```

## 上一版（test1）的问题已修

test1 交给你时，界面基本不能用。四个问题的原因和现状：

| 问题 | 原因 | 现状 |
| --- | --- | --- |
| **画笔、橡皮、图形、文字、选择全都没反应** | egui 的 `CentralPanel` 覆盖整个中央区域，`egui-winit` 据此把画布内的 `MouseInput` 判成「UI 已消费」，事件在进 core 之前就被丢掉了。所有靠「按下」的工具因此一起失效 | **已修**。CI 上的 GUI 自测断言 `[PASS] 笔画落纸 — strokes=1 points=24`（24 个点全部落纸） |
| **窗口拖不动** | 全屏启动后没有可拖动的区域 | 已修：默认无边框全屏（能 Alt+Tab 切出、`F11` 退回窗口）；窗口模式下顶栏是拖动区，双击顶栏最大化 |
| **启动不是全屏** | 之前默认开 1440×900 的窗口 | 已修：默认 `Borderless` 全屏启动；若你在窗口模式下退出过，下次按你上次的尺寸开 |
| **画布只剩一条缝** | 顶栏漏了 `ui.horizontal`，egui 默认垂直布局，于是每个按钮各占一行，把顶栏撑到 382px 高 | **已修**。实测画布从 `1148x365` 恢复到 `1148x714` |

自测结论（每次提交都由 GitHub Actions 在两个平台跑一遍，构造真实鼠标事件走完整输入链路）：

```text
[PASS] 笔画落纸 — strokes=1 points=24
[PASS] 元素数增加 — 0 → 2
[PASS] 撤销生效 — 文字后 2 → 撤销后 1
[PASS] 重做生效 — 重做后 2，期望 2
[PASS] 加页生效 — 1 → 2
[PASS] 导出 PNG — 40988 字节
[PASS] 存盘读回一致 — 存前 2页/2元素，读回 2页/2元素
smoke 结果：7 项检查，0 失败
```

仍待处理：**图标还是我自绘的几何简化版**（不像），界面结构也还没按原软件的
「备课顶部工具栏 + 授课底部工具条」重排。图标等你出图，结构接着改。

## 怎么拿到

三个平台的包都是 GitHub Actions 现场构建的（不是本地编译）：

| 平台 | 文件 |
| --- | --- |
| Windows x86_64 | `rustynote-<tag>-windows-x86_64.zip` |
| macOS (Apple Silicon) | `rustynote-<tag>-macos-arm64.tar.gz` |
| Linux x86_64 | `rustynote-<tag>-linux-x86_64.tar.gz` |

每个包里有**两个可执行文件**：

- `rustynote`（`rustynote.exe`）：图形主程序
- `rnote`（`rnote.exe`）：无界面命令行（投屏收发、课件导出、环境诊断）

## 怎么打开

### Windows

解压即用，**不需要装 VC++ 运行库**（这个包用静态 CRT 链接，两个 exe 自足）。

```powershell
Expand-Archive rustynote-*-windows-x86_64.zip -DestinationPath .
.\rustynote.exe
```

首次启动建议先看一眼环境诊断：

```powershell
.\rnote.exe doctor
```

### macOS

**未做代码签名与公证**，直接双击会被 Gatekeeper 拦下（"无法验证开发者"）。去掉隔离标记再运行：

```bash
tar -xzf rustynote-*-macos-arm64.tar.gz
cd rustynote-*-macos-arm64
xattr -dr com.apple.quarantine ./rustynote ./rnote
./rustynote
```

抓屏与显示器枚举需要**屏幕录制权限**：系统设置 → 隐私与安全性 → 屏幕录制 → 勾选 `rustynote`。

> 这个包是 **Apple Silicon（arm64）** 的。Intel Mac 上需要在 GitHub Actions 里补一个 `macos-13` 的矩阵项，或者自己 `cargo build --release --target x86_64-apple-darwin`。

### Linux

需要 X11 或 Wayland 会话，以及图形栈的运行库：

```bash
tar -xzf rustynote-*-linux-x86_64.tar.gz
cd rustynote-*-linux-x86_64
./rnote doctor          # 先看环境

# 若提示缺库：
sudo apt-get install -y libegl1 libgbm1 libgl1 libgles2 libxkbcommon0 \
  libxcb1 libxcb-randr0 libwayland-client0
./rustynote
```

## 能测什么

| 能力 | 怎么看它work |
| --- | --- |
| 白板书写 | 硬笔 / 软笔 / 荧光笔 / 橡皮，压感与笔锋 |
| 智能笔 | 画圆、矩形、三角、五角星等，松手自动规整成标准图形 |
| 图形工具 | 19 种图形 + 填充色 / 描边 / 旋转 / 圆角 |
| 文字 | 双击落字，就地编辑，中英混排换行 |
| 图片 | 粘贴或拖入，等比缩放、吸附对齐 |
| 选择与编辑 | 框选、多选、平移、缩放、旋转、吸附参考线 |
| 撤销重做 | Ctrl+Z / Ctrl+Y，200 步以上 |
| 多页 | 加页 / 删页 / 翻页 / 页面背景与背景样式（方格、点阵、田字格、四线格、五线谱…） |
| 导出 | `rnote export` 出每页 PNG + 整本 PDF；打印走 PDF |
| 录制 | 录制按钮 → PNG 序列 + 时间戳索引（不是 MP4） |
| **投屏** | 见下节 |
| 热键 | 见「快捷键」 |

### 投屏怎么测（这是重点）

两台设备**不需要公网、不需要账号、不需要云服务**：

1. A 机（教师机）开 `rustynote`，点工具栏「投屏」，记下 4 位配对码
2. B 机开 `rustynote`（或 `rnote cast-client --first --pin <配对码>`）
3. 两台在同一局域网 → 自动发现 → 输入配对码 → 连上就开始推屏

没有第二台机器时，也能在**一台机器上起两个进程**自测：

```powershell
# 终端 A：接收端
.\rnote.exe cast-host --quality high --seconds 40
# 终端 B：发送端（读 A 打印的配对码；--source test 用合成测试图，不需要抓屏权限）
.\rnote.exe cast-client --first --pin <配对码> --seconds 15 --source test
```

用 `--source test` 时画面应当是彩条渐变 + 顶部灰阶条 + 一个来回移动的白色方块。这条路径已经实测通过（单次会话收到 200+ 帧 1280×720）。

**离线热点**：`rnote hotspot status` 看能力，`rnote hotspot on --ssid <名> --pass <密码>` 开启。Windows 走 `netsh`，Linux 走 `nmcli`，macOS 需要在「系统设置 → 通用 → 共享 → 互联网共享」里手动打开。开启需要管理员权限和支持 AP 模式的无线网卡——**这条我没在真机上验证过**。

## 快捷键

| 组合 | 作用 |
| --- | --- |
| `P` / `H` / `E` / `S` / `T` / `L` | 笔 / 荧光笔 / 橡皮 / 选择 / 文字 / 激光笔 |
| `Ctrl+Z` / `Ctrl+Y` | 撤销 / 重做 |
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` / `Ctrl+Shift+S` | 新建 / 打开 / 保存 / 另存 |
| `Ctrl+V` | 粘贴文字或图片 |
| `Ctrl+A` / `Delete` | 全选 / 删除选中 |
| `Ctrl+0` / `Ctrl+=` / `Ctrl+-` | 缩放重置 / 放大 / 缩小 |
| `PgUp` / `PgDn` | 上/下一页 |
| `F5` | 播放投屏；`F11` 全屏；`Esc` 退出全屏或取消当前操作 |
| 空格拖拽 / 中键拖拽 | 临时平移画布 |

## 还没接线的部分（别当 bug 报）

这些是**故意留着没做**，不是坏了：

- **反向控制只解析不执行**：接收端能收到 `RemoteInput` 事件（翻页/黑屏等指令），但**不会注入到你本地系统**去真的操作你的电脑。
- **音频通道未接**：协议里留了能力位，没有实现采集与播放。
- **多显示器分别投屏未接**：只能投主显示器或指定区域。
- **录制不是 MP4**：产出 PNG 序列 + 索引清单（无第三方 muxer 依赖）。想要 MP4 需要自己合成。
- **媒体元素只画占位块**：插入 mp3/mp4 会画出占位方块与播放三角，**不解码播放**。
- **放大视图时文字是插值放大**：屏幕上的字形按世界字号栅格化，导出时才按倍率重新排版。所以放到 300% 会有点糊，但导出的 PNG/PDF 是清的。
- **macOS / Linux 只有 CI 级验证**：编译、clippy、418 个测试、release 构建都过了，但**窗口、输入、字体渲染没在真机上跑过**——这正是需要你帮忙测的地方。
- **热点实际开关**：协议与命令都实现了，没在真机上验证。

## 环境要求

- 显卡驱动要能提供 D3D12 / Metal / Vulkan / GL 之一。纯软件光栅化（如远程桌面、虚拟机）也能跑，但慢。
- 没装显卡驱动、或在无桌面的服务会话里，**抓屏会失败**（Windows 上表现为 DXGI 句柄无效）——这时用 `--source test` 验证媒体链路。

## 报问题请带上

```powershell
# 1. 环境体检
.\rnote.exe doctor

# 2. 报告操作过程与现象；崩溃/异常请带上日志
#    Windows: %APPDATA%\RustyNote\
#    macOS:   ~/Library/Application Support/RustyNote/
#    Linux:   ~/.config/rustynote/
```

已知问题的完整清单和每一条的验证状态见仓库里的 `docs/verification.md` 第 6 节。
