# 贡献指南

面向 RustyNote（`https://github.com/DFFurina/RustyNote`）的提交约定。目标是：改动可审、可回滚、跨平台都能过。

## 分支命名

- `feat/<简短描述>`：新能力，例如 `feat/cast-hotspot`
- `fix/<简短描述>`：修缺陷，例如 `fix/cast-frag-reorder`
- `docs/<简短描述>`：文档，例如 `docs/cast-protocol`
- `refactor/<简短描述>`：行为保持不变的重构
- `perf/<简短描述>`：性能优化
- `test/<简短描述>`：只加或改测试
- `chore/<简短描述>`：构建、脚本、CI 等杂项

描述用小写英文短横线连接，不要带空格与中文标点。

## 提交信息格式

```
<类型>: <简短中文描述>
```

类型只取以下七种：`feat` / `fix` / `docs` / `refactor` / `perf` / `test` / `chore`。

- 标题一行内说完，不加句号，不超过 60 字。
- 需要展开时，空一行后写正文：说明**为什么**改，以及影响面（涉及哪些 crate、协议是否变化）。
- 一个提交只做一件事。协议常量、消息 ID、序列化字段的任何改动都要在正文里单独点名。

示例：

```
fix: 修正媒体分片乱序重组的完成判定

- frag.rs 按 frag_total 判定收齐，缺片不再提前交付
- 影响 crates/cast，协议未变（FragHdr 17 字节布局不动）
```


## 本仓库的坑（改代码前先看）

**这一节的每一条都真的发生过**，而且都属于同一类：**局部看对了、整体看漏了**。

### 1. `Enum::fn` 之前，先确认它真是关联函数

`capture.rs` 里的 `pub fn test_pattern` 出现在 `impl CaptureSource` 块**之后** ——
它是**模块级函数**，不是 `CaptureSource` 的关联函数，所以

```rust
CaptureSource::test_pattern(..)              // ❌ 编译不过
rustynote_cast::capture::test_pattern(..)    // ✅
```

**怎么防**：看到 `pub fn` 不等于"它挂在某个类型上"。**往上找最近的 `impl`，看中间有没有 `}` 把它结束了。**
自动化检查：`tools/check_cast_symbols.py`（已挂 CI，针对 CLI）。

### 2. 调 trait 方法要先 `use` 那个 trait

`VideoEncoder::encode` / `name` 是 **trait 方法**，trait 不在作用域内就报
`no method named encode found`。

```rust
use rustynote_cast::VideoEncoder;   // ← 少了这行，.encode() 就找不到
```

### 3. 写 `assert!` 比较之前，核对**两边**的类型

`Reassembler::bad()` 返回 **`u64`**，而 `rounds` 是 **`u32`**：

```rust
assert!(r.bad() < rounds / 2);          // ❌ E0308
assert!(r.bad() < (rounds / 2) as u64); // ✅
```

**先查过返回类型，不等于写比较时用上了它。**

### 4. 加结构体字段之前，确认是**哪个** `impl` / 哪个 struct

`CastBridge` 和 `CastSnapshot` **都有 `state` 字段**，所以锚点 `Self { state: … }`
两边都能匹配 —— 于是字段加到了 `CastSnapshot` 上，而 `CastBridge::new` 里缺了它。

**怎么防**：插字段时用**该结构体独有**的那一行作锚点（例如 `CastBridge::new` 里的
`stream_rec: crate::recorder::Recorder::new(),`），不要用两个结构体都有的字段名。

### 5. **`cargo fmt --check` 绿 ≠ 能编译**

它只**解析语法**（格式），**抓不到类型错误**。所以：

| 本地能验证 | 抓不到 |
| --- | --- |
| `cargo fmt --all -- --check` —— 格式 + 语法 | 类型、trait 方法、字段名、借用检查 |

**本仓库的规矩是编译与测试都在 CI 上跑**，所以「本地全绿」离「能编译」还有一段；
**改动涉及的每个符号，都要逐个核对它的定义位置与类型**，而不是靠 fmt 通过来安心。

### 6. 测试的断言，要测它**真正构造出来**的场景

有一条断言是这么写的：先洪泛 114 个新 `frame_id`（每个只发 `idx=0`），
再补发 `frame_id=0` 的 `idx=1..3`，然后断言"能拼出一帧"。

**问题**：洪泛阶段 `frame_id=0` 只发过 `idx=0`。若那片在此期间被丢掉，
补发 1/2/3 只能让 `have` 到 3 —— **永远凑不齐 `total=4`**，而失败原因与
"上限是否饿死老帧"**毫无关系**。

**怎么防**：**一个断言只依赖一个前提**。要验证 A 性质，就用一个只为 A 构造的干净状态，
不要在"跑了 114 步之后的中间态"上验证它。

---

### 7. 写文件一律用 Python / 编辑器，**不要用 PowerShell 的 `Set-Content`**

这条与 Rust 无关，但代价一样大：**`Set-Content -Encoding UTF8` 会损坏本仓库的中文文件。**

我在同一个命令上栽了**两次** —— 第二次让 `docs/STATUS.md` 出现 149 例 mojibake
（`check_encoding.py` 报出来的）。

```powershell
Set-Content $f -Value $c -Encoding UTF8      # ❌ 中文会被写坏
```

**怎么防**：改文件用 Python（`pathlib.write_text(..., encoding="utf-8")`）或编辑器工具；
改完**跑一次 `python tools/check_encoding.py`** —— 它是这条坑的自动检查。

同类地，这个仓库里**脚本一律写成 `.py` 文件再跑**，不要用 `python -c "…"` /
`python - <<EOF`（PowerShell 会把引号与 heredoc 吃掉，我在这上面也栽过几次）。

## PR 描述模板

```markdown
## 背景

（什么问题 / 需求，为什么现在做；相关 issue 或分析文档链接）

## 改动

- （按 crate 或按文件列出，逐条写清做了什么）
- （涉及协议 / 文件格式 / 平台行为时明确写出兼容性结论）

## 验证

命令与输出（贴原始输出，不要只写"已测试"）：

```text
$ cargo test --workspace
test result: ok. xx passed; 0 failed

$ cargo clippy --workspace --all-targets -- -D warnings
Finished `dev` profile
```

（手工验证另行说明：平台、操作步骤、观察到的结果）
```

要求：

- **背景 / 改动 / 验证** 三节都要有，缺一节视为未完成。
- 验证一节必须贴真实命令输出，不接受口头描述。
- 涉及 `.rnote` 格式、投屏协议或平台实现时，写清向后兼容性与回滚方式。

## 代码风格

- 提交前跑 `cargo fmt --all`；CI 里的 `cargo fmt --all -- --check` 是**硬校验**，会因格式差异直接失败。
- 工作区清单保持干净：`Cargo.toml` 里不要留没人用的依赖，`cargo` 会报 `unused workspace dependency`。
- `cargo clippy --workspace --all-targets -- -D warnings` 必须零警告。
- 模块划分按**文件 / 包**层面（`utils`、`functions` 分文件），单个函数不要拆碎，不要为两行代码造抽象层或新类型。
- 命名偏短：`tot`、`tgt_w`、`curr`、`cnt`、`stCol` 这类缩写可用；循环变量 `i` / `j` / `idx`；参数 `bin` / `w` / `h`。
- 错误处理以日志为主（`log::warn!` / `log::error!`），必要时直接 `return Err(..)`；禁止裸 `except` 式的吞错——Rust 侧即 `let _ = ...` 吞掉 `Result` 而不记日志。
- 输出与日志：面向用户的正文用中文，标识符、命令、错误原文保持英文。

## 注释约定

- 注释用中文，只说明**这是什么 / 怎么用**；避免大段"为什么这么做"的设计散文。
- 公共接口写规范文档注释（`//!` 模块级、`///` 项级），把参数与返回值含义写清。
- 改动他人代码时，用注释标明来源，例如 `// PR#105 @reviewer 的改动`。
- 禁止 emoji、装饰性 banner、分割线花活。
- 禁止安抚式客套话（"放心就好""注意安全"这类）与无信息量的补救建议；这类内容该写进 PR 描述或 issue，不塞进注释。

## 测试要求

- 新增逻辑必须有单元测试，放在同文件 `#[cfg(test)] mod tests` 里；跨模块行为在就近的 crate 内测。
- 解析类纯函数（协议、平台命令输出、路径）必须带样例输入与边界用例。
- 跨平台代码三平台都要过 CI 编译与测试：`cargo build --release --workspace` 与 `cargo test --workspace` 在 `ubuntu-latest` / `macos-latest` / `windows-latest` 上全绿。
- 涉及网络（发现、握手、分片重组、画质自适应）的改动，用回环地址或内存套接字构造用例，不要依赖外部网络。

## 不要提交的内容

- `target/` 与 `target-*` 等编译产物（`.gitignore` 已覆盖）。
- 任何原软件（希沃白板 EasiNote）的二进制、安装包与反编译产物：`crack/`、`extracted/`、`decompiled/`、`analysis/`、`tools/bin`、`tools/ilspy`、`tools/dotnet` 均已忽略，不要用 `git add -f` 强制入库。
- 个人 IDE 状态（`.idea/`、`.vscode/` 除可选的 `extensions.json`）。
- 大体积资源文件；确需入库时先确认体积与许可证。
