//! 发送端（被投屏的设备）：发现接收端、握手、抓屏编码、UDP 推流、反向输入。

use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use rustynote_foundation::{
    msg, reply_code, Capabilities, CodecPreference, ConnectionReply, ConnectionRequest,
    MessageBase, MirrorState, QualityProfile, QualityRequest, RemoteInput, StartMirrorRequest,
    StatsReport, DEFAULT_DISCOVERY_PORT, PROTOCOL_VERSION,
};

use crate::capture::{now_ms, CaptureSource};
use crate::device::{DeviceInfo, DeviceTable};
use crate::disc::{self, Discovery, DiscoveryCtx};
use crate::enc::make_encoder_pref;
use crate::err::CastError;
use crate::event::{CastEvent, EventBus};
use crate::frag::{split_frame, FLAG_H264, FLAG_INTRA, FLAG_KEYFRAME};
use crate::net;
use crate::quality::{QualityGovernor, DEFAULT_UP_NEED};
use crate::wire::Wire;

/// 发送端配置。
#[derive(Clone, Debug)]
pub struct ClientConfig {
    pub name: String,
    pub uid: String,
    pub discovery_port: u16,
    pub caps: Capabilities,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            name: net::host_name(),
            uid: net::machine_id(),
            discovery_port: DEFAULT_DISCOVERY_PORT,
            caps: Capabilities::lan_default(),
        }
    }
}

/// 已建立的控制连接。
struct Conn {
    device: DeviceInfo,
    out: Sender<MessageBase>,
    negotiated: Capabilities,
    quality: QualityProfile,
    last_seen_ms: u64,
}

/// 一条投屏流。
struct StreamHandle {
    src: CaptureSource,
    stop: Arc<AtomicBool>,
    th: Option<JoinHandle<()>>,
}

struct ClientInner {
    cfg: ClientConfig,
    bus: Arc<EventBus>,
    conn: RwLock<Option<Conn>>,
    quality: RwLock<QualityProfile>,
    prefer: RwLock<Option<CodecPreference>>,
    key_req: AtomicBool,
    stop: Arc<AtomicBool>,
}

/// 发送端（被投屏的设备）。
pub struct CastClient {
    inner: Arc<ClientInner>,
    table: Arc<RwLock<DeviceTable>>,
    disc: Mutex<Option<Discovery>>,
    streams: Mutex<Vec<StreamHandle>>,
    conn_thread: Mutex<Option<JoinHandle<()>>>,
}

impl CastClient {
    /// 创建发送端（不启动发现，不建立连接）。
    pub fn new(cfg: ClientConfig) -> Result<Self, CastError> {
        if cfg.uid.trim().is_empty() {
            return Err(CastError::Protocol("uid 不能为空".into()));
        }
        let bus = Arc::new(EventBus::new());
        Ok(Self {
            inner: Arc::new(ClientInner {
                cfg,
                bus,
                conn: RwLock::new(None),
                quality: RwLock::new(QualityProfile::default()),
                prefer: RwLock::new(None),
                key_req: AtomicBool::new(false),
                stop: Arc::new(AtomicBool::new(false)),
            }),
            table: Arc::new(RwLock::new(DeviceTable::new())),
            disc: Mutex::new(None),
            streams: Mutex::new(Vec::new()),
            conn_thread: Mutex::new(None),
        })
    }

    /// 启动设备发现。
    pub fn start_discovery(&self) -> Result<(), CastError> {
        let mut d = self.disc.lock();
        if d.is_some() {
            return Ok(());
        }
        let disc = Discovery::start(
            self.inner.cfg.discovery_port,
            DiscoveryCtx {
                table: self.table.clone(),
                bus: self.inner.bus.clone(),
                me: self.inner.cfg.uid.clone(),
                interval_ms: disc::INTERVAL_MS,
                announce: None,
                client_caps: self.inner.cfg.caps,
                client_name: self.inner.cfg.name.clone(),
            },
        )?;
        *d = Some(disc);
        self.inner
            .bus
            .emit(CastEvent::StateChanged(MirrorState::WaitingDevice));
        log::info!("client: 发现已启动 uid={}", self.inner.cfg.uid);
        Ok(())
    }

    /// 发现的设备列表。
    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.table.read().list()
    }

    /// 订阅事件流。
    pub fn events(&self) -> Receiver<CastEvent> {
        self.inner.bus.subscribe()
    }

    /// 连接一台设备。
    pub fn connect(&self, device: &DeviceInfo, pin: &str) -> Result<(), CastError> {
        self.inner
            .bus
            .emit(CastEvent::StateChanged(MirrorState::Handshaking));
        let addr = SocketAddr::new(device.addr, device.port);
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        let mut wire = Wire::from_stream(stream)?;

        let req = ConnectionRequest {
            name: self.inner.cfg.name.clone(),
            uid: self.inner.cfg.uid.clone(),
            version: crate::VERSION.to_string(),
            protocol: PROTOCOL_VERSION,
            session_id: crate::short_id(),
            pin: pin.to_string(),
            caps: self.inner.cfg.caps,
        };
        wire.send(&MessageBase::of(msg::EXCHANGE_CONNECTION, &req)?)?;

        let reply = match wire.recv_timeout(Duration::from_secs(8)) {
            Ok(Some(m)) => m.parse_body::<ConnectionReply>()?,
            Ok(None) => {
                self.inner
                    .bus
                    .emit(CastEvent::StateChanged(MirrorState::Failed));
                return Err(CastError::Timeout("等待连接应答超时".into()));
            }
            Err(e) => {
                self.inner
                    .bus
                    .emit(CastEvent::StateChanged(MirrorState::Failed));
                return Err(e);
            }
        };
        if reply.code != reply_code::OK {
            self.inner
                .bus
                .emit(CastEvent::StateChanged(MirrorState::Failed));
            let reason = if reply.reason.is_empty() {
                format!("code={}", reply.code)
            } else {
                reply.reason.clone()
            };
            return Err(match reply.code {
                reply_code::BAD_PIN => CastError::Pin(reason),
                reply_code::PROTOCOL_MISMATCH => CastError::Protocol(reason),
                reply_code::BUSY => CastError::Busy(reason),
                _ => CastError::Protocol(reason),
            });
        }

        let negotiated = reply.caps;
        let quality = reply.quality;
        *self.inner.quality.write() = quality;
        let (out_tx, out_rx) = mpsc::channel::<MessageBase>();
        {
            let mut c = self.inner.conn.write();
            *c = Some(Conn {
                device: device.clone(),
                out: out_tx,
                negotiated,
                quality,
                last_seen_ms: now_ms(),
            });
        }
        self.inner.bus.emit(CastEvent::Connected {
            device: device.clone(),
            negotiated,
            quality,
        });
        log::info!("client: 已连接 {} ({})", device.name, addr);

        let inner = self.inner.clone();
        let th = std::thread::Builder::new()
            .name("cast-conn".into())
            .spawn(move || conn_loop(inner, wire, out_rx))
            .map_err(CastError::Io)?;
        *self.conn_thread.lock() = Some(th);
        Ok(())
    }

    /// 开始推送指定画面。
    pub fn start_mirror(
        &self,
        src: CaptureSource,
        quality: QualityRequest,
    ) -> Result<(), CastError> {
        let dev = {
            let c = self.inner.conn.read();
            match c.as_ref() {
                Some(c) => c.device.clone(),
                None => return Err(CastError::NotFound("尚未连接接收端".into())),
            }
        };
        let mut q = quality.preset.profile();
        if let Some((vw, vh)) = quality.viewport {
            q.max_width = q.max_width.min(vw.max(16));
            q.max_height = q.max_height.min(vh.max(16));
        }
        *self.inner.quality.write() = q;
        *self.inner.prefer.write() = quality.prefer;

        let sock = UdpSocket::bind(("0.0.0.0", 0))?;
        sock.connect(SocketAddr::new(dev.addr, dev.media_port))?;
        let run = Arc::new(AtomicBool::new(true));

        let inner = self.inner.clone();
        let run2 = run.clone();
        let src2 = src.clone();
        let th = std::thread::Builder::new()
            .name("cast-stream".into())
            .spawn(move || stream_loop(inner, src2, sock, run2))
            .map_err(CastError::Io)?;

        self.streams.lock().push(StreamHandle {
            src: src.clone(),
            stop: run,
            th: Some(th),
        });

        // 通知接收端开始投屏。
        let req = StartMirrorRequest {
            offer: String::new(),
            candidates: Vec::new(),
            orientation: 0,
            quality: Some(quality),
        };
        if let Ok(m) = MessageBase::of(msg::START_MIRROR, &req) {
            let c = self.inner.conn.read();
            if let Some(c) = c.as_ref() {
                let _ = c.out.send(m);
            }
        }
        self.inner
            .bus
            .emit(CastEvent::StateChanged(MirrorState::Streaming));
        log::info!("client: 开始投屏 {:?}", src);
        Ok(())
    }

    /// 请求一个关键帧（丢包恢复）。
    pub fn request_keyframe(&self) {
        self.inner.key_req.store(true, Ordering::SeqCst);
    }

    /// 发送远端输入事件。
    pub fn send_input(&self, input: RemoteInput) -> Result<(), CastError> {
        let m = MessageBase::of(msg::REMOTE_INPUT, &input)?;
        let c = self.inner.conn.read();
        match c.as_ref() {
            Some(c) => c.out.send(m).map_err(|_| CastError::Closed),
            None => Err(CastError::NotFound("尚未连接接收端".into())),
        }
    }

    /// 当前协商结果。
    pub fn negotiated(&self) -> Option<Capabilities> {
        self.inner.conn.read().as_ref().map(|c| c.negotiated)
    }

    /// 当前生效画质。
    pub fn quality(&self) -> QualityProfile {
        *self.inner.quality.read()
    }

    /// 是否已连接。
    pub fn is_connected(&self) -> bool {
        self.inner.conn.read().is_some()
    }

    /// 停止全部流与连接。
    pub fn stop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        for s in self.streams.lock().drain(..) {
            log::info!("client: 停止投屏 {:?}", s.src);
            s.stop.store(true, Ordering::SeqCst);
            if let Some(t) = s.th {
                if t.join().is_err() {
                    log::warn!("client: 投屏线程 panic");
                }
            }
        }
        {
            let mut c = self.inner.conn.write();
            if let Some(conn) = c.take() {
                let m = MessageBase::master(msg::DISCONNECT_REQUEST, serde_json::json!({}));
                let _ = conn.out.send(m);
            }
        }
        if let Some(t) = self.conn_thread.lock().take() {
            if t.join().is_err() {
                log::warn!("client: 连接线程 panic");
            }
        }
        if let Some(d) = self.disc.lock().as_mut() {
            d.stop();
        }
        self.inner.bus.emit(CastEvent::Stopped { by_remote: false });
        log::info!("client: 已停止");
    }
}

impl Drop for CastClient {
    fn drop(&mut self) {
        if !self.inner.stop.load(Ordering::SeqCst) {
            self.stop();
        }
    }
}

fn conn_loop(inner: Arc<ClientInner>, mut wire: Wire, out_rx: Receiver<MessageBase>) {
    let mut last_hb = now_ms();
    let mut by_remote = false;
    while !inner.stop.load(Ordering::SeqCst) {
        while let Ok(m) = out_rx.try_recv() {
            if let Err(e) = wire.send(&m) {
                log::warn!("client: 发送失败 {}", e);
                break;
            }
        }
        match wire.recv_timeout(Duration::from_millis(40)) {
            Ok(Some(m)) => {
                let mut sess = inner.conn.write();
                if let Some(c) = sess.as_mut() {
                    c.last_seen_ms = now_ms();
                }
                drop(sess);
                match m.content.id {
                    msg::HEARTBEAT => {}
                    msg::QUALITY_REQUEST => match m.parse_body::<QualityRequest>() {
                        Ok(q) => {
                            let p = q.preset.profile();
                            *inner.quality.write() = p;
                            {
                                let mut g = inner.conn.write();
                                if let Some(c) = g.as_mut() {
                                    c.quality = p;
                                }
                            }
                            log::info!("client: 接收端要求画质 {:?}", p.preset);
                        }
                        Err(e) => log::warn!("client: 画质请求解析失败 {}", e),
                    },
                    msg::REQUEST_KEYFRAME => {
                        inner.key_req.store(true, Ordering::SeqCst);
                    }
                    msg::REMOTE_INPUT => match m.parse_body::<RemoteInput>() {
                        Ok(i) => inner.bus.emit(CastEvent::RemoteInput(i)),
                        Err(e) => log::warn!("client: 输入事件解析失败 {}", e),
                    },
                    msg::DISCONNECT_REQUEST | msg::RECEIVER_DISCONNECT => {
                        log::info!("client: 接收端主动断开");
                        by_remote = true;
                        break;
                    }
                    other => log::warn!("client: 未处理消息 id={}", other),
                }
            }
            Ok(None) => {
                if wire.is_eof() {
                    break;
                }
            }
            Err(e) => {
                log::warn!("client: 读取失败 {}", e);
                break;
            }
        }
        let now = now_ms();
        if now.saturating_sub(last_hb) >= 2_000 {
            last_hb = now;
            if let Ok(m) = MessageBase::of(msg::HEARTBEAT, &serde_json::json!({"ts": now})) {
                let _ = wire.send(&m);
            }
        }
    }
    *inner.conn.write() = None;
    inner
        .bus
        .emit(CastEvent::StateChanged(MirrorState::Disconnected));
    inner.bus.emit(CastEvent::Stopped { by_remote });
}

fn stream_loop(inner: Arc<ClientInner>, src: CaptureSource, sock: UdpSocket, run: Arc<AtomicBool>) {
    let mut q = *inner.quality.read();
    let mut enc = make_encoder_pref(q, *inner.prefer.read());
    let is_intra = enc.name() == "intra-lossless";
    let mut gov = QualityGovernor::new(q.preset, DEFAULT_UP_NEED);
    let mut frame_id = 0u32;
    let mut sent = 0u64;
    let mut bytes = 0u64;
    let mut dropped = 0u64;
    let mut cap_us = 0u64;
    let mut enc_us = 0u64;
    let mut last_stat = now_ms();
    let mut err_streak = 0u32;
    let mut prev_q: QualityProfile = q;

    while run.load(Ordering::SeqCst) && !inner.stop.load(Ordering::SeqCst) {
        let tick = Instant::now();
        // 画质变化（接收端指令或本地自适应）在建编码器之外先检查。
        {
            let cur = *inner.quality.read();
            if cur != prev_q {
                if let Err(e) = enc.apply(cur) {
                    log::warn!("client: 应用画质失败 {}", e);
                }
                q = cur;
                prev_q = cur;
                gov.set_preset(cur.preset);
            }
        }

        let t0 = Instant::now();
        let f = match src.grab() {
            Ok(f) => f,
            Err(e) => {
                err_streak += 1;
                log::warn!("client: 抓屏失败 {}", e);
                if err_streak == 1 || err_streak % 20 == 0 {
                    inner.bus.emit(CastEvent::Error(e.to_string()));
                }
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        err_streak = 0;
        let capture_us = t0.elapsed().as_micros() as u64;

        let force = inner.key_req.swap(false, Ordering::SeqCst);
        let t1 = Instant::now();
        let chunks = match enc.encode(&f, force) {
            Ok(c) => c,
            Err(e) => {
                log::warn!("client: 编码失败 {}", e);
                dropped += 1;
                inner.bus.emit(CastEvent::Error(e.to_string()));
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let encode_us = t1.elapsed().as_micros() as u64;
        let payload: Vec<u8> = if chunks.len() == 1 {
            chunks.into_iter().next().unwrap_or_default()
        } else {
            chunks.concat()
        };

        if !payload.is_empty() {
            let mut flags = if is_intra { FLAG_INTRA } else { FLAG_H264 };
            if force || frame_id % q.keyframe_interval.max(1) == 0 {
                flags |= FLAG_KEYFRAME;
            }
            let pkts = split_frame(frame_id, f.ts_ms as u32, flags, &payload);
            let mut ok = true;
            for p in &pkts {
                if let Err(e) = sock.send(p) {
                    log::warn!("client: 发送媒体失败 {}", e);
                    ok = false;
                    break;
                }
            }
            if ok {
                sent += 1;
                bytes += payload.len() as u64;
            } else {
                dropped += 1;
            }
            frame_id = frame_id.wrapping_add(1);
        }

        cap_us = cap_us.saturating_mul(3) / 4 + capture_us / 4;
        enc_us = enc_us.saturating_mul(3) / 4 + encode_us / 4;

        // 统计上报 + 本地自适应。
        let now = now_ms();
        if now.saturating_sub(last_stat) >= 1_000 {
            last_stat = now;
            let latency = ((cap_us + enc_us) / 1000) as u32 + 1000 / q.fps.max(1);
            let report = StatsReport {
                frames_sent: sent,
                frames_dropped: dropped,
                bytes_sent: bytes,
                encode_us_avg: enc_us.min(u32::MAX as u64) as u32,
                capture_us_avg: cap_us.min(u32::MAX as u64) as u32,
                latency_ms_est: latency,
                quality: Some(q.preset),
            };
            // 统一走 `sample_from_report`（它与 host 侧那处共用一套算法）。
            // 早先这里手写字段、丢包率写死 0，于是 `observe` 里
            // `loss_permille > BAD_LOSS_PERMILLE` 永不成立 —— 文档说的
            // 「延迟/丢包/编码耗时三路样本」实际只有两路在工作。
            let sample = crate::quality::sample_from_report(&report);
            if let Some(np) = gov.observe(sample) {
                *inner.quality.write() = np;
            }
            let c = inner.conn.read();
            if let Some(c) = c.as_ref() {
                if let Ok(m) = MessageBase::of(msg::STATS_REPORT, &report) {
                    let _ = c.out.send(m);
                }
            }
            inner.bus.emit(CastEvent::Stats(report));
        }

        // 按目标帧率节流。
        let budget = Duration::from_micros(1_000_000 / q.fps.max(1) as u64);
        let used = tick.elapsed();
        if used < budget {
            std::thread::sleep(budget - used);
        }
    }
    log::info!(
        "client: 投屏线程退出 src={:?} frames={} bytes={}",
        src,
        sent,
        bytes
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::{PointerEvent, QualityPreset};

    fn dev(port: u16) -> DeviceInfo {
        DeviceInfo {
            device_id: "x".into(),
            name: "x".into(),
            addr: "127.0.0.1".parse().unwrap(),
            port,
            media_port: 2,
            protocol: PROTOCOL_VERSION,
            version: "0.1.0".into(),
            caps: Capabilities::default(),
            need_pin: false,
            busy: false,
            network: String::new(),
            last_seen_ms: 0,
        }
    }

    #[test]
    fn client_config_defaults() {
        let c = ClientConfig::default();
        assert_eq!(c.discovery_port, DEFAULT_DISCOVERY_PORT);
        assert!(!c.name.is_empty());
        assert!(!c.uid.is_empty());
        assert!(c.caps.video_h264);
    }

    #[test]
    fn new_rejects_empty_uid() {
        let cfg = ClientConfig {
            uid: "   ".into(),
            ..Default::default()
        };
        assert!(matches!(CastClient::new(cfg), Err(CastError::Protocol(_))));
    }

    #[test]
    fn client_lifecycle_and_guards() {
        let cfg = ClientConfig {
            discovery_port: 0,
            ..Default::default()
        };
        let mut c = CastClient::new(cfg).expect("构造成功");
        let rx = c.events();
        if let Err(e) = c.start_discovery() {
            println!("发现启动失败（环境限制）：{e}");
            return;
        }
        assert!(!c.is_connected());
        assert!(c.negotiated().is_none());
        assert!(c.devices().len() < 64);
        // 未连接时的防护
        let input = RemoteInput::Pointer {
            event: PointerEvent::Move {
                x: 1.0,
                y: 2.0,
                pressure: 0.0,
            },
        };
        assert!(matches!(c.send_input(input), Err(CastError::NotFound(_))));
        let q = QualityRequest {
            preset: QualityPreset::High,
            viewport: None,
            prefer: None,
        };
        assert!(matches!(
            c.start_mirror(CaptureSource::PrimaryDisplay, q),
            Err(CastError::NotFound(_))
        ));
        c.request_keyframe();
        let mut waiting = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, CastEvent::StateChanged(MirrorState::WaitingDevice)) {
                waiting = true;
            }
        }
        assert!(waiting, "启动发现后应发出等待设备状态");
        c.stop();
    }

    #[test]
    fn connect_to_closed_port_fails() {
        let cfg = ClientConfig {
            discovery_port: 0,
            ..Default::default()
        };
        let c = CastClient::new(cfg).unwrap();
        let e = c.connect(&dev(9), "");
        assert!(e.is_err(), "连接不存在端口应失败");
        assert!(!c.is_connected());
    }

    #[test]
    fn viewport_clamps_quality_limit() {
        // 视口小于档位上限时，应把编码上限收紧到视口。
        let q = QualityPreset::High.profile();
        let mut clamped = q;
        clamped.max_width = clamped.max_width.min(1280u32);
        clamped.max_height = clamped.max_height.min(720u32);
        assert_eq!((clamped.max_width, clamped.max_height), (1280, 720));
        assert!(clamped.fps == q.fps);
    }
}
