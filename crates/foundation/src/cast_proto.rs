//! 投屏协议定义。
//!
//! 设计目标（对齐并超越原软件的投屏链路）：
//!
//! * **零云依赖**：全部发现 / 信令 / 媒体都在局域网内完成，可脱离互联网在热点下工作。
//! * **显式版本协商**：握手交换 `protocol` 与能力位图，不匹配时自动降级。
//! * **单连接多路复用**：一条 TCP 连接承载控制面，媒体面走独立通道（RTP/UDP 或 TCP 隧道）。
//! * **可控延迟**：握手中即交换期望帧率 / 码率 / 分辨率，接收端可随时下发质量指令。
//!
//! 消息统一为 JSON：`{"action": "...", "content": {"id": N, "body": {...}}}`。
//! 与原软件一致的外层结构，便于用同一套抓包工具对比验证。

use serde::{Deserialize, Serialize};

/// 固定信令端口（教师端监听）。原软件使用动态端口 + 固定端口双监听，
/// 这里只保留固定端口 + 发现广播，避免端口扫描。
pub const DEFAULT_SIGNAL_PORT: u16 = 47110;
/// 媒体通道端口（RTP/UDP 或 TCP 隧道）。
pub const DEFAULT_MEDIA_PORT: u16 = 47111;
/// UDP 发现广播端口。
pub const DEFAULT_DISCOVERY_PORT: u16 = 47112;

/// 设备自动发现广播的组播地址（局域网内可用，热点下回退到 255.255.255.255）。
pub const DISCOVERY_MULTICAST: &str = "239.255.71.10";

/// 消息 action。
pub mod action {
    /// 教师端（接收端）发给自己的控制面动作，与原软件保持同名以便对照。
    pub const MASTER: &str = "Master_Message";
    /// 学生端（发送端 / 手机端）控制面动作。
    pub const MOBILE: &str = "Mobile_Message";
    /// 发现广播（UDP）。
    pub const DISCOVER: &str = "RustyNote_Discover";
    /// 发现应答（UDP）。
    pub const ANNOUNCE: &str = "RustyNote_Announce";
}

/// 控制面消息 ID。数值沿用原软件的分段，新增项使用 1000+ 段，避免语义冲突。
pub mod msg {
    // ---- 设备与连接 ----
    pub const HEARTBEAT: u16 = 0;
    pub const CONNECTION_INFO: u16 = 1;
    pub const CONNECTION_INFO_REPLY: u16 = 2;
    pub const DEVICE_CONNECTION_CHANGED: u16 = 10;
    /// 请求开始投屏（屏幕共享）。
    pub const START_MIRROR: u16 = 11;
    pub const USER_CHANGED: u16 = 20;
    pub const DISCONNECT_REQUEST: u16 = 30;

    // ---- WebRTC 信令 ----
    pub const START_RTC_MIRROR: u16 = 40;
    pub const START_RTC_MIRROR_REPLY: u16 = 41;
    pub const STOP_RTC_MIRROR: u16 = 42;
    pub const NOTIFY_RTC_STOPPED: u16 = 43;
    pub const NOTIFY_RTC_CONNECTED: u16 = 44;
    pub const NOTIFY_RTC_CONNECT_FAILED: u16 = 45;
    pub const NOTIFY_RTC_ABNORMAL_DISCONNECT: u16 = 46;
    pub const CLOSE_MIRROR_WINDOW: u16 = 47;
    pub const NOTIFY_BROWSER_ERROR: u16 = 48;
    pub const ORIENTATION_CHANGED: u16 = 49;
    pub const NOTIFY_START_MIRROR_ERROR: u16 = 50;
    pub const RECEIVE_CANDIDATES: u16 = 51;
    pub const SEND_CANDIDATES: u16 = 52;

    // ---- 学生端 → 教师端（原软件 7xx 段）----
    pub const EXCHANGE_CONNECTION: u16 = 701;
    pub const EXCHANGE_CONNECTION_REPLY: u16 = 702;
    pub const DEVICE_DISCONNECT: u16 = 703;
    pub const RECEIVER_DISCONNECT: u16 = 704;
    pub const START_MIRROR_REQUEST: u16 = 711;
    pub const START_MIRROR_REPLY: u16 = 712;
    pub const RECEIVE_CANDIDATES_REQ: u16 = 713;
    pub const SEND_CANDIDATES_REQ: u16 = 714;
    pub const DEVICE_END_MIRROR: u16 = 715;
    pub const RECEIVER_END_MIRROR: u16 = 716;
    pub const SIZE_ORIENTATION_CHANGE: u16 = 721;
    pub const WINDOW_SIZE_CHANGED: u16 = 724;
    pub const CHANGE_WINDOW_STATE: u16 = 725;
    pub const CHANGE_WINDOW_STATE_REPLY: u16 = 726;

    // ---- RustyNote 扩展：双向控制与质量调节 ----
    /// 控制端（观看方）→ 被投屏端：指针 / 触控 / 键盘事件。
    pub const REMOTE_INPUT: u16 = 1000;
    pub const REMOTE_INPUT_REPLY: u16 = 1001;
    /// 观看方请求调整画质参数。
    pub const QUALITY_REQUEST: u16 = 1002;
    /// 被投屏端上报当前编码状态与统计。
    pub const STATS_REPORT: u16 = 1003;
    /// 同步白板场景增量（用于离线协同批注）。
    pub const SCENE_DELTA: u16 = 1004;
    pub const SCENE_DELTA_REPLY: u16 = 1005;
    /// 请求完整场景快照。
    pub const SCENE_SNAPSHOT_REQUEST: u16 = 1006;
    pub const SCENE_SNAPSHOT: u16 = 1007;
    /// 激光笔轨迹实时同步（轻量、不落盘）。
    pub const LASER_TRACE: u16 = 1008;
    /// 观看方主动请求关键帧（丢包恢复）。
    pub const REQUEST_KEYFRAME: u16 = 1009;
}

/// 统一消息信封。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageBase {
    pub action: String,
    pub content: MessageContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageContent {
    pub id: u16,
    /// 消息体；用 `serde_json::Value` 保持与对端解耦。
    #[serde(default)]
    pub body: serde_json::Value,
}

impl MessageBase {
    pub fn new(id: u16, body: serde_json::Value) -> Self {
        Self {
            action: action::MASTER.to_string(),
            content: MessageContent { id, body },
        }
    }

    pub fn master(id: u16, body: serde_json::Value) -> Self {
        Self {
            action: action::MASTER.to_string(),
            content: MessageContent { id, body },
        }
    }

    pub fn mobile(id: u16, body: serde_json::Value) -> Self {
        Self {
            action: action::MOBILE.to_string(),
            content: MessageContent { id, body },
        }
    }

    /// 从类型化负载构造。
    pub fn of<T: Serialize>(id: u16, payload: &T) -> serde_json::Result<Self> {
        Ok(Self {
            action: action::MASTER.to_string(),
            content: MessageContent {
                id,
                body: serde_json::to_value(payload)?,
            },
        })
    }

    /// 解析类型化负载。
    pub fn parse_body<T: for<'de> Deserialize<'de>>(&self) -> serde_json::Result<T> {
        serde_json::from_value(self.content.body.clone())
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    pub fn from_json(s: &str) -> serde_json::Result<Self> {
        serde_json::from_str(s)
    }
}

// ---------------------------------------------------------------------------
// 发现广播
// ---------------------------------------------------------------------------

/// UDP 发现包（教师端周期广播，学生端据此填充设备列表）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoverPacket {
    pub action: String,
    /// 设备唯一 ID。
    pub device: String,
    /// 人类可读名称。
    pub name: String,
    /// 信令端口。
    pub port: u16,
    /// 媒体端口。
    pub media_port: u16,
    pub protocol: u32,
    pub version: String,
    /// 能力位图。
    pub caps: Capabilities,
    /// 是否要求配对码。
    pub need_pin: bool,
    /// 当前是否已在投屏（用于列表展示）。
    pub busy: bool,
    /// 所在网络（SSID 或热点名，仅展示用）。
    #[serde(default)]
    pub network: String,
}

/// 能力位图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Capabilities {
    /// 支持 H.264 硬/软编码。
    pub video_h264: bool,
    /// 支持 AV1（若两端都支持则优先，压缩率更高）。
    pub video_av1: bool,
    /// 支持无损帧内编码（局域网高带宽下的最低延迟档）。
    pub video_lossless: bool,
    /// 支持音频。
    pub audio: bool,
    /// 支持反向控制（观看方注入指针 / 键盘）。
    pub remote_input: bool,
    /// 支持白板场景增量同步。
    pub scene_sync: bool,
    /// 支持多屏（多显示器分别投屏）。
    pub multi_display: bool,
    /// 支持录制。
    pub record: bool,
}

impl Capabilities {
    pub fn bits(&self) -> u32 {
        let mut b = 0u32;
        for (i, v) in [
            self.video_h264,
            self.video_av1,
            self.video_lossless,
            self.audio,
            self.remote_input,
            self.scene_sync,
            self.multi_display,
            self.record,
        ]
        .iter()
        .enumerate()
        {
            if *v {
                b |= 1 << i;
            }
        }
        b
    }

    pub fn from_bits(b: u32) -> Self {
        Self {
            video_h264: b & 1 != 0,
            video_av1: b & 2 != 0,
            video_lossless: b & 4 != 0,
            audio: b & 8 != 0,
            remote_input: b & 16 != 0,
            scene_sync: b & 32 != 0,
            multi_display: b & 64 != 0,
            record: b & 128 != 0,
        }
    }

    /// 双方能力的交集。
    pub fn intersect(&self, other: &Capabilities) -> Capabilities {
        Capabilities::from_bits(self.bits() & other.bits())
    }

    /// 局域网直连（热点）默认能力集。
    ///
    /// **这里的位是发给对端的承诺，不是愿望清单。** 对端拿到 `true` 就会按
    /// 「你能」来发包/发指令——声明了却没人处理，对端只会石沉大海，而且
    /// 排查时还会以为是网络问题。
    ///
    /// 所以没做完的一律 `false`，做完再翻过来。当前的账：
    ///
    /// | 位 | 状态 |
    /// | --- | --- |
    /// | `video_h264` | 有（openh264，投屏在用） |
    /// | `video_av1` | 无 |
    /// | `video_lossless` | 有（自研帧内无损） |
    /// | `audio` | **无**——除能力位外全仓没有音频代码；macOS 上还受平台限制 |
    /// | `remote_input` | 有（语义按键 + 指针手势，见 `core::on_remote_input`） |
    /// | `scene_sync` | **无**——`SCENE_DELTA` 等常量在，但没有收发方 |
    /// | `multi_display` | **无**——只有投屏选屏，没有「多显示器各自投」 |
    /// | `record` | 有（MP4 录制，CI 里 ffprobe 验证过） |
    pub fn lan_default() -> Self {
        Self {
            video_h264: true,
            video_av1: false,
            video_lossless: true,
            audio: false,
            remote_input: true,
            scene_sync: false,
            multi_display: false,
            record: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 连接与鉴权
// ---------------------------------------------------------------------------

/// 连接交换请求（学生端 → 教师端）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionRequest {
    pub name: String,
    pub uid: String,
    pub version: String,
    pub protocol: u32,
    pub session_id: String,
    /// 配对码（教师端展示，学生端输入）。
    #[serde(default)]
    pub pin: String,
    pub caps: Capabilities,
}

/// 连接交换应答（教师端 → 学生端）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionReply {
    /// 0 = 成功；非 0 见 `reason`。
    pub code: i32,
    #[serde(default)]
    pub reason: String,
    pub name: String,
    pub uid: String,
    pub version: String,
    pub protocol: u32,
    /// 协商后的能力集。
    pub caps: Capabilities,
    /// 期望的编码参数。
    pub quality: QualityProfile,
    /// 屏幕尺寸，便于观看端预排版。
    pub screen: (u32, u32),
}

/// 错误码。
pub mod reply_code {
    pub const OK: i32 = 0;
    pub const DEVICE_EXISTS: i32 = -1;
    pub const BAD_PIN: i32 = -2;
    pub const PROTOCOL_MISMATCH: i32 = -3;
    pub const BUSY: i32 = -4;
    pub const REJECTED: i32 = -5;
}

// ---------------------------------------------------------------------------
// 质量参数
// ---------------------------------------------------------------------------

/// 画质档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityPreset {
    /// 无障碍局域网：近乎无损，追求最低延迟。
    Ultra,
    /// 默认：1080p60，码率自适应。
    High,
    /// 普通办公 Wi-Fi：1080p30。
    Medium,
    /// 弱网：720p30。
    Low,
    /// 极弱网：仅关键帧 + 场景变化。
    Minimal,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 5] = [
        QualityPreset::Ultra,
        QualityPreset::High,
        QualityPreset::Medium,
        QualityPreset::Low,
        QualityPreset::Minimal,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            QualityPreset::Ultra => "极速（无损）",
            QualityPreset::High => "高清",
            QualityPreset::Medium => "流畅",
            QualityPreset::Low => "省流",
            QualityPreset::Minimal => "极省流",
        }
    }

    /// 推荐编码参数。
    pub fn profile(self) -> QualityProfile {
        match self {
            QualityPreset::Ultra => QualityProfile {
                preset: self,
                max_width: 2560,
                max_height: 1440,
                fps: 60,
                bitrate_kbps: 0, // 0 = 不限（无损 / 帧内高质量）
                keyframe_interval: 120,
                lossless: true,
                adaptive: false,
            },
            QualityPreset::High => QualityProfile {
                preset: self,
                max_width: 1920,
                max_height: 1080,
                fps: 60,
                bitrate_kbps: 12_000,
                keyframe_interval: 120,
                lossless: false,
                adaptive: true,
            },
            QualityPreset::Medium => QualityProfile {
                preset: self,
                max_width: 1920,
                max_height: 1080,
                fps: 30,
                bitrate_kbps: 6_000,
                keyframe_interval: 90,
                lossless: false,
                adaptive: true,
            },
            QualityPreset::Low => QualityProfile {
                preset: self,
                max_width: 1280,
                max_height: 720,
                fps: 30,
                bitrate_kbps: 2_500,
                keyframe_interval: 60,
                lossless: false,
                adaptive: true,
            },
            QualityPreset::Minimal => QualityProfile {
                preset: self,
                max_width: 960,
                max_height: 540,
                fps: 12,
                bitrate_kbps: 800,
                keyframe_interval: 30,
                lossless: false,
                adaptive: true,
            },
        }
    }
}

/// 具体编码参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualityProfile {
    pub preset: QualityPreset,
    pub max_width: u32,
    pub max_height: u32,
    pub fps: u32,
    /// 目标码率 kbps；0 表示不限。
    pub bitrate_kbps: u32,
    /// 关键帧间隔（帧）。
    pub keyframe_interval: u32,
    pub lossless: bool,
    /// 是否允许发送端根据带宽反馈自动升降档。
    pub adaptive: bool,
}

impl Default for QualityProfile {
    fn default() -> Self {
        QualityPreset::High.profile()
    }
}

/// 观看方下发的画质请求。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QualityRequest {
    pub preset: QualityPreset,
    /// 观看端窗口尺寸，发送端据此裁剪 / 缩放，避免发送无用像素。
    #[serde(default)]
    pub viewport: Option<(u32, u32)>,
    /// 期望编码后端。
    #[serde(default)]
    pub prefer: Option<CodecPreference>,
}

/// 编码偏好。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodecPreference {
    H264,
    Av1,
    /// 帧内无损压缩（最低延迟，带宽换延迟）。
    IntraLossless,
}

// ---------------------------------------------------------------------------
// 信令
// ---------------------------------------------------------------------------

/// 开始投屏请求（观看方 → 被投屏端）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartMirrorRequest {
    /// SDP offer。
    pub offer: String,
    /// 已收集的 ICE candidate（可为空，走动态收集）。
    #[serde(default)]
    pub candidates: Vec<String>,
    /// 观看端窗口朝向。
    #[serde(default)]
    pub orientation: u8,
    #[serde(default)]
    pub quality: Option<QualityRequest>,
}

/// 开始投屏应答。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartMirrorReply {
    pub code: i32,
    #[serde(default)]
    pub reason: String,
    pub answer: String,
    #[serde(default)]
    pub candidates: Vec<String>,
    #[serde(default)]
    pub process_id: u32,
    /// 各阶段耗时，用于诊断启动速度。
    #[serde(default)]
    pub lifespan: Option<MirrorLifespan>,
}

/// 投屏链路各阶段时间戳（毫秒，相对接收邀请时刻），用于延迟归因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MirrorLifespan {
    pub receive_invite: u64,
    pub process_start: u64,
    pub tcp_connect: u64,
    pub send_start_rtc: u64,
    pub receive_start_rtc: u64,
    pub window_loaded: u64,
    pub browser_loaded: u64,
    pub set_offer: u64,
    pub receive_answer: u64,
    /// 首帧上屏时刻——端到端延迟的关键指标。
    #[serde(default)]
    pub first_frame: u64,
}

/// ICE 服务器配置（局域网下通常为空；保留字段以兼容中继场景）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct IceConfig {
    #[serde(default)]
    pub ice_servers: Vec<IceServer>,
    /// 强制只使用主机候选（局域网直连，避免 STUN 往返带来的握手延迟）。
    #[serde(default)]
    pub host_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}

/// ICE candidate 交换。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateSet {
    pub candidates: Vec<String>,
}

// ---------------------------------------------------------------------------
// 反向控制
// ---------------------------------------------------------------------------

/// 远程指针事件。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PointerEvent {
    Down {
        x: f32,
        y: f32,
        button: u8,
        pressure: f32,
    },
    Move {
        x: f32,
        y: f32,
        pressure: f32,
    },
    Up {
        x: f32,
        y: f32,
        button: u8,
    },
    /// 滚轮 / 触控板滚动。
    Wheel {
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    },
    /// 双击。
    DoubleClick {
        x: f32,
        y: f32,
    },
}

/// 远程键盘事件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum KeyEvent {
    Down {
        code: String,
        text: Option<String>,
        modifiers: u8,
    },
    Up {
        code: String,
        modifiers: u8,
    },
}

/// 远程输入包。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteInput {
    Pointer {
        event: PointerEvent,
    },
    Key {
        event: KeyEvent,
    },
    /// 滑动 / 拖拽整段轨迹，接收端按时间重放，弱网下比逐点更稳。
    Gesture {
        points: Vec<(f32, f32, u64)>,
        duration_ms: u32,
    },
}

/// 发送端统计上报。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct StatsReport {
    pub frames_sent: u64,
    pub frames_dropped: u64,
    pub bytes_sent: u64,
    /// 编码耗时（微秒，滑动平均）。
    pub encode_us_avg: u32,
    /// 抓屏耗时（微秒，滑动平均）。
    pub capture_us_avg: u32,
    /// 端到端估算延迟（毫秒）。
    pub latency_ms_est: u32,
    /// 当前生效的档位。
    pub quality: Option<QualityPreset>,
}

/// 观看端（教师端）状态上报，用于 UI 展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorState {
    Idle,
    WaitingDevice,
    Handshaking,
    Negotiating,
    Streaming,
    Degraded,
    Disconnected,
    Failed,
}

impl MirrorState {
    pub fn label_zh(self) -> &'static str {
        match self {
            MirrorState::Idle => "空闲",
            MirrorState::WaitingDevice => "等待设备",
            MirrorState::Handshaking => "握手中",
            MirrorState::Negotiating => "协商中",
            MirrorState::Streaming => "投屏中",
            MirrorState::Degraded => "弱网降级",
            MirrorState::Disconnected => "已断开",
            MirrorState::Failed => "失败",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_roundtrip() {
        let m = MessageBase::master(msg::CONNECTION_INFO, serde_json::json!({"name": "PC"}));
        let s = m.to_json().unwrap();
        let back = MessageBase::from_json(&s).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.content.id, msg::CONNECTION_INFO);
    }

    #[test]
    fn typed_body_roundtrip() {
        let req = ConnectionRequest {
            name: "iPhone".into(),
            uid: "u1".into(),
            version: "0.1.0".into(),
            protocol: 1,
            session_id: "s".into(),
            pin: "1234".into(),
            caps: Capabilities::lan_default(),
        };
        let m = MessageBase::of(msg::EXCHANGE_CONNECTION, &req).unwrap();
        let back: ConnectionRequest = m.parse_body().unwrap();
        assert_eq!(back, req);
    }

    #[test]
    fn caps_bit_roundtrip() {
        let c = Capabilities::lan_default();
        assert_eq!(Capabilities::from_bits(c.bits()), c);
    }

    #[test]
    fn caps_intersect() {
        let a = Capabilities {
            video_h264: true,
            audio: true,
            ..Default::default()
        };
        let b = Capabilities {
            video_h264: true,
            audio: false,
            record: true,
            ..Default::default()
        };
        let i = a.intersect(&b);
        assert!(i.video_h264);
        assert!(!i.audio);
        assert!(!i.record);
    }

    #[test]
    fn quality_profiles_monotonic() {
        let u = QualityPreset::Ultra.profile();
        let m = QualityPreset::Minimal.profile();
        assert!(u.fps > m.fps);
        assert!(u.max_width >= m.max_width);
    }

    #[test]
    fn remote_input_tagged_json() {
        let r = RemoteInput::Pointer {
            event: PointerEvent::Down {
                x: 1.0,
                y: 2.0,
                button: 0,
                pressure: 0.5,
            },
        };
        let s = serde_json::to_string(&r).unwrap();
        assert!(s.contains("\"kind\":\"pointer\""));
        assert!(s.contains("\"type\":\"down\""));
        let back: RemoteInput = serde_json::from_str(&s).unwrap();
        assert_eq!(back, r);
    }
}
