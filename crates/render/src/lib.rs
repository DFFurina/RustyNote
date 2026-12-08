//! RustyNote 渲染层：wgpu 笔迹 / 图形 / 文字绘制，字形缓存，软渲染回退。
//!
//! 三层结构：
//! - `mesh` / `shape` / `bg` / `overlay`：纯逻辑几何（顶点、三角化、背景线、叠加层），可单测；
//! - `text`：fontdb 系统字体 + cosmic-text 排版 + 字形位图缓存；
//! - `gpu` / `soft`：两条绘制后端，共用上面的几何公式。
//!
//! 用法（app 层）：
//! ```text
//! # use rustynote_render::{Renderer, RenderOptions, OverlayData, AssetProvider};
//! # fn demo(device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, page: &rustynote_foundation::Page, assets: &dyn AssetProvider) {
//! let mut r = Renderer::new(device, queue, wgpu::TextureFormat::Bgra8UnormSrgb, 4).unwrap();
//! r.resize(device, 1920, 1080);
//! let view_t = rustynote_foundation::ViewTransform::new(rustynote_foundation::Point::ZERO, 1.0);
//! r.render_page(
//!     device, queue, view, (0, 0, 1280, 720), page, &view_t,
//!     rustynote_foundation::Point::new(640.0, 360.0),
//!     &RenderOptions::default(), assets,
//! ).unwrap();
//! r.render_overlay(device, queue, view, (0, 0, 1280, 720), &OverlayData::default(), &view_t,
//!     rustynote_foundation::Point::new(640.0, 360.0)).unwrap();
//! # }
//! ```

mod api;
mod bg;
mod err;
mod gpu;
mod mesh;
mod overlay;
mod shape;
mod soft;
mod text;

pub use api::{
    AssetProvider, CacheStats, FontDesc, NoAssets, OverlayData, RGBAImage, RenderOptions,
    TextMeasure,
};
pub use err::RenderError;
pub use gpu::Renderer;
pub use text::GlyphSlot;

/// 供 app 层复用的背景样式几何（例如缩略图预览）。
pub use bg::{BgDot, BgGeom, BgLine};

/// 图形几何（例如命中测试扩展、缩略图）。
pub use shape::{PathPart, ShapeGeom};

/// 笔迹顶点与四边形批量（例如自定义叠加层、离线几何校验）。
pub use mesh::{stroke_vertex_pos, QuadBatch, QuadVtx, StrokeVtx};

/// 叠加层几何。
pub use overlay::Batches;

/// 当前选用的系统字体族名（中文字体优先，空字体栈时的默认族）。
pub fn default_font_family() -> String {
    text::lock().sans().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::{
        BackgroundStyle, Element, ElementBody, ElementMeta, Page, Point, Rect, Rgba, ShapeElement,
        ShapeKind, Stroke, StrokePt, TextStyle, ViewTransform,
    };
    use std::sync::Arc;

    struct Mem(std::collections::HashMap<String, Arc<RGBAImage>>);

    impl AssetProvider for Mem {
        fn image(&self, key: &str) -> Option<Arc<RGBAImage>> {
            self.0.get(key).cloned()
        }
    }

    #[test]
    fn render_options_default_is_sane() {
        let o = RenderOptions::default();
        assert!(o.show_selection);
        assert!(o.laser_traces.is_empty());
        assert!(o.background.a > 0.0);
    }

    #[test]
    fn rgba_image_helpers() {
        let mut img = RGBAImage::new(4, 4);
        img.set_pixel(1, 2, Rgba::from_hex(0x1E7BE0));
        assert_eq!(img.pixel(1, 2).to_hex(), 0x1E7BE0);
        assert!((img.pixel(1, 2).a - 1.0).abs() < 1e-6);
        assert_eq!(img.bytes(), 64);
        assert!(RGBAImage::from_pixels(2, 2, vec![0; 8]).is_none());
    }

    #[test]
    fn view_transform_matches_world_to_screen() {
        let v = ViewTransform::new(Point::new(10.0, 20.0), 2.0);
        let c = Point::new(400.0, 300.0);
        let s = v.world_to_screen(Point::new(110.0, 120.0), c);
        assert!((s.x - 200.0).abs() < 1e-3);
        assert!((s.y - 200.0).abs() < 1e-3);
    }

    #[test]
    fn offscreen_matches_scale_and_hosts_all_styles() {
        for style in BackgroundStyle::ALL {
            let mut p = Page::new("s");
            p.background_style = style;
            p.size = rustynote_foundation::Size::new(400.0, 200.0);
            let img =
                Renderer::render_page_offscreen(&p, 0.5, &RenderOptions::default(), &NoAssets)
                    .unwrap();
            assert_eq!((img.width, img.height), (200, 100));
            assert!(img.pixels.iter().any(|b| *b != 0), "{style:?} 全透明");
        }
    }

    #[test]
    fn offscreen_image_asset_is_used() {
        // 2x2 红图；采样应带红
        let mut img = RGBAImage::new(2, 2);
        for y in 0..2 {
            for x in 0..2 {
                img.set_pixel(x, y, Rgba::from_hex(0xE02020));
            }
        }
        let mut m = std::collections::HashMap::new();
        m.insert("tex".to_string(), Arc::new(img));
        let assets = Mem(m);
        let mut p = Page::new("i");
        p.background = Rgba::from_hex(0xFFFFFF);
        p.elements.push(Element {
            meta: ElementMeta::new(1),
            body: ElementBody::Image(rustynote_foundation::ImageElement {
                asset: "tex".into(),
                rect: Rect::new(0.0, 0.0, 200.0, 100.0),
                flip_h: false,
                flip_v: false,
                corner_radius: 0.0,
                pixel_size: rustynote_foundation::Size::new(2.0, 2.0),
            }),
        });
        let out =
            Renderer::render_page_offscreen(&p, 0.5, &RenderOptions::default(), &assets).unwrap();
        let c = out.pixel(50, 25);
        assert!(c.r > 0.7 && c.g < 0.4, "{c:?}");
    }

    #[test]
    fn page_with_many_elements_renders() {
        let mut p = Page::new("many");
        p.size = rustynote_foundation::Size::new(800.0, 600.0);
        for i in 0..200 {
            let x = (i % 20) as f32 * 40.0;
            let y = (i / 20) as f32 * 60.0;
            p.elements.push(Element::new(
                ElementBody::Stroke(Stroke {
                    points: vec![
                        StrokePt::new(Point::new(x, y), 0.4),
                        StrokePt::new(Point::new(x + 30.0, y + 40.0), 0.8),
                    ],
                    width: 3.0,
                    color: Rgba::BLACK,
                    highlighter: false,
                }),
                i,
            ));
        }
        p.elements.push(Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Star,
                rect: Rect::new(10.0, 10.0, 60.0, 60.0),
                stroke_color: Rgba::from_hex(0xF5A623),
                stroke_width: 3.0,
                fill: Some(Rgba::from_hex(0xF8E71C)),
                rotation: 0.5,
                corner_radius: 0.0,
            }),
            999,
        ));
        p.elements.push(Element::new(
            ElementBody::Text(rustynote_foundation::TextElement {
                text: "大量元素压力测试".into(),
                origin: Point::new(20.0, 500.0),
                wrap_width: 400.0,
                style: TextStyle {
                    size: 24.0,
                    ..Default::default()
                },
                measured: Rect::ZERO,
            }),
            1000,
        ));
        let img =
            Renderer::render_page_offscreen(&p, 0.5, &RenderOptions::default(), &NoAssets).unwrap();
        assert_eq!((img.width, img.height), (400, 300));
        let dark = img.pixels.chunks_exact(4).filter(|p| p[3] == 255).count();
        assert!(dark > 1000);
    }

    #[test]
    fn text_measure_public_path() {
        // 不依赖 Renderer 实例（无 GPU），直接走字体系统
        let mut f = text::lock();
        let m = f.measure(
            "中英混排 RustyNote",
            &FontDesc {
                family: String::new(),
                size: 20.0,
                bold: false,
                italic: false,
            },
            0.0,
        );
        assert!(m.width > 0.0 && m.height > 0.0 && m.lines == 1);
    }
}
