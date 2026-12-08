//! 资源库：图片 / 音视频 / 附件。
//!
//! 资源以内容哈希为键，天然去重；内存里保留一份可淘汰的像素缓存（LRU），
//! 落盘时每个资源单独存一个文件，避免课件文件膨胀。

use crate::error::{Result, SceneError};
use rustynote_foundation::AssetRef;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// 解码后的位图（RGBA8）。
#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bitmap")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

impl Bitmap {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let expect = width as usize * height as usize * 4;
        if rgba.len() != expect {
            return Err(SceneError::Image(format!(
                "rgba len {} != {}x{}x4",
                rgba.len(),
                width,
                height
            )));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// 从 PNG / JPEG / WebP / GIF / BMP 字节解码。
    pub fn decode_bytes(bytes: &[u8]) -> Result<Self> {
        let fmt = image::guess_format(bytes).map_err(|e| SceneError::Image(e.to_string()))?;
        let img = image::load_from_memory_with_format(bytes, fmt)
            .map_err(|e| SceneError::Image(e.to_string()))?;
        let rgba = img.to_rgba8();
        Ok(Self {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        })
    }

    pub fn decode_file(p: &Path) -> Result<Self> {
        let bytes = std::fs::read(p)?;
        Self::decode_bytes(&bytes)
    }

    pub fn encode_png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc
                .write_header()
                .map_err(|e| SceneError::Image(e.to_string()))?;
            w.write_image_data(&self.rgba)
                .map_err(|e| SceneError::Image(e.to_string()))?;
        }
        Ok(out)
    }

    /// 双线性缩放。
    pub fn scale_to(&self, w: u32, h: u32) -> Bitmap {
        if w == 0 || h == 0 {
            return Bitmap {
                width: w.max(1),
                height: h.max(1),
                rgba: vec![0; (w.max(1) as usize) * (h.max(1) as usize) * 4],
            };
        }
        if w == self.width && h == self.height {
            return self.clone();
        }
        let mut out = vec![0u8; w as usize * h as usize * 4];
        let sx = self.width as f32 / w as f32;
        let sy = self.height as f32 / h as f32;
        for y in 0..h {
            let fy = (y as f32 + 0.5) * sy - 0.5;
            let y0 = fy.floor().max(0.0) as u32;
            let y1 = (y0 + 1).min(self.height.saturating_sub(1));
            let ty = (fy - y0 as f32).clamp(0.0, 1.0);
            for x in 0..w {
                let fx = (x as f32 + 0.5) * sx - 0.5;
                let x0 = fx.floor().max(0.0) as u32;
                let x1 = (x0 + 1).min(self.width.saturating_sub(1));
                let tx = (fx - x0 as f32).clamp(0.0, 1.0);
                let i00 = ((y0 * self.width + x0) * 4) as usize;
                let i10 = ((y0 * self.width + x1) * 4) as usize;
                let i01 = ((y1 * self.width + x0) * 4) as usize;
                let i11 = ((y1 * self.width + x1) * 4) as usize;
                let o = ((y * w + x) * 4) as usize;
                for c in 0..4 {
                    let a = self.rgba[i00 + c] as f32;
                    let b = self.rgba[i10 + c] as f32;
                    let cc = self.rgba[i01 + c] as f32;
                    let d = self.rgba[i11 + c] as f32;
                    let top = a + (b - a) * tx;
                    let bot = cc + (d - cc) * tx;
                    out[o + c] = (top + (bot - top) * ty).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Bitmap {
            width: w,
            height: h,
            rgba: out,
        }
    }

    /// 缩略图（保持比例，长边不超过 max_edge）。
    pub fn thumbnail(&self, max_edge: u32) -> Bitmap {
        let long = self.width.max(self.height);
        if long <= max_edge || long == 0 {
            return self.clone();
        }
        let k = max_edge as f32 / long as f32;
        let w = ((self.width as f32 * k).round() as u32).max(1);
        let h = ((self.height as f32 * k).round() as u32).max(1);
        self.scale_to(w, h)
    }

    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }
}

/// 资源键 = 内容哈希前缀 + 扩展名。
pub fn content_key(bytes: &[u8], ext: &str) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    let hex: String = d.iter().take(12).map(|b| format!("{b:02x}")).collect();
    if ext.is_empty() {
        hex
    } else {
        format!("{hex}.{}", ext.trim_start_matches('.'))
    }
}

/// 探测图片扩展名。
pub fn image_ext(bytes: &[u8]) -> &'static str {
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => "png",
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::WebP) => "webp",
        Ok(image::ImageFormat::Gif) => "gif",
        Ok(image::ImageFormat::Bmp) => "bmp",
        _ => "bin",
    }
}

/// 像素缓存条目。
struct Cached {
    bmp: std::sync::Arc<Bitmap>,
    last_used: u64,
    bytes: usize,
}

/// 资源仓库。
///
/// * `bytes`：键 → 原始文件字节（小文件常驻）。
/// * `pixels`：键 → 解码后位图（LRU 淘汰）。
pub struct AssetStore {
    refs: HashMap<String, AssetRef>,
    bytes: HashMap<String, Vec<u8>>,
    pixels: HashMap<String, Cached>,
    tick: u64,
    pixel_budget: usize,
    pixel_used: usize,
    /// 外部落盘目录（打开 .rnote 后指向解包目录；未落盘时为 None，资源只在内存）。
    dir: Option<PathBuf>,
}

impl Default for AssetStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetStore {
    /// 默认像素预算 512MB：足够放满 1080p 的几十张图，超出即淘汰。
    pub const DEFAULT_PIXEL_BUDGET: usize = 512 * 1024 * 1024;

    pub fn new() -> Self {
        Self {
            refs: HashMap::new(),
            bytes: HashMap::new(),
            pixels: HashMap::new(),
            tick: 0,
            pixel_budget: Self::DEFAULT_PIXEL_BUDGET,
            pixel_used: 0,
            dir: None,
        }
    }

    pub fn with_pixel_budget(budget: usize) -> Self {
        let mut s = Self::new();
        s.pixel_budget = budget.max(1024 * 1024);
        s
    }

    pub fn set_dir(&mut self, dir: Option<PathBuf>) {
        self.dir = dir;
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// 导入图片字节：去重后登记，返回资源键。
    pub fn insert_image_bytes(&mut self, bytes: &[u8]) -> Result<String> {
        let ext = image_ext(bytes);
        let key = content_key(bytes, ext);
        if self.refs.contains_key(&key) {
            return Ok(key);
        }
        // 立刻解码一次，拿到尺寸；解码失败直接报错，避免课件里存坏资源。
        let bmp = Bitmap::decode_bytes(bytes)?;
        let bmp = std::sync::Arc::new(bmp);
        let r = AssetRef {
            key: key.clone(),
            file: key.clone(),
            mime: mime_of(ext).to_string(),
            bytes: bytes.len() as u64,
        };
        self.refs.insert(key.clone(), r);
        self.bytes.insert(key.clone(), bytes.to_vec());
        self.put_pixels(&key, bmp);
        Ok(key)
    }

    pub fn insert_file(&mut self, p: &Path) -> Result<String> {
        let bytes = std::fs::read(p)?;
        self.insert_image_bytes(&bytes)
    }

    /// 直接插入已解码位图（截图、录制帧用）。
    pub fn insert_bitmap(&mut self, bmp: Bitmap) -> Result<String> {
        let png = bmp.encode_png()?;
        let key = content_key(&png, "png");
        if !self.refs.contains_key(&key) {
            let r = AssetRef {
                key: key.clone(),
                file: key.clone(),
                mime: "image/png".into(),
                bytes: png.len() as u64,
            };
            self.refs.insert(key.clone(), r);
            self.bytes.insert(key.clone(), png);
        }
        self.put_pixels(&key, std::sync::Arc::new(bmp));
        Ok(key)
    }

    fn put_pixels(&mut self, key: &str, bmp: std::sync::Arc<Bitmap>) {
        self.tick += 1;
        let bytes = bmp.bytes();
        if let Some(old) = self.pixels.insert(
            key.to_string(),
            Cached {
                bmp,
                last_used: self.tick,
                bytes,
            },
        ) {
            self.pixel_used = self.pixel_used.saturating_sub(old.bytes);
        }
        self.pixel_used += bytes;
        self.evict_if_needed();
    }

    fn evict_if_needed(&mut self) {
        // 至少保留 1 张，否则同一帧内反复解码会带来抖动
        while self.pixel_used > self.pixel_budget && self.pixels.len() > 1 {
            // 淘汰最久未用的
            let victim = self
                .pixels
                .iter()
                .min_by_key(|(_, c)| c.last_used)
                .map(|(k, _)| k.clone());
            match victim {
                Some(k) => {
                    if let Some(c) = self.pixels.remove(&k) {
                        self.pixel_used = self.pixel_used.saturating_sub(c.bytes);
                    }
                }
                None => break,
            }
        }
    }

    /// 取位图。
    ///
    /// 命中像素缓存直接返回；未命中时尝试用内存里的原始字节即时解码
    /// （不写回缓存，因为本方法只拿 `&self`）。打开课件后走 `load_from_dir`
    /// 的资源都在 `bytes` 里，所以导出路径不会丢图；需要缓存就别用这个，
    /// 用 `ensure_loaded` 或 `Scene::preload_assets`。
    pub fn bitmap(&self, key: &str) -> Option<std::sync::Arc<Bitmap>> {
        if let Some(c) = self.pixels.get(key) {
            return Some(c.bmp.clone());
        }
        let raw = self.bytes.get(key)?;
        match Bitmap::decode_bytes(raw) {
            Ok(b) => Some(std::sync::Arc::new(b)),
            Err(e) => {
                log::warn!("资源 {key} 解码失败：{e}");
                None
            }
        }
    }

    /// 刷新使用时间戳（渲染时每帧对可见资源调用即可）。
    pub fn touch(&mut self, key: &str) {
        self.tick += 1;
        if let Some(c) = self.pixels.get_mut(key) {
            c.last_used = self.tick;
        }
    }

    /// 确保位图可用（必要时解码 / 从磁盘加载）。
    pub fn ensure_loaded(&mut self, key: &str) -> Result<std::sync::Arc<Bitmap>> {
        if let Some(c) = self.pixels.get(key) {
            return Ok(c.bmp.clone());
        }
        let bytes = if let Some(b) = self.bytes.get(key) {
            b.clone()
        } else if let Some(dir) = &self.dir {
            let p = dir.join(key);
            if !p.exists() {
                return Err(SceneError::AssetMissing(key.to_string()));
            }
            let mut f = std::fs::File::open(&p)?;
            let mut v = Vec::new();
            f.read_to_end(&mut v)?;
            v
        } else {
            return Err(SceneError::AssetMissing(key.to_string()));
        };
        let bmp = Bitmap::decode_bytes(&bytes)?;
        let arc = std::sync::Arc::new(bmp);
        self.put_pixels(key, arc.clone());
        Ok(arc)
    }

    /// 直接登记一条已存在的资源（打开课件时用，不做解码，节省启动时间）。
    pub fn insert_raw_ref(&mut self, r: AssetRef, bytes: Vec<u8>) {
        let key = r.key.clone();
        self.refs.insert(key.clone(), r);
        self.bytes.insert(key, bytes);
    }

    pub fn raw(&self, key: &str) -> Option<&[u8]> {
        self.bytes.get(key).map(|v| v.as_slice())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.refs.contains_key(key)
    }

    pub fn refs(&self) -> Vec<AssetRef> {
        let mut v: Vec<AssetRef> = self.refs.values().cloned().collect();
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v
    }

    pub fn len(&self) -> usize {
        self.refs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.refs.is_empty()
    }

    /// 移除未被引用的资源（`keep` 是仍被元素引用的键集合）。
    pub fn gc(&mut self, keep: &std::collections::HashSet<String>) -> Vec<String> {
        let dead: Vec<String> = self
            .refs
            .keys()
            .filter(|k| !keep.contains(*k))
            .cloned()
            .collect();
        for k in &dead {
            self.refs.remove(k);
            self.bytes.remove(k);
            if let Some(c) = self.pixels.remove(k) {
                self.pixel_used = self.pixel_used.saturating_sub(c.bytes);
            }
        }
        dead
    }

    /// 把所有资源写到目录（用于打包 / 另存）。
    pub fn write_all_to(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        for (k, v) in &self.bytes {
            std::fs::write(dir.join(k), v)?;
        }
        Ok(())
    }

    /// 从目录加载资源（打开课件时用）。
    pub fn load_from_dir(&mut self, dir: &Path) -> Result<()> {
        if !dir.exists() {
            return Ok(());
        }
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            if !e.file_type()?.is_file() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let bytes = std::fs::read(e.path())?;
            let ext = name.rsplit('.').next().unwrap_or("bin").to_string();
            let r = AssetRef {
                key: name.clone(),
                file: name.clone(),
                mime: mime_of(&ext).to_string(),
                bytes: bytes.len() as u64,
            };
            self.refs.insert(name.clone(), r);
            self.bytes.insert(name, bytes);
        }
        self.dir = Some(dir.to_path_buf());
        Ok(())
    }

    pub fn stats(&self) -> AssetStats {
        AssetStats {
            count: self.refs.len(),
            raw_bytes: self.bytes.values().map(|v| v.len() as u64).sum(),
            pixel_bytes: self.pixel_used as u64,
            cached_bitmaps: self.pixels.len(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AssetStats {
    pub count: usize,
    pub raw_bytes: u64,
    pub pixel_bytes: u64,
    pub cached_bitmaps: usize,
}

pub fn mime_of(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_png(w: u32, h: u32, seed: u8) -> Vec<u8> {
        let bmp = Bitmap {
            width: w,
            height: h,
            rgba: (0..(w * h * 4))
                .map(|i| (i as u8).wrapping_add(seed))
                .collect(),
        };
        bmp.encode_png().unwrap()
    }

    #[test]
    fn content_key_stable_and_dedup() {
        let a = mk_png(4, 4, 1);
        let b = mk_png(4, 4, 1);
        assert_eq!(content_key(&a, "png"), content_key(&b, "png"));
        let c = mk_png(4, 4, 2);
        assert_ne!(content_key(&a, "png"), content_key(&c, "png"));
    }

    #[test]
    fn insert_and_fetch_bitmap() {
        let mut s = AssetStore::new();
        let png = mk_png(8, 6, 3);
        let k = s.insert_image_bytes(&png).unwrap();
        assert!(s.contains(&k));
        let b = s.bitmap(&k).unwrap();
        assert_eq!((b.width, b.height), (8, 6));
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn insert_dedups() {
        let mut s = AssetStore::new();
        let png = mk_png(5, 5, 7);
        let k1 = s.insert_image_bytes(&png).unwrap();
        let k2 = s.insert_image_bytes(&png).unwrap();
        assert_eq!(k1, k2);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn scale_preserves_dimensions() {
        let src = Bitmap {
            width: 10,
            height: 20,
            rgba: vec![128; 10 * 20 * 4],
        };
        let d = src.scale_to(5, 10);
        assert_eq!((d.width, d.height), (5, 10));
        assert_eq!(d.rgba.len(), 5 * 10 * 4);
    }

    #[test]
    fn thumbnail_keeps_aspect() {
        let src = Bitmap {
            width: 400,
            height: 200,
            rgba: vec![0; 400 * 200 * 4],
        };
        let t = src.thumbnail(100);
        assert!(t.width <= 100 && t.height <= 100);
        assert_eq!((t.width, t.height), (100, 50));
    }

    #[test]
    fn png_roundtrip_pixels() {
        let src = Bitmap {
            width: 3,
            height: 2,
            rgba: vec![
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                24,
            ],
        };
        let png = src.encode_png().unwrap();
        let back = Bitmap::decode_bytes(&png).unwrap();
        assert_eq!(back.rgba, src.rgba);
    }

    #[test]
    fn lru_evicts_over_budget() {
        // 预算 1MB，塞多张 512x512（每张 1MB）
        let mut s = AssetStore::with_pixel_budget(1024 * 1024);
        for i in 0..4u8 {
            let png = mk_png(512, 512, i * 17);
            s.insert_image_bytes(&png).unwrap();
        }
        let st = s.stats();
        assert!(
            st.pixel_bytes <= 1024 * 1024,
            "pixel_bytes={}",
            st.pixel_bytes
        );
        assert!(st.cached_bitmaps <= 2);
    }

    #[test]
    fn gc_removes_unreferenced() {
        let mut s = AssetStore::new();
        let k1 = s.insert_image_bytes(&mk_png(2, 2, 1)).unwrap();
        let k2 = s.insert_image_bytes(&mk_png(2, 2, 9)).unwrap();
        let mut keep = std::collections::HashSet::new();
        keep.insert(k1.clone());
        let dead = s.gc(&keep);
        assert_eq!(dead, vec![k2.clone()]);
        assert!(s.contains(&k1));
        assert!(!s.contains(&k2));
    }

    #[test]
    fn write_and_load_dir() {
        let dir = std::env::temp_dir().join(format!("rnote_asset_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = AssetStore::new();
        let k = s.insert_image_bytes(&mk_png(4, 4, 5)).unwrap();
        s.write_all_to(&dir).unwrap();
        let mut s2 = AssetStore::new();
        s2.load_from_dir(&dir).unwrap();
        assert!(s2.contains(&k));
        let b = s2.ensure_loaded(&k).unwrap();
        assert_eq!(b.width, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_bitmap_len_rejected() {
        assert!(Bitmap::new(2, 2, vec![0; 8]).is_err());
        assert!(Bitmap::new(2, 2, vec![0; 16]).is_ok());
    }

    #[test]
    fn missing_asset_errors() {
        let s = AssetStore::new();
        assert!(s.bitmap("nope").is_none());
        let mut s2 = AssetStore::new();
        assert!(s2.ensure_loaded("nope").is_err());
    }

    #[test]
    fn insert_bitmap_via_encode() {
        let mut s = AssetStore::new();
        let bmp = Bitmap {
            width: 6,
            height: 6,
            rgba: vec![7; 6 * 6 * 4],
        };
        let k = s.insert_bitmap(bmp).unwrap();
        assert!(k.ends_with(".png"));
        assert_eq!(s.bitmap(&k).unwrap().width, 6);
    }
}
