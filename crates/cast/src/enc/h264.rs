//! openh264 编码 / 解码（H.264 实时屏内容）。

use std::borrow::Cow;
use std::sync::OnceLock;

use openh264::decoder::Decoder as CoreDecoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder as CoreEncoder, EncoderConfig, FrameRate, IntraFramePeriod,
    UsageType,
};
use openh264::formats::{RgbaSliceU8, YUVBuffer, YUVSource};
use openh264::OpenH264API;
use rustynote_foundation::QualityProfile;

use crate::capture::{now_ms, CapturedFrame};
use crate::enc::VideoEncoder;
use crate::err::CastError;

/// 不限码率档位（Ultra）使用的目标码率。
pub const UNLIMITED_BPS: u32 = 20_000_000;

/// H.264 能力标记类型。真正状态在 `H264Enc` / `H264Dec` 内。
pub struct H264Encoder;

impl H264Encoder {
    /// openh264 是否可用（进程内只探测一次）。
    pub fn available() -> bool {
        static PROBE: OnceLock<bool> = OnceLock::new();
        *PROBE.get_or_init(
            || match CoreEncoder::with_api_config(api(), EncoderConfig::new()) {
                Ok(_) => {
                    log::info!("h264: openh264 可用");
                    true
                }
                Err(e) => {
                    log::warn!("h264: openh264 不可用 {}", e);
                    false
                }
            },
        )
    }

    /// 创建一个解码器。
    pub fn decoder() -> Result<H264Dec, CastError> {
        H264Dec::new()
    }
}

fn api() -> OpenH264API {
    OpenH264API::from_source()
}

// ---------------------------------------------------------------------------
// Annex-B ↔ AVCC
// ---------------------------------------------------------------------------

/// 在 `at` 处的起始码长度（`00 00 01` 为 3，`00 00 00 01` 为 4）。
fn start_code_len(data: &[u8], at: usize) -> Option<usize> {
    if at + 3 > data.len() || data[at] != 0 || data[at + 1] != 0 {
        return None;
    }
    match data[at + 2] {
        1 => Some(3),
        0 if at + 4 <= data.len() && data[at + 3] == 1 => Some(4),
        _ => None,
    }
}

/// 把 Annex-B 码流切成 NAL（**不含**起始码）。
///
/// openh264 吐出来的是 Annex-B，而 MP4 的 `mdat` 要 AVCC（长度前缀），
/// 所以这一步是封装必需，顺便也是取 SPS/PPS 的唯一途径——`CoreEncoder`
/// 不直接暴露它们。
pub fn annexb_to_nals(data: &[u8]) -> Vec<&[u8]> {
    let mut nals = Vec::new();
    let mut i = 0usize;
    let mut start: Option<usize> = None;
    while i < data.len() {
        if let Some(n) = start_code_len(data, i) {
            if let Some(s) = start {
                if s < i {
                    nals.push(&data[s..i]);
                }
            }
            i += n;
            start = Some(i);
        } else {
            i += 1;
        }
    }
    if let Some(s) = start {
        if s < data.len() {
            nals.push(&data[s..]);
        }
    }
    nals
}

/// NAL 类型（字节低 5 位）：7 = SPS、8 = PPS、5 = IDR。
pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map(|b| b & 0x1f).unwrap_or(0)
}

/// 把 NAL 们拼成 AVCC：每段前面加 4 字节大端长度。
pub fn nals_to_avcc(nals: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nals.iter().map(|n| n.len() + 4).sum());
    for n in nals {
        out.extend_from_slice(&(n.len() as u32).to_be_bytes());
        out.extend_from_slice(n);
    }
    out
}

/// 从一个关键帧码流里取出 (SPS, PPS)。取不到就返回 `None`。
pub fn extract_sps_pps(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut sps = None;
    let mut pps = None;
    for n in annexb_to_nals(data) {
        match nal_type(n) {
            7 if sps.is_none() => sps = Some(n.to_vec()),
            8 if pps.is_none() => pps = Some(n.to_vec()),
            _ => {}
        }
    }
    match (sps, pps) {
        (Some(s), Some(p)) => Some((s, p)),
        _ => None,
    }
}

fn build_encoder(q: &QualityProfile) -> Result<CoreEncoder, CastError> {
    let bps = if q.bitrate_kbps == 0 {
        UNLIMITED_BPS
    } else {
        q.bitrate_kbps.saturating_mul(1000)
    };
    let cfg = EncoderConfig::new()
        .bitrate(BitRate::from_bps(bps))
        .max_frame_rate(FrameRate::from_hz(q.fps.max(1) as f32))
        .usage_type(UsageType::ScreenContentRealTime)
        .intra_frame_period(IntraFramePeriod::from_num_frames(
            q.keyframe_interval.max(1),
        ))
        // 屏幕内容模式下 openh264 不支持自适应量化与背景检测，
        // 显式关掉以免它每次初始化都打一堆 ParamValidation 警告。
        // 丢帧必须保持开启：一旦带目标码率，openh264 需要靠它做码率控制。
        .adaptive_quantization(false)
        .background_detection(false)
        .skip_frames(true)
        .complexity(Complexity::Medium);
    CoreEncoder::with_api_config(api(), cfg)
        .map_err(|e| CastError::Encode(format!("openh264 初始化失败 {e}")))
}

/// H.264 编码器。
pub struct H264Enc {
    enc: CoreEncoder,
    q: QualityProfile,
    since_key: u32,
    frames: u64,
    bytes: u64,
    /// 最近一次关键帧里带出来的 (SPS, PPS)，给 MP4 封装的 `avcC` 用。
    sps_pps: Option<(Vec<u8>, Vec<u8>)>,
}

impl H264Enc {
    pub fn new(q: QualityProfile) -> Result<Self, CastError> {
        Ok(Self {
            enc: build_encoder(&q)?,
            q,
            since_key: u32::MAX,
            frames: 0,
            bytes: 0,
            sps_pps: None,
        })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn sent_bytes(&self) -> u64 {
        self.bytes
    }

    /// 最近一次关键帧里的 (SPS, PPS)。
    ///
    /// `CoreEncoder` 不暴露这两个，只能从码流里提；所以非要关键帧先编过才有值。
    /// MP4 封装的 `avcC` 必须拿到它们，否则播放器解不出参数集。
    pub fn sps_pps(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
        self.sps_pps.as_ref()
    }
}

impl VideoEncoder for H264Enc {
    fn encode(
        &mut self,
        f: &CapturedFrame,
        force_keyframe: bool,
    ) -> Result<Vec<Vec<u8>>, CastError> {
        if !f.is_consistent() {
            return Err(CastError::Encode(format!(
                "帧数据不自洽 {}x{}",
                f.width, f.height
            )));
        }
        // H.264 4:2:0 要求偶数宽高。
        let w = (f.width as usize) & !1;
        let h = (f.height as usize) & !1;
        if w < 2 || h < 2 {
            return Err(CastError::Encode(format!(
                "尺寸过小 {}x{}",
                f.width, f.height
            )));
        }
        let rgba: Cow<'_, [u8]> = if w == f.width as usize && h == f.height as usize {
            Cow::Borrowed(f.pixels.as_slice())
        } else {
            Cow::Owned(trim_even(&f.pixels, f.width as usize, w, h))
        };

        let need_key = force_keyframe
            || self.since_key == u32::MAX
            || self.since_key + 1 >= self.q.keyframe_interval;
        if need_key {
            self.enc.force_intra_frame();
            self.since_key = 0;
        } else {
            self.since_key = self.since_key.saturating_add(1);
        }

        let yuv = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(rgba.as_ref(), (w, h)));
        let bs = self
            .enc
            .encode(&yuv)
            .map_err(|e| CastError::Encode(format!("openh264 编码失败 {e}")))?;
        let data = bs.to_vec();
        self.frames += 1;
        if data.is_empty() {
            // 编码器判定本帧可跳过。
            return Ok(Vec::new());
        }
        // 关键帧里带着 SPS/PPS，顺手存下来给 MP4 封装用（`CoreEncoder` 不直接给）。
        if need_key {
            if let Some(sp) = extract_sps_pps(&data) {
                self.sps_pps = Some(sp);
            }
        }
        self.bytes += data.len() as u64;
        Ok(vec![data])
    }

    fn apply(&mut self, q: QualityProfile) -> Result<(), CastError> {
        if q != self.q {
            self.enc = build_encoder(&q)?;
            self.q = q;
            self.since_key = u32::MAX;
        }
        Ok(())
    }

    fn name(&self) -> &'static str {
        "openh264"
    }
}

/// 裁掉最后一列 / 行，使宽高为偶数。
fn trim_even(px: &[u8], src_w: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let s = y * src_w * 4;
        let d = y * w * 4;
        out[d..d + w * 4].copy_from_slice(&px[s..s + w * 4]);
    }
    out
}

/// H.264 解码器。
pub struct H264Dec {
    dec: CoreDecoder,
    frames: u64,
}

impl H264Dec {
    pub fn new() -> Result<Self, CastError> {
        let dec = CoreDecoder::new()
            .map_err(|e| CastError::Encode(format!("openh264 解码器初始化失败 {e}")))?;
        Ok(Self { dec, frames: 0 })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// 解码一个访问单元；编码器暂不出图时返回 `None`。
    pub fn decode(&mut self, data: &[u8]) -> Result<Option<CapturedFrame>, CastError> {
        let yuv = self
            .dec
            .decode(data)
            .map_err(|e| CastError::Encode(format!("openh264 解码失败 {e}")))?;
        let yuv = match yuv {
            Some(y) => y,
            None => return Ok(None),
        };
        let (w, h) = yuv.dimensions();
        if w == 0 || h == 0 {
            return Err(CastError::Encode("解码尺寸为 0".into()));
        }
        let mut out = vec![0u8; w * h * 4];
        yuv.write_rgba8(&mut out);
        self.frames += 1;
        Ok(Some(CapturedFrame::new(w as u32, h as u32, out, now_ms())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一段 Annex-B：起始码 + NAL。
    fn annexb(nals: &[&[u8]]) -> Vec<u8> {
        let mut v = Vec::new();
        for n in nals {
            v.extend_from_slice(&[0, 0, 0, 1]);
            v.extend_from_slice(n);
        }
        v
    }

    #[test]
    fn annexb_splits_on_four_byte_start_codes() {
        // 0x67 = SPS(7)，0x68 = PPS(8)，0x65 = IDR(5)
        let data = annexb(&[&[0x67, 0xaa], &[0x68, 0xbb], &[0x65, 0xcc]]);
        let nals = annexb_to_nals(&data);
        assert_eq!(nals.len(), 3, "应切出 3 个 NAL");
        assert_eq!(nal_type(nals[0]), 7, "第一个应是 SPS");
        assert_eq!(nal_type(nals[1]), 8, "第二个应是 PPS");
        assert_eq!(nal_type(nals[2]), 5, "第三个应是 IDR");
        assert_eq!(nals[0], &[0x67, 0xaa], "起始码必须被剥掉");
        assert_eq!(nals[2], &[0x65, 0xcc]);
    }

    #[test]
    fn annexb_accepts_three_byte_start_codes() {
        let mut data = Vec::new();
        data.extend_from_slice(&[0, 0, 1]);
        data.extend_from_slice(&[0x67, 0x01]);
        data.extend_from_slice(&[0, 0, 1]);
        data.extend_from_slice(&[0x68, 0x02]);
        let nals = annexb_to_nals(&data);
        assert_eq!(nals.len(), 2, "3 字节起始码也要认");
        assert_eq!(nals[1], &[0x68, 0x02]);
    }

    #[test]
    fn annexb_trailing_nal_without_next_start_code_is_kept() {
        let data = annexb(&[&[0x67, 0x01], &[0x65, 0x02, 0x03]]);
        let nals = annexb_to_nals(&data);
        assert_eq!(
            nals.last().unwrap(),
            &[0x65, 0x02, 0x03],
            "最后一个 NAL 要到流末尾"
        );
    }

    #[test]
    fn avcc_prefixes_each_nal_with_its_length() {
        let nals: Vec<&[u8]> = vec![&[0x65, 0xaa, 0xbb], &[0x41, 0xcc]];
        let out = nals_to_avcc(&nals);
        assert_eq!(&out[0..4], &3u32.to_be_bytes(), "第一段长度 3");
        assert_eq!(&out[4..7], &[0x65, 0xaa, 0xbb]);
        assert_eq!(&out[7..11], &2u32.to_be_bytes(), "第二段长度 2");
        assert_eq!(&out[11..13], &[0x41, 0xcc]);
        assert_eq!(out.len(), 5 + 8);
    }

    #[test]
    fn extract_sps_pps_pulls_both_out_of_a_keyframe() {
        let data = annexb(&[&[0x67, 0x64, 0x00], &[0x68, 0xee], &[0x65, 0x88]]);
        let (sps, pps) = extract_sps_pps(&data).expect("关键帧里应有 SPS/PPS");
        assert_eq!(sps, vec![0x67, 0x64, 0x00]);
        assert_eq!(pps, vec![0x68, 0xee]);
    }

    #[test]
    fn extract_sps_pps_is_none_without_parameter_sets() {
        // 只有 IDR，没有 SPS/PPS
        let data = annexb(&[&[0x65, 0x88]]);
        assert!(extract_sps_pps(&data).is_none());
    }

    use super::*;
    use rustynote_foundation::QualityPreset;

    fn frame(w: u32, h: u32) -> CapturedFrame {
        let mut px = vec![0u8; w as usize * h as usize * 4];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (y * w as usize + x) * 4;
                px[i] = (x % 256) as u8;
                px[i + 1] = (y % 256) as u8;
                px[i + 2] = ((x + y) % 256) as u8;
                px[i + 3] = 255;
            }
        }
        CapturedFrame::new(w, h, px, 1)
    }

    #[test]
    fn probe_is_stable() {
        let a = H264Encoder::available();
        let b = H264Encoder::available();
        assert_eq!(a, b);
        println!("openh264 available = {a}");
    }

    #[test]
    fn encode_decode_roundtrip_when_available() {
        if !H264Encoder::available() {
            println!("openh264 不可用，跳过往返测试");
            return;
        }
        let mut e = H264Enc::new(QualityPreset::High.profile()).expect("编码器可建");
        let mut d = H264Dec::new().expect("解码器可建");
        let f = frame(320, 240);
        let mut decoded = None;
        for _ in 0..3 {
            let chunks = e.encode(&f, true).expect("编码成功");
            if chunks.is_empty() {
                continue;
            }
            if let Ok(Some(out)) = d.decode(&chunks[0]) {
                decoded = Some(out);
                break;
            }
        }
        let out = decoded.expect("应解出一帧");
        assert_eq!((out.width, out.height), (320, 240));
        assert!(out.is_consistent());
    }

    #[test]
    fn odd_size_is_trimmed() {
        if !H264Encoder::available() {
            return;
        }
        let mut e = H264Enc::new(QualityPreset::Medium.profile()).unwrap();
        let f = frame(321, 241);
        let chunks = e.encode(&f, true).expect("奇数尺寸应被裁剪后编码");
        assert!(chunks.len() <= 1);
    }

    #[test]
    fn apply_rebuilds_with_new_params() {
        if !H264Encoder::available() {
            return;
        }
        let mut e = H264Enc::new(QualityPreset::High.profile()).unwrap();
        let f = frame(64, 64);
        let _ = e.encode(&f, true).unwrap();
        e.apply(QualityPreset::Low.profile()).unwrap();
        assert_eq!(e.since_key, u32::MAX);
        assert!(e.encode(&f, false).is_ok());
    }

    #[test]
    fn tiny_frame_rejected() {
        let e = H264Enc::new(QualityPreset::Low.profile());
        if let Ok(mut e) = e {
            let f = CapturedFrame::new(1, 1, vec![0; 4], 0);
            assert!(e.encode(&f, true).is_err());
        }
    }

    #[test]
    fn frag_pipeline_roundtrip_when_available() {
        use crate::frag::{split_frame, Reassembler, FLAG_H264, FLAG_KEYFRAME, MAX_FRAME_BYTES};
        if !H264Encoder::available() {
            println!("openh264 不可用，跳过分片管道测试");
            return;
        }
        let mut e = H264Enc::new(QualityPreset::High.profile()).expect("编码器可建");
        let mut d = H264Dec::new().expect("解码器可建");
        let f = frame(160, 128);
        let mut decoded = None;
        for i in 0..5u32 {
            let chunks = match e.encode(&f, i == 0) {
                Ok(c) => c,
                Err(err) => panic!("编码失败 {err}"),
            };
            if chunks.is_empty() {
                continue;
            }
            let payload: Vec<u8> = chunks.concat();
            let mut flags = FLAG_H264;
            if i == 0 {
                flags |= FLAG_KEYFRAME;
            }
            let pkts = split_frame(i, 100 + i, flags, &payload);
            let mut r = Reassembler::new(MAX_FRAME_BYTES);
            let mut done = None;
            for p in &pkts {
                if let Some(x) = r.push(p) {
                    done = Some(x);
                }
            }
            let done = done.expect("分片后应能重组");
            assert_eq!(done.data, payload);
            assert!(done.h264 && !done.intra);
            match d.decode(&done.data) {
                Ok(Some(out)) => {
                    decoded = Some(out);
                    break;
                }
                Ok(None) => continue,
                Err(err) => panic!("解码失败 {err}"),
            }
        }
        let out = decoded.expect("应解出一帧");
        assert_eq!((out.width, out.height), (160, 128));
    }
}
