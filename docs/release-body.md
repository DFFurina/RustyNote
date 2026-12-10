# RustyNote 测试版说明

> 这份文本会作为 GitHub Release 的正文，下载页面上直接能看到。
> 只写「怎么开始」「能测什么」「还没接线什么」，不写路线图。

## 这一版（test55）：接线"投屏期间抑制休眠" + 投屏编码基准 + 三处编译/测试修复

### 一、修掉一个真缺口：**投屏期间电脑照常休眠，流直接断**

`platform::shell::prevent_sleep(prevent: bool)` **三平台实现齐全**：

| 平台 | 实现 |
| --- | --- |
| Windows | `SetThreadExecutionState(ES_CONTINUOUS \| ES_SYSTEM_REQUIRED \| ES_DISPLAY_REQUIRED)` |
| macOS | `caffeinate -dimsu -w <pid>`（进程退出自结束） |
| Linux | `systemd-inhibit --what=idle:sleep` |

**而 app 层 0 次调用** —— 于是投屏期间电脑照常休眠，**流直接断**（笔记本合盖或长时间不动尤其明显）。

**原语、跨平台封装、错误处理全都在，只是没人接。** 现在在 `CastBridge` 里加 `sync_sleep_inhibit()`，在状态写入的四处调用（`Streaming` / `Idle` / `Failed` / `CastEvent::StateChanged`），四个设计点：

1. **只在真正投流时抑制**（`Streaming | Degraded`）
2. **幂等** —— 用字段记住状态，不重复起子进程
3. **`Drop` 里撤销** —— Linux 那条是子进程，非正常退出时残留会让**整机一直不休眠**
4. **在主线程调用** —— Windows 那条是**线程级**的，原语注释里写了这个前提

### 二、新增 `rnote bench-cast` —— 投屏的编码基准

```
rnote bench-cast [轮数]
[cast-enc-bench] preset=Ultra encoder=intra-lossless scaled=false 1920x1080 \
  synth_us=.. down_us=.. enc_us=.. bytes_per_frame=.. enc_ok=true \
  intra_dec_ok=true intra_dec_us=.. openh264=no
```

**为什么需要它**：唯一的投屏基准 `[cast-e2e-bench]` 要走两个进程 + 网络 + 发现，
**改一次编码参数没法立刻知道快了还是慢了**。这个只测编码本身，走 `make_encoder`（与实际投屏同一条路）。

已挂进 `cast-e2e.yml`，并**两处前缀分开**：`[cast-e2e-bench]` 回答"整条链路端到端多久"，`[cast-enc-bench]` 回答"编码本身多快"。

### 三、三处编译/测试错误 —— **全部是我自己引入的**

| 错误 | 我"看了"的 | 我"没看"的 |
| --- | --- | --- |
| `CastSnapshot has no field sleep_inhibited` | 签名 | **它属于哪个 `impl`**（`CastBridge` 和 `CastSnapshot` 都有 `state`）|
| `no associated function test_pattern for CaptureSource` | `capture.rs:150` 有它 | **它在 `impl` 块之后，是模块级函数** |
| `no method encode found for IntraLosslessEncoder` | `encode` 在 trait 里 | **trait 必须在作用域内** |
| `bad()` 是 `u64` 而我拿 `u32` 比 | 返回类型 | **写比较时有没有用上它** |

**共同点：局部看对了、整体看漏了。** 已提炼成 `CONTRIBUTING.md` 的「本仓库的坑」六条，
每条带**怎么防**；其中第 1 条配了自动检查 `tools/check_cast_symbols.py`（已挂 CI）。

**还加了一条**：`cargo fmt --check` 绿 **≠ 能编译** —— 它只解析语法，抓不到类型。
这一条是我这几轮最实际的收获。

### 四、新增检查与文档

| 新增 | 作用 |
| --- | --- |
| `tools/check_cast_symbols.py` | CLI 用到的 cast 符号是否有可见路径（不编译也能跑）|
| `tools/check_coverage_numbers.py` | 文档里的覆盖率数字必须与脚本一致 |
| `tools/sim_frag.py` | **用 Python 复现 `frag` 的重组算法** —— 本地无 Rust 时验证算法 |
| `docs/STATUS.md` | 「回来看一眼就懂」的总览（含**我自己犯的错**）|
| `CONTRIBUTING.md`「本仓库的坑」 | 六条，每条带预防动作 |

## 上一版（test54）：网络中断期间累积的 14 项工作
