//! RGBA8 位图与编解码。

use image::ImageEncoder;
use std::path::Path;

/// 单张位图最大像素数，防止误传超大尺寸直接 OOM。
const MAX_PIXELS: u64 = 100_000_000;

/// 内存中的 RGBA8 位图，行优先、无行对齐填充。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    /// 长度必须是 `width * height * 4`。
    pub rgba: Vec<u8>,
}

impl Bitmap {
    /// 用已有缓冲构造，长度不匹配返回 Err。
    pub fn new(w: u32, h: u32, rgba: Vec<u8>) -> Result<Self, String> {
        if w == 0 || h == 0 {
            return Err("bitmap size must be non-zero".to_string());
        }
        let want = w as u64 * h as u64 * 4;
        if want / 4 > MAX_PIXELS {
            return Err(format!("bitmap too large: {w}x{h}"));
        }
        if rgba.len() as u64 != want {
            return Err(format!("rgba length {} != {w}x{h}x4", rgba.len()));
        }
        Ok(Self {
            width: w,
            height: h,
            rgba,
        })
    }

    /// 从图片文件解码（格式由内容判定）。
    pub fn from_file(p: &Path) -> Result<Self, String> {
        let img = image::open(p).map_err(|e| format!("open {}: {e}", p.display()))?;
        Self::from_dynamic(img)
    }

    /// 从内存字节解码。
    pub fn from_bytes(b: &[u8]) -> Result<Self, String> {
        let img = image::load_from_memory(b).map_err(|e| format!("decode: {e}"))?;
        Self::from_dynamic(img)
    }

    fn from_dynamic(img: image::DynamicImage) -> Result<Self, String> {
        let (w, h) = (img.width(), img.height());
        Self::new(w, h, img.into_rgba8().into_raw())
    }

    /// 编码为 PNG（RGBA8 无损）。
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().map_err(|e| format!("png header: {e}"))?;
            wr.write_image_data(&self.rgba)
                .map_err(|e| format!("png data: {e}"))?;
            wr.finish().map_err(|e| format!("png finish: {e}"))?;
        }
        Ok(out)
    }

    /// 编码为 JPEG，`quality` 取 1..100，alpha 与白色合成。
    pub fn encode_jpeg(&self, quality: u8) -> Result<Vec<u8>, String> {
        let q = quality.clamp(1, 100);
        let rgb = self.rgb_over_white();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q)
            .write_image(
                &rgb,
                self.width,
                self.height,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| format!("jpeg: {e}"))?;
        Ok(out)
    }

    /// 双线性缩放到指定尺寸，w/h 为 0 时按 1 处理。
    pub fn scale_to(&self, w: u32, h: u32) -> Bitmap {
        let dw = w.max(1);
        let dh = h.max(1);
        if dw == self.width && dh == self.height {
            return self.clone();
        }
        let mut out = vec![0u8; dw as usize * dh as usize * 4];
        let xr = self.width as f32 / dw as f32;
        let yr = self.height as f32 / dh as f32;
        for dy in 0..dh {
            // 目标像素中心反映射回源坐标
            let sy = ((dy as f32 + 0.5) * yr - 0.5).max(0.0);
            let y0 = sy.floor() as u32;
            let y1 = (y0 + 1).min(self.height - 1);
            let wy = (sy - y0 as f32).clamp(0.0, 1.0);
            for dx in 0..dw {
                let sx = ((dx as f32 + 0.5) * xr - 0.5).max(0.0);
                let x0 = sx.floor() as u32;
                let x1 = (x0 + 1).min(self.width - 1);
                let wx = (sx - x0 as f32).clamp(0.0, 1.0);
                let o = ((dy * dw + dx) * 4) as usize;
                for c in 0..4usize {
                    let i00 = ((y0 * self.width + x0) * 4 + c as u32) as usize;
                    let i10 = ((y0 * self.width + x1) * 4 + c as u32) as usize;
                    let i01 = ((y1 * self.width + x0) * 4 + c as u32) as usize;
                    let i11 = ((y1 * self.width + x1) * 4 + c as u32) as usize;
                    let p00 = self.rgba[i00] as f32;
                    let p10 = self.rgba[i10] as f32;
                    let p01 = self.rgba[i01] as f32;
                    let p11 = self.rgba[i11] as f32;
                    let top = p00 + (p10 - p00) * wx;
                    let bot = p01 + (p11 - p01) * wx;
                    out[o + c] = (top + (bot - top) * wy).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Bitmap {
            width: dw,
            height: dh,
            rgba: out,
        }
    }

    /// 长边缩到 `max_edge`，不放大。
    pub fn thumbnail(&self, max_edge: u32) -> Bitmap {
        let m = max_edge.max(1);
        let longest = self.width.max(self.height);
        if longest <= m {
            return self.clone();
        }
        let k = m as f32 / longest as f32;
        let w = ((self.width as f32 * k).round() as u32).max(1);
        let h = ((self.height as f32 * k).round() as u32).max(1);
        self.scale_to(w, h)
    }

    fn rgb_over_white(&self) -> Vec<u8> {
        let n = (self.width as usize) * (self.height as usize);
        let mut out = Vec::with_capacity(n * 3);
        for i in 0..n {
            let p = &self.rgba[i * 4..i * 4 + 4];
            let a = p[3] as u32;
            for c in 0..3 {
                let v = (p[c] as u32 * a + 255 * (255 - a)) / 255;
                out.push(v as u8);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, px: [u8; 4]) -> Bitmap {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            v.extend_from_slice(&px);
        }
        Bitmap::new(w, h, v).unwrap()
    }

    #[test]
    fn new_rejects_bad_size() {
        assert!(Bitmap::new(0, 4, Vec::new()).is_err());
        assert!(Bitmap::new(2, 2, vec![0u8; 15]).is_err());
        assert!(Bitmap::new(2, 2, vec![0u8; 16]).is_ok());
    }

    #[test]
    fn png_roundtrip_keeps_pixels() {
        let bm = solid(4, 3, [10, 20, 30, 255]);
        let png = bm.encode_png().unwrap();
        assert_eq!(&png[1..4], b"PNG");
        let back = Bitmap::from_bytes(&png).unwrap();
        assert_eq!(back.width, bm.width);
        assert_eq!(back.height, bm.height);
        assert_eq!(back.rgba, bm.rgba);
    }

    #[test]
    fn jpeg_roundtrip_keeps_size() {
        let bm = solid(8, 5, [200, 100, 50, 255]);
        let jpg = bm.encode_jpeg(80).unwrap();
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
        let back = Bitmap::from_bytes(&jpg).unwrap();
        assert_eq!((back.width, back.height), (8, 5));
    }

    #[test]
    fn scale_to_target_size() {
        let bm = solid(10, 4, [1, 2, 3, 4]);
        let s = bm.scale_to(5, 2);
        assert_eq!((s.width, s.height), (5, 2));
        assert_eq!(s.rgba.len(), 5 * 2 * 4);
        assert_eq!(s.scale_to(5, 2).rgba, s.rgba);
    }

    #[test]
    fn scale_2x2_to_1x1_averages() {
        let mut v = Vec::new();
        v.extend_from_slice(&[0, 0, 0, 0]);
        v.extend_from_slice(&[100, 0, 0, 0]);
        v.extend_from_slice(&[0, 200, 0, 0]);
        v.extend_from_slice(&[0, 0, 240, 0]);
        let bm = Bitmap::new(2, 2, v).unwrap();
        let s = bm.scale_to(1, 1);
        assert_eq!(s.rgba, vec![25, 50, 60, 0]);
    }

    #[test]
    fn thumbnail_keeps_aspect_and_never_upscales() {
        let bm = solid(800, 400, [1, 1, 1, 255]);
        let t = bm.thumbnail(200);
        assert_eq!((t.width, t.height), (200, 100));
        let same = solid(10, 10, [1, 1, 1, 255]).thumbnail(64);
        assert_eq!((same.width, same.height), (10, 10));
    }

    #[test]
    fn from_file_reads_png() {
        let bm = solid(3, 3, [7, 8, 9, 255]);
        let dir = std::env::temp_dir().join("rustynote-platform-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("bitmap-from-file.png");
        std::fs::write(&p, bm.encode_png().unwrap()).unwrap();
        let back = Bitmap::from_file(&p).unwrap();
        assert_eq!((back.width, back.height), (3, 3));
        assert_eq!(back.rgba, bm.rgba);
        let _ = std::fs::remove_file(&p);
    }
}
