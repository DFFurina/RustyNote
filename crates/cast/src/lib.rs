//! RustyNote 投屏层。
//!
//! 目标：局域网 / 热点内**完全离线**的对等投屏，对标并超过原软件体验。
//!
//! 组成：
//! * `disc`  —— UDP 组播 + 广播双通道设备发现（热点下也能兜住）
//! * `host`  —— 接收端（教师电脑）：广播自身、握手鉴权、收媒体、下发画质与反向输入
//! * `client` —— 发送端（被投屏设备）：发现、握手、抓屏编码、UDP 推流
//! * `enc`   —— 两条编码路径：openh264 与自研帧内无损（变化区 + lz4/zstd）
//! * `frag`  —— 媒体分片 / 重组（容忍乱序、丢片、超大帧）
//! * `hotspot` —— Windows / macOS / Linux 热点控制（外部命令封装）

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod capture;
pub mod client;
pub mod device;
pub mod disc;
pub mod enc;
pub mod err;
pub mod event;
pub mod frag;
pub mod host;
pub mod hotspot;
pub mod net;
pub mod quality;
pub mod web;
pub mod wire;

pub use capture::{CaptureSource, CapturedFrame, DiffState, DirtyRect};
pub use client::{CastClient, ClientConfig};
pub use device::{DevChange, DeviceInfo, DeviceTable, DEVICE_TTL_MS};
pub use disc::{Discovery, DiscoveryCtx};
pub use enc::{
    annexb_to_nals, extract_sps_pps, make_encoder, make_encoder_pref, nal_type, nals_to_avcc, Comp,
    H264Enc, H264Encoder, IntraDecoder, IntraLosslessEncoder, VideoEncoder,
};
pub use err::CastError;
pub use event::{CastEvent, DecodedFrame, EventBus};
pub use frag::{
    split_frame, FragHdr, Reassembled, Reassembler, FLAG_H264, FLAG_INTRA, FLAG_KEYFRAME,
    FLAG_LAST, MAX_PAYLOAD,
};
pub use host::{CastHost, HostConfig};
pub use hotspot::{HotspotController, HotspotInfo};
pub use net::{diagnose, NetworkDiag};
pub use quality::{QualityGovernor, Sample};
pub use web::{WebConfig, DEFAULT_WEB_PORT, PAGE_HTML};

/// 8 位十六进制随机标识，用于会话 id / 设备 id 后缀。
pub fn short_id() -> String {
    let u = uuid::Uuid::new_v4();
    u.simple().to_string()[..8].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_manifest() {
        assert_eq!(VERSION, env!("CARGO_PKG_VERSION"));
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn short_id_is_stable_shape() {
        let a = short_id();
        let b = short_id();
        assert_eq!(a.len(), 8);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
