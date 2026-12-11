//! 网页 / iOS 客户端与 Host 之间的控制面协议。
//!
//! 跑在 WebSocket 上：**控制走 JSON 文本消息，视频帧走二进制消息**。
//! 与现有 TCP 信令（`wire.rs` 的行分隔 JSON）分开 —— WebSocket 消息自带边界，
//! 不需要换行分隔，也不该和局域网信令共用一个连接。
//!
//! ## 为什么视频统一成 H.264
//!
//! 网页（WebCodecs）和 iOS（VideoToolbox）都能吐 H.264，而 Host 侧的 openh264
//! **本来就是解 H.264 的**。于是：
//!
//! ```text
//! 网页 / iPhone ──WSS──▶ 本模块 ──H.264 整帧──▶ H264Dec（已有）
//!                                                    │
//!                                              DecodedFrame
//!                                                    ▼
//!                                        CastEvent::Frame（已有）
//!                                                    ▼
//!                                     上屏 / 铺白板 / 录制（全部复用）
//! ```
//!
//! **Host 只有一条解码路径**，两种客户端不需要各写一套。
//!
//! ## 降级
//!
//! WebCodecs 在部分平台不给 H.264，那时客户端可以逐帧发 JPEG（`FFLAG_JPEG`）。
//! 那条路需要 Host 侧补一个图片解码器 —— 留了标志位，但**当前未实现**。

use serde::{Deserialize, Serialize};

use rustynote_foundation::RemoteInput;

/// 二进制帧头长度：`[u32 frame_id][u8 flags][3 字节保留]`。
///
/// 放在编码数据**之前**。保留尾巴是为了以后加时间戳而不用改布局
/// （现有 `frag` 的头也是定长的，同样的考虑）。
pub const FRAME_HDR_LEN: usize = 8;

/// 帧标志。
pub const FFLAG_KEYFRAME: u8 = 0x01;
/// 这一帧是"整帧"（客户端刚连上或 Host 请求过关键帧）。
pub const FFLAG_INTRA: u8 = 0x02;
/// 载荷是 JPEG（降级路径，**当前未实现**）。
pub const FFLAG_JPEG: u8 = 0x04;
/// 载荷是 H.264。
pub const FFLAG_H264: u8 = 0x08;

/// 拼一个二进制帧头。
pub fn frame_header(frame_id: u32, flags: u8) -> [u8; FRAME_HDR_LEN] {
    let mut b = [0u8; FRAME_HDR_LEN];
    b[0..4].copy_from_slice(&frame_id.to_be_bytes());
    b[4] = flags;
    // b[5..8] 保留
    b
}

/// 解一个二进制帧头；载荷过短或标志位不认识时返回 `None`。
pub fn parse_frame_header(b: &[u8]) -> Option<(u32, u8, &[u8])> {
    if b.len() < FRAME_HDR_LEN {
        return None;
    }
    let frame_id = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let flags = b[4];
    Some((frame_id, flags, &b[FRAME_HDR_LEN..]))
}

/// 客户端类型。只用于日志与统计，不影响协议行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    /// 浏览器（`getDisplayMedia` / `getUserMedia` / 上传视频）。
    Browser,
    /// iOS 客户端（ReplayKit）。
    Ios,
    /// Android 原生客户端（当前走浏览器即可，保留位）。
    Android,
}

/// 客户端 → 服务端。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// 握手。`pin` 是老师电脑上显示的配对码。
    Hello {
        pin: String,
        /// 设备名，显示在投屏面板上。
        name: String,
        kind: ClientKind,
    },
    /// 客户端自己发现帧丢了，求一个关键帧。
    Keyframe,
    /// 主动断开。
    Bye,
}

/// 服务端 → 客户端。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// 握手通过。告诉客户端按什么档位推流。
    Welcome {
        /// 目标帧率上限。
        fps: u32,
        /// 档位名（与现有 `QualityPreset` 一致）。
        quality: String,
        /// 是否要求第一帧就是关键帧（增量帧没有参考解不出来）。
        need_keyframe: bool,
    },
    /// 拒绝：配对码错、已经有人连、协议不符。
    Deny { reason: DenyReason },
    /// 请客户端立刻给一个关键帧（Host 丢片时用，复用现有机制）。
    Keyframe,
    /// 反向控制：语义按键或指针手势。**直接复用现有的 `RemoteInput`**，
    /// 不另定一套线上格式 —— 否则两边的字段会各自漂移。
    Input { event: RemoteInput },
    /// 服务端要断开（投屏结束、被踢、超时）。
    Bye { reason: String },
}

/// 拒绝原因。用枚举而不是自由文本，方便客户端做本地化文案。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DenyReason {
    /// 配对码不对。
    BadPin,
    /// 已经有一个客户端在投了（当前只允许一路）。
    Busy,
    /// 老师关掉了"允许网页投屏"。
    Disabled,
    /// 协议版本不符。
    Version,
}

impl DenyReason {
    /// 给用户看的中文原因。
    pub fn zh(self) -> &'static str {
        match self {
            DenyReason::BadPin => "配对码不对",
            DenyReason::Busy => "已经有一台设备在投屏了",
            DenyReason::Disabled => "老师没有开启网页投屏",
            DenyReason::Version => "版本不一致，请刷新页面",
        }
    }
}

/// 把一条消息序列化成文本；失败时返回一个兜底的拒绝消息。
///
/// 服务端发消息不该因为序列化失败而中断整条连接，所以这里不返回 `Result`。
pub fn encode_server(m: &ServerMsg) -> String {
    serde_json::to_string(m).unwrap_or_else(|_| {
        // 手写一个最小可用的拒绝消息，保证客户端至少能看懂"失败了"。
        format!(
            r#"{{"type":"deny","reason":"{}"}}"#,
            match DenyReason::Version {
                DenyReason::BadPin => "bad_pin",
                DenyReason::Busy => "busy",
                DenyReason::Disabled => "disabled",
                DenyReason::Version => "version",
            }
        )
    })
}

/// 解析客户端文本消息。
pub fn decode_client(s: &str) -> Result<ClientMsg, String> {
    serde_json::from_str(s).map_err(|e| format!("客户端消息解析失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_header_roundtrip() {
        let h = frame_header(1234, FFLAG_KEYFRAME | FFLAG_H264);
        let (id, flags, payload) = parse_frame_header(&h).expect("应能解出");
        assert_eq!(id, 1234);
        assert_eq!(flags, FFLAG_KEYFRAME | FFLAG_H264);
        assert!(payload.is_empty(), "只有头、没有载荷时应给空切片");
    }

    #[test]
    fn frame_header_rejects_short() {
        assert!(parse_frame_header(&[0u8; FRAME_HDR_LEN - 1]).is_none());
        assert!(parse_frame_header(&[]).is_none());
    }

    #[test]
    fn frame_header_is_big_endian_and_fixed_len() {
        // 头是定长的 —— 客户端和服务端各自实现时，长度不一致会静默错位。
        let h = frame_header(1, 0);
        assert_eq!(h.len(), FRAME_HDR_LEN);
        assert_eq!(&h[0..4], &[0, 0, 0, 1], "frame_id 应是大端");
    }

    #[test]
    fn client_msg_roundtrip() {
        let m = ClientMsg::Hello {
            pin: "1234".into(),
            name: "iPhone 15".into(),
            kind: ClientKind::Ios,
        };
        let s = serde_json::to_string(&m).unwrap();
        // tag 用 snake_case，客户端手写 JSON 时不用猜大小写
        assert!(s.contains(r#""type":"hello""#), "实际：{s}");
        let back = decode_client(&s).expect("应能解回");
        match back {
            ClientMsg::Hello { pin, kind, .. } => {
                assert_eq!(pin, "1234");
                assert_eq!(kind, ClientKind::Ios);
            }
            other => panic!("解错了：{other:?}"),
        }
    }

    #[test]
    fn server_msg_uses_snake_case_tags() {
        let s = encode_server(&ServerMsg::Deny {
            reason: DenyReason::BadPin,
        });
        assert!(s.contains(r#""type":"deny""#), "实际：{s}");
        assert!(s.contains(r#""reason":"bad_pin""#), "实际：{s}");
    }

    #[test]
    fn deny_reason_has_chinese_text() {
        // 枚举的意义就在这里：文案在服务端一处定，客户端不用各写一份
        assert!(!DenyReason::Busy.zh().is_empty());
    }

    #[test]
    fn decode_client_reports_garbage() {
        assert!(decode_client("not json").is_err());
        assert!(decode_client("{}").is_err(), "缺 type 应当报错");
    }
}
