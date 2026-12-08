//! 最小 PDF 写出器（零依赖）。
//!
//! 只实现导出课件所需的功能：每页一张 JPEG/无损 RGB 图像 XObject，按页面尺寸铺满。
//! 为什么不引第三方库：PDF 1.7 的这个子集足够简单，自己写可以完全控制体积与启动
//! 开销，也避免在 macOS/Linux 上引入额外原生库。
//!
//! 支持：单页 / 多页、页面尺寸（pt，1pt = 1/72 inch）、FlateDecode 内容流、
//! DCTDecode（JPEG）/ FlateDecode 原始 RGB、文档信息字典。

use std::collections::BTreeMap;

/// 待嵌入的一张图。
#[derive(Debug, Clone)]
pub struct PdfImage {
    pub data: PdfImageData,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub enum PdfImageData {
    /// JPEG 原始字节（DCTDecode）。
    Jpeg(Vec<u8>),
    /// RGB8 像素（FlateDecode，3 通道）。
    Rgb(Vec<u8>),
}

/// 一页。
#[derive(Debug, Clone)]
pub struct PdfPage {
    /// 页面宽高（pt）。
    pub width_pt: f32,
    pub height_pt: f32,
    pub image: PdfImage,
}

#[derive(Debug, Clone, Default)]
pub struct PdfMeta {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub producer: String,
    pub creator: String,
}

/// 写出多页 PDF。
pub fn write_pdf(pages: &[PdfPage], meta: &PdfMeta) -> Vec<u8> {
    let mut out = Vec::with_capacity(pages.len() * 200_000 + 1024);
    let mut offsets: BTreeMap<usize, usize> = BTreeMap::new();

    // 对象编号：1 = Catalog, 2 = Pages, 3 = Info；每页 3 个：Page / Contents / Image
    let obj_info = 3usize;
    let first_page_obj = 4usize;
    let page_obj = |i: usize| first_page_obj + i * 3;
    let content_obj = |i: usize| first_page_obj + i * 3 + 1;
    let image_obj = |i: usize| first_page_obj + i * 3 + 2;
    let total_objs = 3 + pages.len() * 3;

    out.extend_from_slice(b"%PDF-1.7\n");
    out.extend_from_slice(&[b'%', 0xE2, 0xE3, 0xCF, 0xD3, b'\n']);

    let begin_obj = |out: &mut Vec<u8>, id: usize, offsets: &mut BTreeMap<usize, usize>| {
        offsets.insert(id, out.len());
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
    };

    // 1) Catalog
    begin_obj(&mut out, 1, &mut offsets);
    out.extend_from_slice(b"<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");

    // 2) Pages
    begin_obj(&mut out, 2, &mut offsets);
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", page_obj(i)))
        .collect();
    out.extend_from_slice(
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>\nendobj\n",
            pages.len(),
            kids.join(" ")
        )
        .as_bytes(),
    );

    // 3) Info
    begin_obj(&mut out, obj_info, &mut offsets);
    let esc = pdf_string;
    out.extend_from_slice(
        format!(
            "<< /Title {} /Author {} /Subject {} /Producer {} /Creator {} >>\nendobj\n",
            esc(&meta.title),
            esc(&meta.author),
            esc(&meta.subject),
            esc(if meta.producer.is_empty() {
                "RustyNote"
            } else {
                &meta.producer
            }),
            esc(if meta.creator.is_empty() {
                "RustyNote"
            } else {
                &meta.creator
            }),
        )
        .as_bytes(),
    );

    for (i, p) in pages.iter().enumerate() {
        // Page
        begin_obj(&mut out, page_obj(i), &mut offsets);
        out.extend_from_slice(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>\nendobj\n",
                p.width_pt.max(1.0),
                p.height_pt.max(1.0),
                image_obj(i),
                content_obj(i)
            )
            .as_bytes(),
        );

        // Contents：把图铺满整页
        let raw = format!(
            "q\n{:.2} 0 0 {:.2} 0 0 cm\n/Im0 Do\nQ\n",
            p.width_pt.max(1.0),
            p.height_pt.max(1.0)
        )
        .into_bytes();
        let comp = flate_compress(&raw);
        let use_comp = comp.len() < raw.len();
        let (stream, filter): (Vec<u8>, &str) = if use_comp {
            (comp, " /Filter /FlateDecode")
        } else {
            (raw, "")
        };
        begin_obj(&mut out, content_obj(i), &mut offsets);
        out.extend_from_slice(
            format!("<< /Length {}{} >>\nstream\n", stream.len(), filter).as_bytes(),
        );
        out.extend_from_slice(&stream);
        out.extend_from_slice(b"\nendstream\nendobj\n");

        // Image XObject
        begin_obj(&mut out, image_obj(i), &mut offsets);
        match &p.image.data {
            PdfImageData::Jpeg(j) => {
                out.extend_from_slice(
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
                        p.image.width, p.image.height, j.len()
                    )
                    .as_bytes(),
                );
                out.extend_from_slice(j);
                out.extend_from_slice(b"\nendstream\nendobj\n");
            }
            PdfImageData::Rgb(rgb) => {
                let comp = flate_compress(rgb);
                out.extend_from_slice(
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                        p.image.width, p.image.height, comp.len()
                    )
                    .as_bytes(),
                );
                out.extend_from_slice(&comp);
                out.extend_from_slice(b"\nendstream\nendobj\n");
            }
        }
    }

    // xref
    let xref_off = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", total_objs + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for id in 1..=total_objs {
        let off = offsets.get(&id).copied().unwrap_or(0);
        out.extend_from_slice(format!("{:010} 00000 n \n", off).as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info {} 0 R >>\nstartxref\n{}\n%%EOF\n",
            total_objs + 1,
            obj_info,
            xref_off
        )
        .as_bytes(),
    );
    out
}

/// PDF 字符串转义（括号与反斜杠，非 ASCII 走 UTF-16BE 十六进制）。
pub fn pdf_string(s: &str) -> String {
    let has_non_ascii = s.chars().any(|c| (c as u32) > 0x7F);
    let mut o = String::with_capacity(s.len() + 8);
    if has_non_ascii {
        // PDFDocEncoding 之外的内容必须用 UTF-16BE 并前置 BOM
        o.push_str("(\\376\\377");
        for c in s.encode_utf16() {
            o.push_str(&format!("{:04X}", c));
        }
        o.push(')');
        return o;
    }
    o.push('(');
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            _ if (c as u32) < 0x20 => o.push_str(&format!("\\{:03o}", c as u32)),
            _ => o.push(c),
        }
    }
    o.push(')');
    o
}

/// 极简 zlib（deflate stored 块）压缩：不做熵编码，只加 zlib 头尾。
///
/// 为了零依赖，这里只保证「可被任何 zlib 实现解码」。体积优化交给 JPEG，
/// 内容流本身只有几十字节。
pub fn flate_compress(data: &[u8]) -> Vec<u8> {
    // zlib header: CMF=0x78, FLG=0x01 (no dict, level 0)
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 6);
    out.push(0x78);
    out.push(0x01);
    if data.is_empty() {
        out.push(1);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    }
    let mut i = 0usize;
    while i < data.len() {
        let n = (data.len() - i).min(65535);
        let last = i + n >= data.len();
        out.push(if last { 1 } else { 0 });
        out.extend_from_slice(&(n as u16).to_le_bytes());
        out.extend_from_slice(&(!(n as u16)).to_le_bytes());
        out.extend_from_slice(&data[i..i + n]);
        i += n;
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// 像素尺寸 → PDF 点尺寸。
pub fn page_size_pt(px_w: u32, px_h: u32, dpi: f32) -> (f32, f32) {
    let d = if dpi.is_finite() && dpi > 1.0 {
        dpi
    } else {
        96.0
    };
    (px_w as f32 * 72.0 / d, px_h as f32 * 72.0 / d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_page(width: u32, height: u32) -> PdfPage {
        let (w, h) = page_size_pt(width, height, 96.0);
        PdfPage {
            width_pt: w,
            height_pt: h,
            image: PdfImage {
                data: PdfImageData::Rgb(vec![128; (width * height * 3) as usize]),
                width,
                height,
            },
        }
    }

    #[test]
    fn writes_valid_header_and_trailer() {
        let pdf = write_pdf(&[one_page(8, 8)], &PdfMeta::default());
        assert!(pdf.starts_with(b"%PDF-1.7\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Type /Catalog"));
        assert!(s.contains("/Type /Pages"));
        assert!(s.contains("/Type /Page "));
        assert!(s.contains("/Subtype /Image"));
        assert!(s.contains("trailer"));
    }

    #[test]
    fn xref_offsets_point_at_objects() {
        let pdf = write_pdf(&[one_page(4, 4)], &PdfMeta::default());
        let s = String::from_utf8_lossy(&pdf);
        let xref_pos = s.find("xref\n").unwrap();
        let mut lines = s[xref_pos..].lines();
        lines.next();
        lines.next();
        assert!(lines.next().unwrap().starts_with("0000000000"));
        let obj1 = lines.next().unwrap();
        let off: usize = obj1.split_whitespace().next().unwrap().parse().unwrap();
        assert!(pdf[off..].starts_with(b"1 0 obj"));
    }

    #[test]
    fn multi_page_count_matches() {
        let pages = vec![one_page(4, 4), one_page(4, 4), one_page(4, 4)];
        let pdf = write_pdf(&pages, &PdfMeta::default());
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 3"));
        assert_eq!(s.matches("/Type /Page /").count(), 3);
    }

    #[test]
    fn adler32_known_value() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"a"), 0x00620062);
        assert_eq!(adler32(b"Wikipedia"), 0x11E60398);
    }

    #[test]
    fn flate_stored_blocks_roundtrip_shape() {
        let data = vec![7u8; 100_000];
        let z = flate_compress(&data);
        assert_eq!(z[0], 0x78);
        assert!(z.len() > data.len());
        // 两个 stored 块（65535 + 34465）
        let mut pos = 2usize;
        let mut total = 0usize;
        loop {
            let bfinal = z[pos];
            let len = u16::from_le_bytes([z[pos + 1], z[pos + 2]]);
            pos += 5;
            total += len as usize;
            pos += len as usize;
            if bfinal == 1 {
                break;
            }
        }
        assert_eq!(total, data.len());
    }

    #[test]
    fn pdf_string_escapes() {
        assert_eq!(pdf_string("a(b)c"), "(a\\(b\\)c)");
        assert_eq!(pdf_string("x\\y"), "(x\\\\y)");
    }

    #[test]
    fn pdf_string_cjk_uses_utf16() {
        let s = pdf_string("课件");
        assert!(s.starts_with("(\\376\\377"));
        assert!(s.ends_with(')'));
        // 2 个汉字 = 2 个 UTF-16 码元 = 8 个十六进制字符
        let body = &s[("(\\376\\377".len())..s.len() - 1];
        assert_eq!(body.len(), 8, "body={body}");
        assert_eq!(body, "8BFE4EF6");
    }

    #[test]
    fn page_size_conversion() {
        let (w, h) = page_size_pt(96, 192, 96.0);
        assert!((w - 72.0).abs() < 0.01, "w={w}");
        assert!((h - 144.0).abs() < 0.01, "h={h}");
        let (w2, _) = page_size_pt(96, 96, 0.0);
        assert!((w2 - 72.0).abs() < 0.01);
    }

    #[test]
    fn jpeg_variant_uses_dctdecode() {
        let p = PdfPage {
            width_pt: 10.0,
            height_pt: 10.0,
            image: PdfImage {
                data: PdfImageData::Jpeg(vec![0xFF, 0xD8, 0xFF, 0xD9]),
                width: 1,
                height: 1,
            },
        };
        let s = String::from_utf8_lossy(&write_pdf(&[p], &PdfMeta::default())).to_string();
        assert!(s.contains("/DCTDecode"));
    }

    #[test]
    fn meta_is_written() {
        let m = PdfMeta {
            title: "Course A".into(),
            author: "DFFurina".into(),
            producer: "RustyNote".into(),
            ..Default::default()
        };
        let s = String::from_utf8_lossy(&write_pdf(&[one_page(2, 2)], &m)).to_string();
        assert!(s.contains("/Author (DFFurina)"));
        assert!(s.contains("/Producer (RustyNote)"));
        assert!(s.contains("/Title (Course A)"));
    }

    #[test]
    fn empty_pages_still_valid() {
        let pdf = write_pdf(&[], &PdfMeta::default());
        let s = String::from_utf8_lossy(&pdf);
        assert!(s.contains("/Count 0"));
        assert!(pdf.ends_with(b"%%EOF\n"));
    }
}
