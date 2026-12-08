//! 基线 JPEG 编码器（零依赖，纯 Rust）。
//!
//! 用途：PDF 导出时把页面位图压成 JPEG，体积比 PNG 小一个数量级。
//! 只实现 Baseline Sequential + 8x8 DCT + 标准亮度/色度量化表 + 标准 Huffman 表，
//! 足够被任何 PDF 阅读器（DCTDecode）解码。
//!
//! 参考：ITU-T T.81 Annex K（标准表）与 JFIF 1.02。

use std::io::Write;

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// 质量 1..100 → 量化表缩放因子（IJG 公式）。
pub fn quant_scale(quality: u8) -> u32 {
    let q = quality.clamp(1, 100) as i32;
    if q < 50 {
        (5000 / q) as u32
    } else {
        (200 - q * 2) as u32
    }
}

fn scale_table(base: &[u8; 64], scale: u32) -> [u16; 64] {
    let mut t = [0u16; 64];
    for i in 0..64 {
        let v = (base[i] as u32 * scale + 50) / 100;
        t[i] = v.clamp(1, 255) as u16;
    }
    t
}

// ITU-T T.81 Annex K.1 亮度量化表
const STD_LUMA_Q: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
// Annex K.1 色度量化表
const STD_CHROMA_Q: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

// Annex K.3 标准 Huffman 表（DC 亮度 / AC 亮度 / DC 色度 / AC 色度）
const DC_LUMA_BITS: [u8; 17] = [0, 0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHROMA_BITS: [u8; 17] = [0, 0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHROMA_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUMA_BITS: [u8; 17] = [0, 0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];
const AC_CHROMA_BITS: [u8; 17] = [0, 0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

struct Huff {
    // 码表：值 → (码长, 码字)
    codes: [u16; 256],
    sizes: [u8; 256],
}

fn build_huff(bits: &[u8; 17], vals: &[u8]) -> Huff {
    let mut codes = [0u16; 256];
    let mut sizes = [0u8; 256];
    let mut code: u16 = 0;
    let mut k = 0usize;
    for len in 1..=16usize {
        for _ in 0..bits[len] {
            if k < vals.len() {
                let v = vals[k] as usize;
                codes[v] = code;
                sizes[v] = len as u8;
                k += 1;
            }
            code += 1;
        }
        code <<= 1;
    }
    Huff { codes, sizes }
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    nbits: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            acc: 0,
            nbits: 0,
        }
    }

    fn write(&mut self, bits: u32, len: u32) {
        if len == 0 {
            return;
        }
        self.acc = (self.acc << len) | (bits & ((1u32 << len) - 1));
        self.nbits += len;
        while self.nbits >= 8 {
            self.nbits -= 8;
            let b = ((self.acc >> self.nbits) & 0xFF) as u8;
            self.out.push(b);
            if b == 0xFF {
                // 字节填充：0xFF 后必须跟 0x00
                self.out.push(0x00);
            }
        }
    }

    fn flush(&mut self) {
        if self.nbits > 0 {
            let pad = 8 - self.nbits;
            self.write(0, pad);
        }
    }
}

/// 前向 DCT（8x8，浮点）。
fn fdct(block: &mut [f32; 64]) {
    // 预计算余弦表，避免每次算 cos
    const N: usize = 8;
    let mut tmp = [0f32; 64];
    let c =
        |u: usize, x: usize| ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos();
    let cu = |u: usize| {
        if u == 0 {
            std::f32::consts::FRAC_1_SQRT_2
        } else {
            1.0
        }
    };
    // 行变换
    for y in 0..N {
        for u in 0..N {
            let mut s = 0f32;
            for x in 0..N {
                s += block[y * N + x] * c(u, x);
            }
            tmp[y * N + u] = 0.5 * cu(u) * s;
        }
    }
    // 列变换
    for u in 0..N {
        for v in 0..N {
            let mut s = 0f32;
            for y in 0..N {
                s += tmp[y * N + u] * c(v, y);
            }
            block[v * N + u] = 0.5 * cu(v) * s;
        }
    }
}

fn encode_block(
    bw: &mut BitWriter,
    block: &[f32; 64],
    q: &[u16; 64],
    dc: &Huff,
    ac: &Huff,
    pred: &mut i32,
) {
    // 量化（zigzag 顺序）
    let mut coeff = [0i32; 64];
    for i in 0..64 {
        let z = ZIGZAG[i];
        let v = block[z] / q[i] as f32;
        coeff[i] = v.round() as i32;
    }
    // DC 差分
    let diff = coeff[0] - *pred;
    *pred = coeff[0];
    write_coeff(bw, diff, dc);
    // AC：run-length + 幅值分类
    let mut run = 0usize;
    for i in 1..64 {
        let v = coeff[i];
        if v == 0 {
            run += 1;
            continue;
        }
        while run >= 16 {
            // ZRL
            bw.write(ac.codes[0xF0] as u32, ac.sizes[0xF0] as u32);
            run -= 16;
        }
        let size = magnitude_bits(v);
        let sym = ((run as u8) << 4) | size as u8;
        bw.write(ac.codes[sym as usize] as u32, ac.sizes[sym as usize] as u32);
        write_amplitude(bw, v, size);
        run = 0;
    }
    if run > 0 {
        // EOB
        bw.write(ac.codes[0x00] as u32, ac.sizes[0x00] as u32);
    }
}

fn write_coeff(bw: &mut BitWriter, v: i32, h: &Huff) {
    let size = magnitude_bits(v);
    bw.write(h.codes[size as usize] as u32, h.sizes[size as usize] as u32);
    if size > 0 {
        write_amplitude(bw, v, size);
    }
}

fn magnitude_bits(v: i32) -> u32 {
    let a = v.unsigned_abs();
    if a == 0 {
        0
    } else {
        32 - a.leading_zeros()
    }
}

fn write_amplitude(bw: &mut BitWriter, v: i32, size: u32) {
    if size == 0 {
        return;
    }
    let a = v.unsigned_abs();
    let bits = if v < 0 { a ^ ((1u32 << size) - 1) } else { a };
    bw.write(bits, size);
}

/// RGB 去交错 → 3 个平面。
fn deinterleave(rgba: &[u8], w: u32, h: u32) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let n = (w * h) as usize;
    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for i in 0..n {
        let o = i * 4;
        r.push(rgba[o]);
        g.push(rgba[o + 1]);
        b.push(rgba[o + 2]);
    }
    (r, g, b)
}

/// 编码为基线 JPEG（YCbCr 4:2:0）。
///
/// `rgba` 必须长度 = width*height*4。`quality` 1..100。
pub fn encode_jpeg(rgba: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, String> {
    let expect = width as usize * height as usize * 4;
    if width == 0 || height == 0 {
        return Err("jpeg: zero size".into());
    }
    if rgba.len() != expect {
        return Err(format!(
            "jpeg: rgba len {} != {}x{}x4",
            rgba.len(),
            width,
            height
        ));
    }
    let scale = quant_scale(quality);
    let qt_luma = scale_table(&STD_LUMA_Q, scale);
    let qt_chroma = scale_table(&STD_CHROMA_Q, scale);
    let huff_dc_l = build_huff(&DC_LUMA_BITS, &DC_LUMA_VALS);
    let huff_ac_l = build_huff(&AC_LUMA_BITS, &AC_LUMA_VALS);
    let huff_dc_c = build_huff(&DC_CHROMA_BITS, &DC_CHROMA_VALS);
    let huff_ac_c = build_huff(&AC_CHROMA_BITS, &AC_CHROMA_VALS);

    let (r, g, b) = deinterleave(rgba, width, height);
    let n = (width * height) as usize;

    // RGB → YCbCr（JFIF 公式，保持在 0..255 便于采样）
    let mut yy = vec![0f32; n];
    let mut cb = vec![0f32; n];
    let mut cr = vec![0f32; n];
    for i in 0..n {
        let rf = r[i] as f32;
        let gf = g[i] as f32;
        let bf = b[i] as f32;
        yy[i] = 0.299 * rf + 0.587 * gf + 0.114 * bf - 128.0;
        cb[i] = -0.168736 * rf - 0.331264 * gf + 0.5 * bf;
        cr[i] = 0.5 * rf - 0.418688 * gf - 0.081312 * bf;
    }

    let w = width as usize;
    let h = height as usize;
    let mcux = w.div_ceil(16);
    let mcuy = h.div_ceil(16);

    let mut bw = BitWriter::new();
    let mut pred_y = 0i32;
    let mut pred_cb = 0i32;
    let mut pred_cr = 0i32;

    let fetch = |plane: &[f32], x: isize, yv: isize| -> f32 {
        let xx = x.clamp(0, w as isize - 1) as usize;
        let yyy = yv.clamp(0, h as isize - 1) as usize;
        plane[yyy * w + xx]
    };

    for my in 0..mcuy {
        for mx in 0..mcux {
            // 亮度 4 个 8x8 块
            for by in 0..2 {
                for bx in 0..2 {
                    let mut blk = [0f32; 64];
                    let x0 = (mx * 16 + bx * 8) as isize;
                    let y0 = (my * 16 + by * 8) as isize;
                    for row in 0..8 {
                        for col in 0..8 {
                            blk[row * 8 + col] = fetch(&yy, x0 + col as isize, y0 + row as isize);
                        }
                    }
                    fdct(&mut blk);
                    encode_block(&mut bw, &blk, &qt_luma, &huff_dc_l, &huff_ac_l, &mut pred_y);
                }
            }
            // 色度 1 个 8x8 块（2x2 平均下采样）
            for (plane, pred, hd, ha) in [
                (&cb, &mut pred_cb, &huff_dc_c, &huff_ac_c),
                (&cr, &mut pred_cr, &huff_dc_c, &huff_ac_c),
            ] {
                let mut blk = [0f32; 64];
                let x0 = (mx * 16) as isize;
                let y0 = (my * 16) as isize;
                for row in 0..8 {
                    for col in 0..8 {
                        let sx = x0 + col as isize * 2;
                        let sy = y0 + row as isize * 2;
                        let s = fetch(plane, sx, sy)
                            + fetch(plane, sx + 1, sy)
                            + fetch(plane, sx, sy + 1)
                            + fetch(plane, sx + 1, sy + 1);
                        blk[row * 8 + col] = s * 0.25;
                    }
                }
                fdct(&mut blk);
                encode_block(&mut bw, &blk, &qt_chroma, hd, ha, pred);
            }
        }
    }
    bw.flush();

    // ---- 组装文件
    let mut out = Vec::with_capacity(bw.out.len() + 1024);
    // SOI
    out.extend_from_slice(&[0xFF, 0xD8]);
    // APP0 JFIF
    out.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
    out.extend_from_slice(b"JFIF\0");
    out.extend_from_slice(&[0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
    // DQT
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    for z in 0..64 {
        out.push(qt_luma[zigzag_index(z)] as u8);
    }
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x01]);
    for z in 0..64 {
        out.push(qt_chroma[zigzag_index(z)] as u8);
    }
    // SOF0（基线，YCbCr 4:2:0）
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.push(3);
    out.extend_from_slice(&[0x01, 0x22, 0x00]); // Y: h=2,v=2,qt=0
    out.extend_from_slice(&[0x02, 0x11, 0x01]); // Cb
    out.extend_from_slice(&[0x03, 0x11, 0x01]); // Cr
                                                // DHT
    write_dht(&mut out, 0x00, &DC_LUMA_BITS, &DC_LUMA_VALS);
    write_dht(&mut out, 0x10, &AC_LUMA_BITS, &AC_LUMA_VALS);
    write_dht(&mut out, 0x01, &DC_CHROMA_BITS, &DC_CHROMA_VALS);
    write_dht(&mut out, 0x11, &AC_CHROMA_BITS, &AC_CHROMA_VALS);
    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x0C, 0x03]);
    out.extend_from_slice(&[0x01, 0x00]);
    out.extend_from_slice(&[0x02, 0x11]);
    out.extend_from_slice(&[0x03, 0x11]);
    out.extend_from_slice(&[0x00, 0x3F, 0x00]);
    // 熵编码数据
    out.extend_from_slice(&bw.out);
    // EOI
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

// DQT 与量化表都按自然顺序存储，写入文件时需转成 zigzag 顺序
fn zigzag_index(natural: usize) -> usize {
    ZIGZAG[natural]
}

fn write_dht(out: &mut Vec<u8>, class_id: u8, bits: &[u8; 17], vals: &[u8]) {
    let mut body = Vec::with_capacity(1 + 16 + vals.len());
    body.push(class_id);
    body.extend_from_slice(&bits[1..17]);
    body.extend_from_slice(vals);
    out.push(0xFF);
    out.push(0xC4);
    out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    let _ = out.write_all(&body);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_rgba(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
        let mut v = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            v.extend_from_slice(&c);
        }
        v
    }

    #[test]
    fn encodes_minimal_jpeg_with_markers() {
        let rgba = solid_rgba(16, 16, [128, 128, 128, 255]);
        let j = encode_jpeg(&rgba, 16, 16, 80).unwrap();
        assert_eq!(&j[0..2], &[0xFF, 0xD8]);
        assert_eq!(&j[j.len() - 2..], &[0xFF, 0xD9]);
        // 含 SOF0 与 SOS
        assert!(j.windows(2).any(|w| w == [0xFF, 0xC0]));
        assert!(j.windows(2).any(|w| w == [0xFF, 0xDA]));
        assert!(j.windows(2).any(|w| w == [0xFF, 0xDB]));
        assert!(j.windows(2).any(|w| w == [0xFF, 0xC4]));
    }

    #[test]
    fn jfif_header_present() {
        let j = encode_jpeg(&solid_rgba(8, 8, [0, 0, 0, 255]), 8, 8, 70).unwrap();
        // SOI(2) APP0(2) len(2) => "JFIF\0" 从第 6 字节开始
        assert_eq!(&j[6..11], b"JFIF\0");
        assert_eq!(&j[2..4], &[0xFF, 0xE0]);
    }

    #[test]
    fn thumbnail_fits_long_edge() {
        // 缩略图长边等于 max_edge，短边按比例
        let big = crate::assets::Bitmap {
            width: 1600,
            height: 900,
            rgba: vec![1; 1600 * 900 * 4],
        };
        let t = big.thumbnail(120);
        assert_eq!((t.width, t.height), (120, 68));
    }

    #[test]
    fn dimensions_in_sof() {
        let j = encode_jpeg(&solid_rgba(24, 40, [10, 20, 30, 255]), 24, 40, 60).unwrap();
        let pos = j.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        // FF C0 len(2) precision(1) height(2) width(2)
        let h = u16::from_be_bytes([j[pos + 5], j[pos + 6]]);
        let w = u16::from_be_bytes([j[pos + 7], j[pos + 8]]);
        assert_eq!(h, 40);
        assert_eq!(w, 24);
    }

    #[test]
    fn no_raw_ff_in_entropy_data() {
        // 熵编码段里出现的 0xFF 后面必须紧跟 0x00（除了标记）
        let j = encode_jpeg(&solid_rgba(32, 32, [255, 0, 0, 255]), 32, 32, 90).unwrap();
        let sos = j.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
        let data_start = sos + 2 + 2 + 1 + 6 + 1 + 3; // 近似定位熵数据起点
        let end = j.len() - 2;
        if data_start < end {
            let mut i = data_start;
            while i + 1 < end {
                if j[i] == 0xFF {
                    assert_eq!(j[i + 1], 0x00, "stray 0xFF at {i}");
                    i += 2;
                } else {
                    i += 1;
                }
            }
        }
    }

    #[test]
    fn higher_quality_bigger_file() {
        let rgba: Vec<u8> = (0..(64 * 64 * 4)).map(|i| ((i * 7) % 256) as u8).collect();
        let low = encode_jpeg(&rgba, 64, 64, 20).unwrap();
        let high = encode_jpeg(&rgba, 64, 64, 95).unwrap();
        assert!(
            high.len() > low.len(),
            "low={} high={}",
            low.len(),
            high.len()
        );
    }

    #[test]
    fn rejects_bad_input() {
        assert!(encode_jpeg(&[0; 8], 4, 4, 80).is_err());
        assert!(encode_jpeg(&[], 0, 0, 80).is_err());
    }

    #[test]
    fn magnitude_and_amplitude() {
        assert_eq!(magnitude_bits(0), 0);
        assert_eq!(magnitude_bits(1), 1);
        assert_eq!(magnitude_bits(2), 2);
        assert_eq!(magnitude_bits(255), 8);
        assert_eq!(magnitude_bits(-3), 2);
    }

    #[test]
    fn huff_tables_build_without_panic() {
        let h = build_huff(&DC_LUMA_BITS, &DC_LUMA_VALS);
        assert!(h.sizes[0] > 0);
        assert!(h.sizes[11] > 0);
        let a = build_huff(&AC_LUMA_BITS, &AC_LUMA_VALS);
        assert!(a.sizes[0x00] > 0);
        assert!(a.sizes[0xF0] > 0);
    }

    #[test]
    fn quant_scale_monotonic() {
        assert!(quant_scale(10) > quant_scale(50));
        assert!(quant_scale(50) > quant_scale(95));
        assert_eq!(quant_scale(50), 100);
    }

    #[test]
    fn zigzag_is_permutation() {
        let mut v = ZIGZAG.to_vec();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), 64);
    }

    #[test]
    fn fdct_dc_of_constant_block() {
        // 常数块的能量应集中在 DC
        let mut blk = [64f32; 64]; // 均值 64 → 减去 128 后是 -64，这里直接测变换
        fdct(&mut blk);
        assert!(blk[0].abs() > 1.0);
        for i in 1..64 {
            assert!(blk[i].abs() < 1e-3, "ac[{i}]={}", blk[i]);
        }
    }
}
