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
