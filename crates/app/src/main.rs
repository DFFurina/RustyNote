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

fn main() {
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
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--open" | "-o" if i + 1 < args.len() => {
                open_file = Some(std::path::PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--cast-host" => {
                println!("无界面投屏接收请使用命令行工具：rnote cast-host");
                return;
            }
            "--help" | "-h" => {
                println!("RustyNote v{}", rustynote_foundation::VERSION);
                println!("用法: rustynote [--open <文件.rnote|图片>] [--help]");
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

    let ui = rustynote_ui::UiState::new(cfg.lang, cfg.dark);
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
        last_frame: std::time::Instant::now(),
        fps: FpsMeter::default(),
        thumb_handles: Vec::new(),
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
}

impl App {
    fn init_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title("RustyNote")
            .with_min_inner_size(winit::dpi::LogicalSize::new(960.0, 600.0));
        attrs = match self.core.cfg.window {
            Some((w, h)) => attrs.with_inner_size(winit::dpi::LogicalSize::new(w, h)),
            None => attrs.with_inner_size(winit::dpi::LogicalSize::new(1440.0, 900.0)),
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
            log::info!("首帧上屏，启动总耗时 {:?}", self.startup_at.elapsed());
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
                    let dev = self
                        .core
                        .cast
                        .devices()
                        .into_iter()
                        .find(|d| d.device_id == device_id);
                    match dev {
                        Some(d) => {
                            match self.core.cast.connect_sender(&d, &pin) {
                                Ok(()) => {
                                    self.core.toast(format!("正在连接 {}", d.name));
                                    if let Err(e) = self.core.cast.start_sending(
                                        rustynote_cast::CaptureSource::PrimaryDisplay,
                                    ) {
                                        self.core.toast(e);
                                    }
                                }
                                Err(e) => self.core.toast(e),
                            }
                        }
                        None => self.core.toast("设备已离线"),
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
                        Some(d) => self
                            .core
                            .toast(format!("录制完成（{frames} 帧）：{}", d.display())),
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

        let mut consumed = false;
        if let (Some(state), Some(window)) = (self.egui_state.as_mut(), self.window.as_ref()) {
            let resp = state.on_window_event(window, &event);
            consumed = resp.consumed;
            if resp.repaint {
                window.request_redraw();
            }
        }
        if consumed {
            return;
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

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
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
        preview: snapshot.preview.clone(),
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
        mirror,
        can_undo: status.can_undo,
        can_redo: status.can_redo,
        has_selection: status.has_selection,
        devices,
        hotspot: snapshot.hotspot.clone(),
        toast: core.toast.clone(),
        recorder: rustynote_ui::RecorderState {
            active: recorder.active,
            seconds: recorder.seconds,
        },
        dirty: status.dirty,
        file_name: status.file_name.clone(),
    }
}

fn build_overlay(core: &AppCore) -> rustynote_render::OverlayData {
    rustynote_render::OverlayData {
        live_stroke: core.live_stroke(),
        live_shape: core.shape_preview(),
        selection: core.selection_boxes(),
        marquee: core.marquee(),
        laser: core.laser.clone(),
        snapping: None,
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
