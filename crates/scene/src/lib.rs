//! RustyNote 场景层。
//!
//! 职责：文档状态、撤销重做、资源库、`.rnote` 读写、导出（PNG / PDF）。
//! 渲染与 UI 只读地消费这里的数据结构，所有修改都经过 `Scene` 的方法。

pub mod assets;
pub mod enbx;
pub mod error;
pub mod history;
pub mod jpeg;
pub mod pdf;
pub mod png;
pub mod rnote_file;
pub mod scene;

pub use assets::{content_key, image_ext, mime_of, AssetStats, AssetStore, Bitmap};
pub use error::{Result, SceneError};
pub use history::{Change, ChangeBuilder, History, HistoryStats, MAX_HISTORY, MAX_SNAPSHOT_ELEMS};
pub use png::{render_all_pages_cpu, render_page_cpu, ExportOptions};
pub use rnote_file::{
    load as load_deck, load_bytes as load_deck_bytes, read_manifest, save as save_deck, Manifest,
};
pub use scene::{element_with_id, now_secs, simplify, texture_key, Scene, SceneStats, Selection};

pub use rustynote_foundation as base;

/// 导出为 PDF（多页）。
///
/// `jpeg_quality` 为 0 时改用无损 RGB 流（体积更大）。
pub fn export_pdf(
    scene: &Scene,
    opts: &ExportOptions,
    jpeg_quality: u8,
    dpi: f32,
) -> Result<Vec<u8>> {
    let dpi = if dpi.is_finite() && dpi > 1.0 {
        dpi
    } else {
        96.0
    };
    let mut pages = Vec::with_capacity(scene.page_count());
    for i in 0..scene.page_count() {
        let Some(page) = scene.page(i) else { continue };
        let bmp = render_page_cpu(page, opts, |k| {
            scene.assets().bitmap(k).map(|a| (*a).clone())
        })?;
        let (wpt, hpt) = pdf::page_size_pt(bmp.width, bmp.height, dpi);
        let data = if jpeg_quality > 0 {
            let j = jpeg::encode_jpeg(&bmp.rgba, bmp.width, bmp.height, jpeg_quality)?;
            pdf::PdfImageData::Jpeg(j)
        } else {
            // 去掉 alpha，转 RGB
            let mut rgb = Vec::with_capacity((bmp.width * bmp.height * 3) as usize);
            for px in bmp.rgba.chunks_exact(4) {
                rgb.push(px[0]);
                rgb.push(px[1]);
                rgb.push(px[2]);
            }
            pdf::PdfImageData::Rgb(rgb)
        };
        pages.push(pdf::PdfPage {
            width_pt: wpt,
            height_pt: hpt,
            image: pdf::PdfImage {
                data,
                width: bmp.width,
                height: bmp.height,
            },
        });
    }
    let meta = pdf::PdfMeta {
        title: scene.deck_title().to_string(),
        author: if scene.deck().author.is_empty() {
            "DFFurina".into()
        } else {
            scene.deck().author.clone()
        },
        subject: "RustyNote 课件导出".into(),
        producer: format!("RustyNote {}", rustynote_foundation::VERSION),
        creator: "RustyNote".into(),
    };
    Ok(pdf::write_pdf(&pages, &meta))
}

/// 导出单页 PNG。
pub fn export_png(scene: &Scene, page_idx: usize, opts: &ExportOptions) -> Result<Vec<u8>> {
    let page = scene.page(page_idx).ok_or(SceneError::PageOutOfRange {
        index: page_idx,
        pages: scene.page_count(),
    })?;
    let bmp = render_page_cpu(page, opts, |k| {
        scene.assets().bitmap(k).map(|a| (*a).clone())
    })?;
    bmp.encode_png()
}

/// 页面缩略图（供 UI 页面栏）。
pub fn page_thumbnail(scene: &Scene, page_idx: usize, max_edge: u32) -> Result<Bitmap> {
    let page = scene.page(page_idx).ok_or(SceneError::PageOutOfRange {
        index: page_idx,
        pages: scene.page_count(),
    })?;
    png::page_thumbnail(page, max_edge, |k| {
        scene.assets().bitmap(k).map(|a| (*a).clone())
    })
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use rustynote_foundation::{PenStyle, Point, StrokePt};

    fn scene_with_two_pages() -> Scene {
        let mut s = Scene::new();
        s.set_title("导出测试");
        s.commit_stroke(
            vec![
                StrokePt::new(Point::new(20.0, 20.0), 0.5),
                StrokePt::new(Point::new(200.0, 120.0), 0.5),
            ],
            PenStyle::default(),
        );
        s.add_page();
        s.commit_stroke(
            vec![
                StrokePt::new(Point::new(30.0, 30.0), 0.5),
                StrokePt::new(Point::new(300.0, 200.0), 0.5),
            ],
            PenStyle::default(),
        );
        s
    }

    #[test]
    fn export_pdf_multi_page() {
        let s = scene_with_two_pages();
        let opts = ExportOptions {
            scale: 1.0,
            ..Default::default()
        };
        let pdf = export_pdf(&s, &opts, 80, 96.0).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.7\n"));
        let t = String::from_utf8_lossy(&pdf);
        assert!(t.contains("/Count 2"));
        assert!(t.contains("/DCTDecode"));
        assert!(t.contains("/Author (DFFurina)") || t.contains("/Author ("));
    }

    #[test]
    fn export_pdf_lossless_variant() {
        let s = scene_with_two_pages();
        let opts = ExportOptions {
            scale: 0.5,
            ..Default::default()
        };
        let pdf = export_pdf(&s, &opts, 0, 96.0).unwrap();
        let t = String::from_utf8_lossy(&pdf);
        assert!(t.contains("/Filter /FlateDecode"));
    }

    #[test]
    fn export_png_single_page() {
        let s = scene_with_two_pages();
        let opts = ExportOptions {
            scale: 1.0,
            ..Default::default()
        };
        let png = export_png(&s, 1, &opts).unwrap();
        let bmp = Bitmap::decode_bytes(&png).unwrap();
        assert_eq!(bmp.width, 1600);
    }

    #[test]
    fn thumbnail_pipeline() {
        let s = scene_with_two_pages();
        let t = page_thumbnail(&s, 0, 120).unwrap();
        assert!(t.width <= 120 && t.height <= 120);
    }

    #[test]
    fn save_then_export_roundtrip() {
        let dir = std::env::temp_dir().join(format!("rnote_int_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.rnote");
        let s = scene_with_two_pages();
        save_deck(&s, &p).unwrap();
        let back = load_deck(&p, Some(&dir.join("cache"))).unwrap();
        assert_eq!(back.page_count(), 2);
        let pdf = export_pdf(
            &back,
            &ExportOptions {
                scale: 1.0,
                ..Default::default()
            },
            70,
            96.0,
        )
        .unwrap();
        assert!(pdf.len() > 1000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
