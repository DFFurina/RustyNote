//! RustyNote 主程序：窗口、事件循环、GPU 画布、egui 界面。
//!
//! 渲染流程（每帧两趟）：
//! 1. **画布趟**：把当前页与叠加层直接画进 surface 纹理的「画布区域」（`area_px` 子矩形）；
//! 2. **界面趟**：egui 以 `LoadOp::Load` 叠在上面画工具栏 / 页面栏 / 投屏面板。
//!
//! 这么做的原因：画布与界面共用一个 surface，不需要中间纹理与额外合成，
//! 也没有「界面盖住画布」的层级问题；DPI 换算只发生在计算 `area_px` 的那一处。
//!
//! 录制时额外走一趟离屏渲染并 `copy_texture_to_buffer` 读回像素——因为 surface
//! 纹理通常不可作为拷贝源。这一路径只在录制开启时启用。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cast_bridge;
mod config;
mod core;
mod input;
mod mp4;
mod recorder;
mod thumbs;
mod tools;
mod view;

use crate::config::Config;
use crate::core::{AppCmd, AppCore};
use crate::input::{InputEvent, Key, Mods};
use rustynote_foundation::Point;
use rustynote_render::AssetProvider as _;
use rustynote_ui::UiAction;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WinitKey, NamedKey};
use winit::window::{Window, WindowId};

/// 探测一个希沃课件（`.enbx` / `.enb`）的容器结构。返回进程退出码。
///
/// 只读容器、**不解析内容**。已经确定的部分见 `rustynote_scene::enbx` 的模块注释；
/// 这一条命令的用处是让老师能直接看到手上的课件里到底有什么，
/// 也是将来真做导入时的第一步。
fn probe_enbx(path: &std::path::Path) -> i32 {
    match rustynote_scene::enbx::probe(path) {
        Ok(r) => {
            println!("[enbx] file={}", path.display());
            println!("[enbx] opc={} has_xml={}", r.is_opc, r.has_xml);
            println!("[enbx] {}", r.summary());
            for e in r.entries.iter().take(40) {
                let size = if e.kind == rustynote_scene::enbx::EntryKind::Directory {
                    "-".to_string()
                } else {
                    e.uncompressed.to_string()
                };
                println!("  {:>10}  {:?}  {}", size, e.kind, e.name);
            }
            if r.entries.len() > 40 {
                println!("  …（另有 {} 项）", r.entries.len() - 40);
            }
            // 关系表是 OPC 的骨架，也是元数据里两个必需字段（Id/Target）的宿主——
            // 所以「导入该从读关系表起步」。这里先把它读出来给人看。
            match rustynote_scene::enbx::read_relationships(path) {
                Ok(all) if !all.is_empty() => {
                    println!("[enbx] 关系表 {} 份：", all.len());
                    for (src, rels) in all {
                        println!("  {src}");
                        for rel in rels {
                            println!("    {}  {:14}  {}", rel.id, rel.short_type(), rel.target);
                        }
                    }
                }
                Ok(_) => println!("[enbx] 没有关系表"),
                Err(e) => println!("[enbx] 关系表读取失败：{e}"),
            }
            0
        }
        Err(e) => {
            println!("[enbx] 打不开：{e}");
            1
        }
    }
}

/// 交互基准：压模型层与序列化，回答「进门之后做事快不快」。返回进程退出码。
///
/// `--bench-startup` 只回答「能不能快速进门」。目标是「使用流畅」，而这一半
/// 一直没测过——所以这里把常见的重活各压一遍，打印一行机器可解析的数：
///
/// ```text
/// [bench] shape_ms=.. table_ms=.. mindmap_ms=.. undo_ms=.. redo_ms=.. png_ms=.. pdf_ms=.. save_ms=.. load_ms=..
/// ```
///
/// 不建窗口：要测的是模型与序列化，而渲染那半有 GPU、另有 GUI 自测覆盖。
/// 取 `rounds` 次的**平均**，避免被单次抖动带偏。
fn bench_interaction(rounds: u32) -> i32 {
    use rustynote_foundation::{Rgba, ShapeKind};
    use rustynote_scene::scene::Scene;

    let rounds = rounds.clamp(1, 200);
    let mut scene = Scene::new();

    // 单位一律毫秒：`as_secs_f64() * 1000.0` 得到的**本来就是毫秒**，
    // 我第一版把标签写成 `_us`，读起来差一千倍。名字里带 ms 是为了不再犯。
    fn per(total: std::time::Duration, rounds: u32) -> f64 {
        total.as_secs_f64() * 1000.0 / rounds.max(1) as f64
    }
    // 一次性操作（表格、思维导图、导出…）**不该除次数**——那会得出
    // 「整张 4x6 表格 0 毫秒」这种笑话。
    fn once(total: std::time::Duration) -> f64 {
        total.as_secs_f64() * 1000.0
    }

    // 1) 建形状（`add_shape` 每次都会记一条历史，所以这同时压了历史模块）
    let t = std::time::Instant::now();
    for i in 0..rounds {
        let x = (i % 20) as f32 * 30.0;
        scene.add_shape(
            ShapeKind::Rect,
            rustynote_foundation::Rect::new(x, 0.0, 24.0, 24.0),
            Rgba::BLACK,
            2.0,
            None,
        );
    }
    let shape_ms = per(t.elapsed(), rounds);

    // 2) 表格（一次 with_page_change 里塞 rows*cols 个格子）
    let t = std::time::Instant::now();
    scene.insert_table(
        rustynote_foundation::Rect::new(0.0, 200.0, 600.0, 400.0),
        4,
        6,
        Rgba::BLACK,
        1.0,
    );
    let table_ms = once(t.elapsed());

    // 3) 思维导图（RoundRect 节点 + 连接线）
    let t = std::time::Instant::now();
    scene.insert_mindmap(
        rustynote_foundation::Point::new(700.0, 300.0),
        4,
        Rgba::BLACK,
        Some(Rgba::WHITE),
    );
    let mindmap_ms = once(t.elapsed());

    // 4) 撤销 / 重做（每次都是整条历史的头部操作）
    let t = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = scene.undo();
    }
    let undo_ms = per(t.elapsed(), rounds);
    let t = std::time::Instant::now();
    for _ in 0..rounds {
        let _ = scene.redo();
    }
    let redo_ms = per(t.elapsed(), rounds);

    // 5) 导出（PNG / PDF）与存盘、读回
    let dir = std::env::temp_dir().join(format!("rn_bench_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let opts = rustynote_scene::ExportOptions::default();

    let t = std::time::Instant::now();
    let png = rustynote_scene::export_png(&scene, 0, &opts);
    let png_ms = t.elapsed().as_secs_f64() * 1000.0;
    let png_kb = png.as_ref().map(|b| b.len() / 1024).unwrap_or(0);

    let t = std::time::Instant::now();
    let pdf = rustynote_scene::export_pdf(&scene, &opts, 85, 96.0);
    let pdf_ms = t.elapsed().as_secs_f64() * 1000.0;

    let deck = dir.join("bench.rnote");
    let t = std::time::Instant::now();
    let saved = rustynote_scene::rnote_file::save(&scene, &deck);
    let save_ms = t.elapsed().as_secs_f64() * 1000.0;
    let file_kb = std::fs::metadata(&deck)
        .map(|m| m.len() / 1024)
        .unwrap_or(0);

    let t = std::time::Instant::now();
    let loaded = rustynote_scene::rnote_file::load(&deck, None);
    let load_ms = t.elapsed().as_secs_f64() * 1000.0;

    println!(
        "[bench] rounds={rounds} shape_ms={shape_ms:.4} table_ms={table_ms:.3} \
         mindmap_ms={mindmap_ms:.3} undo_ms={undo_ms:.4} redo_ms={redo_ms:.4} \
         png_ms={png_ms:.2}({png_kb}KB) pdf_ms={pdf_ms:.2} save_ms={save_ms:.2}({file_kb}KB) \
         load_ms={load_ms:.2}"
    );
    let ok = png.is_ok() && pdf.is_ok() && saved.is_ok() && loaded.is_ok();
    if !ok {
        println!(
            "[bench] 有步骤失败：png={:?} pdf={:?} save={:?} load={:?}",
            png.err(),
            pdf.err(),
            saved.err(),
            loaded.err().map(|e| e.to_string())
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    if ok {
        0
    } else {
        1
    }
}

/// 录制自测：录一段合成动画并写成 mp4。返回进程退出码。
///
/// 不建窗口，因为它要能在**没有桌面会话**的环境里跑（CI 的容器），而且它要验的
/// 就是 `Recorder` 本身。真正的价值在于：CI 拿到产物后可以用 **ffprobe** 这种
/// 独立工具去判「是不是合法 mp4」——单元测试只能查自己写的字节。
fn record_selftest(dir: &std::path::Path) -> i32 {
    let mut r = crate::recorder::Recorder::new();
    if let Err(e) = r.start(dir.to_path_buf()) {
        println!("[record] 启动失败：{e}");
        return 1;
    }
    let (w, h) = (320u32, 240u32);
    // 造一段**有运动**的动画：编码器对整帧不变的画面会跳过，得有真实变化。
    for i in 0..12u32 {
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let k = ((y * w + x) * 4) as usize;
                let bar = (x + i * 12) % w < 40;
                px[k] = if bar { 240 } else { 40 };
                px[k + 1] = (y % 256) as u8;
                px[k + 2] = (x % 256) as u8;
                px[k + 3] = 255;
            }
        }
        r.push_frame(w, h, &px);
        std::thread::sleep(std::time::Duration::from_millis(110));
    }
    let stopped = r.stop();
    let errs = r.errors();
    if stopped.is_none() {
        println!("[record] 录制未启动");
        return 1;
    }
    match r.output_path() {
        Some(p) if p.exists() => {
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            println!("[record] ok path={} bytes={size}", p.display());
            0
        }
        _ => {
            println!("[record] 没有产出文件：{errs:?}");
            1
        }
    }
}

fn main() {
    // 进程起点。必须放在**最前面**：`App.startup_at` 是 App 构造时才取的，
    // 它之后才有意义（缩略图限速把它当时间基准），但它**不包含**配置读取、
    // Scene 构造、EventLoop 创建这一段。启动耗时要从这里算起。
    let process_start = std::time::Instant::now();
    {
        // 日志级别：RUSTYNOTE_LOG 优先，其次标准的 RUST_LOG，默认 warn。
        // 启动耗时这类关键指标走 info，排障时用 RUSTYNOTE_LOG=info 打开。
        let filter = std::env::var("RUSTYNOTE_LOG")
            .or_else(|_| std::env::var("RUST_LOG"))
            .unwrap_or_else(|_| "warn".to_string());
        let mut b = env_logger::Builder::new();
        b.parse_filters(&filter);
        b.format_timestamp_millis();
        let _ = b.try_init();
    }
    log::info!("RustyNote v{}", rustynote_foundation::VERSION);

    // ---- 命令行
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut open_file: Option<std::path::PathBuf> = None;
    let mut smoke_dir: Option<std::path::PathBuf> = None;
    let mut bench_startup = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--open" | "-o" if i + 1 < args.len() => {
                open_file = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 1;
            }
            // GUI 自测：构造真实输入事件跑完整链路，结算后自动退出。
            // 给 CI 用（配 xvfb），不需要人看界面。
            "--smoke" => {
                let dir = args
                    .get(i + 1)
                    .filter(|s| !s.starts_with("--"))
                    .map(std::path::PathBuf::from);
                if dir.is_some() {
                    i += 1;
                }
                smoke_dir = Some(dir.unwrap_or_else(|| std::path::PathBuf::from("smoke-out")));
            }
            // 启动耗时基准：读完首帧耗时打一行机器可解析的 `[startup] first_frame_ms=N`
            // 就退出。目标里「启动迅速」是硬要求，这个数就是它的证据。
            "--bench-startup" => {
                bench_startup = true;
            }
            // 交互基准：压模型层与序列化。`--bench-startup` 只回答「进门快不快」，
            // 这里回答「进门之后做事快不快」——目标里「使用流畅」的后一半。
            "--bench-interaction" => {
                let rounds = args
                    .get(i + 1)
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(30);
                std::process::exit(bench_interaction(rounds));
            }
            // 录制自测：不建窗口，直接录一段合成动画写成 mp4 后退出。
            // 存在的理由是让 CI 能用 **ffprobe** 这种独立工具去判「产出的是不是
            // 合法 mp4」——单元测试只能查自己写的字节。
            "--record-selftest" => {
                // 不吃下一个参数就能走：目录可选，缺省 record-out。
                let dir = args
                    .get(i + 1)
                    .filter(|s| !s.starts_with("--"))
                    .map(std::path::PathBuf::from);
                let dir = dir.unwrap_or_else(|| std::path::PathBuf::from("record-out"));
                let code = record_selftest(&dir);
                std::process::exit(code);
            }
            // 探测希沃课件容器：只读结构、不解析内容，让老师能看见课件里有什么。
            "--probe-enbx" => {
                let Some(p) = args.get(i + 1).map(std::path::PathBuf::from) else {
                    println!("用法：rustynote --probe-enbx <课件.enbx>");
                    std::process::exit(2);
                };
                std::process::exit(probe_enbx(&p));
            }
            // 从希沃课件里解出图片素材。内容 XML 的 schema 还没吃透，但图片是
            // 自解释的——让老师至少能把课件里的素材拿出来用。
            "--extract-enbx" => {
                let (Some(src), Some(dst)) = (
                    args.get(i + 1).map(std::path::PathBuf::from),
                    args.get(i + 2).map(std::path::PathBuf::from),
                ) else {
                    println!("用法：rustynote --extract-enbx <课件.enbx> <输出目录>");
                    std::process::exit(2);
                };
                match rustynote_scene::enbx::extract_assets(&src, &dst) {
                    Ok((n, bytes)) => {
                        println!(
                            "[enbx] 解出 {n} 个图片（{} KB）→ {}",
                            bytes / 1024,
                            dst.display()
                        );
                        std::process::exit(0);
                    }
                    Err(e) => {
                        println!("[enbx] 解不出来：{e}");
                        std::process::exit(1);
                    }
                }
            }
            "--cast-host" => {
                println!("无界面投屏接收请使用命令行工具：rnote cast-host");
                return;
            }
            "--help" | "-h" => {
                println!("RustyNote v{}", rustynote_foundation::VERSION);
                println!(
                    "用法: rustynote [--open <文件.rnote|图片>] [--smoke [输出目录]] [--help]"
                );
                return;
            }
            other => {
                let p = std::path::PathBuf::from(other);
                if p.exists() {
                    open_file = Some(p);
                }
            }
        }
        i += 1;
    }

    // ---- 配置与初始文档
    let mut cfg = Config::load();
    cfg.prune_recent();
    let scene = match &open_file {
        Some(p)
            if p.extension()
                .map(|e| e.eq_ignore_ascii_case("rnote"))
                .unwrap_or(false) =>
        {
            rustynote_scene::load_deck(p, Some(&core::thumb_cache_dir())).unwrap_or_else(|e| {
                log::error!("打开 {p:?} 失败：{e}");
                rustynote_scene::Scene::new()
            })
        }
        _ => rustynote_scene::Scene::new(),
    };

    let mut ui = rustynote_ui::UiState::new(cfg.lang, cfg.dark);
    // 开机自启的真相源是**系统状态**（注册表 / LaunchAgent），不是配置。
    // 启动时同步一次即可：之后用户在设置里改，`UiState` 自己会更新本地值。
    // （不每帧读——那是查注册表/文件，没必要。）
    ui.set_start_on_boot(rustynote_platform::autostart_enabled());
    // 自测模式下固定窗口尺寸：CI 的 xvfb 上全屏行为不一定可靠，
    // 而且固定尺寸让画布区域可预期。
    if smoke_dir.is_some() {
        cfg.window = Some((1280.0, 800.0));
    }
    let core = AppCore::new(cfg, scene);
    let event_loop = match EventLoop::new() {
        Ok(e) => e,
        Err(e) => {
            log::error!("创建事件循环失败：{e}");
            return;
        }
    };
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut app = App {
        core,
        ui,
        window: None,
        gpu: None,
        canvas: None,
        egui_ctx: egui::Context::default(),
        egui_state: None,
        egui_renderer: None,
        cursor: Point::ZERO,
        mods: Mods::none(),
        pending_ui_actions: Vec::new(),
        pending_open: open_file,
        startup_at: std::time::Instant::now(),
        first_frame_logged: false,
        bench_startup,
        process_start,
        last_frame: std::time::Instant::now(),
        fps: FpsMeter::default(),
        thumb_handles: Vec::new(),
        smoke: smoke_dir.map(Smoke::new),
    };
    if let Err(e) = event_loop.run_app(&mut app) {
        log::error!("事件循环异常退出：{e}");
    }
}

/// GPU 资源。
struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    format: wgpu::TextureFormat,
    renderer: rustynote_render::Renderer,
}

/// 录制用的离屏画布。
struct Offscreen {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    buffer: wgpu::Buffer,
    padded_row: u32,
}

#[derive(Default)]
struct FpsMeter {
    frames: u32,
    last_ms: u128,
    fps: f32,
}

impl FpsMeter {
    fn tick(&mut self, now: std::time::Instant) -> bool {
        self.frames += 1;
        let ms = now.elapsed().as_millis();
        if ms.saturating_sub(self.last_ms) >= 1000 {
            let span = (ms - self.last_ms) as f32 / 1000.0;
            self.fps = self.frames as f32 / span.max(0.001);
            self.frames = 0;
            self.last_ms = ms;
            true
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// GUI 自测（`--smoke`）
//
// 为什么需要它：GUI 的「输入 → 落笔 → 渲染 → 导出」这条链路在无桌面会话里
// 没法用肉眼验，而它恰恰是最容易出问题的地方（例如同一个 bug 会让所有画布工具
// 一起失效）。这里构造**真实 `WindowEvent`**，走的是与真人操作完全相同的代码路径
// （含 winit → InputEvent 的转换、core 的画布命中判定），最后按统计量结算，
// 任一断言失败即退出码 1。CI 上配 xvfb 跑。
// ---------------------------------------------------------------------------

/// 自测整体超时（秒）。CI 上软件渲染可能偏慢，给足余量，
/// 但必须有上限——否则一个环节卡住会把 workflow 挂到超时。
const SMOKE_TIMEOUT_SECS: u64 = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SmokeStage {
    /// 等第一帧出来，好拿到画布区域
    Wait,
    /// 逐条执行脚本（跑完即结算）
    Feed,
}

/// 脚本里的一步。
enum SmokeOp {
    Ev(WindowEvent),
    Actions(Vec<UiAction>),
    PasteText(String),
    Snapshot(&'static str),
}

struct Smoke {
    out_dir: std::path::PathBuf,
    stage: SmokeStage,
    ops: Vec<Option<SmokeOp>>,
    idx: usize,
    before_pages: usize,
    before_elements: usize,
    snap: Vec<(&'static str, usize, usize)>,
    lines: Vec<String>,
    failed: u32,
    /// 起始时刻，用于超时兜底
    start_at: std::time::Instant,
}

impl Smoke {
    fn new(out_dir: std::path::PathBuf) -> Self {
        Self {
            out_dir,
            stage: SmokeStage::Wait,
            ops: Vec::new(),
            idx: 0,
            before_pages: 0,
            before_elements: 0,
            snap: Vec::new(),
            lines: Vec::new(),
            failed: 0,
            start_at: std::time::Instant::now(),
        }
    }

    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if !ok {
            self.failed += 1;
        }
        let line = format!(
            "[{}] {} — {}",
            if ok { "PASS" } else { "FAIL" },
            name,
            detail
        );
        println!("smoke {line}");
        log::info!("smoke {line}");
        self.lines.push(line);
    }
}

/// 生成自测脚本。画布坐标是逻辑点，事件里要换回物理像素。
fn build_smoke_ops(scale: f64, area: rustynote_ui::CanvasLayout) -> Vec<Option<SmokeOp>> {
    use rustynote_foundation::{ShapeKind, Tool};
    use winit::dpi::PhysicalPosition;
    use winit::event::DeviceId;

    let sf = scale as f32;
    let to_phys = |x: f32, y: f32| PhysicalPosition::new((x * sf) as f64, (y * sf) as f64);
    let cx = area.x + area.w * 0.26;
    let cy = area.y + area.h * 0.30;

    let mut ops: Vec<Option<SmokeOp>> = Vec::new();
    let mv = |ops: &mut Vec<Option<SmokeOp>>, x: f32, y: f32| {
        ops.push(Some(SmokeOp::Ev(WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: to_phys(x, y),
        })));
    };
    let down = |ops: &mut Vec<Option<SmokeOp>>| {
        ops.push(Some(SmokeOp::Ev(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button: MouseButton::Left,
        })));
    };
    let up = |ops: &mut Vec<Option<SmokeOp>>| {
        ops.push(Some(SmokeOp::Ev(WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Left,
        })));
    };

    // 1) 直接画一笔（默认工具就是笔）——这一步失败说明「画笔用不了」
    mv(&mut ops, cx, cy);
    down(&mut ops);
    for i in 1..=24 {
        let t = i as f32 / 24.0;
        mv(
            &mut ops,
            cx + t * area.w * 0.32,
            cy + (t * std::f32::consts::TAU).sin() * (area.h * 0.10),
        );
    }
    up(&mut ops);
    ops.push(Some(SmokeOp::Snapshot("笔画")));

    // 2) 切矩形工具再拖一次 —— 验证「画布内的事件没被 UI 吃掉」
    ops.push(Some(SmokeOp::Actions(vec![
        UiAction::SetTool(Tool::Shape),
        UiAction::SetShape(ShapeKind::Rect),
    ])));
    let rx = cx + area.w * 0.10;
    let ry = cy + area.h * 0.34;
    mv(&mut ops, rx, ry);
    down(&mut ops);
    for i in 1..=10 {
        let t = i as f32 / 10.0;
        mv(&mut ops, rx + t * area.w * 0.18, ry + t * area.h * 0.14);
    }
    up(&mut ops);
    ops.push(Some(SmokeOp::Snapshot("矩形")));

    // 3) 文字：点一下落字框，再贴一段文本进去
    ops.push(Some(SmokeOp::Actions(vec![UiAction::SetTool(Tool::Text)])));
    let tx = cx + area.w * 0.06;
    let ty = cy + area.h * 0.62;
    mv(&mut ops, tx, ty);
    down(&mut ops);
    up(&mut ops);
    ops.push(Some(SmokeOp::PasteText("RustyNote 自测文字".into())));
    // 必须切走工具：文字是「输入中」状态，只有结束会话才会提交成元素
    // （core::cancel_session 里对新建文字调 add_text）。少了这一步，
    // 文字一直挂在会话里，看起来就像「文字工具没反应」。
    ops.push(Some(SmokeOp::Actions(vec![UiAction::SetTool(
        Tool::Select,
    )])));
    ops.push(Some(SmokeOp::Snapshot("文字")));

    // 4) 撤销一步、再重做回来
    ops.push(Some(SmokeOp::Actions(vec![UiAction::Undo])));
    ops.push(Some(SmokeOp::Snapshot("撤销后")));
    ops.push(Some(SmokeOp::Actions(vec![UiAction::Redo])));
    ops.push(Some(SmokeOp::Snapshot("重做后")));

    // 5) 加一页
    ops.push(Some(SmokeOp::Actions(vec![UiAction::AddPage])));

    // 6) 回到第一页，确认翻页可用
    ops.push(Some(SmokeOp::Actions(vec![UiAction::GotoPage(0)])));

    // 7) 插入表格：验证顶栏新加的插入项走完整动作链路后元素真的落纸
    ops.push(Some(SmokeOp::Actions(vec![UiAction::InsertTable(3, 3)])));
    ops.push(Some(SmokeOp::Snapshot("表格")));

    // 8) 插入思维导图：同一条链路，第二个插入项
    ops.push(Some(SmokeOp::Actions(vec![UiAction::InsertMindMap(3)])));
    ops.push(Some(SmokeOp::Snapshot("导图")));

    ops
}

struct App {
    core: AppCore,
    ui: rustynote_ui::UiState,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    canvas: Option<Offscreen>,
    egui_ctx: egui::Context,
    egui_state: Option<egui_winit::State>,
    egui_renderer: Option<egui_wgpu::Renderer>,
    cursor: Point,
    mods: Mods,
    pending_ui_actions: Vec<UiAction>,
    pending_open: Option<std::path::PathBuf>,
    startup_at: std::time::Instant,
    first_frame_logged: bool,
    last_frame: std::time::Instant,
    fps: FpsMeter,
    thumb_handles: Vec<egui::TextureHandle>,
    /// `--smoke` 自测脚本；为 None 时是正常交互模式。
    smoke: Option<Smoke>,
    /// `--bench-startup`：首帧上屏后打印耗时并退出。
    bench_startup: bool,
    /// **进程**起点（main 第一行）。与 `startup_at` 不同：后者是 App 构造时取的，
    /// 用作缩略图限速的时间基准，不含配置读取/Scene 构造/EventLoop 创建那一段。
    process_start: std::time::Instant,
}

impl App {
    fn init_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("RustyNote")
            .with_min_inner_size(winit::dpi::LogicalSize::new(960.0, 600.0));
        // 默认无边框全屏启动（原软件启动就是满屏，教室里不用再点一次最大化）。
        // 用 Borderless 而不是 Exclusive：能 Alt+Tab 切出去、能 F11 退回窗口，
        // 独占全屏会锁住显示模式切换。
        // 若配置里存过窗口尺寸，说明用户上次主动窗口化了，就按那个尺寸开。
        attrs = match self.core.cfg.window {
            Some((w, h)) => attrs.with_inner_size(winit::dpi::LogicalSize::new(w, h)),
            None => attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None))),
        };
        // macOS 保留系统装饰（红绿灯无法自绘）；其它平台自绘标题栏
        #[cfg(target_os = "macos")]
        {
            attrs = attrs.with_decorations(true);
        }
        #[cfg(not(target_os = "macos"))]
        {
            attrs = attrs.with_decorations(false);
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                log::error!("创建窗口失败：{e}");
                event_loop.exit();
                return;
            }
        };

        let backends = if cfg!(target_os = "windows") {
            wgpu::Backends::DX12 | wgpu::Backends::VULKAN
        } else if cfg!(target_os = "macos") {
            wgpu::Backends::METAL
        } else {
            wgpu::Backends::VULKAN | wgpu::Backends::GL
        };
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let surface = match instance.create_surface(window.clone()) {
            Ok(s) => s,
            Err(e) => {
                log::error!("创建 surface 失败：{e}");
                event_loop.exit();
                return;
            }
        };
        let adapter = match block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        })) {
            Ok(a) => a,
            Err(e) => {
                log::error!("没有可用 GPU 适配器：{e}");
                event_loop.exit();
                return;
            }
        };
        log::info!("使用适配器：{}", adapter.get_info().name);
        let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        let (device, queue) = match block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rustynote"),
            required_features: wgpu::Features::empty(),
            required_limits: limits,
            ..Default::default()
        })) {
            Ok(dq) => dq,
            Err(e) => {
                log::error!("创建 GPU 设备失败：{e}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        // 选**非 sRGB** 表面格式：egui 自己按 sRGB 处理颜色，用 sRGB 表面会被
        // 驱动再做一次线性→sRGB 转换，导致界面偏亮并在启动时打一条警告。
        // 画布与本 crates 内的渲染器都用同一格式，两侧一致。
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .or_else(|| caps.formats.iter().copied().find(|f| !f.is_srgb()))
            .unwrap_or(caps.formats[0]);
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let renderer = match rustynote_render::Renderer::new(&device, &queue, format, 1) {
            Ok(r) => r,
            Err(e) => {
                log::error!("初始化渲染器失败：{e}");
                event_loop.exit();
                return;
            }
        };

        let egui_ctx = self.egui_ctx.clone();
        let egui_state = egui_winit::State::new(
            egui_ctx,
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let egui_renderer = egui_wgpu::Renderer::new(
            &device,
            format,
            egui_wgpu::RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                ..Default::default()
            },
        );

        self.gpu = Some(Gpu {
            device,
            queue,
            surface,
            config,
            format,
            renderer,
        });
        self.egui_state = Some(egui_state);
        self.egui_renderer = Some(egui_renderer);
        self.window = Some(window.clone());

        // 把主机信息与数据目录喂给界面（配对码区与设置窗要显示）
        let host = rustynote_platform::hostname();
        let ip = rustynote_platform::default_route_ip()
            .map(|i| i.to_string())
            .or_else(|| {
                rustynote_platform::local_ipv4_list()
                    .first()
                    .map(|i| i.to_string())
            });
        self.ui
            .set_host_info(Some(host), ip, rustynote_foundation::DEFAULT_SIGNAL_PORT);
        self.ui.set_data_dir(Some(
            rustynote_platform::data_dir().to_string_lossy().to_string(),
        ));
        self.ui.set_lang(self.core.cfg.lang);
        self.ui.set_dark(self.core.cfg.dark);

        // 打开命令行文件 / 恢复上次
        let to_open = self.pending_open.take().or_else(|| {
            if self.core.cfg.restore_last {
                self.core.cfg.recent.first().cloned()
            } else {
                None
            }
        });
        if let Some(p) = to_open {
            let cmds = self.core.handle_opened(p);
            self.run_cmds(cmds);
        }
        window.request_redraw();
        log::info!("窗口与 GPU 就绪，用时 {:?}", self.startup_at.elapsed());
    }

    /// 一帧。
    fn redraw(&mut self) {
        if self.gpu.is_none() || self.window.is_none() {
            return;
        }
        // 把 GPU/离屏资源取出为局部变量，避免与 self.core / self.ui 的借用冲突
        let mut gpu = match self.gpu.take() {
            Some(g) => g,
            None => return,
        };
        let mut offscreen = self.canvas.take();
        let window = self.window.clone().unwrap();

        let now = std::time::Instant::now();
        let dt_ms = now.duration_since(self.last_frame).as_millis().min(200) as u64;
        self.last_frame = now;

        // ---- 时间驱动
        let cmds = self.core.tick(dt_ms);
        self.run_cmds(cmds);
        self.core.recorder.tick();
        if self.fps.tick(now) {
            log::debug!("fps={:.1}", self.fps.fps);
        }
        self.pump_thumbnails();

        // ---- egui 输入
        let raw_input = match self.egui_state.as_mut() {
            Some(s) => s.take_egui_input(&window),
            None => {
                self.gpu = Some(gpu);
                self.canvas = offscreen;
                return;
            }
        };
        let pp = window.scale_factor() as f32;
        let status = self.core.status();
        let snapshot = self.core.cast_snapshot().clone();
        let devices = self.core.cast.devices();
        let recorder_state = self.core.recorder_state();
        let ui_ctx = build_ui_ctx(&self.core, &status, &snapshot, &devices, recorder_state);

        let ctx = self.egui_ctx.clone();
        let ui_state = &mut self.ui;
        let pending: &mut Vec<UiAction> = &mut self.pending_ui_actions;
        let mut wants_drag = false;
        let full_output = ctx.run(raw_input, |ctx| {
            let out = ui_state.show(ctx, &ui_ctx);
            pending.extend(out.actions);
            wants_drag = out.wants_drag;
        });
        if wants_drag {
            let _ = window.drag_window();
        }
        let actions = std::mem::take(&mut self.pending_ui_actions);
        if !actions.is_empty() {
            let cmds = self.core.apply_actions(actions);
            self.run_cmds(cmds);
        }

        // ---- 画布区域（逻辑点 → 物理像素）
        let area = self.ui.canvas_area();
        self.core.set_canvas_area(area.x, area.y, area.w, area.h);
        let px = (area.x * pp).round().max(0.0) as u32;
        let py = (area.y * pp).round().max(0.0) as u32;
        let pw =
            ((area.w * pp).round() as u32).clamp(1, gpu.config.width.saturating_sub(px).max(1));
        let ph =
            ((area.h * pp).round() as u32).clamp(1, gpu.config.height.saturating_sub(py).max(1));

        // ---- 取 surface 帧
        let frame = match gpu.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                let cfg = gpu.config.clone();
                gpu.surface.configure(&gpu.device, &cfg);
                window.request_redraw();
                self.gpu = Some(gpu);
                self.canvas = offscreen;
                return;
            }
            Err(e) => {
                log::warn!("获取 surface 帧失败：{e}");
                self.gpu = Some(gpu);
                self.canvas = offscreen;
                return;
            }
        };
        let surface_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let render_opts = rustynote_render::RenderOptions {
            background: self.core.page_bg,
            show_grid: self.core.bg_style != rustynote_foundation::BackgroundStyle::Plain,
            show_selection: !self.core.scene.selection().is_empty(),
            show_cursor: false,
            laser_traces: self.core.laser.clone(),
        };
        let vscale = self.core.view.t.scale * pp;
        let view_t = rustynote_foundation::ViewTransform {
            origin: self.core.view.t.origin,
            scale: vscale,
            rotation: 0.0,
        };
        let center = Point::new(pw as f32 * 0.5, ph as f32 * 0.5);
        let overlay = build_overlay(&self.core);

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("clear"),
            });

        // ---- 趟 1：清屏（画布渲染由渲染层自己提交命令缓冲，所以这里先单独提交清屏）
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("canvas-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.10,
                            g: 0.11,
                            b: 0.13,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }
        gpu.queue.submit(std::iter::once(encoder.finish()));

        let assets = AssetAdapter {
            scene: &self.core.scene,
        };
        {
            let page = self.core.scene.current_page();
            if let Err(e) = gpu.renderer.render_page(
                &gpu.device,
                &gpu.queue,
                &surface_view,
                (px, py, pw, ph),
                page,
                &view_t,
                center,
                &render_opts,
                &assets,
            ) {
                log::warn!("画布渲染失败：{e}");
            }
            if let Err(e) = gpu.renderer.render_overlay(
                &gpu.device,
                &gpu.queue,
                &surface_view,
                (px, py, pw, ph),
                &overlay,
                &view_t,
                center,
            ) {
                log::warn!("叠加层渲染失败：{e}");
            }
        }

        // ---- 录制：离屏渲染 + 读回（surface 纹理一般不可作为拷贝源）
        if self.core.recorder.is_active() && self.core.recorder.next_frame_due() {
            ensure_offscreen(&mut offscreen, &mut gpu, pw, ph);
            if let Some(off) = offscreen.as_ref() {
                let page = self.core.scene.current_page();
                let _ = gpu.renderer.render_page(
                    &gpu.device,
                    &gpu.queue,
                    &off.view,
                    (0, 0, pw, ph),
                    page,
                    &view_t,
                    center,
                    &render_opts,
                    &assets,
                );
                let _ = gpu.renderer.render_overlay(
                    &gpu.device,
                    &gpu.queue,
                    &off.view,
                    (0, 0, pw, ph),
                    &overlay,
                    &view_t,
                    center,
                );
            }
            let data = offscreen.as_mut().and_then(|o| read_offscreen(&gpu, o));
            if let Some(rgba) = data {
                self.core.record_frame(pw, ph, &rgba);
            }
        }

        // ---- 趟 2：egui 叠加
        let shapes = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [gpu.config.width, gpu.config.height],
            pixels_per_point: full_output.pixels_per_point,
        };
        if let Some(er) = self.egui_renderer.as_mut() {
            for (id, deltas) in &full_output.textures_delta.set {
                er.update_texture(&gpu.device, &gpu.queue, *id, deltas);
            }
            // 先提交顶点/索引/纹理上传，再画，顺序不能反
            let mut upload = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("egui-upload"),
                });
            let mut extra =
                er.update_buffers(&gpu.device, &gpu.queue, &mut upload, &shapes, &screen);
            extra.push(upload.finish());
            gpu.queue.submit(extra);

            let mut enc = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("egui"),
                });
            {
                // egui 的 render 要求 `RenderPass<'static>`，用 forget_lifetime 抹掉借用，
                // 并在本块内结束 Pass，之后才能 move `enc` 去 finish
                let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &surface_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                let mut pass = pass.forget_lifetime();
                er.render(&mut pass, &shapes, &screen);
            }
            gpu.queue.submit(std::iter::once(enc.finish()));
        }
        for id in &full_output.textures_delta.free {
            if let Some(er) = self.egui_renderer.as_mut() {
                er.free_texture(id);
            }
        }

        frame.present();

        if let Some(state) = self.egui_state.as_mut() {
            state.handle_platform_output(&window, full_output.platform_output);
        }

        if !self.first_frame_logged {
            self.first_frame_logged = true;
            // 从**进程起点**算，不是从 App 构造算——后者会漏掉配置读取与 Scene
            // 构造那一段，那个数偏小、会让人以为启动比实际快。
            let ms = self.process_start.elapsed().as_millis();
            log::info!("首帧上屏，启动总耗时 {:?}", self.process_start.elapsed());
            // `--bench-startup`：把「进程启动 → 首帧上屏」这一个数打出来就退出。
            // 这行是**机器可解析**的（固定前缀 + 单一数字），CI 直接抓它跟踪趋势。
            // 目标里「启动迅速」是硬要求，得有可测量的证据，不能靠手感。
            if self.bench_startup {
                println!("[startup] first_frame_ms={ms}");
                std::process::exit(0);
            }
        }

        self.gpu = Some(gpu);
        self.canvas = offscreen;
    }

    /// 每帧最多生成一张页面缩略图（限速，避免抢渲染帧）。
    fn pump_thumbnails(&mut self) {
        let now_ms = self.startup_at.elapsed().as_millis() as u64;
        let page_count = self.core.scene.page_count();
        let current = self.core.scene.page_idx();
        self.core.thumbs.touch(current);
        let Some(idx) = self.core.thumbs.due(page_count, now_ms) else {
            return;
        };
        let Some(page) = self.core.scene.page(idx).cloned() else {
            return;
        };
        let edge = self.core.thumbs.policy().max_edge;
        let assets = AssetAdapter {
            scene: &self.core.scene,
        };
        match rustynote_scene::png::page_thumbnail(&page, edge, |k| {
            // 缩略图走 CPU 软渲染，需要 scene 的 Bitmap 形态
            assets.image(k).map(|a| rustynote_scene::Bitmap {
                width: a.width,
                height: a.height,
                rgba: a.pixels.clone(),
            })
        }) {
            Ok(b) => {
                self.core.thumbs.put(idx, b.width, b.height, b.rgba.clone());
                self.push_thumb_handle(idx, b.width, b.height, &b.rgba);
            }
            Err(e) => log::warn!("缩略图生成失败（第 {} 页）：{e}", idx + 1),
        }
        self.ui.thumbnails = self.thumb_handles.clone();
    }

    fn push_thumb_handle(&mut self, idx: usize, w: u32, h: u32, rgba: &[u8]) {
        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba);
        let handle =
            self.egui_ctx
                .load_texture(format!("thumb-{idx}"), img, egui::TextureOptions::LINEAR);
        if self.thumb_handles.len() <= idx {
            self.thumb_handles.resize(idx + 1, handle.clone());
        }
        self.thumb_handles[idx] = handle;
    }
    /// 执行核心给出的副作用命令。
    fn run_cmds(&mut self, cmds: Vec<AppCmd>) {
        for c in cmds {
            match c {
                AppCmd::Redraw => {}
                AppCmd::OpenDeck(p) => {
                    let picked = if p.as_os_str().is_empty() {
                        let filters = vec![
                            rustynote_platform::FileFilter {
                                name: "RustyNote 课件".into(),
                                exts: vec!["rnote".into()],
                            },
                            rustynote_platform::FileFilter {
                                name: "图片".into(),
                                exts: vec![
                                    "png".into(),
                                    "jpg".into(),
                                    "jpeg".into(),
                                    "webp".into(),
                                    "gif".into(),
                                    "bmp".into(),
                                ],
                            },
                        ];
                        rustynote_platform::open_file(&filters, "打开课件")
                    } else {
                        Some(p)
                    };
                    if let Some(p) = picked {
                        let c2 = self.core.handle_opened(p);
                        self.run_cmds(c2);
                    }
                }
                AppCmd::SaveDeck(Some(p)) => {
                    if let Err(e) = self.core.save_to(p) {
                        self.core.toast(format!("保存失败：{e}"));
                    }
                }
                AppCmd::SaveDeck(None) | AppCmd::SaveDeckAs => {
                    let filters = vec![rustynote_platform::FileFilter {
                        name: "RustyNote 课件".into(),
                        exts: vec!["rnote".into()],
                    }];
                    let name = self
                        .core
                        .file
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| format!("{}.rnote", self.core.scene.deck_title()));
                    if let Some(p) = rustynote_platform::save_file(&filters, "保存课件", &name)
                    {
                        if let Err(e) = self.core.save_to(p) {
                            self.core.toast(format!("保存失败：{e}"));
                        }
                    }
                }
                AppCmd::OpenPath(p) => {
                    // 「打开数据目录」：真的交给系统文件管理器。失败要说出来，
                    // 不能让按钮看着像生效了。
                    let path = std::path::Path::new(&p);
                    if let Err(e) = rustynote_platform::shell::open_in_file_manager(path) {
                        self.core.toast(format!("打开失败：{e}"));
                    }
                }
                AppCmd::ExportPng(_) => {
                    let filters = vec![rustynote_platform::FileFilter {
                        name: "PNG 图片".into(),
                        exts: vec!["png".into()],
                    }];
                    if let Some(p) =
                        rustynote_platform::save_file(&filters, "导出当前页 PNG", "page.png")
                    {
                        if let Err(e) = self.core.export(p, false) {
                            self.core.toast(format!("导出失败：{e}"));
                        }
                    }
                }
                AppCmd::ExportPdf(_) => {
                    let filters = vec![rustynote_platform::FileFilter {
                        name: "PDF 文档".into(),
                        exts: vec!["pdf".into()],
                    }];
                    let def = format!("{}.pdf", self.core.scene.deck_title());
                    if let Some(p) = rustynote_platform::save_file(&filters, "导出 PDF", &def) {
                        if let Err(e) = self.core.export(p, true) {
                            self.core.toast(format!("导出失败：{e}"));
                        }
                    }
                }
                AppCmd::ImportFile(p) => {
                    let picked = if p.as_os_str().is_empty() {
                        let filters = vec![rustynote_platform::FileFilter {
                            name: "图片".into(),
                            exts: vec![
                                "png".into(),
                                "jpg".into(),
                                "jpeg".into(),
                                "webp".into(),
                                "gif".into(),
                                "bmp".into(),
                            ],
                        }];
                        rustynote_platform::open_file(&filters, "插入图片")
                    } else {
                        Some(p)
                    };
                    if let Some(p) = picked {
                        let c2 = self.core.handle_opened(p);
                        self.run_cmds(c2);
                    }
                }
                AppCmd::CaptureScreen => match rustynote_platform::capture::capture_display(0) {
                    Ok(bmp) => {
                        self.core.paste_image(bmp.width, bmp.height, &bmp.rgba);
                        // 覆盖 paste_image 的「粘贴」提示：这里是截图
                        self.core.toast("已截图到白板");
                    }
                    Err(e) => {
                        // 无桌面会话（CI / 纯远程登录）时必然失败，说清楚而不是静默
                        self.core.toast(format!("截图失败：{e}"));
                    }
                },
                AppCmd::Quit => {
                    self.shutdown();
                    if let Some(w) = &self.window {
                        w.set_visible(false);
                    }
                    std::process::exit(0);
                }
                AppCmd::SetTitle(t) => {
                    if let Some(w) = &self.window {
                        let dirty = if self.core.scene.is_dirty() { " *" } else { "" };
                        w.set_title(&format!("{t}{dirty} - RustyNote"));
                    }
                }
                AppCmd::Toast(m) => self.core.toast(m),
                AppCmd::CastStart => match self.core.cast.start_receiver() {
                    Ok(()) => self.core.toast("投屏已就绪，等待设备连接"),
                    Err(e) => self.core.toast(e),
                },
                AppCmd::CastStop => self.core.cast.stop(),
                AppCmd::CastConnect { device_id, pin } => {
                    // `manual:<ip>` 绕过发现直连。教室 / 企业 WiFi 常把多播与广播关掉，
                    // 那时自动发现一台设备都收不到，只能手输对方 IP。
                    if let Some(rest) = device_id.strip_prefix("manual:") {
                        match rest.parse::<std::net::IpAddr>() {
                            Ok(ip) => self.connect_manual(ip, &pin),
                            Err(_) => self.core.toast(format!("不是有效的 IP：{rest}")),
                        }
                    } else {
                        let dev = self
                            .core
                            .cast
                            .devices()
                            .into_iter()
                            .find(|d| d.device_id == device_id);
                        match dev {
                            Some(d) => self.connect_and_send(&d, &pin),
                            None => self.core.toast("设备已离线"),
                        }
                    }
                }
                AppCmd::CastRefreshDevices => {
                    let _ = self.core.cast.diagnose();
                }
                AppCmd::RecordStart(dir) => match self.core.recorder.start(dir.clone()) {
                    Ok(()) => self.core.toast(format!("开始录制：{}", dir.display())),
                    Err(e) => self.core.toast(e),
                },
                AppCmd::RecordStop => {
                    let frames = self.core.recorder_state().frames;
                    match self.core.recorder.stop() {
                        Some(_) => {
                            // 录制的意义是拿到一个**能播的视频文件**，所以提示给文件
                            // 而不是目录；编码没成功时更要明说，不能让 toast 装作成功。
                            let path = self.core.recorder.output_path();
                            let produced = path.as_ref().map(|p| p.exists()).unwrap_or(false);
                            if produced {
                                let p = path.map(|p| p.display().to_string()).unwrap_or_default();
                                self.core.toast(format!("录制完成（{frames} 帧）：{p}"));
                            } else {
                                let why = self
                                    .core
                                    .recorder
                                    .errors()
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| "未知原因".into());
                                self.core
                                    .toast(format!("录制没出视频（{frames} 帧）：{why}"));
                            }
                        }
                        None => self.core.toast("录制已停止"),
                    }
                }
                AppCmd::CopyToClipboard(s) => {
                    if !s.is_empty() {
                        if let Err(e) = rustynote_platform::clipboard_set_text(&s) {
                            log::warn!("写剪贴板失败：{e}");
                        }
                    }
                }
                AppCmd::PasteFromClipboard => {
                    // 优先文本，其次图片
                    match rustynote_platform::clipboard_get_text() {
                        Ok(t) if !t.is_empty() => self.core.paste_text(&t),
                        _ => match rustynote_platform::clipboard_get_image() {
                            Ok(Some((w, h, rgba))) => self.core.paste_image(w, h, &rgba),
                            Ok(None) => self.core.toast("剪贴板里没有可粘贴的内容"),
                            Err(e) => log::warn!("读剪贴板失败：{e}"),
                        },
                    }
                }
                AppCmd::InvalidateThumbs => {}
            }
        }
    }

    fn shutdown(&mut self) {
        if self.core.scene.is_dirty() {
            log::warn!("退出时仍有未保存改动");
        }
        self.core.cfg.window = self.window.as_ref().map(|w| {
            let s = w.inner_size();
            let k = w.scale_factor() as f32;
            (s.width as f32 / k, s.height as f32 / k)
        });
        self.core.cfg.cast_quality = self.core.cast.snapshot().quality;
        self.core.cfg.lang = self.core.lang;
        self.core.cfg.dark = self.core.theme_dark;
        if let Err(e) = self.core.cfg.save() {
            log::warn!("写配置失败：{e}");
        }
        let _ = self.core.recorder.stop();
        self.core.cast.stop();
    }

    fn translate(&self, event: &WindowEvent) -> Option<InputEvent> {
        let scale = self
            .window
            .as_ref()
            .map(|w| w.scale_factor() as f32)
            .unwrap_or(1.0);
        let mods = self.mods;
        let t = self.startup_at.elapsed().as_millis() as u64;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let p = Point::new(position.x as f32 / scale, position.y as f32 / scale);
                Some(InputEvent::PointerMove {
                    p,
                    pressure: 1.0,
                    time_ms: t,
                    mods,
                })
            }
            WindowEvent::CursorLeft { .. } => Some(InputEvent::PointerLeave),
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    MouseButton::Left => 0,
                    MouseButton::Right => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Back => 3,
                    MouseButton::Forward => 4,
                    MouseButton::Other(n) => *n as u8,
                };
                match state {
                    ElementState::Pressed => Some(InputEvent::PointerDown {
                        p: self.cursor,
                        button: b,
                        pressure: 1.0,
                        time_ms: t,
                        mods,
                    }),
                    ElementState::Released => Some(InputEvent::PointerUp {
                        p: self.cursor,
                        button: b,
                        time_ms: t,
                        mods,
                    }),
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (*x * 48.0, *y * 48.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32 / scale, p.y as f32 / scale),
                };
                Some(InputEvent::Wheel {
                    p: self.cursor,
                    dx,
                    dy,
                    ctrl: mods.ctrl,
                    mods,
                })
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.repeat {
                    return None;
                }
                let pressed = event.state == ElementState::Pressed;
                let key = translate_key(&event.logical_key)?;
                let text = match (&event.logical_key, pressed) {
                    (WinitKey::Character(s), true) => Some(s.to_string()),
                    _ => None,
                };
                Some(InputEvent::Key {
                    key,
                    pressed,
                    mods,
                    text,
                })
            }
            WindowEvent::Ime(winit::event::Ime::Commit(s)) => Some(InputEvent::Key {
                key: Key::Char('\u{0}'),
                pressed: true,
                mods,
                text: Some(s.clone()),
            }),
            WindowEvent::Resized(size) => Some(InputEvent::Resize {
                width: size.width,
                height: size.height,
                dpi: scale,
            }),
            WindowEvent::Focused(false) => Some(InputEvent::FocusLost),
            _ => None,
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.init_window(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let WindowEvent::ModifiersChanged(m) = &event {
            let st = m.state();
            self.mods = Mods {
                shift: st.shift_key(),
                ctrl: st.control_key(),
                alt: st.alt_key(),
                meta: st.super_key(),
            };
        }
        match &event {
            WindowEvent::CloseRequested => {
                self.shutdown();
                event_loop.exit();
                return;
            }
            WindowEvent::Resized(size) => {
                if let Some(gpu) = self.gpu.as_mut() {
                    if size.width > 0 && size.height > 0 {
                        gpu.config.width = size.width;
                        gpu.config.height = size.height;
                        let cfg = gpu.config.clone();
                        gpu.surface.configure(&gpu.device, &cfg);
                    }
                }
                self.canvas = None;
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(w) = &self.window {
                    let size = w.inner_size();
                    if let Some(gpu) = self.gpu.as_mut() {
                        gpu.config.width = size.width.max(1);
                        gpu.config.height = size.height.max(1);
                        let cfg = gpu.config.clone();
                        gpu.surface.configure(&gpu.device, &cfg);
                    }
                }
                self.canvas = None;
            }
            WindowEvent::RedrawRequested => {
                self.redraw();
                return;
            }
            _ => {}
        }

        // egui 对 MouseInput 的 `consumed` 判据是 `ctx.wants_pointer_input()`，
        // 而 `CentralPanel` 覆盖整个中央区域，于是**画布内的按下也被判为「UI 已消费」**，
        // 笔画永远收不到 PointerDown —— 这是「画笔用不了」的直接原因。
        // 因此只让 egui 拦键盘与 IME（输入框里打字不该触发快捷键），
        // 指针事件继续往下走，由 core 按画布矩形自己过滤（见 `core::in_canvas`）。
        if let (Some(state), Some(window)) = (self.egui_state.as_mut(), self.window.as_ref()) {
            let resp = state.on_window_event(window, &event);
            if resp.repaint {
                window.request_redraw();
            }
            if resp.consumed
                && matches!(
                    event,
                    WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_)
                )
            {
                return;
            }
        }
        if let Some(ev) = self.translate(&event) {
            // 先记录指针位置，再交给核心（handle_input 按值消费事件）
            if let InputEvent::PointerMove { p, .. } = &ev {
                self.cursor = *p;
            }
            let cmds = self.core.handle_input(ev);
            self.run_cmds(cmds);
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // 自测模式：脚本驱动，跑完自动结算退出
        if self.smoke.is_some() {
            self.drive_smoke(event_loop);
            return;
        }
        let busy = self.core.cast.is_running()
            || self.core.recorder.is_active()
            || !self.core.laser.is_empty();
        if busy {
            if let Some(w) = &self.window {
                w.request_redraw();
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.shutdown();
    }
}

impl App {
    /// 连接一台设备并开始投屏。发现来的设备与手动直连共用这一段。
    fn connect_and_send(&mut self, d: &rustynote_cast::DeviceInfo, pin: &str) {
        match self.core.cast.connect_sender(d, pin) {
            Ok(()) => {
                self.core.toast(format!("正在连接 {}", d.name));
                // 用用户选的显示器；没选才是主屏。教室里接了投影仪的副屏靠这个。
                let src = match self.core.cast_display {
                    Some(id) => rustynote_cast::CaptureSource::Display(id),
                    None => rustynote_cast::CaptureSource::PrimaryDisplay,
                };
                if let Err(e) = self.core.cast.start_sending(src) {
                    self.core.toast(e);
                }
            }
            Err(e) => self.core.toast(e),
        }
    }

    /// 手动直连给定地址（跳过设备发现）。多播/广播被禁的网络里靠这个。
    fn connect_manual(&mut self, ip: std::net::IpAddr, pin: &str) {
        let d = self.core.cast.manual_device(ip);
        self.connect_and_send(&d, pin);
    }

    /// 推进自测脚本一步。每步之后都请求重绘，否则 `ControlFlow::Wait` 会睡住。
    fn drive_smoke(&mut self, el: &ActiveEventLoop) {
        // 超时兜底：任何环节卡住都必须给出结论，不能让 CI 挂到天荒地老。
        // （第一版踩过：脚本跑完那一支只改了 stage 却没请求重绘，进程睡死不退出。）
        let elapsed = self
            .smoke
            .as_ref()
            .map(|s| s.start_at.elapsed().as_secs())
            .unwrap_or(0);
        if elapsed > SMOKE_TIMEOUT_SECS {
            if let Some(sm) = self.smoke.as_mut() {
                let stage = match sm.stage {
                    SmokeStage::Wait => "等待首帧布局",
                    SmokeStage::Feed => "执行脚本",
                };
                sm.check(
                    &format!("自测在 {SMOKE_TIMEOUT_SECS} 秒内完成"),
                    false,
                    format!(
                        "超时（{elapsed}s），卡在「{stage}」，已执行 {}/{} 步",
                        sm.idx,
                        sm.ops.len()
                    ),
                );
            }
            self.finish_smoke(el);
            return;
        }

        let wid = match &self.window {
            Some(w) => w.id(),
            None => {
                // 窗口还没建起来（比如软件渲染下初始化很慢）：等下一轮，
                // 超时兜底会拦住无限等待
                return;
            }
        };
        let stage = match self.smoke.as_ref() {
            Some(s) => s.stage,
            None => return,
        };

        match stage {
            SmokeStage::Wait => {
                let area = self.ui.canvas_area();
                if area.w < 16.0 || area.h < 16.0 {
                    // 布局还没算出来：必须继续请求重绘，否则 ControlFlow::Wait 会睡死
                    if let Some(w) = &self.window {
                        w.request_redraw();
                    }
                    return;
                }
                let sf = self
                    .window
                    .as_ref()
                    .map(|w| w.scale_factor())
                    .unwrap_or(1.0);
                let isz = self
                    .window
                    .as_ref()
                    .map(|w| w.inner_size())
                    .unwrap_or_default();
                let ops = build_smoke_ops(sf, area);
                let st = self.core.scene.stats();
                let n = ops.len();
                if let Some(sm) = self.smoke.as_mut() {
                    sm.ops = ops;
                    sm.before_pages = st.pages;
                    sm.before_elements = st.elements;
                    sm.stage = SmokeStage::Feed;
                }
                log::info!(
                    "smoke: 画布区域 {}x{} @({}, {})，脚本 {} 步",
                    area.w as i32,
                    area.h as i32,
                    area.x as i32,
                    area.y as i32,
                    n
                );
                // 布局诊断：画布上下各被占掉多少，直接反映面板高度是否合理
                println!(
                    "smoke: 窗口 {}x{} 物理 / scale={} → 逻辑 {}x{}",
                    isz.width,
                    isz.height,
                    sf,
                    (isz.width as f64 / sf) as i32,
                    (isz.height as f64 / sf) as i32
                );
                println!(
                    "smoke: 画布 {}x{} @({}, {})；上留 {} 下留 {} 右留 {}",
                    area.w as i32,
                    area.h as i32,
                    area.x as i32,
                    area.y as i32,
                    area.y as i32,
                    ((isz.height as f64 / sf) as i32) - (area.y + area.h) as i32,
                    ((isz.width as f64 / sf) as i32) - (area.x + area.w) as i32
                );
                for (name, r) in self.ui.debug_rects.iter() {
                    println!(
                        "smoke: panel {name:<8} @({:.0}, {:.0}) {:.0}x{:.0}",
                        r[0], r[1], r[2], r[3]
                    );
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            SmokeStage::Feed => {
                let op = self
                    .smoke
                    .as_mut()
                    .and_then(|sm| sm.ops.get_mut(sm.idx).and_then(|o| o.take()));
                match op {
                    Some(op) => {
                        if let Some(sm) = self.smoke.as_mut() {
                            sm.idx += 1;
                        }
                        self.exec_smoke_op(op, el, wid);
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                    }
                    None => {
                        // 脚本执行完：直接结算。**不要**只改 stage 就返回——
                        // 那样没有人再请求重绘，事件循环会一直睡。
                        println!("smoke: 脚本执行完毕，进入结算");
                        self.finish_smoke(el);
                    }
                }
            }
        }
    }

    fn exec_smoke_op(&mut self, op: SmokeOp, el: &ActiveEventLoop, wid: WindowId) {
        match op {
            SmokeOp::Ev(ev) => self.window_event(el, wid, ev),
            SmokeOp::Actions(acts) => {
                let cmds = self.core.apply_actions(acts);
                self.run_cmds(cmds);
            }
            SmokeOp::PasteText(s) => self.core.paste_text(&s),
            SmokeOp::Snapshot(name) => {
                let st = self.core.scene.stats();
                if let Some(sm) = self.smoke.as_mut() {
                    sm.snap.push((name, st.pages, st.elements));
                }
            }
        }
    }

    /// 结算：断言统计量 → 导出 PNG → 存盘 → 读回 → 退出码。
    fn finish_smoke(&mut self, el: &ActiveEventLoop) {
        let Some(mut sm) = self.smoke.take() else {
            return;
        };
        std::fs::create_dir_all(&sm.out_dir).ok();

        let st = self.core.scene.stats();
        sm.check(
            "笔画落纸",
            st.strokes >= 1,
            format!("strokes={} points={}", st.strokes, st.points),
        );
        sm.check(
            "元素数增加",
            st.elements > sm.before_elements,
            format!("{} → {}", sm.before_elements, st.elements),
        );

        // 中间快照：撤销应当让元素变少，重做应当补回来。
        // 先把快照拷成局部值再查——直接用闭包捕获 `sm` 会一直借住它，
        // 后面 `sm.check(&mut sm)` 就报 E0502（第二次取快照时才暴露出来）。
        let snap: Vec<(&'static str, usize, usize)> = sm.snap.clone();
        let get = |name: &str| snap.iter().find(|(n, _, _)| *n == name).map(|(_, _, e)| *e);
        if let (Some(text), Some(undo), Some(redo)) = (get("文字"), get("撤销后"), get("重做后"))
        {
            sm.check(
                "撤销生效",
                undo < text,
                format!("文字后 {text} → 撤销后 {undo}"),
            );
            sm.check(
                "重做生效",
                redo == text,
                format!("重做后 {redo}，期望 {text}"),
            );
        } else {
            sm.check("撤销/重做快照", false, "缺少中间快照");
        }

        sm.check(
            "加页生效",
            st.pages > sm.before_pages,
            format!("{} → {}", sm.before_pages, st.pages),
        );

        // 表格：3×3 的每个格子是一个独立矩形元素，所以应当正好多出 9 个。
        // 用差值判断，这样前面几步的元素数怎么变都不影响这条。
        match (get("重做后"), get("表格")) {
            (Some(a), Some(b)) => sm.check(
                "插入表格（3×3 应多 9 个格子）",
                b == a + 9,
                format!("重做后 {a} → 表格后 {b}"),
            ),
            _ => sm.check("插入表格（3×3 应多 9 个格子）", false, "缺少中间快照"),
        }

        // 思维导图：3 分支 = 1 中心 + 3 连线 + 3 子节点 = 7 个元素
        match (get("表格"), get("导图")) {
            (Some(a), Some(b)) => sm.check(
                "插入思维导图（3 分支应多 7 个元素）",
                b == a + 7,
                format!("表格后 {a} → 导图后 {b}"),
            ),
            _ => sm.check("插入思维导图（3 分支应多 7 个元素）", false, "缺少中间快照"),
        }

        // 导出 PNG：验证「场景 → 光栅化 → 编码」这条链路
        let opts = rustynote_scene::ExportOptions {
            scale: 1.0,
            ..Default::default()
        };
        match rustynote_scene::export_png(&self.core.scene, 0, &opts) {
            Ok(bytes) => {
                let png = sm.out_dir.join("smoke-page1.png");
                let ok = !bytes.is_empty() && std::fs::write(&png, &bytes).is_ok();
                sm.check(
                    "导出 PNG",
                    ok,
                    format!("{} 字节 → {}", bytes.len(), png.display()),
                );
            }
            Err(e) => sm.check("导出 PNG", false, format!("{e}")),
        }

        // 存盘 + 读回：验证容器格式与序列化
        let deck = sm.out_dir.join("smoke.rnote");
        match rustynote_scene::save_deck(&self.core.scene, &deck) {
            Ok(()) => match rustynote_scene::load_deck(&deck, None) {
                Ok(back) => {
                    let bst = back.stats();
                    sm.check(
                        "存盘读回一致",
                        bst.elements == st.elements && bst.pages == st.pages,
                        format!(
                            "存前 {}页/{}元素，读回 {}页/{}元素",
                            st.pages, st.elements, bst.pages, bst.elements
                        ),
                    );
                }
                Err(e) => sm.check("存盘读回一致", false, format!("读回失败：{e}")),
            },
            Err(e) => sm.check("存盘读回一致", false, format!("存盘失败：{e}")),
        }

        let total = sm.lines.len() as u32;
        println!("smoke 结果：{} 项检查，{} 失败", total, sm.failed);
        log::info!("smoke: {} 项检查，{} 失败", total, sm.failed);

        // 用进程退出码把结论带给 CI（顺带跳过常规退出的配置写回，
        // 免得自测污染真实用户的设置）
        el.exit();
        std::process::exit(if sm.failed > 0 { 1 } else { 0 });
    }
}

/// 组装界面上下文。
fn build_ui_ctx<'a>(
    core: &AppCore,
    status: &'a crate::core::StatusInfo,
    snapshot: &'a crate::cast_bridge::CastSnapshot,
    devices: &'a [rustynote_cast::DeviceInfo],
    recorder: crate::recorder::RecorderState,
) -> rustynote_ui::UiCtx<'a> {
    // 面板需要的字段全给齐，不用 Default 兜底（漏字段会在编译期报错，避免新增字段被静默忽略）
    let mirror = rustynote_ui::MirrorPanelState {
        state: snapshot.state,
        pin: snapshot.pin.clone(),
        quality: snapshot.quality,
        auto_quality: snapshot.auto_quality,
        allow_remote_input: snapshot.allow_remote_input,
        host_only: snapshot.host_only,
        packet_loss_hint: snapshot.packet_loss_hint.clone(),
        stats: snapshot.stats,
        connected_device: snapshot.connected.clone(),
        device_count: snapshot.device_count,
        hotspot_reason: core.cast.hotspot_unavailable_reason(),
        preview: snapshot.preview.clone(),
        recording_stream: core.cast.recording_stream(),
    };
    rustynote_ui::UiCtx {
        lang: core.lang,
        theme_dark: core.theme_dark,
        tool: status.tool,
        pen: status.pen,
        shape: status.shape,
        bg: status.background,
        page_bg: status.page_bg,
        zoom: status.zoom,
        page: status.page,
        page_count: status.page_count,
        present: status.present,
        fullscreen: status.fullscreen,
        settings_open: core.settings_open,
        restore_last: core.cfg.restore_last,
        recent: core
            .cfg
            .recent
            .iter()
            .map(|p| {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| p.to_string_lossy().to_string());
                (name, p.to_string_lossy().to_string())
            })
            .collect(),
        mirror,
        can_undo: status.can_undo,
        can_redo: status.can_redo,
        has_selection: status.has_selection,
        can_group: status.can_group,
        can_ungroup: status.can_ungroup,
        can_lock: status.can_lock,
        can_unlock: status.can_unlock,
        all_locked: status.all_locked,
        devices,
        hotspot: snapshot.hotspot.clone(),
        toast: core.toast.clone(),
        recorder: rustynote_ui::RecorderState {
            active: recorder.active,
            seconds: recorder.seconds,
        },
        dirty: status.dirty,
        file_name: status.file_name.clone(),
        text_size: status.text_size,
        text_bold: status.text_bold,
        text_italic: status.text_italic,
        text_underline: status.text_underline,
        text_align: status.text_align,
        shape_fill: status.shape_fill,
    }
}

fn build_overlay(core: &AppCore) -> rustynote_render::OverlayData {
    rustynote_render::OverlayData {
        live_stroke: core.live_stroke(),
        live_shape: core.shape_preview(),
        selection: core.selection_boxes(),
        marquee: core.marquee(),
        laser: core.laser.clone(),
        snapping: core.snap_hint,
        caret: core.caret_world_rect(),
    }
}

/// 场景资源 → 渲染层资源。
struct AssetAdapter<'a> {
    scene: &'a rustynote_scene::Scene,
}

impl rustynote_render::AssetProvider for AssetAdapter<'_> {
    fn image(&self, key: &str) -> Option<Arc<rustynote_render::RGBAImage>> {
        let b = self.scene.assets().bitmap(key)?;
        Some(Arc::new(rustynote_render::RGBAImage {
            width: b.width,
            height: b.height,
            pixels: b.rgba.clone(),
        }))
    }
}

/// 保证离屏录制纹理尺寸正确。
fn ensure_offscreen(off: &mut Option<Offscreen>, gpu: &mut Gpu, w: u32, h: u32) {
    let need = match off {
        Some(o) => o.width != w || o.height != h,
        None => true,
    };
    if !need {
        return;
    }
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("record-canvas"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: gpu.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            .union(wgpu::TextureUsages::COPY_SRC)
            .union(wgpu::TextureUsages::TEXTURE_BINDING),
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let padded = padded_bytes_per_row(w * 4);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("record-readback"),
        size: padded as u64 * h as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    *off = Some(Offscreen {
        texture,
        view,
        width: w,
        height: h,
        buffer,
        padded_row: padded,
    });
}

/// 读回离屏纹理（录制）。内部自己提交拷贝命令。
fn read_offscreen(gpu: &Gpu, off: &mut Offscreen) -> Option<Vec<u8>> {
    let mut enc = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("record-copy"),
        });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &off.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &off.buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(off.padded_row),
                rows_per_image: Some(off.height),
            },
        },
        wgpu::Extent3d {
            width: off.width,
            height: off.height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(std::iter::once(enc.finish()));

    let slice = off.buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let _ = gpu.device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    let ok = matches!(
        rx.recv_timeout(std::time::Duration::from_millis(400)),
        Ok(Ok(()))
    );
    if !ok {
        return None;
    }
    let swap = matches!(
        gpu.format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let mut out = Vec::with_capacity((off.width * off.height * 4) as usize);
    {
        let data = slice.get_mapped_range();
        for row in 0..off.height {
            let start = (row * off.padded_row) as usize;
            let end = start + (off.width * 4) as usize;
            if end > data.len() {
                break;
            }
            if swap {
                for px in data[start..end].chunks_exact(4) {
                    out.push(px[2]);
                    out.push(px[1]);
                    out.push(px[0]);
                    out.push(px[3]);
                }
            } else {
                out.extend_from_slice(&data[start..end]);
            }
        }
    }
    off.buffer.unmap();
    Some(out)
}

fn padded_bytes_per_row(width: u32) -> u32 {
    let unpadded = width.max(1) * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    unpadded.div_ceil(align) * align
}

fn translate_key(k: &WinitKey) -> Option<Key> {
    match k {
        WinitKey::Named(n) => Some(match n {
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Escape => Key::Escape,
            NamedKey::Enter => Key::Enter,
            NamedKey::Tab => Key::Tab,
            NamedKey::Space => Key::Space,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F5 => Key::Function(5),
            NamedKey::F11 => Key::Function(11),
            _ => return None,
        }),
        WinitKey::Character(s) => s.chars().next().map(Key::Char),
        _ => None,
    }
}

/// 极简 block_on，仅用于启动期同步等待 adapter/device，避免引入 async 运行时。
///
/// 安全性：waker 是空操作实现，poll 立即返回 Pending 时用 `yield_now` 让出，
/// 由驱动侧（wgpu 后台线程）推进 future。
fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::pin::pin;
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

    fn noop(_: *const ()) {}
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);

    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}
