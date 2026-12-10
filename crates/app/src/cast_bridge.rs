//! 投屏桥接：把 `rustynote-cast` 的会话包装成界面能消费的状态快照。
//!
//! 关键设计：**懒启动**。`CastBridge::new` 不绑定任何端口、不创建线程，
//! 只有用户真的点了「开始投屏」才启动 `CastHost`/`CastClient`。
//! 这是启动速度指标的一部分：不投屏的白板启动路径完全不碰网络。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use rustynote_cast::{
    CaptureSource, CastClient, CastEvent, CastHost, ClientConfig, DeviceInfo, HostConfig,
    HotspotController, HotspotInfo, NetworkDiag,
};
use rustynote_foundation::{
    Capabilities, MirrorState, QualityPreset, QualityRequest, RemoteInput, StatsReport,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// 界面需要展示的投屏状态。
#[derive(Debug, Clone, PartialEq)]
pub struct CastSnapshot {
    pub state: MirrorState,
    pub pin: String,
    pub quality: QualityPreset,
    pub auto_quality: bool,
    pub allow_remote_input: bool,
    pub host_only: bool,
    pub device_count: usize,
    pub connected: Option<String>,
    pub stats: Option<StatsReport>,
    pub packet_loss_hint: Option<String>,
    pub preview: Option<(u32, u32, Vec<u8>)>,
    /// **最新一帧的完整分辨率**（预览那份是缩略图，铺到白板上太糊）。
    ///
    /// 只留一帧是有意的：投屏是连续流，留历史没有意义，只占内存。
    pub last_frame: Option<(u32, u32, Vec<u8>)>,
    pub hotspot: Option<HotspotInfo>,
    pub error: Option<String>,
    pub local_ips: Vec<String>,
    pub role: CastRole,
}

impl Drop for CastBridge {
    /// 退出（含 panic 展开）时一定要把休眠抑制撤掉。
    ///
    /// Linux 那条是 `systemd-inhibit` **子进程**，程序非正常退出时可能残留 ——
    /// 那会让整机一直不休眠，比"投屏时断了"更难查。
    fn drop(&mut self) {
        if self.sleep_inhibited {
            let _ = rustynote_platform::shell::prevent_sleep(false);
        }
    }
}

impl Default for CastSnapshot {
    fn default() -> Self {
        Self {
            state: MirrorState::Idle,
            sleep_inhibited: false,
            pin: String::new(),
            quality: QualityPreset::High,
            auto_quality: true,
            allow_remote_input: true,
            host_only: true,
            device_count: 0,
            connected: None,
            stats: None,
            packet_loss_hint: None,
            preview: None,
            last_frame: None,
            hotspot: None,
            error: None,
            local_ips: Vec::new(),
            role: CastRole::Receiver,
        }
    }
}

/// 本机在投屏里的角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastRole {
    /// 接收端（教师电脑，被别人投屏上来）。
    Receiver,
    /// 发送端（把自己的屏幕投到对方的 RustyNote）。
    Sender,
}

/// 传给界面的桥接事件。
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeEvent {
    Toast(String),
    Title(String),
    Stopped,
    /// 对端发来的反向输入（手机当遥控器）。由 core 翻成白板动作，
    /// 或按需注入本地系统（后者见 platform 的按键注入）。
    RemoteInput(RemoteInput),
}

/// 桥接配置。
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeConfig {
    pub display_name: String,
    pub need_pin: bool,
    pub auto_start_quality: QualityPreset,
    pub allow_remote_input: bool,
    pub host_only: bool,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            display_name: rustynote_platform::hostname(),
            need_pin: true,
            auto_start_quality: QualityPreset::High,
            allow_remote_input: true,
            host_only: true,
        }
    }
}

/// 投屏桥。
pub struct CastBridge {
    /// 当前是否已抑制系统休眠。用于幂等：状态没变就不必重复起子进程。
    sleep_inhibited: bool,
    cfg: BridgeConfig,
    snap: CastSnapshot,
    host: Option<CastHost>,
    client: Option<CastClient>,
    rx: Option<Receiver<CastEvent>>,
    /// 设备表（由事件维护，避免每帧查询锁）。
    devices: HashMap<String, DeviceInfo>,
    stats: HashMap<String, StatsReport>,
    /// 热点的可用性在启动时探一次，之后缓存（探测会执行外部命令，不能每帧做）。
    hotspot_available: Option<bool>,
    /// 录制投屏流用的录制器——**复用白板那套 MP4 封装**（openh264 → Annex-B →
    /// AVCC → 自写 MP4）。协议的 `Capabilities.record` 一直只是个能力位，
    /// 这是第一次把它落地。
    stream_rec: crate::recorder::Recorder,
}

/// 画质阶梯（从低到高）。显式写出来，不依赖枚举的声明顺序——一共 **5** 档，
/// 别漏了 `Medium`（`Ultra / High / Medium / Low / Minimal`）。
const QUALITY_LADDER: [QualityPreset; 5] = [
    QualityPreset::Minimal,
    QualityPreset::Low,
    QualityPreset::Medium,
    QualityPreset::High,
    QualityPreset::Ultra,
];

/// 按一次统计决定该不该换档；`None` = 维持现状。
///
/// 刻意带**滞回**：降档看「延迟 > 300ms 或丢包率 > 5%」，升档要求
/// 「延迟 < 120ms **且**丢包率 < 1%」。中间那一段什么都不做——否则链路在
/// 阈值附近抖动时会反复换档，画面比一直用低档还难看。
fn pick_quality(s: &StatsReport, current: QualityPreset) -> Option<QualityPreset> {
    let cur = s.quality.unwrap_or(current);
    let sent = s.frames_sent.max(1) as f32;
    let loss = s.frames_dropped as f32 / sent;
    let idx = QUALITY_LADDER.iter().position(|q| *q == cur)?;

    let next = if s.latency_ms_est > 300 || loss > 0.05 {
        idx.saturating_sub(1)
    } else if s.latency_ms_est < 120 && loss < 0.01 {
        (idx + 1).min(QUALITY_LADDER.len() - 1)
    } else {
        return None;
    };
    let next = QUALITY_LADDER[next];
    if next == cur {
        None
    } else {
        Some(next)
    }
}

impl CastBridge {
    pub fn new(cfg: BridgeConfig) -> Self {
        let mut snap = CastSnapshot::default();
        snap.pin = String::new();
        snap.quality = cfg.auto_start_quality;
        snap.allow_remote_input = cfg.allow_remote_input;
        snap.host_only = cfg.host_only;
        self_ip_hint(&mut snap);
        Self {
            cfg,
            snap,
            host: None,
            client: None,
            rx: None,
            devices: HashMap::new(),
            stats: HashMap::new(),
            hotspot_available: None,
            stream_rec: crate::recorder::Recorder::new(),
        }
    }

    pub fn snapshot(&self) -> &CastSnapshot {
        &self.snap
    }

    /// 按当前状态同步"抑制休眠"：**只有真正在投流时才抑制**。
    ///
    /// 原语一直在 `platform::shell::prevent_sleep`，但此前 **app 层一次都没调** ——
    /// 投屏期间电脑照常休眠，**流直接断**（笔记本尤其明显）。
    ///
    /// 幂等：用一个字段记住当前状态，避免每帧都去起子进程。
    fn sync_sleep_inhibit(&mut self) {
        let want = matches!(
            self.snap.state,
            MirrorState::Streaming | MirrorState::Degraded
        );
        if want == self.sleep_inhibited {
            return;
        }
        match rustynote_platform::shell::prevent_sleep(want) {
            Ok(()) => {
                self.sleep_inhibited = want;
                log::info!("投屏：休眠抑制 -> {}", want);
            }
            // 失败不影响投屏本身，只记一条。不吞成静默。
            Err(e) => log::warn!("投屏：切换休眠抑制失败 {}", e),
        }
    }

    pub fn devices(&self) -> Vec<DeviceInfo> {
        let mut v: Vec<DeviceInfo> = self.devices.values().cloned().collect();
        v.sort_by(|a, b| {
            b.last_seen_ms
                .cmp(&a.last_seen_ms)
                .then_with(|| a.name.cmp(&b.name))
        });
        v
    }

    pub fn is_running(&self) -> bool {
        self.host.is_some() || self.client.is_some()
    }

    pub fn role(&self) -> CastRole {
        self.snap.role
    }

    /// 作为接收端启动（本机被投屏）。
    pub fn start_receiver(&mut self) -> Result<(), String> {
        if self.host.is_some() {
            return Ok(());
        }
        let cfg = HostConfig {
            name: self.cfg.display_name.clone(),
            need_pin: self.cfg.need_pin,
            quality: self.snap.quality.profile(),
            caps: Capabilities::lan_default(),
            network: rustynote_platform::hostname(),
            // 把隐私开关交给 cast 侧：开关关掉时在网络层就回绝对端，
            // 而不是收下来再丢（也顺便让对端知道自己被拒）。
            allow_remote_input: self.cfg.allow_remote_input,
            ..HostConfig::default()
        };
        match CastHost::start(cfg) {
            Ok(h) => {
                self.snap.pin = h.pin().to_string();
                self.rx = Some(h.events());
                self.host = Some(h);
                self.snap.role = CastRole::Receiver;
                self.snap.state = MirrorState::WaitingDevice;
                self.snap.error = None;
                Ok(())
            }
            Err(e) => {
                self.snap.state = MirrorState::Failed;
                self.sync_sleep_inhibit();
                let msg = format!("投屏服务启动失败：{e}");
                self.snap.error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// 作为发送端连接某台设备。
    pub fn connect_sender(&mut self, device: &DeviceInfo, pin: &str) -> Result<(), String> {
        if self.client.is_none() {
            let cfg = ClientConfig {
                name: self.cfg.display_name.clone(),
                ..ClientConfig::default()
            };
            match CastClient::new(cfg) {
                Ok(c) => {
                    self.rx = Some(c.events());
                    self.client = Some(c);
                }
                Err(e) => return Err(format!("初始化发送端失败：{e}")),
            }
        }
        let c = self.client.as_ref().unwrap();
        c.connect(device, pin).map_err(|e| e.to_string())?;
        self.snap.role = CastRole::Sender;
        self.snap.state = MirrorState::Handshaking;
        self.snap.connected = Some(device.name.clone());
        Ok(())
    }

    /// 构造一个「手动直连」用的设备信息：跳过发现，直接连给定地址。
    ///
    /// 信令端口、媒体端口、协议版本都是协议固定的常量，所以直连不需要任何新机制——
    /// 造一个等价于「发现结果」的 `DeviceInfo`，走同一条 `connect_sender`。
    ///
    /// 用途：教室 / 企业 WiFi 常把多播与广播关掉，那时自动发现一台设备都收不到，
    /// 只能靠手输对方 IP。
    pub fn manual_device(&self, ip: IpAddr) -> DeviceInfo {
        DeviceInfo {
            device_id: format!("manual:{ip}"),
            name: format!("直连 {ip}"),
            addr: ip,
            port: rustynote_foundation::DEFAULT_SIGNAL_PORT,
            media_port: rustynote_foundation::DEFAULT_MEDIA_PORT,
            protocol: rustynote_foundation::PROTOCOL_VERSION,
            version: String::new(),
            caps: rustynote_foundation::Capabilities::lan_default(),
            need_pin: true,
            busy: false,
            network: "manual".into(),
            last_seen_ms: 0,
        }
    }

    /// 热点**开不了的原因**。可用时返回 None。
    ///
    /// 现代 Windows 已移除 `netsh` 承载网络，`hotspot::available()` 在那里恒为
    /// false；只说「不支持」用户没法办，所以要把原因和替代路径带上界面。
    pub fn hotspot_unavailable_reason(&self) -> Option<String> {
        if rustynote_cast::HotspotController::available() {
            None
        } else {
            rustynote_cast::HotspotController::unavailable_reason()
        }
    }

    /// 发送端开始抓屏投屏。
    pub fn start_sending(&mut self, source: CaptureSource) -> Result<(), String> {
        let Some(c) = self.client.as_ref() else {
            return Err("未连接设备".into());
        };
        let q = QualityRequest {
            preset: self.snap.quality,
            viewport: None,
            prefer: None,
        };
        c.start_mirror(source, q).map_err(|e| e.to_string())?;
        self.snap.state = MirrorState::Streaming;
        self.sync_sleep_inhibit();
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(h) = self.host.as_mut() {
            h.stop();
        }
        if let Some(c) = self.client.as_mut() {
            c.stop();
        }
        self.host = None;
        self.client = None;
        self.rx = None;
        self.devices.clear();
        self.stats.clear();
        self.snap.state = MirrorState::Idle;
        self.sync_sleep_inhibit();
        self.snap.connected = None;
        self.snap.stats = None;
        self.snap.preview = None;
        self.snap.last_frame = None;
        self.snap.pin.clear();
    }

    pub fn set_quality(&mut self, q: QualityPreset) {
        self.snap.quality = q;
        if let Some(h) = self.host.as_ref() {
            h.set_quality(q.profile());
        }
    }

    pub fn set_auto_quality(&mut self, on: bool) {
        self.snap.auto_quality = on;
    }

    /// 开始/结束录制投屏流。
    ///
    /// 用**独立于白板录制**的一个录制器：老师可能一边讲课录制、一边投屏，
    /// 两条产物不该互相打断。录的是**收到的那一帧**（屏幕上真看到的画面）。
    pub fn set_record_stream(&mut self, on: bool) -> Result<(), String> {
        if on {
            if self.stream_rec.is_active() {
                return Ok(());
            }
            let dir = rustynote_platform::data_dir()
                .join("cast-recordings")
                .join(rustynote_scene::now_secs().to_string());
            // 投屏有动画与手写，10fps 会一顿一顿；20 够顺，体积也可控。
            self.stream_rec.set_fps(20);
            self.stream_rec.start(dir)?;
        } else {
            let _ = self.stream_rec.stop();
        }
        Ok(())
    }

    /// 投屏流是否正在录制。
    pub fn recording_stream(&self) -> bool {
        self.stream_rec.is_active()
    }

    /// 录制流的产物路径（结束后才有意义）。
    pub fn stream_output(&self) -> Option<std::path::PathBuf> {
        self.stream_rec.output_path()
    }

    /// 录制流过程中攒下的错误（编码失败之类）。
    pub fn stream_errors(&self) -> Vec<String> {
        self.stream_rec.errors()
    }

    pub fn set_remote_input(&mut self, on: bool) {
        self.snap.allow_remote_input = on;
        self.cfg.allow_remote_input = on;
        // 同步到 cast 侧：开关关掉时它会在网络层直接回绝对端，
        // 而不是收下来再靠这里丢掉。
        if let Some(h) = &self.host {
            h.set_allow_remote_input(on);
        }
    }

    pub fn set_host_only(&mut self, on: bool) {
        self.snap.host_only = on;
    }

    /// 开关离线热点。返回热点信息。
    pub fn set_hotspot(&mut self, on: bool) -> Result<Option<HotspotInfo>, String> {
        if on {
            let ssid = format!("RustyNote-{}", short_suffix(&self.cfg.display_name));
            let pass = pin_like_password();
            match HotspotController::enable(&ssid, &pass) {
                Ok(info) => {
                    self.snap.hotspot = Some(info.clone());
                    self.snap.local_ips = HotspotController::current()
                        .and_then(|h| h.ip)
                        .map(|ip| vec![ip.to_string()])
                        .unwrap_or_else(|| self.snap.local_ips.clone());
                    Ok(Some(info))
                }
                Err(e) => {
                    self.snap.error = Some(format!("热点开启失败：{e}"));
                    Err(e.to_string())
                }
            }
        } else {
            HotspotController::disable().map_err(|e| e.to_string())?;
            self.snap.hotspot = None;
            Ok(None)
        }
    }

    pub fn hotspot_available(&mut self) -> bool {
        if self.hotspot_available.is_none() {
            self.hotspot_available = Some(HotspotController::available());
        }
        self.hotspot_available.unwrap_or(false)
    }

    /// 网络诊断（只在用户点「诊断」时调用）。
    pub fn diagnose(&mut self) -> NetworkDiag {
        let d = rustynote_cast::diagnose();
        self.snap.local_ips = d.locals.iter().map(|i| i.to_string()).collect();
        if !d.multicast_ok {
            self.snap.packet_loss_hint = Some("组播受限，已回退广播发现".into());
        }
        d
    }

    /// 轮询投屏事件。返回给外壳的提示事件。
    pub fn poll(&mut self) -> Vec<BridgeEvent> {
        let mut out = Vec::new();
        // 先取走事件避免同时借用 self
        let events: Vec<CastEvent> = match &self.rx {
            Some(rx) => {
                let mut v = Vec::new();
                loop {
                    match rx.recv_timeout(Duration::from_millis(0)) {
                        Ok(e) => v.push(e),
                        Err(_) => break,
                    }
                    if v.len() >= 256 {
                        break;
                    }
                }
                v
            }
            None => Vec::new(),
        };
        for e in events {
            match e {
                CastEvent::DeviceFound(d) | CastEvent::DeviceUpdated(d) => {
                    self.snap.device_count = self.devices.len().max(1);
                    self.devices.insert(d.device_id.clone(), d);
                    self.snap.device_count = self.devices.len();
                }
                CastEvent::DeviceLost(id) => {
                    self.devices.remove(&id);
                    self.snap.device_count = self.devices.len();
                }
                CastEvent::Connected {
                    device, quality, ..
                } => {
                    self.snap.connected = Some(device.name.clone());
                    self.snap.quality = quality.preset;
                    self.snap.state = MirrorState::Negotiating;
                    out.push(BridgeEvent::Toast(format!("已连接 {}", device.name)));
                }
                CastEvent::StateChanged(s) => {
                    self.snap.state = s;
                    self.sync_sleep_inhibit();
                }
                CastEvent::Frame(f) => {
                    // 投屏流录制：**每帧都喂**。
                    //
                    // 位置放在预览那段之前、且在它的 `if` 之外是有意的：预览只在
                    // 尺寸小时才更新（节流省内存），而录制不该跟着省——少喂一帧
                    // 就是少一帧画面。`push_frame` 自己会按帧率丢帧。
                    if self.stream_rec.is_active() {
                        self.stream_rec.push_frame(f.width, f.height, &f.pixels);
                    }
                    // 预览只保留 1/4 缩略，避免占内存
                    if self
                        .snap
                        .preview
                        .as_ref()
                        .map(|(w, h, _)| (*w as u64 * *h as u64) < 64 * 1024)
                        .unwrap_or(true)
                    {
                        // 完整帧留一份，供「铺到白板」用（缩略图只能看，铺上去太糊）
                        self.snap.last_frame = Some((f.width, f.height, f.pixels.clone()));
                        if let Some((w, h, px)) = thumb_rgba(&f.pixels, f.width, f.height, 320) {
                            self.snap.preview = Some((w, h, px))
                        }
                    }
                }
                CastEvent::Stats(s) => {
                    self.snap.stats = Some(s);
                    if let Some(id) = &self.snap.connected {
                        self.stats.insert(id.clone(), s);
                    }
                    if s.latency_ms_est > 200
                        && s.quality
                            .map(|q| q != QualityPreset::Minimal)
                            .unwrap_or(true)
                    {
                        self.snap.packet_loss_hint =
                            Some(format!("延迟偏高 {} ms", s.latency_ms_est));
                        self.snap.state = MirrorState::Degraded;
                    } else if s.latency_ms_est < 120 {
                        if self.snap.state == MirrorState::Degraded {
                            self.snap.state = MirrorState::Streaming;
                        }
                        self.snap.packet_loss_hint = None;
                    }
                    // 「自动画质」真正干活的地方。`auto_quality` 之前只是个标志位：
                    // `set_auto_quality` 存它、界面读它显示，但**没有任何一处真的
                    // 调质量**——开着自动画质和关着完全一样。
                    if self.snap.auto_quality {
                        if let Some(next) = pick_quality(&s, self.snap.quality) {
                            self.set_quality(next);
                        }
                    }
                }
                CastEvent::RemoteInput(input) => {
                    // 反向控制：对端（手机）发来的按键/指针。是否允许由
                    // `allow_remote_input` 决定；翻成白板动作的事交给 core，
                    // 这里只负责把事件透出去。
                    if self.snap.allow_remote_input {
                        out.push(BridgeEvent::RemoteInput(input));
                    }
                }
                CastEvent::Error(msg) => {
                    self.snap.error = Some(msg.clone());
                    self.snap.state = MirrorState::Failed;
                    out.push(BridgeEvent::Toast(msg));
                }
                CastEvent::Stopped { by_remote } => {
                    self.snap.state = MirrorState::Idle;
                    self.snap.connected = None;
                    let m = if by_remote {
                        "对方已停止投屏"
                    } else {
                        "投屏已停止"
                    };
                    out.push(BridgeEvent::Toast(m.to_string()));
                    out.push(BridgeEvent::Stopped);
                }
            }
        }
        // 设备存活检查（每帧跑，成本极低）
        let now = now_ms();
        let before = self.devices.len();
        self.devices.retain(|_, d| d.is_alive(now));
        if self.devices.len() != before {
            self.snap.device_count = self.devices.len();
        }
        out
    }

    /// 会话统计（UI 用）。
    pub fn session_stats(&self) -> Vec<(String, StatsReport)> {
        let mut v: Vec<(String, StatsReport)> =
            self.stats.iter().map(|(k, s)| (k.clone(), *s)).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn self_ip_hint(snap: &mut CastSnapshot) {
    let locals = rustynote_platform::local_ipv4_list();
    snap.local_ips = locals.iter().map(|i| i.to_string()).collect();
}

fn short_suffix(name: &str) -> String {
    let cleaned: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if cleaned.len() >= 4 {
        cleaned[cleaned.len() - 4..].to_string()
    } else if cleaned.is_empty() {
        "0000".to_string()
    } else {
        format!("{:0>4}", cleaned)
    }
}

/// 生成一个 8 位数字热点密码。
fn pin_like_password() -> String {
    let n = now_ms();
    format!("{:08}", (n % 90_000_000) + 10_000_000)
}

/// 最近邻缩放到长边 `max_edge`（预览用，快而够用）。
fn thumb_rgba(src: &[u8], w: u32, h: u32, max_edge: u32) -> Option<(u32, u32, Vec<u8>)> {
    if w == 0 || h == 0 || src.len() < (w as usize * h as usize * 4) {
        return None;
    }
    let long = w.max(h);
    if long <= max_edge {
        return None;
    }
    let k = max_edge as f32 / long as f32;
    let nw = ((w as f32 * k).round() as u32).max(1);
    let nh = ((h as f32 * k).round() as u32).max(1);
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    for y in 0..nh {
        let sy = ((y as f32 / k) as u32).min(h - 1);
        for x in 0..nw {
            let sx = ((x as f32 / k) as u32).min(w - 1);
            let so = ((sy * w + sx) * 4) as usize;
            let do_ = ((y * nw + x) * 4) as usize;
            out[do_..do_ + 4].copy_from_slice(&src[so..so + 4]);
        }
    }
    Some((nw, nh, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_quality_steps_down_on_bad_link() {
        let mut s = StatsReport {
            frames_sent: 100,
            frames_dropped: 20, // 丢包 20%
            latency_ms_est: 400,
            quality: Some(QualityPreset::High),
            ..Default::default()
        };
        assert_eq!(
            pick_quality(&s, QualityPreset::High),
            Some(QualityPreset::Medium),
            "弱网应降一档"
        );

        // 已经是底档就不动了
        s.quality = Some(QualityPreset::Minimal);
        assert_eq!(pick_quality(&s, QualityPreset::Minimal), None);
    }

    #[test]
    fn adaptive_quality_steps_up_on_clean_link() {
        let s = StatsReport {
            frames_sent: 1000,
            frames_dropped: 0,
            latency_ms_est: 40,
            quality: Some(QualityPreset::Low),
            ..Default::default()
        };
        assert_eq!(
            pick_quality(&s, QualityPreset::Low),
            Some(QualityPreset::Medium),
            "链路干净应升一档"
        );
    }

    #[test]
    fn adaptive_quality_has_hysteresis() {
        // 延迟落在 120..300 之间、丢包也不高：属于「还行」，不该动档位。
        // 没有这段滞回的话，链路在阈值附近抖动会让画面反复重编码，
        // 看起来比一直用低档还差。
        let s = StatsReport {
            frames_sent: 100,
            frames_dropped: 2,
            latency_ms_est: 200,
            quality: Some(QualityPreset::High),
            ..Default::default()
        };
        assert_eq!(
            pick_quality(&s, QualityPreset::High),
            None,
            "中间区间不动作"
        );
    }

    #[test]
    fn new_is_lazy_and_does_not_bind_ports() {
        let b = CastBridge::new(BridgeConfig::default());
        assert!(!b.is_running());
        assert_eq!(b.snapshot().state, MirrorState::Idle);
        assert!(b.devices().is_empty());
    }

    #[test]
    fn manual_device_uses_protocol_fixed_endpoints() {
        let b = CastBridge::new(BridgeConfig::default());
        let ip: IpAddr = "192.168.1.20".parse().unwrap();
        let d = b.manual_device(ip);
        // 直连能成立的前提：信令/媒体端口与协议版本都是**协议固定**的常量，
        // 所以不需要先发现对方就能连。这几条断言就是在钉住这个前提。
        assert_eq!(d.addr, ip);
        assert_eq!(d.port, rustynote_foundation::DEFAULT_SIGNAL_PORT);
        assert_eq!(d.media_port, rustynote_foundation::DEFAULT_MEDIA_PORT);
        assert_eq!(d.protocol, rustynote_foundation::PROTOCOL_VERSION);
        assert_eq!(d.device_id, "manual:192.168.1.20");
        assert!(d.need_pin, "直连也要走配对码校验");
    }

    #[test]
    fn snapshot_defaults_are_sane() {
        let s = CastSnapshot::default();
        assert_eq!(s.quality, QualityPreset::High);
        assert!(s.auto_quality);
        assert!(s.allow_remote_input);
        assert!(s.host_only);
        assert_eq!(s.role, CastRole::Receiver);
        assert!(s.preview.is_none());
    }

    #[test]
    fn quality_change_keeps_snapshot_in_sync() {
        let mut b = CastBridge::new(BridgeConfig::default());
        b.set_quality(QualityPreset::Low);
        assert_eq!(b.snapshot().quality, QualityPreset::Low);
        b.set_auto_quality(false);
        assert!(!b.snapshot().auto_quality);
    }

    #[test]
    fn stop_is_idempotent() {
        let mut b = CastBridge::new(BridgeConfig::default());
        b.stop();
        b.stop();
        assert!(!b.is_running());
        assert_eq!(b.snapshot().state, MirrorState::Idle);
    }

    #[test]
    fn poll_without_session_returns_empty() {
        let mut b = CastBridge::new(BridgeConfig::default());
        assert!(b.poll().is_empty());
    }

    #[test]
    fn short_suffix_handles_names() {
        assert_eq!(short_suffix("PC-A1B2"), "A1B2");
        assert_eq!(short_suffix("x"), "000x");
        assert_eq!(short_suffix(""), "0000");
        assert_eq!(short_suffix("中文"), "0000");
    }

    #[test]
    fn password_is_8_digits() {
        let p = pin_like_password();
        assert_eq!(p.len(), 8);
        assert!(p.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn thumb_scales_down_only() {
        let src = vec![9u8; 640 * 320 * 4];
        assert!(thumb_rgba(&src, 64, 32, 320).is_none());
        let (w, h, px) = thumb_rgba(&src, 640, 320, 320).unwrap();
        assert_eq!((w, h), (320, 160));
        assert_eq!(px.len(), 320 * 160 * 4);
    }

    #[test]
    fn thumb_rejects_bad_buffer() {
        assert!(thumb_rgba(&[0; 8], 640, 480, 320).is_none());
        // 尺寸够大但缓冲不足
        assert!(thumb_rgba(&[0; 64], 640, 480, 320).is_none());
    }

    #[test]
    fn stats_sorted_by_device() {
        let mut b = CastBridge::new(BridgeConfig::default());
        b.stats.insert("b".into(), StatsReport::default());
        b.stats.insert("a".into(), StatsReport::default());
        let v = b.session_stats();
        assert_eq!(v[0].0, "a");
        assert_eq!(v[1].0, "b");
    }
}
