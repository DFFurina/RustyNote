//! 编码器抽象与两条实现。
//!
//! * `H264Encoder`（`h264.rs`）：openh264 实时屏内容编码，带宽优先。
//! * `IntraLosslessEncoder`（`intra.rs`）：自研帧内无损 + 变化区 + lz4/zstd，延迟优先。

pub mod h264;
pub mod intra;

use rustynote_foundation::{CodecPreference, QualityProfile};

use crate::capture::CapturedFrame;
use crate::err::CastError;

pub use h264::{annexb_to_nals, extract_sps_pps, nal_type, nals_to_avcc, H264Enc, H264Encoder};
pub use intra::{Comp, IntraDecoder, IntraLosslessEncoder, INTRA_MAGIC};

/// 编码器接口。
///
/// `encode` 返回该帧的若干编码块；空表示本帧无需发送（画面无变化）。
pub trait VideoEncoder: Send {
    /// 编码一帧。`force_keyframe` 为真时强制关键帧。
    fn encode(
        &mut self,
        f: &CapturedFrame,
        force_keyframe: bool,
    ) -> Result<Vec<Vec<u8>>, CastError>;
    /// 应用新的画质参数（内部按需重建编码器）。
    fn apply(&mut self, q: QualityProfile) -> Result<(), CastError>;
    /// 编码器名称，用于日志与统计。
    fn name(&self) -> &'static str;
}

/// 按画质参数选择编码器：openh264 可用则用 H.264，否则回退无损路径。
pub fn make_encoder(q: QualityProfile) -> Box<dyn VideoEncoder> {
    if H264Encoder::available() {
        match h264::H264Enc::new(q) {
            Ok(e) => {
                log::info!("cast: 使用 openh264 编码器 {:?}", q.preset);
                return Box::new(e);
            }
            Err(e) => log::warn!("cast: openh264 初始化失败 {}，回退无损编码", e),
        }
    }
    log::info!("cast: 使用帧内无损编码器 {:?}", q.preset);
    Box::new(IntraLosslessEncoder::new(q))
}

/// 按编码偏好选择编码器；偏好不可用时自动回退。
pub fn make_encoder_pref(
    q: QualityProfile,
    prefer: Option<CodecPreference>,
) -> Box<dyn VideoEncoder> {
    match prefer {
        Some(CodecPreference::IntraLossless) => {
            log::info!("cast: 按请求使用帧内无损编码 {:?}", q.preset);
            Box::new(IntraLosslessEncoder::new(q))
        }
        Some(CodecPreference::H264) => {
            if H264Encoder::available() {
                if let Ok(e) = h264::H264Enc::new(q) {
                    return Box::new(e);
                }
            }
            log::warn!("cast: H.264 不可用，回退无损编码");
            Box::new(IntraLosslessEncoder::new(q))
        }
        Some(CodecPreference::Av1) => {
            log::warn!("cast: AV1 未实现，回退自动选择");
            make_encoder(q)
        }
        None => make_encoder(q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::{CodecPreference, QualityPreset};

    #[test]
    fn make_encoder_always_returns_usable() {
        for p in QualityPreset::ALL {
            let e = make_encoder(p.profile());
            assert!(!e.name().is_empty());
        }
    }

    #[test]
    fn encoder_name_matches_impl() {
        let e = make_encoder(QualityPreset::Low.profile());
        let n = e.name();
        assert!(n == "openh264" || n == "intra-lossless", "未知编码器名 {n}");
    }

    #[test]
    fn forced_preference_is_respected() {
        let q = QualityPreset::High.profile();
        let e = make_encoder_pref(q, Some(CodecPreference::IntraLossless));
        assert_eq!(e.name(), "intra-lossless");
        // AV1 未实现：回退到可用编码器而不是 panic。
        let e = make_encoder_pref(q, Some(CodecPreference::Av1));
        assert!(!e.name().is_empty());
    }
}
