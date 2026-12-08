//! 自研帧内无损编码：变化区域 + lz4 / zstd 压缩，最低延迟档。
//!
//! payload 布局（大端）：
//! ```text
//! 0..4    magic "RNI1"
//! 4       flags   bit0 关键帧 / bit1 增量 / bit2 已缩放
//! 5..9    w  u32  编码帧宽
//! 9..13   h  u32  编码帧高
//! 13..17  src_w    源帧宽
//! 17..21  src_h    源帧高
//! 21..25  rx u32   变化区左上角 x
//! 25..29  ry u32
//! 29..33  rw u32
//! 33..37  rh u32
//! 37..41  raw_len  压缩前字节数
//! 41      comp     0 原始 / 1 lz4 / 2 zstd
//! 42..    data
//! ```

use rustynote_foundation::QualityProfile;

use crate::capture::{CapturedFrame, DiffState, DirtyRect};
use crate::enc::VideoEncoder;
use crate::err::CastError;

/// payload 魔数。
pub const INTRA_MAGIC: [u8; 4] = *b"RNI1";
/// payload 头长度。
pub const INTRA_HDR_LEN: usize = 42;

/// flags 位。
pub const IF_KEY: u8 = 0x01;
pub const IF_DELTA: u8 = 0x02;
pub const IF_SCALED: u8 = 0x04;

/// 压缩算法。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comp {
    Raw = 0,
    Lz4 = 1,
    Zstd = 2,
}

impl Comp {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Comp::Raw),
            1 => Some(Comp::Lz4),
            2 => Some(Comp::Zstd),
            _ => None,
        }
    }

    fn pack(data: &[u8]) -> (Comp, Vec<u8>) {
        if data.is_empty() {
            return (Comp::Raw, Vec::new());
        }
        let lz = lz4_flex::compress_prepend_size(data);
        if lz.len() < data.len() {
            return (Comp::Lz4, lz);
        }
        (Comp::Raw, data.to_vec())
    }

    fn unpack(self, data: &[u8], raw_len: usize) -> Result<Vec<u8>, CastError> {
        match self {
            Comp::Raw => Ok(data.to_vec()),
            Comp::Lz4 => lz4_flex::decompress_size_prepended(data)
                .map_err(|e| CastError::Encode(format!("lz4 解压失败 {e}"))),
            Comp::Zstd => zstd::bulk::decompress(data, raw_len.max(1))
                .map_err(|e| CastError::Encode(format!("zstd 解压失败 {e}"))),
        }
    }
}

/// 帧内无损编码器。
pub struct IntraLosslessEncoder {
    q: QualityProfile,
    diff: DiffState,
    since_key: u32,
    frames: u64,
    sent_bytes: u64,
}

impl IntraLosslessEncoder {
    pub fn new(q: QualityProfile) -> Self {
        Self {
            q,
            diff: DiffState::new(),
            since_key: u32::MAX,
            frames: 0,
            sent_bytes: 0,
        }
    }

    /// 已编码帧数。
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// 已发出字节数（压缩后）。
    pub fn sent_bytes(&self) -> u64 {
        self.sent_bytes
    }
}

impl VideoEncoder for IntraLosslessEncoder {
    fn encode(
        &mut self,
        f: &CapturedFrame,
        force_keyframe: bool,
    ) -> Result<Vec<Vec<u8>>, CastError> {
        if !f.is_consistent() {
            return Err(CastError::Encode(format!(
                "帧数据不自洽 {}x{} len={}",
                f.width,
                f.height,
                f.pixels.len()
            )));
        }
        self.frames += 1;

        // 1. 按档位上限决定编码尺寸（不超限则原样，保证无损）。
        let (ew, eh) = target_size(f.width, f.height, &self.q);
        let scaled = ew != f.width || eh != f.height;
        let enc_px: Vec<u8> = if scaled {
            downscale(&f.pixels, f.width, f.height, ew, eh)
        } else {
            f.pixels.clone()
        };
        let eframe = CapturedFrame::new(ew, eh, enc_px, f.ts_ms);

        // 2. 变化区域。
        let prev_dims = self.diff.dims();
        let rect = match self.diff.analyse(&eframe) {
            Some(r) => r,
            None => return Ok(Vec::new()),
        };
        let size_changed = prev_dims != Some((ew, eh));
        let need_key = force_keyframe
            || self.since_key == u32::MAX
            || self.since_key + 1 >= self.q.keyframe_interval
            || size_changed
            || rect.area() * 10 > (ew as usize * eh as usize) * 9;

        // 3. 取待压缩的原始像素。
        let (rect, raw) = if need_key {
            (DirtyRect::full(ew, eh), eframe.pixels.clone())
        } else {
            (rect, extract_rect(&eframe.pixels, ew, rect))
        };

        // 4. 压缩。
        let (comp, data) = Comp::pack(&raw);

        // 5. 组包。
        let mut flags = 0u8;
        if need_key {
            flags |= IF_KEY;
        } else {
            flags |= IF_DELTA;
        }
        if scaled {
            flags |= IF_SCALED;
        }
        let mut out = Vec::with_capacity(INTRA_HDR_LEN + data.len());
        out.extend_from_slice(&INTRA_MAGIC);
        out.push(flags);
        out.extend_from_slice(&ew.to_be_bytes());
        out.extend_from_slice(&eh.to_be_bytes());
        out.extend_from_slice(&f.width.to_be_bytes());
        out.extend_from_slice(&f.height.to_be_bytes());
        out.extend_from_slice(&rect.x.to_be_bytes());
        out.extend_from_slice(&rect.y.to_be_bytes());
        out.extend_from_slice(&rect.w.to_be_bytes());
        out.extend_from_slice(&rect.h.to_be_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_be_bytes());
        out.push(comp as u8);
        out.extend_from_slice(&data);

        if need_key {
            self.since_key = 0;
        } else {
            self.since_key = self.since_key.saturating_add(1);
        }
        self.sent_bytes += out.len() as u64;
        Ok(vec![out])
    }

    fn apply(&mut self, q: QualityProfile) -> Result<(), CastError> {
        if q != self.q {
            self.q = q;
            self.since_key = u32::MAX; // 参数变化后重新出关键帧
            self.diff.reset();
        }
        Ok(())
    }

    fn name(&self) -> &'static str {
        "intra-lossless"
    }
}

/// 帧内无损解码器（持有参考帧）。
#[derive(Default)]
pub struct IntraDecoder {
    prev_w: u32,
    prev_h: u32,
    prev: Vec<u8>,
    need_key: bool,
    frames: u64,
}

impl IntraDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否需要关键帧（增量帧缺参考时置位）。
    pub fn need_key(&self) -> bool {
        self.need_key
    }

    /// 已解码帧数。
    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn reset(&mut self) {
        self.prev.clear();
        self.prev_w = 0;
        self.prev_h = 0;
    }

    /// 解码一个 payload；时间戳由调用方提供。
    pub fn decode(&mut self, payload: &[u8], ts_ms: u64) -> Result<CapturedFrame, CastError> {
        let p = parse(payload)?;
        let data = p.comp.unpack(p.data, p.raw_len as usize)?;
        let ecount = p.w as usize * p.h as usize;
        let mut enc_px: Vec<u8>;
        if p.key {
            if data.len() != ecount * 4 {
                return Err(CastError::Encode(format!(
                    "关键帧长度不符 {} != {}",
                    data.len(),
                    ecount * 4
                )));
            }
            enc_px = data;
            self.need_key = false;
        } else {
            if self.prev.len() != ecount * 4 || self.prev_w != p.w || self.prev_h != p.h {
                self.need_key = true;
                return Err(CastError::Encode("增量帧缺少参考，需要关键帧".into()));
            }
            let want = p.rw as usize * p.rh as usize * 4;
            if data.len() != want {
                return Err(CastError::Encode(format!(
                    "增量区长度不符 {} != {}",
                    data.len(),
                    want
                )));
            }
            enc_px = self.prev.clone();
            blit_rect(&mut enc_px, p.w, &data, &p);
        }
        self.prev = enc_px.clone();
        self.prev_w = p.w;
        self.prev_h = p.h;
        self.frames += 1;

        let px = if p.scaled {
            upscale(&enc_px, p.w, p.h, p.src_w, p.src_h)
        } else {
            enc_px
        };
        let f = CapturedFrame::new(p.src_w, p.src_h, px, ts_ms);
        if !f.is_consistent() {
            return Err(CastError::Encode("解码结果尺寸不符".into()));
        }
        Ok(f)
    }
}

/// 无状态解码（关键帧用；增量帧会因缺参考失败）。
pub fn decode_intra(
    payload: &[u8],
    prev: Option<&CapturedFrame>,
) -> Result<CapturedFrame, CastError> {
    let p = parse(payload)?;
    if p.key {
        let mut d = IntraDecoder::new();
        return d.decode(payload, prev.map(|f| f.ts_ms).unwrap_or(0));
    }
    let prev = prev.ok_or_else(|| CastError::Encode("增量帧缺少参考".into()))?;
    let mut d = IntraDecoder::new();
    d.prev = prev.pixels.clone();
    d.prev_w = prev.width;
    d.prev_h = prev.height;
    d.decode(payload, prev.ts_ms)
}

/// 判断 payload 是否为帧内无损格式。
pub fn is_intra_payload(b: &[u8]) -> bool {
    b.len() >= INTRA_HDR_LEN && b[..4] == INTRA_MAGIC
}

struct Parsed<'a> {
    key: bool,
    scaled: bool,
    w: u32,
    h: u32,
    src_w: u32,
    src_h: u32,
    rx: u32,
    ry: u32,
    rw: u32,
    rh: u32,
    raw_len: u32,
    comp: Comp,
    data: &'a [u8],
}

fn parse(b: &[u8]) -> Result<Parsed<'_>, CastError> {
    if b.len() < INTRA_HDR_LEN {
        return Err(CastError::Encode(format!("payload 过短 {}", b.len())));
    }
    if b[..4] != INTRA_MAGIC {
        return Err(CastError::Encode("payload 魔数不符".into()));
    }
    let u32at = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let flags = b[4];
    let comp =
        Comp::from_u8(b[41]).ok_or_else(|| CastError::Encode(format!("未知压缩算法 {}", b[41])))?;
    let p = Parsed {
        key: flags & IF_KEY != 0,
        scaled: flags & IF_SCALED != 0,
        w: u32at(5),
        h: u32at(9),
        src_w: u32at(13),
        src_h: u32at(17),
        rx: u32at(21),
        ry: u32at(25),
        rw: u32at(29),
        rh: u32at(33),
        raw_len: u32at(37),
        comp,
        data: &b[INTRA_HDR_LEN..],
    };
    if p.w == 0 || p.h == 0 || p.src_w == 0 || p.src_h == 0 {
        return Err(CastError::Encode("payload 尺寸为 0".into()));
    }
    if !p.key && (p.rw == 0 || p.rh == 0 || p.rx + p.rw > p.w || p.ry + p.rh > p.h) {
        return Err(CastError::Encode("增量区越界".into()));
    }
    Ok(p)
}

/// 从整帧里抠出矩形区域像素。
fn extract_rect(px: &[u8], w: u32, r: DirtyRect) -> Vec<u8> {
    let stride = w as usize * 4;
    let row = r.w as usize * 4;
    let mut out = Vec::with_capacity(row * r.h as usize);
    for y in 0..r.h as usize {
        let sy = r.y as usize + y;
        let start = sy * stride + r.x as usize * 4;
        out.extend_from_slice(&px[start..start + row]);
    }
    out
}

/// 把矩形数据写回整帧。
fn blit_rect(dst: &mut [u8], w: u32, data: &[u8], p: &Parsed<'_>) {
    let stride = w as usize * 4;
    let row = p.rw as usize * 4;
    for y in 0..p.rh as usize {
        let dy = p.ry as usize + y;
        let start = dy * stride + p.rx as usize * 4;
        let src = y * row;
        let n = row.min(data.len().saturating_sub(src));
        if n == 0 {
            break;
        }
        dst[start..start + n].copy_from_slice(&data[src..src + n]);
    }
}

/// 按档位上限计算编码尺寸（不超限则不变）。
pub fn target_size(w: u32, h: u32, q: &QualityProfile) -> (u32, u32) {
    if w <= q.max_width && h <= q.max_height {
        return (w.max(1), h.max(1));
    }
    let kx = w as f32 / q.max_width as f32;
    let ky = h as f32 / q.max_height as f32;
    let k = kx.max(ky).ceil().max(1.0) as u32;
    ((w / k).max(16), (h / k).max(16))
}

/// 最近邻抽稀。
pub fn downscale(px: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; dw as usize * dh as usize * 4];
    for y in 0..dh as usize {
        let sy = (y as u64 * sh as u64 / dh as u64) as usize;
        for x in 0..dw as usize {
            let sx = (x as u64 * sw as u64 / dw as u64) as usize;
            let si = (sy * sw as usize + sx) * 4;
            let di = (y * dw as usize + x) * 4;
            out[di..di + 4].copy_from_slice(&px[si..si + 4]);
        }
    }
    out
}

/// 最近邻放大。
pub fn upscale(px: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    downscale(px, sw, sh, dw, dh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::QualityPreset;

    fn grad(w: u32, h: u32, seed: u32) -> CapturedFrame {
        let mut px = vec![0u8; w as usize * h as usize * 4];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (y * w as usize + x) * 4;
                px[i] = ((x as u32 * 3 + seed) % 251) as u8;
                px[i + 1] = ((y as u32 * 5 + seed) % 241) as u8;
                px[i + 2] = ((x as u32 + y as u32 + seed) % 233) as u8;
                px[i + 3] = 255;
            }
        }
        CapturedFrame::new(w, h, px, 1234)
    }

    #[test]
    fn keyframe_roundtrip_is_lossless() {
        let q = QualityPreset::High.profile();
        let mut e = IntraLosslessEncoder::new(q);
        let mut d = IntraDecoder::new();
        let f = grad(160, 120, 7);
        let chunks = e.encode(&f, true).unwrap();
        assert_eq!(chunks.len(), 1);
        let out = d.decode(&chunks[0], f.ts_ms).unwrap();
        assert_eq!(out.width, f.width);
        assert_eq!(out.height, f.height);
        assert_eq!(out.pixels, f.pixels, "关键帧必须无损");
    }

    #[test]
    fn delta_roundtrip_is_lossless() {
        let q = QualityPreset::High.profile();
        let mut e = IntraLosslessEncoder::new(q);
        let mut d = IntraDecoder::new();
        let f1 = grad(160, 120, 0);
        let c1 = e.encode(&f1, true).unwrap();
        let _ = d.decode(&c1[0], f1.ts_ms).unwrap();

        let mut f2 = f1.clone();
        for y in 40..60 {
            for x in 10..30 {
                let i = (y * 160 + x) * 4;
                f2.pixels[i] = 200;
                f2.pixels[i + 1] = 10;
                f2.pixels[i + 2] = 99;
            }
        }
        f2.ts_ms = 567;
        let chunks = e.encode(&f2, false).unwrap();
        assert_eq!(chunks.len(), 1, "应产生一个增量 payload");
        assert!(is_intra_payload(&chunks[0]));
        assert_eq!(chunks[0][4] & IF_DELTA, IF_DELTA);
        let out = d.decode(&chunks[0], f2.ts_ms).unwrap();
        assert_eq!(out.pixels, f2.pixels, "增量帧必须无损");
        assert_eq!(out.ts_ms, 567);
    }

    #[test]
    fn unchanged_frame_emits_nothing() {
        let mut e = IntraLosslessEncoder::new(QualityPreset::High.profile());
        let f = grad(64, 64, 3);
        assert_eq!(e.encode(&f, true).unwrap().len(), 1);
        assert!(e.encode(&f, false).unwrap().is_empty(), "无变化不应发包");
    }

    #[test]
    fn delta_without_reference_errors() {
        let mut e = IntraLosslessEncoder::new(QualityPreset::High.profile());
        let f1 = grad(64, 64, 1);
        let _ = e.encode(&f1, true).unwrap();
        let mut f2 = f1.clone();
        f2.pixels[0] = f1.pixels[0].wrapping_add(77);
        let chunks = e.encode(&f2, false).unwrap();
        assert_eq!(chunks.len(), 1);
        let mut fresh = IntraDecoder::new();
        assert!(fresh.decode(&chunks[0], 1).is_err(), "缺参考应报错");
        assert!(fresh.need_key());
    }

    #[test]
    fn short_and_corrupt_payload_rejected() {
        assert!(parse(&[0u8; 4]).is_err());
        let mut bad = vec![0u8; INTRA_HDR_LEN];
        bad[..4].copy_from_slice(b"XXXX");
        assert!(parse(&bad).is_err());
        assert!(!is_intra_payload(&bad));
    }

    #[test]
    fn scalar_sizes_roundtrip() {
        let mut e = IntraLosslessEncoder::new(QualityPreset::Minimal.profile());
        let mut d = IntraDecoder::new();
        let f = grad(640, 360, 11);
        let c = e.encode(&f, true).unwrap();
        let out = d.decode(&c[0], 1).unwrap();
        // Minimal 档上限 960x540，源 640x360 不缩放 -> 无损。
        assert_eq!((out.width, out.height), (640, 360));
        assert_eq!(out.pixels, f.pixels);
    }

    #[test]
    fn scaled_source_reports_original_dims() {
        let q = QualityPreset::Minimal.profile(); // 960x540 上限
        let mut e = IntraLosslessEncoder::new(q);
        let mut d = IntraDecoder::new();
        let f = grad(1920, 1080, 5);
        let c = e.encode(&f, true).unwrap();
        assert_eq!(c[0][4] & IF_SCALED, IF_SCALED);
        let out = d.decode(&c[0], 1).unwrap();
        assert_eq!((out.width, out.height), (1920, 1080));
        assert!(out.is_consistent());
    }

    #[test]
    fn keyframe_interval_forces_key() {
        let mut q = QualityPreset::Low.profile();
        q.keyframe_interval = 2;
        let mut e = IntraLosslessEncoder::new(q);
        let f = grad(48, 48, 1);
        let _ = e.encode(&f, true).unwrap();
        let mut f2 = f.clone();
        f2.pixels[0] = f.pixels[0].wrapping_add(9);
        let c = e.encode(&f2, false).unwrap();
        assert_eq!(c[0][4] & IF_KEY, 0, "第 1 帧应为增量");
        let mut f3 = f2.clone();
        f3.pixels[4] = f2.pixels[4].wrapping_add(9);
        let c = e.encode(&f3, false).unwrap();
        assert_eq!(c[0][4] & IF_KEY, IF_KEY, "达到关键帧间隔应强制关键帧");
    }

    #[test]
    fn target_size_respects_limits() {
        let q = QualityPreset::High.profile();
        assert_eq!(target_size(1920, 1080, &q), (1920, 1080));
        assert_eq!(target_size(100, 100, &q), (100, 100));
        let (w, h) = target_size(3840, 2160, &q);
        assert!(w <= 1920 && h <= 1080);
        assert_eq!(target_size(0, 0, &q), (1, 1));
    }

    #[test]
    fn compress_bytes_smaller_or_raw() {
        let data = vec![0u8; 8192];
        let (c, out) = Comp::pack(&data);
        assert_eq!(c, Comp::Lz4);
        assert!(out.len() < data.len());
        let back = c.unpack(&out, data.len()).unwrap();
        assert_eq!(back, data);

        let noise: Vec<u8> = (0..64u32).map(|i| (i * 37 % 251) as u8).collect();
        let (c2, out2) = Comp::pack(&noise);
        assert!(matches!(c2, Comp::Raw | Comp::Lz4));
        assert_eq!(c2.unpack(&out2, noise.len()).unwrap(), noise);
    }
}
