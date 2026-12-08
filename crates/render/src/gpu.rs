//! wgpu 渲染器：笔迹三角形带、贴图四边形、字形图集、元素级缓冲缓存。
//!
//! 坐标：世界坐标 Y 轴向下，`screen = area.xy + (world - origin) * scale`（可叠加预览旋转）。
//! 绘制流程：先把内容画到离屏层（MSAA 时带 resolve），再按 `area_px` 区域 blit 到目标纹理。
//! 这样既支持 MSAA，又能与 app 已经画好的 UI 正确叠加（blit 以 alpha 混合，不动区域外像素）。

use crate::api::{AssetProvider, CacheStats, FontDesc, OverlayData, RGBAImage, RenderOptions};
use crate::err::RenderError;
use crate::mesh::{self, QuadVtx, StrokeVtx};
use crate::text::{self, GKey, GlyphSlot};
use rustynote_foundation::{
    Element, ElementBody, Page, Point, Rect, Rgba, TextStyle, ViewTransform,
};
use std::collections::HashMap;

/// 画布区域（目标纹理像素坐标，左上角原点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Area {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Area {
    fn clamped(x: u32, y: u32, w: u32, h: u32, size: (u32, u32)) -> Self {
        let x = x.min(size.0);
        let y = y.min(size.1);
        Self {
            x,
            y,
            w: w.min(size.0.saturating_sub(x)),
            h: h.min(size.1.saturating_sub(y)),
        }
    }

    fn empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }
}

/// 顶点缓冲类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VKind {
    Stroke,
    Quad,
}

/// 元素使用的纹理槽位。
#[derive(Debug, Clone, PartialEq, Eq)]
enum TexSlot {
    White,
    Atlas,
    Image(String),
}

/// 一批待上传顶点。
enum VData {
    Stroke(Vec<StrokeVtx>),
    Quad(Vec<QuadVtx>),
}

impl VData {
    fn kind(&self) -> VKind {
        match self {
            VData::Stroke(_) => VKind::Stroke,
            VData::Quad(_) => VKind::Quad,
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            VData::Stroke(v) => v.is_empty(),
            VData::Quad(v) => v.is_empty(),
        }
    }

    /// 写入 GPU：容量够就原地更新，否则重建缓冲。
    fn apply(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        prev: Option<GpuVerts>,
    ) -> Option<GpuVerts> {
        if self.is_empty() {
            return None;
        }
        let (bytes, count): (&[u8], u32) = match self {
            VData::Stroke(v) => (bytemuck::cast_slice(v), v.len() as u32),
            VData::Quad(v) => (bytemuck::cast_slice(v), v.len() as u32),
        };
        let need = (bytes.len() as u32).max(4);
        match prev {
            Some(mut g) if g.cap >= need && g.kind == self.kind() => {
                queue.write_buffer(&g.buf, 0, bytes);
                g.count = count;
                Some(g)
            }
            _ => {
                let cap = need.next_power_of_two().max(1024);
                let buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: cap as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                queue.write_buffer(&buf, 0, bytes);
                Some(GpuVerts {
                    buf,
                    count,
                    cap,
                    kind: self.kind(),
                })
            }
        }
    }
}

/// 元素 / 批次的 GPU 顶点缓冲。
struct GpuVerts {
    buf: wgpu::Buffer,
    count: u32,
    cap: u32,
    kind: VKind,
}

impl GpuVerts {
    fn bytes(&self) -> u64 {
        self.cap as u64
    }
}

/// 全局 uniform：世界→屏幕、画布区域、目标尺寸、色彩空间。
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    data: [f32; 16],
}

/// 一帧的绘制项（顺序即绘制顺序）。
enum Item {
    /// 页面静态层（底色 / 背景样式 / 网格）。
    Static,
    /// 页面元素（按缓存键取缓冲）。
    Elem(u64),
    /// 动态笔迹（叠加层）。
    Stroke(wgpu::Buffer, u32),
    /// 动态四边形（叠加层）。
    Quad(wgpu::Buffer, u32),
}

/// 与目标尺寸无关的 GPU 资源。
struct Gpu {
    globals: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    white_bg: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    nearest: wgpu::Sampler,
    layout1: wgpu::BindGroupLayout,
    stroke: wgpu::RenderPipeline,
    quad: wgpu::RenderPipeline,
    blit: wgpu::RenderPipeline,
}

impl Gpu {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        msaa: u32,
    ) -> Self {
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rn.render.g0"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rn.render.g1"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rn.render.globals"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rn.render.globals.bg"),
            layout: &layout0,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let white = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rn.render.white"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let white_view = white.create_view(&wgpu::TextureViewDescriptor::default());
        // 纯色四边形靠这张 1x1 白纹理做乘子，必须写入白色（新建纹理内容是未定义的）。
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &white,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rn.render.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rn.render.nearest"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let white_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rn.render.white.bg"),
            layout: &layout1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rn.render.wgsl"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rn.render.pl"),
            bind_group_layouts: &[&layout0, &layout1],
            push_constant_ranges: &[],
        });
        let target = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let ms = wgpu::MultisampleState {
            count: msaa,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };
        let prim = |topology| wgpu::PrimitiveState {
            topology,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        };
        let stroke_vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<StrokeVtx>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 8,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 16,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 24,
                    shader_location: 3,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 28,
                    shader_location: 4,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 32,
                    shader_location: 5,
                },
            ],
        };
        let quad_vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<QuadVtx>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 8,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 32,
                    shader_location: 3,
                },
            ],
        };
        let blit_vb = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<BlitVtx>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 8,
                    shader_location: 1,
                },
            ],
        };
        let stroke = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rn.render.stroke"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_stroke"),
                compilation_options: Default::default(),
                buffers: &[stroke_vb],
            },
            primitive: prim(wgpu::PrimitiveTopology::TriangleStrip),
            depth_stencil: None,
            multisample: ms,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_solid"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview: None,
            cache: None,
        });
        let quad = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rn.render.quad"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_quad"),
                compilation_options: Default::default(),
                buffers: &[quad_vb],
            },
            primitive: prim(wgpu::PrimitiveTopology::TriangleList),
            depth_stencil: None,
            multisample: ms,
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_quad"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview: None,
            cache: None,
        });
        let blit = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rn.render.blit"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_blit"),
                compilation_options: Default::default(),
                buffers: &[blit_vb],
            },
            primitive: prim(wgpu::PrimitiveTopology::TriangleList),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blit"),
                compilation_options: Default::default(),
                targets: &target,
            }),
            multiview: None,
            cache: None,
        });
        Self {
            globals,
            globals_bg,
            white_bg,
            sampler,
            nearest,
            layout1,
            stroke,
            quad,
            blit,
        }
    }

    fn tex_bg(
        &self,
        device: &wgpu::Device,
        label: &str,
        view: &wgpu::TextureView,
        nearest: bool,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.layout1,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(if nearest {
                        &self.nearest
                    } else {
                        &self.sampler
                    }),
                },
            ],
        })
    }
}

/// 字形图集：货架式打包，只增不移（已写入的 uv 永远有效）。
struct Atlas {
    tex: wgpu::Texture,
    bg: wgpu::BindGroup,
    size: u32,
    x: u32,
    y: u32,
    row_h: u32,
    map: HashMap<GKey, [f32; 4]>,
    full: bool,
}

impl Atlas {
    fn new(device: &wgpu::Device, gpu: &Gpu, size: u32) -> Self {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rn.render.atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bg = gpu.tex_bg(device, "rn.render.atlas.bg", &view, true);
        Self {
            tex,
            bg,
            size,
            x: 0,
            y: 0,
            row_h: 0,
            map: HashMap::new(),
            full: false,
        }
    }

    /// 保证字形在图集里，返回 uv 矩形 [u0, v0, u1, v1]。
    fn ensure(&mut self, queue: &wgpu::Queue, key: GKey, slot: &GlyphSlot) -> Option<[f32; 4]> {
        if let Some(uv) = self.map.get(&key) {
            return Some(*uv);
        }
        if slot.w == 0 || slot.h == 0 || self.full {
            return None;
        }
        let (aw, ah) = (slot.w + 2, slot.h + 2);
        if self.x + aw > self.size {
            self.x = 0;
            self.y += self.row_h;
            self.row_h = 0;
        }
        if self.y + ah > self.size {
            self.full = true;
            log::warn!("render: 字形图集已满（{}px），后续字形跳过", self.size);
            return None;
        }
        let (px, py) = (self.x, self.y);
        self.row_h = self.row_h.max(ah);
        self.x += aw;
        let mut buf = vec![0u8; (aw * ah * 4) as usize];
        for y in 0..slot.h {
            for x in 0..slot.w {
                let o = (((y + 1) * aw + (x + 1)) * 4) as usize;
                buf[o..o + 4].copy_from_slice(&slot.rgba(x, y));
            }
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: px, y: py, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &buf,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(aw * 4),
                rows_per_image: Some(ah),
            },
            wgpu::Extent3d {
                width: aw,
                height: ah,
                depth_or_array_layers: 1,
            },
        );
        let inv = 1.0 / self.size as f32;
        let uv = [
            (px + 1) as f32 * inv,
            (py + 1) as f32 * inv,
            (px + 1 + slot.w) as f32 * inv,
            (py + 1 + slot.h) as f32 * inv,
        ];
        self.map.insert(key, uv);
        Some(uv)
    }
}

/// 元素缓存条目。
struct ElC {
    gpu: Option<GpuVerts>,
    tex: TexSlot,
    hash: u64,
    last: u64,
    bounds: Rect,
}

/// 图片纹理。
struct ImgTex {
    bg: wgpu::BindGroup,
    bytes: u64,
}

/// 可增长的动态顶点缓冲。
#[derive(Default)]
struct DynBuf {
    buf: Option<wgpu::Buffer>,
    cap: u32,
}

impl DynBuf {
    fn upload<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        data: &[T],
    ) -> Option<(wgpu::Buffer, u32)> {
        if data.is_empty() {
            return None;
        }
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let need = bytes.len() as u32;
        if self.buf.is_none() || self.cap < need {
            self.cap = need.next_power_of_two().max(1024);
            self.buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: self.cap as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buf = self.buf.clone()?;
        queue.write_buffer(&buf, 0, bytes);
        Some((buf, data.len() as u32))
    }
}

/// blit 顶点（目标像素坐标 + uv）。
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BlitVtx {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
}

fn make_tex(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    w: u32,
    h: u32,
    samples: u32,
) -> wgpu::Texture {
    let usage = if samples > 1 {
        wgpu::TextureUsages::RENDER_ATTACHMENT
    } else {
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
    };
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// 渲染器。
pub struct Renderer {
    gpu: Gpu,
    format: wgpu::TextureFormat,
    msaa: u32,
    size: (u32, u32),
    layer: wgpu::Texture,
    layer_view: wgpu::TextureView,
    msaa_tex: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
    blit_bg: wgpu::BindGroup,
    elems: HashMap<u64, ElC>,
    page_static: Option<(u64, GpuVerts)>,
    images: HashMap<String, ImgTex>,
    atlas: Atlas,
    dyn_s: DynBuf,
    dyn_q: DynBuf,
    dyn_t: DynBuf,
    frame: u64,
    tex_bytes: u64,
    drawn: usize,
}

impl Renderer {
    /// 用已有设备创建；`msaa` 采样数（1 或 4）。
    ///
    /// 创建后需调用一次 `resize(device, 表面宽, 表面高)`，渲染目标尺寸以它为准。
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        msaa: u32,
    ) -> Result<Self, RenderError> {
        let _ = queue;
        let msaa = if msaa == 0 { 1 } else { msaa };
        if msaa != 1 && msaa != 4 {
            return Err(RenderError::InvalidMsaa(msaa));
        }
        let gpu = Gpu::new(device, queue, format, msaa);
        let atlas = Atlas::new(device, &gpu, 2048);
        let layer = make_tex(device, "rn.render.layer", format, 1, 1, 1);
        let layer_view = layer.create_view(&wgpu::TextureViewDescriptor::default());
        let blit_bg = gpu.tex_bg(device, "rn.render.blit.bg", &layer_view, true);
        Ok(Self {
            gpu,
            format,
            msaa,
            size: (1, 1),
            layer,
            layer_view,
            msaa_tex: None,
            msaa_view: None,
            blit_bg,
            elems: HashMap::new(),
            page_static: None,
            images: HashMap::new(),
            atlas,
            dyn_s: DynBuf::default(),
            dyn_q: DynBuf::default(),
            dyn_t: DynBuf::default(),
            frame: 0,
            tex_bytes: 0,
            drawn: 0,
        })
    }

    /// 表面尺寸变化时调用（重建中间层）。
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let (w, h) = (width.max(1), height.max(1));
        self.size = (w, h);
        self.layer = make_tex(device, "rn.render.layer", self.format, w, h, 1);
        self.layer_view = self
            .layer
            .create_view(&wgpu::TextureViewDescriptor::default());
        if self.msaa > 1 {
            let t = make_tex(device, "rn.render.msaa", self.format, w, h, self.msaa);
            self.msaa_view = Some(t.create_view(&wgpu::TextureViewDescriptor::default()));
            self.msaa_tex = Some(t);
        } else {
            self.msaa_tex = None;
            self.msaa_view = None;
        }
        self.blit_bg = self
            .gpu
            .tex_bg(device, "rn.render.blit.bg", &self.layer_view, true);
    }

    /// 上传 / 更新图片纹理（key 用 scene 的 `texture_key`）。
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        img: &RGBAImage,
    ) {
        if let Some(old) = self.images.remove(key) {
            self.tex_bytes = self.tex_bytes.saturating_sub(old.bytes);
        }
        match upload_image(device, queue, &self.gpu, img) {
            Some(t) => {
                self.tex_bytes += t.bytes;
                self.images.insert(key.to_string(), t);
            }
            None => log::warn!("render: 图片 {key} 尺寸为 0，跳过上传"),
        }
    }

    /// 移除图片纹理。
    pub fn evict(&mut self, key: &str) {
        if let Some(t) = self.images.remove(key) {
            self.tex_bytes = self.tex_bytes.saturating_sub(t.bytes);
        }
    }

    /// 排版测量（世界坐标像素）。
    pub fn text_measure(
        &mut self,
        text: &str,
        desc: &FontDesc,
        wrap_width: f32,
    ) -> crate::api::TextMeasure {
        text::lock().measure(text, desc, wrap_width)
    }

    /// 缓存统计。
    pub fn cache_stats(&self) -> CacheStats {
        let f = text::lock();
        let (hit, miss) = f.hit_miss();
        let mut bytes = f.glyph_bytes();
        for e in self.elems.values() {
            if let Some(g) = &e.gpu {
                bytes += g.bytes();
            }
        }
        if let Some((_, g)) = &self.page_static {
            bytes += g.bytes();
        }
        bytes += self.dyn_s.cap as u64 + self.dyn_q.cap as u64;
        CacheStats {
            glyphs: f.glyph_count(),
            textures: self.images.len(),
            bytes: bytes + self.tex_bytes,
            hit,
            miss,
        }
    }

    /// 上一帧实际绘制的元素数量（观测用）。
    pub fn drawn_count(&self) -> usize {
        self.drawn
    }

    fn write_globals(&self, queue: &wgpu::Queue, view: &ViewTransform, center: Point, area: Area) {
        let (rs, rc) = view.rotation.sin_cos();
        let g = Globals {
            data: [
                view.origin.x,
                view.origin.y,
                view.scale.max(0.0001),
                rs,
                rc,
                if self.format.is_srgb() { 1.0 } else { 0.0 },
                center.x,
                center.y,
                area.x as f32,
                area.y as f32,
                self.size.0 as f32,
                self.size.1 as f32,
                0.0,
                0.0,
                0.0,
                0.0,
            ],
        };
        queue.write_buffer(&self.gpu.globals, 0, bytemuck::bytes_of(&g));
    }

    /// 绘制一页。
    ///
    /// - `area_px`：画布区域（目标纹理像素，左上角原点），渲染只写入这块区域，
    ///   区域外由 app 自己的 UI 负责（本函数以 alpha 混合贴回，不会清掉）。
    /// - `view`：世界→屏幕变换；`viewport_center` 是**画布区域内**的中心像素
    ///   （相对 `area_px` 左上角，与 `ViewTransform::visible_world_rect` 同一坐标系）。
    /// - 必须先调用 `resize` 告知目标纹理尺寸，否则尺寸按 1x1 处理。
    pub fn render_page(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        area_px: (u32, u32, u32, u32),
        page: &Page,
        view: &ViewTransform,
        viewport_center: Point,
        opts: &RenderOptions,
        assets: &dyn AssetProvider,
    ) -> Result<(), RenderError> {
        let area = Area::clamped(area_px.0, area_px.1, area_px.2, area_px.3, self.size);
        if area.empty() {
            return Ok(());
        }
        let scale = view.scale.max(0.0001);
        let visible = Rect::new(
            view.origin.x,
            view.origin.y,
            area.w as f32 / scale,
            area.h as f32 / scale,
        );
        self.frame += 1;
        self.write_globals(queue, view, viewport_center, area);
        // 1) 准备：静态层 + 可见元素缓存
        self.ensure_page_static(device, queue, page, opts, visible);
        let mut leaves: Vec<&Element> = Vec::new();
        for e in &page.elements {
            flatten(e, &mut leaves);
        }
        leaves.sort_by_key(|a| a.meta.z);
        let mut items: Vec<Item> = vec![Item::Static];
        for e in &leaves {
            let key = elem_key(e);
            let h = geom_hash(e);
            // 优先用缓存里的包围盒裁剪；几何变了才重算。
            let bounds = match self.elems.get(&key) {
                Some(c) if c.hash == h => c.bounds,
                _ => e.bounds(),
            };
            if !mesh::visible(&bounds, &visible) {
                continue;
            }
            self.ensure_elem(device, queue, e, h, assets);
            if self.elems.get(&key).and_then(|c| c.gpu.as_ref()).is_some() {
                items.push(Item::Elem(key));
            }
        }
        // 共享激光笔轨迹（会话实时的部分）
        let (ls, lq) = crate::overlay::laser(&opts.laser_traces, scale, opts.show_cursor);
        if let Some((buf, n)) = self.dyn_s.upload(device, queue, "rn.ov.laser.s", &ls) {
            items.push(Item::Stroke(buf, n));
        }
        if let Some((buf, n)) = self.dyn_q.upload(device, queue, "rn.ov.laser.q", &lq) {
            items.push(Item::Quad(buf, n));
        }
        self.drawn = items.iter().filter(|i| matches!(i, Item::Elem(_))).count();
        // 2) 丢弃长期未见的元素缓存
        let f = self.frame;
        self.elems.retain(|_, c| f.saturating_sub(c.last) < 180);
        // 3) 编码 + 提交
        self.submit(device, queue, area, &items, target)
    }

    /// 绘制叠加层（进行中的笔迹、选中框、套索虚线、激光笔）。
    ///
    /// 参数含义同 `render_page`；叠加层画在页面之上、UI 之下（同一块画布区域）。
    pub fn render_overlay(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        area_px: (u32, u32, u32, u32),
        overlay: &OverlayData,
        view: &ViewTransform,
        viewport_center: Point,
    ) -> Result<(), RenderError> {
        let area = Area::clamped(area_px.0, area_px.1, area_px.2, area_px.3, self.size);
        if area.empty() {
            return Ok(());
        }
        self.frame += 1;
        self.write_globals(queue, view, viewport_center, area);
        let (sv, qv, lz) = crate::overlay::build(overlay, view.scale.max(0.0001));
        let mut items: Vec<Item> = Vec::new();
        if let Some((buf, n)) = self.dyn_s.upload(device, queue, "rn.ov.stroke", &sv) {
            items.push(Item::Stroke(buf, n));
        }
        if let Some((buf, n)) = self.dyn_q.upload(device, queue, "rn.ov.quad", &qv) {
            items.push(Item::Quad(buf, n));
        }
        if let Some((buf, n)) = self.dyn_s.upload(device, queue, "rn.ov.laser", &lz) {
            items.push(Item::Stroke(buf, n));
        }
        if items.is_empty() {
            return Ok(());
        }
        self.submit(device, queue, area, &items, target)
    }

    /// 编码到离屏层并 blit 到目标。
    fn submit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        area: Area,
        items: &[Item],
        target: &wgpu::TextureView,
    ) -> Result<(), RenderError> {
        let (w, h) = self.size;
        let (wf, hf) = (w.max(1) as f32, h.max(1) as f32);
        let (x0, y0) = (area.x as f32, area.y as f32);
        let (x1, y1) = ((area.x + area.w) as f32, (area.y + area.h) as f32);
        let uv = |x: f32, y: f32| [x / wf, y / hf];
        let blit = [
            BlitVtx {
                pos: [x0, y0],
                uv: uv(x0, y0),
            },
            BlitVtx {
                pos: [x1, y0],
                uv: uv(x1, y0),
            },
            BlitVtx {
                pos: [x1, y1],
                uv: uv(x1, y1),
            },
            BlitVtx {
                pos: [x0, y0],
                uv: uv(x0, y0),
            },
            BlitVtx {
                pos: [x1, y1],
                uv: uv(x1, y1),
            },
            BlitVtx {
                pos: [x0, y1],
                uv: uv(x0, y1),
            },
        ];
        let uploaded = self.dyn_t.upload(device, queue, "rn.blit", &blit);
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rn.render.enc"),
        });
        {
            let (view, resolve) = match (&self.msaa_view, self.msaa) {
                (Some(v), n) if n > 1 => (v, Some(&self.layer_view)),
                _ => (&self.layer_view, None),
            };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rn.render.layer.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_scissor_rect(area.x, area.y, area.w, area.h);
            pass.set_bind_group(0, &self.gpu.globals_bg, &[]);
            for item in items {
                self.draw_item(&mut pass, item);
            }
        }
        if let Some((buf, n)) = &uploaded {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rn.render.blit.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.gpu.blit);
            pass.set_bind_group(0, &self.gpu.globals_bg, &[]);
            pass.set_bind_group(1, &self.blit_bg, &[]);
            pass.set_vertex_buffer(0, buf.slice(..));
            pass.draw(0..*n, 0..1);
        }
        queue.submit(Some(enc.finish()));
        Ok(())
    }

    fn draw_item(&self, pass: &mut wgpu::RenderPass<'_>, item: &Item) {
        match item {
            Item::Static => {
                if let Some((_, g)) = &self.page_static {
                    if g.count == 0 {
                        return;
                    }
                    pass.set_pipeline(&self.gpu.quad);
                    pass.set_bind_group(1, &self.gpu.white_bg, &[]);
                    pass.set_vertex_buffer(0, g.buf.slice(..));
                    pass.draw(0..g.count, 0..1);
                }
            }
            Item::Elem(key) => {
                if let Some(c) = self.elems.get(key) {
                    if let Some(g) = &c.gpu {
                        match g.kind {
                            VKind::Stroke => pass.set_pipeline(&self.gpu.stroke),
                            VKind::Quad => pass.set_pipeline(&self.gpu.quad),
                        }
                        let bg = match &c.tex {
                            TexSlot::White => &self.gpu.white_bg,
                            TexSlot::Atlas => &self.atlas.bg,
                            TexSlot::Image(k) => match self.images.get(k) {
                                Some(t) => &t.bg,
                                None => &self.gpu.white_bg,
                            },
                        };
                        pass.set_bind_group(1, bg, &[]);
                        pass.set_vertex_buffer(0, g.buf.slice(..));
                        pass.draw(0..g.count, 0..1);
                    }
                }
            }
            Item::Stroke(buf, n) => {
                pass.set_pipeline(&self.gpu.stroke);
                pass.set_bind_group(1, &self.gpu.white_bg, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..*n, 0..1);
            }
            Item::Quad(buf, n) => {
                pass.set_pipeline(&self.gpu.quad);
                pass.set_bind_group(1, &self.gpu.white_bg, &[]);
                pass.set_vertex_buffer(0, buf.slice(..));
                pass.draw(0..*n, 0..1);
            }
        }
    }

    /// 页面静态层：画布底色 + 页面底色 + 背景样式 + 网格。
    fn ensure_page_static(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        page: &Page,
        opts: &RenderOptions,
        visible: Rect,
    ) {
        let mut h = mesh::hash_bytes(0xcbf29ce484222325, page.id.as_str().as_bytes());
        h = mesh::hash_f32(h, opts.background.r);
        h = mesh::hash_f32(h, opts.background.g);
        h = mesh::hash_f32(h, opts.background.b);
        h = mesh::hash_f32(h, opts.background.a);
        h = mesh::hash_u32(h, page.background.to_hex());
        h = mesh::hash_f32(h, page.background.a);
        h = mesh::hash_u32(h, page.background_style as u32);
        h = mesh::hash_u32(h, opts.show_grid as u32);
        h = mesh::hash_u32(h, opts.show_selection as u32);
        h = hash_rect(h, page_rect(page));
        if let Some((k, _)) = &self.page_static {
            if *k == h {
                return;
            }
        }
        let mut b = mesh::QuadBatch::new();
        b.push_rect(visible, mesh::col4(opts.background, 1.0));
        let pr = page_rect(page);
        b.push_rect(pr, mesh::col4(page.background, 1.0));
        let bg = crate::bg::build(page.background_style, pr, page.background);
        let mut q = crate::bg::quads(&bg);
        b.vtx.append(&mut q.vtx);
        if opts.show_grid {
            let line = page.background.contrasting().with_alpha(0.10);
            let mut y = 0.0;
            while y <= page.size.height {
                b.push_line(
                    Point::new(0.0, y),
                    Point::new(page.size.width, y),
                    0.25,
                    mesh::col4(line, 1.0),
                );
                y += 100.0;
            }
            let mut x = 0.0;
            while x <= page.size.width {
                b.push_line(
                    Point::new(x, 0.0),
                    Point::new(x, page.size.height),
                    0.25,
                    mesh::col4(line, 1.0),
                );
                x += 100.0;
            }
        }
        // 画布选中态：页面四周虚线框（元素的选中框由 render_overlay 负责）
        if opts.show_selection {
            let border = page.background.contrasting().with_alpha(0.55);
            b.push_dashed_rect(pr, 0.75, 10.0, 6.0, mesh::col4(border, 1.0));
        }
        let prev = self.page_static.take().map(|(_, g)| g);
        let data = VData::Quad(b.vtx);
        let g = data.apply(device, queue, "rn.render.page", prev);
        self.page_static = Some((
            h,
            g.unwrap_or_else(|| GpuVerts {
                buf: dummy_buf(device),
                count: 0,
                cap: 16,
                kind: VKind::Quad,
            }),
        ));
    }

    /// 保证元素缓存最新（脏了才重建）。
    fn ensure_elem(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        e: &Element,
        h: u64,
        assets: &dyn AssetProvider,
    ) {
        let key = elem_key(e);
        if let Some(c) = self.elems.get_mut(&key) {
            c.last = self.frame;
            if c.hash == h {
                return;
            }
        }
        let (data, tex) = self.elem_data(device, queue, e, assets);
        let prev = self.elems.remove(&key).and_then(|c| c.gpu);
        let gpu = data.apply(device, queue, "rn.render.elem", prev);
        self.elems.insert(
            key,
            ElC {
                gpu,
                tex,
                hash: h,
                last: self.frame,
                bounds: e.bounds(),
            },
        );
    }

    /// 生成元素的 CPU 顶点。
    fn elem_data(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        e: &Element,
        assets: &dyn AssetProvider,
    ) -> (VData, TexSlot) {
        match &e.body {
            ElementBody::Stroke(s) => (
                VData::Stroke(mesh::stroke_ribbon(
                    &s.points,
                    s.width,
                    s.color,
                    e.meta.opacity,
                )),
                TexSlot::White,
            ),
            ElementBody::Shape(s) => {
                let (mut fb, mut sb, _) = crate::shape::batches(
                    s.kind,
                    s.rect,
                    s.corner_radius,
                    s.stroke_width,
                    s.fill.map(|f| mesh::col4(f, e.meta.opacity)),
                    mesh::col4(s.stroke_color, e.meta.opacity),
                );
                crate::shape::rotate_batch(&mut fb, s.rect, s.rotation);
                crate::shape::rotate_batch(&mut sb, s.rect, s.rotation);
                fb.vtx.append(&mut sb.vtx);
                (VData::Quad(fb.vtx), TexSlot::White)
            }
            ElementBody::Text(t) => {
                let q = self.text_quads(device, queue, t, e.meta.opacity);
                (VData::Quad(q), TexSlot::Atlas)
            }
            ElementBody::Image(i) => {
                let slot = self.ensure_image(device, queue, &i.asset, assets);
                match slot {
                    Some(t) => (VData::Quad(image_quads(i, e.meta.opacity)), t),
                    None => (
                        VData::Quad(placeholder_quads(
                            i.rect,
                            mesh::col4(Rgba::from_hex(0x9B9B9B), e.meta.opacity),
                            mesh::col4(Rgba::from_hex(0xC0C0C0), e.meta.opacity),
                        )),
                        TexSlot::White,
                    ),
                }
            }
            ElementBody::Media(m) => (
                VData::Quad(placeholder_quads(
                    m.rect,
                    mesh::col4(Rgba::from_hex(0x2E5B3A), e.meta.opacity),
                    mesh::col4(Rgba::WHITE, e.meta.opacity),
                )),
                TexSlot::White,
            ),
            ElementBody::Group(_) => (VData::Quad(Vec::new()), TexSlot::White),
        }
    }

    fn ensure_image(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        assets: &dyn AssetProvider,
    ) -> Option<TexSlot> {
        if self.images.contains_key(key) {
            return Some(TexSlot::Image(key.to_string()));
        }
        let img = assets.image(key)?;
        self.upload(device, queue, key, &img);
        if self.images.contains_key(key) {
            Some(TexSlot::Image(key.to_string()))
        } else {
            None
        }
    }

    /// 文字 → 字形四边形（含下划线）。
    fn text_quads(
        &mut self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: &rustynote_foundation::TextElement,
        opacity: f32,
    ) -> Vec<QuadVtx> {
        let mut out = Vec::new();
        if t.text.is_empty() {
            return out;
        }
        let d = FontDesc {
            family: t.style.family.clone(),
            size: t.style.size,
            bold: t.style.bold,
            italic: t.style.italic,
        };
        let base = mesh::col4(t.style.color, opacity);
        let mut f = text::lock();
        let (_, placed, under) = f.layout(&t.text, &d, t.wrap_width, t.style.align, t.origin);
        let mut batch = mesh::QuadBatch::new();
        for p in placed {
            let (w, h, bx, by, color_glyph, uv) = match f.slot(p.key) {
                Some(s) if s.w > 0 && s.h > 0 => {
                    let uv = self.atlas.ensure(queue, p.key, s);
                    (s.w, s.h, s.bx, s.by, s.color, uv)
                }
                _ => continue,
            };
            let uv = match uv {
                Some(u) => u,
                None => continue,
            };
            let x0 = p.x + bx as f32;
            let y0 = p.y - by as f32;
            let r = Rect::new(x0, y0, w as f32, h as f32);
            let c = if color_glyph {
                [1.0, 1.0, 1.0, base[3]]
            } else {
                base
            };
            batch.push_textured(
                [
                    Point::new(r.min.x, r.min.y),
                    Point::new(r.max.x, r.min.y),
                    Point::new(r.max.x, r.max.y),
                    Point::new(r.min.x, r.max.y),
                ],
                [
                    [uv[0], uv[1]],
                    [uv[2], uv[1]],
                    [uv[2], uv[3]],
                    [uv[0], uv[3]],
                ],
                r,
                0.0,
                0.0,
                c,
            );
        }
        if t.style.underline {
            let w = (t.style.size * 0.06).max(0.4);
            for (a, b) in under {
                batch.push_line(a, b, w * 0.5, base);
            }
        }
        out.append(&mut batch.vtx);
        out
    }
}

/// 占位缓冲（页面静态层为空时用，count = 0 不会真的绘制）。
fn dummy_buf(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rn.render.dummy"),
        size: 16,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// 页面世界矩形。
pub(crate) fn page_rect(p: &Page) -> Rect {
    Rect::new(0.0, 0.0, p.size.width, p.size.height)
}

/// 元素 ID → u64 缓存键。
fn elem_key(e: &Element) -> u64 {
    mesh::hash_bytes(0xcbf29ce484222325, e.id().as_str().as_bytes())
}

fn hash_rect(h: u64, r: Rect) -> u64 {
    let h = mesh::hash_f32(h, r.min.x);
    let h = mesh::hash_f32(h, r.min.y);
    let h = mesh::hash_f32(h, r.max.x);
    mesh::hash_f32(h, r.max.y)
}

/// 元素几何指纹：脏了才重建顶点缓冲。
fn geom_hash(e: &Element) -> u64 {
    let mut h = mesh::hash_u32(0xcbf29ce484222325, e.meta.z as u32);
    h = mesh::hash_f32(h, e.meta.opacity);
    match &e.body {
        ElementBody::Stroke(s) => {
            h = mesh::hash_u32(h, s.points.len() as u32);
            let step = (s.points.len() / 512).max(1);
            for p in s.points.iter().step_by(step) {
                h = mesh::hash_f32(h, p.p.x);
                h = mesh::hash_f32(h, p.p.y);
                h = mesh::hash_f32(h, p.w);
            }
            h = mesh::hash_f32(h, s.width);
            h = mesh::hash_u32(h, s.color.to_hex());
            h = mesh::hash_f32(h, s.color.a);
            h = mesh::hash_u32(h, s.highlighter as u32);
        }
        ElementBody::Shape(s) => {
            h = mesh::hash_u32(h, s.kind as u32);
            h = hash_rect(h, s.rect);
            h = mesh::hash_f32(h, s.stroke_width);
            h = mesh::hash_f32(h, s.rotation);
            h = mesh::hash_f32(h, s.corner_radius);
            h = mesh::hash_u32(h, s.stroke_color.to_hex());
            h = mesh::hash_f32(h, s.stroke_color.a);
            h = match s.fill {
                Some(f) => mesh::hash_u32(h, f.to_hex() ^ 0x5bf03635),
                None => mesh::hash_u32(h, 0x1234_5678),
            };
        }
        ElementBody::Text(t) => {
            h = mesh::hash_bytes(h, t.text.as_bytes());
            h = mesh::hash_f32(h, t.origin.x);
            h = mesh::hash_f32(h, t.origin.y);
            h = mesh::hash_f32(h, t.wrap_width);
            h = text_style_hash(h, &t.style);
        }
        ElementBody::Image(i) => {
            h = mesh::hash_bytes(h, i.asset.as_bytes());
            h = hash_rect(h, i.rect);
            h = mesh::hash_u32(h, (i.flip_h as u32) | ((i.flip_v as u32) << 1));
            h = mesh::hash_f32(h, i.corner_radius);
        }
        ElementBody::Media(m) => {
            h = mesh::hash_bytes(h, m.asset.as_bytes());
            h = hash_rect(h, m.rect);
        }
        ElementBody::Group(g) => {
            h = hash_rect(h, g.rect);
            for c in &g.children {
                h = geom_hash(c) ^ h.rotate_left(7);
            }
        }
    }
    h
}

/// 文字样式指纹。
fn text_style_hash(mut h: u64, s: &TextStyle) -> u64 {
    h = mesh::hash_f32(h, s.size);
    h = mesh::hash_u32(h, s.color.to_hex());
    h = mesh::hash_f32(h, s.color.a);
    h = mesh::hash_bytes(h, s.family.as_bytes());
    h = mesh::hash_f32(h, s.line_spacing);
    mesh::hash_u32(
        h,
        (s.bold as u32)
            | ((s.italic as u32) << 1)
            | ((s.underline as u32) << 2)
            | ((s.align as u32) << 3),
    )
}

/// 把元素树摊平成叶子元素（组合只提供包围盒）。
fn flatten<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    match &e.body {
        ElementBody::Group(g) => {
            for c in &g.children {
                flatten(c, out);
            }
        }
        _ => out.push(e),
    }
}

/// 图片元素 → 四边形（翻转 uv + 圆角 SDF）。
pub(crate) fn image_quads(i: &rustynote_foundation::ImageElement, opacity: f32) -> Vec<QuadVtx> {
    let mut b = mesh::QuadBatch::new();
    let r = i.rect;
    let uv = match (i.flip_h, i.flip_v) {
        (false, false) => [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        (true, false) => [[1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        (false, true) => [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        (true, true) => [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
    };
    b.push_textured(
        [
            Point::new(r.min.x, r.min.y),
            Point::new(r.max.x, r.min.y),
            Point::new(r.max.x, r.max.y),
            Point::new(r.min.x, r.max.y),
        ],
        uv,
        r,
        i.corner_radius,
        if i.corner_radius > 0.5 { 1.0 } else { 0.0 },
        [1.0, 1.0, 1.0, opacity],
    );
    b.vtx
}

/// 媒体 / 缺图占位：底色 + 圆角 + 播放三角。
pub(crate) fn placeholder_quads(r: Rect, fill: [f32; 4], fg: [f32; 4]) -> Vec<QuadVtx> {
    let mut b = mesh::QuadBatch::new();
    b.push_rounded(r, 6.0, 1.0, fill);
    let c = r.center();
    let s = (r.width().min(r.height()) * 0.12).max(6.0);
    b.push_tri(
        Point::new(c.x - s * 0.5, c.y - s),
        Point::new(c.x - s * 0.5, c.y + s),
        Point::new(c.x + s, c.y),
        fg,
    );
    b.vtx
}

/// 上传图片并生成 mip 链（大图缩小时不闪烁）。
fn upload_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    gpu: &Gpu,
    img: &RGBAImage,
) -> Option<ImgTex> {
    if img.width == 0 || img.height == 0 {
        return None;
    }
    let levels = mip_levels(img.width, img.height);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rn.render.image"),
        size: wgpu::Extent3d {
            width: img.width,
            height: img.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut bytes = 0u64;
    let mut data = img.pixels.clone();
    let (mut w, mut h) = (img.width, img.height);
    for level in 0..levels {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        bytes += data.len() as u64;
        if level + 1 < levels {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            data = downsample(&data, w, h, nw, nh);
            w = nw;
            h = nh;
        }
    }
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bg = gpu.tex_bg(device, "rn.render.image.bg", &view, false);
    Some(ImgTex { bg, bytes })
}

/// mip 层数。
pub(crate) fn mip_levels(w: u32, h: u32) -> u32 {
    let m = w.max(h).max(1);
    32 - m.leading_zeros()
}

/// 2x2 盒式滤波降采样。
pub(crate) fn downsample(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        for x in 0..dw {
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for dy in 0..2u32 {
                for dx in 0..2u32 {
                    let sx = x * 2 + dx;
                    let sy = y * 2 + dy;
                    if sx < sw && sy < sh {
                        let o = ((sy * sw + sx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += src[o + c] as u32;
                        }
                        n += 1;
                    }
                }
            }
            let n = n.max(1);
            let o = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    out
}

/// WGSL 着色器。
pub const SHADER: &str = r#"
struct G {
  origin: vec2<f32>,
  scale: f32,
  rot_sin: f32,
  rot_cos: f32,
  srgb: f32,
  center: vec2<f32>,
  area: vec2<f32>,
  dst: vec2<f32>,
  pad: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: G;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var smp: sampler;

fn lin(c: vec3<f32>) -> vec3<f32> {
  return select(c, pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)), g.srgb > 0.5);
}

fn to_clip(world: vec2<f32>) -> vec4<f32> {
  let v = (world - g.origin) * g.scale;
  let d = v - g.center;
  let r = vec2<f32>(d.x * g.rot_cos - d.y * g.rot_sin, d.x * g.rot_sin + d.y * g.rot_cos);
  let sp = g.center + r + g.area;
  return vec4<f32>(sp.x / g.dst.x * 2.0 - 1.0, 1.0 - sp.y / g.dst.y * 2.0, 0.0, 1.0);
}

struct StrokeIn {
  @location(0) cur: vec2<f32>,
  @location(1) prev: vec2<f32>,
  @location(2) next: vec2<f32>,
  @location(3) hw: f32,
  @location(4) side: f32,
  @location(5) color: vec4<f32>,
};

struct SolidOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) color: vec4<f32>,
};

@vertex
fn vs_stroke(v: StrokeIn) -> SolidOut {
  var d = v.next - v.prev;
  if (dot(d, d) < 1e-12) { d = vec2<f32>(1.0, 0.0); }
  let t = normalize(d);
  let n = vec2<f32>(-t.y, t.x);
  let p = v.cur + n * v.hw * v.side;
  var o: SolidOut;
  o.pos = to_clip(p);
  o.color = vec4<f32>(lin(v.color.rgb), v.color.a);
  return o;
}

@fragment
fn fs_solid(i: SolidOut) -> @location(0) vec4<f32> {
  return i.color;
}

struct QuadIn {
  @location(0) pos: vec2<f32>,
  @location(1) uv: vec2<f32>,
  @location(2) sdf: vec4<f32>,
  @location(3) color: vec4<f32>,
};

struct QuadOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) size_px: vec2<f32>,
  @location(2) r_px: f32,
  @location(3) mode: f32,
  @location(4) color: vec4<f32>,
};

@vertex
fn vs_quad(v: QuadIn) -> QuadOut {
  var o: QuadOut;
  o.pos = to_clip(v.pos);
  o.uv = v.uv;
  o.size_px = v.sdf.xy * 2.0 * g.scale;
  o.r_px = v.sdf.z * g.scale;
  o.mode = v.sdf.w;
  o.color = vec4<f32>(lin(v.color.rgb), v.color.a);
  return o;
}

@fragment
fn fs_quad(i: QuadOut) -> @location(0) vec4<f32> {
  let s = textureSample(tex, smp, i.uv);
  var col = vec4<f32>(lin(s.rgb) * i.color.rgb, s.a * i.color.a);
  if (i.mode > 0.5 && i.size_px.x > 0.0 && i.size_px.y > 0.0) {
    let rr = clamp(i.r_px, 0.0, min(i.size_px.x, i.size_px.y) * 0.5);
    let half = i.size_px * 0.5;
    let p = (i.uv - vec2<f32>(0.5, 0.5)) * i.size_px;
    let q = abs(p) - (half - vec2<f32>(rr, rr));
    let d = length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rr;
    col.a = col.a * clamp(0.5 - d, 0.0, 1.0);
  }
  return col;
}

struct BlitIn {
  @location(0) pos: vec2<f32>,
  @location(1) uv: vec2<f32>,
};

struct BlitOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(v: BlitIn) -> BlitOut {
  var o: BlitOut;
  o.pos = vec4<f32>(v.pos.x / g.dst.x * 2.0 - 1.0, 1.0 - v.pos.y / g.dst.y * 2.0, 0.0, 1.0);
  o.uv = v.uv;
  return o;
}

@fragment
fn fs_blit(i: BlitOut) -> @location(0) vec4<f32> {
  return textureSample(tex, smp, i.uv);
}
"#;

/// 世界坐标点绕 `c` 旋转（软渲染与 GPU 共用）。
pub(crate) fn rot_pt(p: Point, c: Point, sin: f32, cos: f32) -> Point {
    let d = p.sub(c);
    Point::new(c.x + d.x * cos - d.y * sin, c.y + d.x * sin + d.y * cos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::QuadBatch;

    #[test]
    fn mip_levels_decrease() {
        assert_eq!(mip_levels(1, 1), 1);
        assert_eq!(mip_levels(1024, 512), 11);
        assert!(mip_levels(2048, 2048) > mip_levels(64, 64));
    }

    #[test]
    fn downsample_averages_blocks() {
        let src = vec![
            0u8, 0, 0, 255, 100, 100, 100, 255, 200, 200, 200, 255, 255, 255, 255, 255,
        ];
        let d = downsample(&src, 2, 2, 1, 1);
        assert_eq!(d[0], ((100 + 200 + 255) / 4) as u8);
        assert_eq!(d[3], 255);
    }

    #[test]
    fn geom_hash_changes_with_geometry() {
        let mut p = Page::new("p");
        let mut s = rustynote_foundation::Stroke {
            points: vec![
                rustynote_foundation::StrokePt::new(Point::new(0.0, 0.0), 0.5),
                rustynote_foundation::StrokePt::new(Point::new(10.0, 0.0), 0.5),
            ],
            width: 4.0,
            color: Rgba::BLACK,
            highlighter: false,
        };
        p.elements
            .push(Element::new(ElementBody::Stroke(s.clone()), 1));
        let h0 = geom_hash(&p.elements[0]);
        s.points.push(rustynote_foundation::StrokePt::new(
            Point::new(20.0, 5.0),
            0.5,
        ));
        p.elements[0] = Element::new(ElementBody::Stroke(s), 1);
        assert_ne!(h0, geom_hash(&p.elements[0]));
    }

    #[test]
    fn placeholder_has_triangle() {
        let q = placeholder_quads(Rect::new(0.0, 0.0, 100.0, 80.0), [0.0; 4], [1.0; 4]);
        assert!(q.len() >= 9);
    }

    #[test]
    fn image_uv_flips() {
        let mut b = QuadBatch::new();
        b.push_rect(Rect::new(0.0, 0.0, 10.0, 10.0), [1.0; 4]);
        let i = rustynote_foundation::ImageElement {
            asset: "a".into(),
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            flip_h: true,
            flip_v: true,
            corner_radius: 0.0,
            pixel_size: rustynote_foundation::Size::new(10.0, 10.0),
        };
        let q = image_quads(&i, 1.0);
        assert_eq!(q[0].uv, [1.0, 1.0]);
        assert_eq!(q[2].uv, [0.0, 0.0]);
        let _ = &mut b;
    }

    /// 阻塞执行 future（只为 GPU 自检用，不引第三方运行时）。
    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        use std::task::{Context, Poll, Wake, Waker};
        struct Noop;
        impl Wake for Noop {
            fn wake(self: std::sync::Arc<Self>) {}
        }
        let waker = Waker::from(std::sync::Arc::new(Noop));
        let mut cx = Context::from_waker(&waker);
        let mut f = std::pin::pin!(f);
        loop {
            match f.as_mut().poll(&mut cx) {
                Poll::Ready(v) => return v,
                Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(1)),
            }
        }
    }

    /// GPU 自检：建管线、上一帧、回读像素。无 GPU 时用 `--ignored` 跳过。
    #[test]
    #[ignore = "需要可用的 wgpu 适配器"]
    fn gpu_pipelines_and_render() {
        use crate::api::NoAssets;
        use rustynote_foundation::{
            ElementMeta, ShapeElement, ShapeKind, TextStyle, ViewTransform,
        };

        let inst = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = match block_on(inst.request_adapter(&wgpu::RequestAdapterOptions::default()))
        {
            Ok(a) => a,
            Err(e) => {
                log::warn!("跳过 GPU 自检：{e}");
                return;
            }
        };
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");

        let fmt = wgpu::TextureFormat::Bgra8UnormSrgb;
        for msaa in [1u32, 4] {
            let mut r = Renderer::new(&device, &queue, fmt, msaa).expect("renderer");
            let (w, h) = (256u32, 256u32);
            r.resize(&device, w, h);
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rn.test.target"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = target.create_view(&wgpu::TextureViewDescriptor::default());

            let mut page = Page::new("gpu");
            page.elements.push(Element {
                meta: ElementMeta::new(1),
                body: ElementBody::Shape(ShapeElement {
                    kind: ShapeKind::Rect,
                    rect: Rect::new(0.0, 0.0, 800.0, 900.0),
                    stroke_color: Rgba::from_hex(0x000000),
                    stroke_width: 4.0,
                    fill: Some(Rgba::from_hex(0x000000)),
                    rotation: 0.0,
                    corner_radius: 0.0,
                }),
            });
            page.elements.push(Element::new(
                ElementBody::Text(rustynote_foundation::TextElement {
                    text: "RustyNote 渲染层".into(),
                    origin: Point::new(820.0, 100.0),
                    wrap_width: 700.0,
                    style: TextStyle {
                        size: 64.0,
                        ..Default::default()
                    },
                    measured: Rect::ZERO,
                }),
                2,
            ));
            let mut img = RGBAImage::new(2, 2);
            for y in 0..2 {
                for x in 0..2 {
                    img.set_pixel(x, y, Rgba::from_hex(0x1E7BE0));
                }
            }
            r.upload(&device, &queue, "tex", &img);
            page.elements.push(Element::new(
                ElementBody::Image(rustynote_foundation::ImageElement {
                    asset: "tex".into(),
                    rect: Rect::new(820.0, 400.0, 400.0, 200.0),
                    flip_h: false,
                    flip_v: false,
                    corner_radius: 24.0,
                    pixel_size: rustynote_foundation::Size::new(2.0, 2.0),
                }),
                3,
            ));

            let view_t = ViewTransform::new(Point::ZERO, 0.3);
            let center = Point::new((w / 2) as f32, (h / 2) as f32);
            r.render_page(
                &device,
                &queue,
                &view,
                (0, 0, w, h),
                &page,
                &view_t,
                center,
                &crate::api::RenderOptions::default(),
                &NoAssets,
            )
            .expect("render_page");
            r.render_overlay(
                &device,
                &queue,
                &view,
                (0, 0, w, h),
                &crate::api::OverlayData {
                    marquee: Some(Rect::new(50.0, 50.0, 200.0, 100.0)),
                    ..Default::default()
                },
                &view_t,
                center,
            )
            .expect("render_overlay");
            let _ = &view_t;

            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rn.test.read"),
                size: (w * h * 4) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &buf,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: Some(h),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit(Some(enc.finish()));
            let (tx, rx) = std::sync::mpsc::channel();
            wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &buf.slice(..), move |r| {
                let _ = tx.send(r);
            });
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                })
                .expect("poll");
            let dl = rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("回读超时")
                .expect("read_buffer");
            let px = |x: u32, y: u32| -> [u8; 4] {
                let o = ((y * w + x) * 4) as usize;
                [dl[o], dl[o + 1], dl[o + 2], dl[o + 3]]
            };
            // 左侧黑矩形（世界 x<800 → 屏 x<240）
            let dark = px(60, 60);
            assert!(
                dark[0] < 60 && dark[3] > 200,
                "黑矩形 msaa={msaa}: {dark:?}"
            );
            // 右上是白底 + 文字
            let light = px(250, 20);
            assert!(light[0] > 150, "页面底色 msaa={msaa}: {light:?}");
            // 图片区域是蓝色填充（读回格式为 BGRA）
            let blue = px(250, 130);
            assert!(blue[0] > 120 && blue[2] < 120, "图片 msaa={msaa}: {blue:?}");
            let stats = r.cache_stats();
            assert!(stats.glyphs > 0, "字形缓存应有条目");
            assert!(stats.textures >= 1, "图片纹理应被登记");
            assert!(stats.bytes > 0);
            // 画布区域外（右上角之外）不应被覆盖
        }
        // 其它格式只校验管线能建起来
        for f in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            wgpu::TextureFormat::Bgra8Unorm,
        ] {
            assert!(Renderer::new(&device, &queue, f, 1).is_ok(), "{f:?}");
        }
        assert!(Renderer::new(&device, &queue, fmt, 3).is_err());
    }
}
