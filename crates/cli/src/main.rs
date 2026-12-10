//! `rnote` 命令行工具：无界面投屏收发、课件格式转换、环境诊断。
//!
//! 为什么需要它：
//! * 投屏要在没有图形界面的机器上跑（教室主机、树莓派、CI 用的接收端）；
//! * 课件格式转换与批量导出不需要开窗口；
//! * 排障时能一条命令打印网络/显示器/字体/协议状态。

use anyhow::{bail, Context, Result};
use rustynote_cast::{
    make_encoder,
    CaptureSource,
    CastClient,
    CastEvent,
    CastHost,
    ClientConfig,
    H264Encoder,
    HostConfig,
    HotspotController,
    IntraDecoder,
    IntraLosslessEncoder,
    // `encode` / `name` 是 trait 方法 —— trait 必须在作用域内才能调用。
    VideoEncoder,
};
use rustynote_foundation::{Capabilities, QualityPreset};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const USAGE: &str = r#"rnote - RustyNote 命令行工具

用法:
  rnote help                                打印本帮助
  rnote version                             打印版本与协议版本
  rnote doctor                              环境与网络诊断（显示器/网卡/字体/组播/热点）
  rnote demo [输出.rnote]                   生成一个演示课件（用于验证渲染/导出链路）
  rnote info <文件.rnote>                   读取课件清单（不完整解析内容）
  rnote export <文件.rnote> <输出目录>      导出每页 PNG 与整本 PDF
  rnote to-png <文件.rnote> <输出.png>      导出当前（第一）页 PNG
  rnote cast-host [--no-pin] [--quality 档] [--seconds N]
                                            作为接收端等待设备投屏（无界面）
  rnote cast-client <设备ID|--first> [--pin 1234] [--quality 档] [--seconds N] [--source test]
                                            作为发送端投屏到指定设备（--first 连第一台，
                                            --source test 用合成测试图，无需桌面会话）
  rnote hotspot <on|off|status> [--ssid S] [--pass P]
                                            离线热点开关
  rnote bench-cast [轮数]                   投屏编码基准（逐画质档测合成/缩放/编码/解码）
                                            不需要第二台设备，也不需要桌面会话

画质档位: ultra | high | medium | low | minimal
"#;

fn main() {
    // 日志级别：RUSTYNOTE_LOG 优先，其次 RUST_LOG，默认 warn
    let filter = std::env::var("RUSTYNOTE_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .unwrap_or_else(|_| "warn".to_string());
    let mut b = env_logger::Builder::new();
    b.parse_filters(&filter);
    b.format_timestamp_millis();
    let _ = b.try_init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        println!("{USAGE}");
        return;
    }
    let code = match run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("错误：{e:#}");
            1
        }
    };
    std::process::exit(code);
}

fn run(args: &[String]) -> Result<()> {
    match args[0].as_str() {
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "version" | "-V" | "--version" => {
            println!(
                "rnote {} (protocol {})",
                rustynote_foundation::VERSION,
                rustynote_foundation::PROTOCOL_VERSION
            );
            Ok(())
        }
        "doctor" => cmd_doctor(),
        "demo" => cmd_demo(args.get(1).map(PathBuf::from)),
        "info" => cmd_info(args.get(1).map(PathBuf::from)),
        "export" => cmd_export(
            args.get(1).map(PathBuf::from),
            args.get(2).map(PathBuf::from),
        ),
        "to-png" => cmd_to_png(
            args.get(1).map(PathBuf::from),
            args.get(2).map(PathBuf::from),
        ),
        "cast-host" => cmd_cast_host(&args[1..]),
        "cast-client" => cmd_cast_client(&args[1..]),
        "hotspot" => cmd_hotspot(&args[1..]),
        "bench-cast" => cmd_bench_cast(&args[1..]),
        other => {
            bail!("未知子命令 `{other}`，运行 `rnote help` 查看用法")
        }
    }
}

/// 取 `--key value` 形式的参数。
fn opt<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == key && i + 1 < args.len() {
            return Some(&args[i + 1]);
        }
        i += 1;
    }
    None
}

fn flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn quality_from(s: &str) -> QualityPreset {
    match s.to_ascii_lowercase().as_str() {
        "ultra" => QualityPreset::Ultra,
        "medium" => QualityPreset::Medium,
        "low" => QualityPreset::Low,
        "minimal" => QualityPreset::Minimal,
        _ => QualityPreset::High,
    }
}

// --------------------------------------------------------------------- doctor

fn cmd_doctor() -> Result<()> {
    println!("RustyNote {}", rustynote_foundation::VERSION);
    println!("协议版本        {}", rustynote_foundation::PROTOCOL_VERSION);
    println!(
        "系统            {} / {}",
        rustynote_platform::os_name(),
        rustynote_platform::arch()
    );
    println!("主机名          {}", rustynote_platform::hostname());
    println!("机器码          {}", rustynote_platform::machine_id());
    println!("CPU             {} 核", rustynote_platform::cpu_count());
    println!(
        "内存            {} MB",
        rustynote_platform::total_memory_mb()
    );
    println!(
        "数据目录        {}",
        rustynote_platform::data_dir().display()
    );
    println!(
        "缓存目录        {}",
        rustynote_platform::cache_dir().display()
    );

    let ips = rustynote_platform::local_ipv4_list();
    println!(
        "本机 IPv4       {}",
        if ips.is_empty() {
            "（无）".into()
        } else {
            ips.iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    println!(
        "默认出口 IP     {}",
        rustynote_platform::default_route_ip()
            .map(|i| i.to_string())
            .unwrap_or_else(|| "（无）".into())
    );

    println!("\n-- 显示器 --");
    let displays = rustynote_platform::displays();
    if displays.is_empty() {
        println!("  （枚举不到显示器：无桌面会话或权限不足）");
    }
    for d in &displays {
        println!(
            "  #{} {:<28} {}x{} @{:.2}x{} {}",
            d.id,
            d.name,
            d.width,
            d.height,
            d.scale,
            d.refresh_hz
                .map(|f| format!("{f}Hz"))
                .unwrap_or_else(|| "-".into()),
            if d.primary { "(主)" } else { "" }
        );
    }

    println!("\n-- 投屏端口 --");
    println!("  信令 TCP   {}", rustynote_foundation::DEFAULT_SIGNAL_PORT);
    println!("  媒体 UDP   {}", rustynote_foundation::DEFAULT_MEDIA_PORT);
    println!(
        "  发现 UDP   {}",
        rustynote_foundation::DEFAULT_DISCOVERY_PORT
    );
    println!("  组播组     {}", rustynote_foundation::DISCOVERY_MULTICAST);

    println!("\n-- 网络诊断 --");
    let d = rustynote_cast::diagnose();
    for (name, addr, up) in &d.interfaces {
        println!(
            "  {:<24} {:<20} {}",
            name,
            addr,
            if *up { "up" } else { "down" }
        );
    }
    println!(
        "  组播可用   {}",
        if d.multicast_ok {
            "是"
        } else {
            "否（回退到广播发现）"
        }
    );

    println!("\n-- 离线热点 --");
    println!(
        "  可用       {}",
        if HotspotController::available() {
            "是"
        } else {
            "否"
        }
    );
    match HotspotController::current() {
        Some(h) => println!(
            "  当前       {} ({}), ip={:?}",
            h.ssid,
            if h.active { "已开启" } else { "未开启" },
            h.ip
        ),
        None => println!("  当前       未开启"),
    }

    println!("\n-- 中文字体 --");
    let fonts = rustynote_platform::cjk_font_candidates();
    if fonts.is_empty() {
        println!("  （未找到候选中文字体文件）");
    }
    for f in fonts.iter().take(6) {
        println!("  {}", f.display());
    }

    println!("\n-- 编码能力 --");
    // 这一段以前是**假的**：无损那行硬编码「可用」，H.264 那行干脆写着
    // 「见 cast 层可用性检测」——**这一节点名「编码能力」，实际什么都没检**。
    // 而 `--record-selftest` 明明在用真的检测（`H264Encoder::available()`）。
    //
    // doctor 是用户出问题时第一个跑的命令，它说的「可用」得是真的可用。
    // 无损编码是纯 Rust、构造不会失败，所以那行只需说明原因；
    // H.264 依赖 openh264 的 C 库初始化，**必须真探一次**。
    println!("  自研帧内无损   可用（纯 Rust，无外部依赖）");
    println!(
        "  H.264(openh264) {}",
        if rustynote_cast::enc::H264Encoder::available() {
            "可用"
        } else {
            "不可用（会自动回退到自研无损）"
        }
    );
    Ok(())
}

// ---------------------------------------------------------------- 演示课件

/// 生成一个覆盖各类元素的演示课件：验证笔迹/图形/文字/背景/图片/多页/导出链路。
fn cmd_demo(out: Option<PathBuf>) -> Result<()> {
    use rustynote_foundation::{
        BackgroundStyle, ElementBody, Page, PenStyle, Point, Rect, Rgba, ShapeKind, StrokePt,
        TextStyle,
    };
    use rustynote_scene::Scene;

    let out = out.unwrap_or_else(|| PathBuf::from("demo.rnote"));
    let mut scene = Scene::new();
    scene.set_title("RustyNote 演示课件");

    // 第 1 页：笔迹 + 图形 + 文字
    {
        let pts: Vec<StrokePt> = (0..80)
            .map(|i| {
                let t = i as f32 / 79.0;
                StrokePt::new(
                    Point::new(
                        120.0 + t * 900.0,
                        220.0 + (t * std::f32::consts::TAU * 2.0).sin() * 90.0,
                    ),
                    0.5,
                )
            })
            .collect();
        scene.commit_stroke(
            pts,
            PenStyle {
                color: Rgba::from_hex(0x1E7BE0),
                width: 5.0,
                ..Default::default()
            },
        );

        scene.commit_highlighter(
            vec![
                StrokePt::new(Point::new(120.0, 420.0), 0.5),
                StrokePt::new(Point::new(1020.0, 420.0), 0.5),
            ],
            PenStyle::highlighter(),
        );

        for (i, kind) in [
            ShapeKind::Rect,
            ShapeKind::Ellipse,
            ShapeKind::Star,
            ShapeKind::Arrow,
            ShapeKind::Heart,
        ]
        .into_iter()
        .enumerate()
        {
            scene.add_shape(
                kind,
                Rect::new(120.0 + i as f32 * 180.0, 500.0, 140.0, 140.0),
                Rgba::from_hex(0xE02020),
                3.0,
                Some(Rgba::from_hex_alpha(0xF5A623, 0.35)),
            );
        }

        scene.add_text(
            "RustyNote：离线互动白板与投屏",
            Point::new(120.0, 110.0),
            TextStyle {
                size: 46.0,
                color: Rgba::from_hex(0x1E1E22),
                ..Default::default()
            },
            1200.0,
        );
        scene.add_text(
            "投屏协议版本 1 · 局域网直连 · 无公网依赖",
            Point::new(120.0, 170.0),
            TextStyle {
                size: 26.0,
                color: Rgba::from_hex(0x4A4A4A),
                ..Default::default()
            },
            1200.0,
        );
    }

    // 第 2 页：背景样式 + 内嵌图片
    scene.add_page();
    {
        let idx = scene.page_idx();
        scene.set_page_name(idx, "第 2 页 · 背景与图片");
        scene.set_background_style(idx, BackgroundStyle::SquareGrid);
        scene.set_page_background(idx, Rgba::from_hex(0xFAF7F0));
        // 生成一张渐变小图并插入
        let w = 240u32;
        let h = 160u32;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                px.push((x * 255 / w) as u8);
                px.push((y * 255 / h) as u8);
                px.push(160);
                px.push(255);
            }
        }
        let bmp = rustynote_scene::Bitmap {
            width: w,
            height: h,
            rgba: px,
        };
        let png = bmp.encode_png()?;
        scene.add_image_bytes(&png, Rect::new(200.0, 200.0, 480.0, 320.0))?;
        scene.add_text(
            "田字格背景 + 内容哈希寻址的内嵌图片",
            Point::new(200.0, 560.0),
            TextStyle {
                size: 30.0,
                ..Default::default()
            },
            1200.0,
        );
    }

    // 第 3 页：空白页（用于对比）
    scene.add_page();
    scene.set_page_name(scene.page_idx(), "第 3 页 · 空白");

    // 回到第 1 页并保存
    scene.goto_page(0);
    rustynote_scene::save_deck(&scene, &out).context("写课件失败")?;

    let m = rustynote_scene::read_manifest(&out)?;
    println!("已生成 {}", out.display());
    println!(
        "  页数 {} / 元素 {} / 资源 {}",
        m.pages, m.elements, m.assets
    );
    println!(
        "  大小 {} 字节",
        std::fs::metadata(&out).map(|x| x.len()).unwrap_or(0)
    );
    let _ = ElementBody::Group; // 保持元素类型集团被引用（避免将来误删导入）
    let _ = Page::new("x");
    Ok(())
}

// ---------------------------------------------------------------- 课件检查

fn cmd_info(path: Option<PathBuf>) -> Result<()> {
    let Some(p) = path else {
        bail!("用法：rnote info <文件.rnote>")
    };
    if !p.exists() {
        bail!("文件不存在：{}", p.display());
    }
    let m = rustynote_scene::read_manifest(&p)?;
    println!("文件        {}", p.display());
    println!("格式        {} v{}", m.format, m.version);
    println!("生成程序    {} {}", m.app, m.app_version);
    println!("协议版本    {}", m.protocol);
    println!("标题        {}", m.title);
    println!("作者        {}", m.author);
    println!("页数        {}", m.pages);
    println!("元素数      {}", m.elements);
    println!("资源数      {}", m.assets);
    println!("内容哈希    {}", m.deck_sha256);
    if m.created_at > 0 {
        println!("创建时间    {}", fmt_time(m.created_at));
    }
    if m.updated_at > 0 {
        println!("修改时间    {}", fmt_time(m.updated_at));
    }
    Ok(())
}

fn fmt_time(secs: u64) -> String {
    // 只做粗略展示，避免引时间库
    let days = secs / 86400;
    format!("Unix {secs}（约 {days} 天前）")
}

fn cmd_export(src: Option<PathBuf>, out_dir: Option<PathBuf>) -> Result<()> {
    let Some(src) = src else {
        bail!("用法：rnote export <文件.rnote> <输出目录>")
    };
    let out = out_dir.unwrap_or_else(|| PathBuf::from("export"));
    std::fs::create_dir_all(&out)?;
    let cache = out.join(".cache");
    let mut scene = rustynote_scene::load_deck(&src, Some(&cache)).context("打开课件失败")?;
    // 先把引用的资源解出来，导出时不必逐张即时解码
    scene.preload_assets();
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "deck".into());

    let opts = rustynote_scene::ExportOptions {
        scale: 2.0,
        crop_content: false,
        padding: 0.0,
        background: true,
        transparent_bg: false,
        respect_locked: false,
    };

    let t0 = Instant::now();
    for i in 0..scene.page_count() {
        let bytes = rustynote_scene::export_png(&scene, i, &opts)?;
        let p = out.join(format!("{stem}-p{:03}.png", i + 1));
        std::fs::write(&p, bytes)?;
        println!("  已导出 {}", p.display());
    }
    let pdf = out.join(format!("{stem}.pdf"));
    let bytes = rustynote_scene::export_pdf(&scene, &opts, 85, 96.0)?;
    std::fs::write(&pdf, &bytes)?;
    println!("  已导出 {}（{} 字节）", pdf.display(), bytes.len());
    println!("完成：{} 页，用时 {:?}", scene.page_count(), t0.elapsed());
    let _ = std::fs::remove_dir_all(&cache);
    Ok(())
}

fn cmd_to_png(src: Option<PathBuf>, dst: Option<PathBuf>) -> Result<()> {
    let Some(src) = src else {
        bail!("用法：rnote to-png <文件.rnote> <输出.png>")
    };
    let dst = dst.unwrap_or_else(|| PathBuf::from("page.png"));
    let mut scene = rustynote_scene::load_deck(&src, None).context("打开课件失败")?;
    scene.preload_assets();
    let opts = rustynote_scene::ExportOptions {
        scale: 2.0,
        ..Default::default()
    };
    let bytes = rustynote_scene::export_png(&scene, 0, &opts)?;
    std::fs::write(&dst, bytes)?;
    println!("已写出 {}", dst.display());
    Ok(())
}

// -------------------------------------------------------------------- 投屏

/// 投屏编码基准：逐画质档测「合成 → 缩放 → 编码 → 解码」各段耗时。
///
/// 输出一行机器可解析的 `[cast-enc-bench]`，与 `--bench-startup` / `--bench-interaction`
/// 同一风格。存在的理由：端到端那个基准（`tests/e2e.rs`）要走两个进程 + 网络 + 发现，
/// 所以改一次编码参数没法立刻知道快了还是慢了 —— 这里只测编码本身。
///
/// 两条编码路径都覆盖：`make_encoder` 在 openh264 可用时给 H.264，否则回退帧内无损；
/// `openh264=no` 就说明这一轮跑的是无损路径。
fn cmd_bench_cast(args: &[String]) -> Result<()> {
    let rounds: u32 = args
        .first()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20)
        .max(1);

    // 用 1080p：多数档位的 max_width 低于它，缩放分支才会真的走到。
    let (w, h) = (1920u32, 1080u32);
    println!("[cast-enc-bench] rounds={rounds} src={w}x{h}");

    for preset in QualityPreset::ALL {
        let q = preset.profile();

        // 合成：换 tick，否则编码器会走"画面无变化"分支、测不到真实耗时。
        let t0 = Instant::now();
        let mut last = rustynote_cast::capture::test_pattern(w, h, 0);
        for i in 1..rounds {
            last = rustynote_cast::capture::test_pattern(w, h, i as u64);
        }
        let synth_us = t0.elapsed().as_micros() as u64 / rounds as u64;

        // 缩放：按档位上限决定目标尺寸（不超限则原样，保证无损）。
        let t1 = Instant::now();
        let (ew, eh) = rustynote_cast::enc::intra::target_size(w, h, &q);
        let scaled = ew != w || eh != h;
        let _ = if scaled {
            rustynote_cast::enc::intra::downscale(&last.pixels, w, h, ew, eh)
        } else {
            last.pixels.clone()
        };
        let down_us = t1.elapsed().as_micros() as u64;

        // 编码：走 make_encoder，与实际投屏同一条路。
        let t2 = Instant::now();
        let mut enc = make_encoder(q);
        let mut bytes = 0u64;
        let mut ok = true;
        for i in 0..rounds {
            match enc.encode(&last, i == 0) {
                Ok(chunks) => bytes += chunks.iter().map(|c| c.len() as u64).sum::<u64>(),
                Err(e) => {
                    ok = false;
                    eprintln!("[cast-enc-bench] {preset:?} 编码失败：{e}");
                    break;
                }
            }
        }
        let enc_us = t2.elapsed().as_micros() as u64 / rounds as u64;

        // 解码：拿同一帧的产物解一次，确认通路完整（解码器只对无损路径有意义）。
        let t3 = Instant::now();
        let mut dec_ok = false;
        let mut intra = IntraLosslessEncoder::new(q);
        if let Ok(chunks) = intra.encode(&last, true) {
            let mut flat = Vec::new();
            for c in chunks {
                flat.extend_from_slice(&c);
            }
            if !flat.is_empty() {
                let mut dec = IntraDecoder::new();
                dec_ok = dec.decode(&flat, 0).is_ok();
            }
        }
        let dec_us = t3.elapsed().as_micros() as u64;

        println!(
            "[cast-enc-bench] preset={preset:?} encoder={} scaled={scaled} {ew}x{eh} \
synth_us={synth_us} down_us={down_us} enc_us={enc_us} bytes_per_frame={} enc_ok={ok} \
intra_dec_ok={dec_ok} intra_dec_us={dec_us} openh264={}",
            enc.name(),
            bytes / rounds as u64,
            if H264Encoder::available() {
                "yes"
            } else {
                "no"
            },
        );
    }
    Ok(())
}

fn cmd_cast_host(args: &[String]) -> Result<()> {
    let q = opt(args, "--quality")
        .map(quality_from)
        .unwrap_or(QualityPreset::High);
    let no_pin = flag(args, "--no-pin");
    let seconds: u64 = opt(args, "--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let cfg = HostConfig {
        name: rustynote_platform::hostname(),
        need_pin: !no_pin,
        quality: q.profile(),
        caps: Capabilities::lan_default(),
        ..HostConfig::default()
    };
    let host = CastHost::start(cfg).context("启动接收端失败")?;
    println!("接收端已启动");
    println!("  设备名   {}", rustynote_platform::hostname());
    println!(
        "  本机 IP  {}",
        rustynote_platform::local_ipv4_list()
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("  信令端口 {}", rustynote_foundation::DEFAULT_SIGNAL_PORT);
    if !no_pin {
        println!("  配对码   {}", host.pin());
    }
    println!("等待设备连接……（Ctrl+C 退出）");

    let rx = host.events();
    let t0 = Instant::now();
    let mut last_state = String::new();
    loop {
        if seconds > 0 && t0.elapsed() >= Duration::from_secs(seconds) {
            println!("到达 --seconds 上限，退出");
            break;
        }
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(500)) {
            match ev {
                CastEvent::DeviceFound(d) | CastEvent::DeviceUpdated(d) => {
                    println!(
                        "发现设备 {} ({}) @ {}:{}",
                        d.name, d.device_id, d.addr, d.port
                    );
                }
                CastEvent::DeviceLost(id) => println!("设备离线 {id}"),
                CastEvent::Connected {
                    device, quality, ..
                } => {
                    println!(
                        "已连接 {}，档位 {}",
                        device.name,
                        quality_label(quality.preset)
                    );
                }
                CastEvent::StateChanged(s) => {
                    let n = s.label_zh().to_string();
                    if n != last_state {
                        println!("状态：{n}");
                        last_state = n;
                    }
                }
                CastEvent::Frame(f) => {
                    println!(
                        "  收到帧 {}x{} keyframe={} ts={}ms",
                        f.width, f.height, f.keyframe, f.ts_ms
                    );
                }
                CastEvent::Stats(s) => {
                    println!(
                        "  统计 延迟≈{}ms 抓屏{}µs 编码{}µs 已发 {} 帧 / {} 字节",
                        s.latency_ms_est,
                        s.capture_us_avg,
                        s.encode_us_avg,
                        s.frames_sent,
                        s.bytes_sent
                    );
                }
                CastEvent::RemoteInput(i) => println!("  收到反向输入 {i:?}"),
                CastEvent::Error(e) => eprintln!("  错误：{e}"),
                CastEvent::Stopped { by_remote } => {
                    println!("会话结束（by_remote={by_remote}）");
                    break;
                }
            }
        }
    }
    Ok(())
}

fn quality_label(q: QualityPreset) -> &'static str {
    q.label_zh()
}

fn cmd_cast_client(args: &[String]) -> Result<()> {
    // 设备 ID 可以是一个短前缀，也可以是 --first（连第一台发现的设备）
    let mut device_id: Option<&str> = None;
    for a in args {
        if !a.starts_with("--") || a == "--first" {
            device_id = Some(a.as_str());
            break;
        }
    }
    let pin = opt(args, "--pin").unwrap_or("");
    let q = opt(args, "--quality")
        .map(quality_from)
        .unwrap_or(QualityPreset::High);
    let seconds: u64 = opt(args, "--seconds")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let client = CastClient::new(ClientConfig {
        name: rustynote_platform::hostname(),
        ..ClientConfig::default()
    })
    .context("初始化发送端失败")?;

    // 目标有两种来路：`--host <ip>` 直连，或走设备发现。
    // 直连那条**完全不启动发现**——教室 WiFi 常把多播/广播关掉，那时只有直连能救；
    // 信令与媒体端口是协议固定的，所以直连只要一个地址。
    let target = if let Some(h) = opt(args, "--host") {
        let ip: std::net::IpAddr = h.parse().with_context(|| format!("--host 地址无效：{h}"))?;
        println!("直连 {ip}（跳过设备发现，不依赖多播/广播）");
        // 造一个等价于「发现结果」的设备：端口与协议版本都是常量
        rustynote_cast::DeviceInfo {
            device_id: format!("manual:{ip}"),
            name: format!("直连 {ip}"),
            addr: ip,
            port: rustynote_foundation::DEFAULT_SIGNAL_PORT,
            media_port: rustynote_foundation::DEFAULT_MEDIA_PORT,
            protocol: rustynote_foundation::PROTOCOL_VERSION,
            version: String::new(),
            caps: rustynote_foundation::Capabilities::lan_default(),
            need_pin: true,
            busy: false,
            network: "manual".into(),
            last_seen_ms: 0,
        }
    } else {
        let Some(device_id) = device_id else {
            bail!(
                "用法：rnote cast-client <设备ID|--first|--host IP> [--pin 1234] [--quality 档] [--seconds N]\n\
                 先用 `rnote cast-host` 在另一台设备上启动接收端，本机会自动发现它；\n\
                 发现不可用（多播被禁）时用 `--host <对方IP>` 直连。"
            )
        };
        client.start_discovery().context("启动发现失败")?;
        println!("正在搜索设备（3 秒）……");
        std::thread::sleep(Duration::from_secs(3));

        let devices = client.devices();
        println!("发现 {} 台设备：", devices.len());
        for d in &devices {
            println!(
                "  {:<28} id={} @ {}:{}",
                d.name, d.device_id, d.addr, d.port
            );
        }
        // `--first` 直接连第一台（同机两进程回环测试、或懒得抄 ID 时用）
        let found = if device_id == "--first" || device_id == "@first" {
            devices.first().cloned()
        } else {
            devices
                .iter()
                .find(|d| d.device_id.starts_with(device_id))
                .cloned()
        };
        let Some(t) = found else {
            bail!(
                "没找到匹配 `{device_id}` 的设备（可用 --first 连接第一台，或用 --host <IP> 直连）"
            );
        };
        t
    };
    println!("连接到 {} …", target.name);
    client.connect(&target, pin).context("握手失败")?;

    let req = rustynote_foundation::QualityRequest {
        preset: q,
        viewport: None,
        prefer: None,
    };
    // `--source test` 用合成测试图，能在没有桌面会话的机器上验证整条媒体链路
    let source = if flag(args, "--source-test") || opt(args, "--source") == Some("test") {
        println!("使用合成测试图作为抓屏源（无需桌面会话）");
        CaptureSource::TestPattern {
            width: 1280,
            height: 720,
            tick: 0,
        }
    } else {
        CaptureSource::PrimaryDisplay
    };
    client
        .start_mirror(source, req)
        .context("开始投屏失败（可能是没有桌面会话，导致抓屏不可用）")?;
    println!("已开始投屏，档位 {}", quality_label(q));

    let rx = client.events();
    let t0 = Instant::now();
    loop {
        if seconds > 0 && t0.elapsed() >= Duration::from_secs(seconds) {
            println!("到达 --seconds 上限，退出");
            break;
        }
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(CastEvent::Stats(s)) => {
                println!(
                    "延迟≈{}ms 抓屏{}µs 编码{}µs 已发 {} 帧 / {} 字节",
                    s.latency_ms_est,
                    s.capture_us_avg,
                    s.encode_us_avg,
                    s.frames_sent,
                    s.bytes_sent
                );
            }
            Ok(CastEvent::Error(e)) => eprintln!("错误：{e}"),
            Ok(CastEvent::Stopped { .. }) => {
                println!("会话结束");
                break;
            }
            Ok(_) => {}
            Err(_) => {}
        }
    }
    client.request_keyframe();
    Ok(())
}

fn cmd_hotspot(args: &[String]) -> Result<()> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("status");
    match sub {
        "status" => {
            println!(
                "热点可用：{}",
                if HotspotController::available() {
                    "是"
                } else {
                    "否"
                }
            );
            match HotspotController::current() {
                Some(h) => println!("当前：{} active={} ip={:?}", h.ssid, h.active, h.ip),
                None => println!("当前：未开启"),
            }
            Ok(())
        }
        "on" => {
            let ssid = opt(args, "--ssid")
                .unwrap_or("RustyNote-Hotspot")
                .to_string();
            let pass = opt(args, "--pass").unwrap_or("rustynote").to_string();
            let info = HotspotController::enable(&ssid, &pass).context("开启热点失败")?;
            println!(
                "热点已开启：{} 密码 {} ip={:?}",
                info.ssid, info.password, info.ip
            );
            Ok(())
        }
        "off" => {
            HotspotController::disable().context("关闭热点失败")?;
            println!("热点已关闭");
            Ok(())
        }
        other => bail!("未知热点子命令 `{other}`，可用：on | off | status"),
    }
}
