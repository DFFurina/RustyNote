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
}

impl H264Enc {
    pub fn new(q: QualityProfile) -> Result<Self, CastError> {
        Ok(Self {
            enc: build_encoder(&q)?,
            q,
            since_key: u32::MAX,
            frames: 0,
            bytes: 0,
        })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn sent_bytes(&self) -> u64 {
        self.bytes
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
