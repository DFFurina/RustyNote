//! 接收端（教师电脑）：广播自身可被投屏、处理握手、接收媒体、下发画质与反向输入。

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use parking_lot::RwLock;
use rustynote_foundation::{
    msg, reply_code, Capabilities, ConnectionReply, ConnectionRequest, DiscoverPacket, MessageBase,
    MirrorState, QualityProfile, QualityRequest, RemoteInput, StatsReport, DEFAULT_DISCOVERY_PORT,
    DEFAULT_MEDIA_PORT, DEFAULT_SIGNAL_PORT, PROTOCOL_VERSION,
};

use crate::capture::{now_ms, CaptureSource};
use crate::device::{DeviceInfo, DeviceTable};
use crate::disc::{self, Discovery, DiscoveryCtx};
use crate::enc::h264::H264Dec;
use crate::enc::intra::IntraDecoder;
use crate::err::CastError;
use crate::event::{CastEvent, DecodedFrame, EventBus};
use crate::frag::{Reassembler, MAX_FRAME_BYTES};
use crate::net;
use crate::quality::QualityGovernor;
use crate::wire::Wire;

/// 接收端配置。
#[derive(Clone, Debug)]
pub struct HostConfig {
    pub name: String,
    pub port: u16,
    pub media_port: u16,
    pub discovery_port: u16,
    pub need_pin: bool,
    /// 是否接受对端发来的反向控制（按键/指针）。
    ///
    /// 早先这个开关只活在 app 侧的快照里：`cast` 全 crate 搜不到它，
    /// `host` 收到 `REMOTE_INPUT` 照样解析并发事件，靠桥接层再拦一道。
    /// 用户在界面上关掉它是生效的（桥接层确实不转发），但**在网络层**含义不明：
    /// 对端不知道被拒，会一直发。放到这里之后 cast 侧可以直接回绝并告知。
    pub allow_remote_input: bool,
    pub caps: Capabilities,
    pub quality: QualityProfile,
    pub network: String,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            name: net::host_name(),
            port: DEFAULT_SIGNAL_PORT,
            media_port: DEFAULT_MEDIA_PORT,
            discovery_port: DEFAULT_DISCOVERY_PORT,
            need_pin: true,
            allow_remote_input: true,
            caps: Capabilities::lan_default(),
            quality: QualityProfile::default(),
            network: String::new(),
        }
    }
}

/// 单个已建立会话。
/// 同时允许的投屏会话数。
///
/// **与 `Capabilities::multi_display` 不是一回事** —— 那个能力位说的是「同一台设备
/// 能不能往多个显示器**分别**投」，而这里是「允许多少台设备**同时**连」。
///
/// 早先借 `multi_display` 当这个开关用（`!sessions.is_empty() && !caps.multi_display`），
/// 于是两件事被绑在一起：**将来把那个位翻开允许分屏投屏，会顺带打开「无限会话」。**
/// 现在拆开 —— 要放开多设备同时投屏时改这里，而不是去动能力位。
///
/// 取 1 是因为当前没有多会话的界面（投屏面板只展示一个连接），不是协议的限制。
const MAX_SESSIONS: usize = 1;

struct Session {
    device: DeviceInfo,
    out: Sender<MessageBase>,
    quality: QualityProfile,
    stats: StatsReport,
    gov: QualityGovernor,
    last_seen_ms: u64,
    started_ms: u64,
}

struct HostInner {
    cfg: HostConfig,
    me: String,
    pin_plain: String,
    pin_hash: String,
    bus: Arc<EventBus>,
    table: Arc<RwLock<DeviceTable>>,
    sessions: RwLock<HashMap<String, Session>>,
    quality: RwLock<QualityProfile>,
    announce: Arc<RwLock<Option<DiscoverPacket>>>,
    stop: Arc<AtomicBool>,
    screen: (u32, u32),
    /// 反向控制开关的**运行时可改**副本。
    ///
    /// `cfg` 是启动时定下的、之后只读，而用户可能在投屏过程中关掉这个开关——
    /// 所以真正被读的是这份原子量，`cfg` 里那个只当初始值。
    allow_remote_input: Arc<AtomicBool>,
}

/// 接收端（教师电脑）。
pub struct CastHost {
    inner: Arc<HostInner>,
    listener: Option<Arc<TcpListener>>,
    disc: Option<Discovery>,
    threads: Vec<JoinHandle<()>>,
    /// 实际监听的信令端口（配置为 0 时由系统分配）。
    pub port: u16,
    /// 媒体端口。
    pub media_port: u16,
}

impl CastHost {
    /// 启动接收端：绑定端口、开始广播、等待连接。
    pub fn start(cfg: HostConfig) -> Result<Self, CastError> {
        let me = format!("rn-host-{}", crate::short_id());
        let pin_plain = if cfg.need_pin {
            gen_pin()
        } else {
            String::new()
        };
        let pin_hash = pin_hash(&pin_plain);

        let listener = Arc::new(TcpListener::bind(("0.0.0.0", cfg.port))?);
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;

        let media_sock = Arc::new(net::bind_udp(cfg.media_port)?);
        media_sock.set_read_timeout(Some(Duration::from_millis(50)))?;
        let media_port = media_sock
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(cfg.media_port);

        let bus = Arc::new(EventBus::new());
        let table = Arc::new(RwLock::new(DeviceTable::new()));
        let screen = CaptureSource::list_displays()
            .first()
            .map(|(_, _, w, h)| (*w, *h))
            .unwrap_or((1920, 1080));

        let announce = Arc::new(RwLock::new(Some(disc::announce_packet(
            &me,
            &cfg.name,
            port,
            media_port,
            cfg.caps,
            cfg.need_pin,
            false,
            &cfg.network,
        ))));

        let stop = Arc::new(AtomicBool::new(false));
        let inner = Arc::new(HostInner {
            cfg: cfg.clone(),
            me,
            pin_plain,
            pin_hash,
            bus: bus.clone(),
            table: table.clone(),
            sessions: RwLock::new(HashMap::new()),
            quality: RwLock::new(cfg.quality),
            announce: announce.clone(),
            stop: stop.clone(),
            screen,
            allow_remote_input: Arc::new(AtomicBool::new(cfg.allow_remote_input)),
        });

        let disc = Discovery::start(
            cfg.discovery_port,
            DiscoveryCtx {
                table,
                bus: bus.clone(),
                me: inner.me.clone(),
                interval_ms: disc::INTERVAL_MS,
                announce: Some(announce),
                client_caps: cfg.caps,
                client_name: cfg.name.clone(),
            },
        )?;

        let mut threads = Vec::new();
        {
            let inner = inner.clone();
            let l2 = listener.clone();
            threads.push(
                std::thread::Builder::new()
                    .name("cast-host-accept".into())
                    .spawn(move || accept_loop(inner, l2))
                    .map_err(CastError::Io)?,
            );
        }
        {
            let inner = inner.clone();
            let sock = media_sock.clone();
            threads.push(
                std::thread::Builder::new()
                    .name("cast-host-media".into())
                    .spawn(move || media_loop(inner, Some(sock)))
                    .map_err(CastError::Io)?,
            );
        }

        bus.emit(CastEvent::StateChanged(MirrorState::WaitingDevice));
        log::info!(
            "host: 已启动 name={} port={} media={}",
            cfg.name,
            port,
            media_port
        );

        Ok(Self {
            inner,
            listener: Some(listener),
            disc: Some(disc),
            threads,
            port,
            media_port,
        })
    }

    /// 当前设备表快照。
    pub fn devices(&self) -> Vec<DeviceInfo> {
        self.inner.table.read().list()
    }

    /// 订阅事件流。
    pub fn events(&self) -> Receiver<CastEvent> {
        self.inner.bus.subscribe()
    }

    /// 本机配对码。
    pub fn pin(&self) -> &str {
        &self.inner.pin_plain
    }

    /// 运行中开关反向控制。
    ///
    /// 关掉之后，对端再发 `REMOTE_INPUT` 会在**网络层被回绝**（并收到
    /// `REMOTE_INPUT_REPLY {accepted:false, reason:"disabled"}`），
    /// 不再产生任何事件——而不是收下来再靠上层丢掉。
    pub fn set_allow_remote_input(&self, on: bool) {
        self.inner.allow_remote_input.store(on, Ordering::SeqCst);
    }

    /// 当前是否接受反向控制。
    pub fn allow_remote_input(&self) -> bool {
        self.inner.allow_remote_input.load(Ordering::SeqCst)
    }

    /// 设置画质并下发给所有会话。
    pub fn set_quality(&self, q: QualityProfile) {
        *self.inner.quality.write() = q;
        for s in self.inner.sessions.read().values() {
            let req = QualityRequest {
                preset: q.preset,
                viewport: None,
                prefer: None,
            };
            if let Ok(m) = MessageBase::of(msg::QUALITY_REQUEST, &req) {
                let _ = s.out.send(m);
            }
        }
        let mut a = self.inner.announce.write();
        if let Some(p) = a.as_mut() {
            p.busy = !self.inner.sessions.read().is_empty();
        }
    }

    /// 断开指定设备。
    pub fn disconnect(&self, device_id: &str) {
        let s = self.inner.sessions.write().remove(device_id);
        if let Some(s) = s {
            let m = MessageBase::master(msg::DISCONNECT_REQUEST, serde_json::json!({}));
            let _ = s.out.send(m);
            log::info!("host: 主动断开 {}", device_id);
            self.inner
                .bus
                .emit(CastEvent::StateChanged(MirrorState::Disconnected));
        } else {
            log::warn!("host: 断开的设备不存在 {}", device_id);
        }
    }

    /// 各会话统计。
    pub fn session_stats(&self) -> Vec<(String, StatsReport)> {
        self.inner
            .sessions
            .read()
            .iter()
            .map(|(k, v)| (k.clone(), v.stats))
            .collect()
    }

    /// 已连接会话数。
    pub fn session_count(&self) -> usize {
        self.inner.sessions.read().len()
    }

    /// 停止并释放全部资源。
    pub fn stop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        // 关闭监听，让 accept 立刻返回。
        if let Some(l) = self.listener.take() {
            let _ =
                TcpStream::connect(("127.0.0.1", l.local_addr().map(|a| a.port()).unwrap_or(0)));
        }
        if let Some(d) = self.disc.as_mut() {
            d.stop();
        }
        for s in self.inner.sessions.write().drain() {
            let m = MessageBase::master(msg::DISCONNECT_REQUEST, serde_json::json!({}));
            let _ = s.1.out.send(m);
        }
        for t in self.threads.drain(..) {
            if t.join().is_err() {
                log::warn!("host: 工作线程 panic");
            }
        }
        self.inner.bus.emit(CastEvent::Stopped { by_remote: false });
        log::info!("host: 已停止");
    }
}

impl Drop for CastHost {
    fn drop(&mut self) {
        if !self.inner.stop.load(Ordering::SeqCst) {
            self.stop();
        }
    }
}

/// 生成 6 位数字配对码。
pub fn gen_pin() -> String {
    let n = rand::random::<u32>() % 1_000_000;
    format!("{n:06}")
}

/// 配对码哈希（十六进制 sha256）。
pub fn pin_hash(pin: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(pin.as_bytes());
    let out = h.finalize();
    let mut s = String::with_capacity(out.len() * 2);
    for b in out {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 校验配对码：`need_pin=false` 时忽略给定值。
pub fn check_pin(need_pin: bool, stored_hash: &str, given: &str) -> Result<(), CastError> {
    if !need_pin {
        return Ok(());
    }
    if given.trim().is_empty() {
        return Err(CastError::Pin("未提供配对码".into()));
    }
    if pin_hash(given.trim()) == stored_hash {
        Ok(())
    } else {
        Err(CastError::Pin("配对码不正确".into()))
    }
}

fn accept_loop(inner: Arc<HostInner>, listener: Arc<TcpListener>) {
    while !inner.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((s, peer)) => {
                let inner2 = inner.clone();
                let r = std::thread::Builder::new()
                    .name("cast-host-sess".into())
                    .spawn(move || session_loop(inner2, s, peer));
                if let Err(e) = r {
                    log::warn!("host: 会话线程创建失败 {}", e);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                log::warn!("host: accept 失败 {}", e);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn session_loop(inner: Arc<HostInner>, stream: TcpStream, peer: SocketAddr) {
    let mut wire = match Wire::from_stream(stream) {
        Ok(w) => w,
        Err(e) => {
            log::warn!("host: 会话初始化失败 {} {}", peer, e);
            return;
        }
    };
    inner
        .bus
        .emit(CastEvent::StateChanged(MirrorState::Handshaking));

    // ---- 握手 ----
    let hello = match wire.recv_timeout(Duration::from_secs(8)) {
        Ok(Some(m)) => m,
        Ok(None) => {
            log::warn!("host: 对端 {} 握手超时", peer);
            return;
        }
        Err(e) => {
            log::warn!("host: 握手读取失败 {}", e);
            return;
        }
    };
    let req: ConnectionRequest = match hello.parse_body() {
        Ok(r) => r,
        Err(e) => {
            log::warn!("host: 连接请求解析失败 {}", e);
            let _ = wire.send(&MessageBase::master(
                msg::EXCHANGE_CONNECTION_REPLY,
                serde_json::json!({"code": reply_code::REJECTED, "reason": "bad request"}),
            ));
            return;
        }
    };

    let code = if req.protocol != PROTOCOL_VERSION {
        reply_code::PROTOCOL_MISMATCH
    } else if inner.sessions.read().len() >= MAX_SESSIONS {
        reply_code::BUSY
    } else {
        match check_pin(inner.cfg.need_pin, &inner.pin_hash, &req.pin) {
            Ok(()) => reply_code::OK,
            Err(_) => reply_code::BAD_PIN,
        }
    };
    let negotiated = inner.cfg.caps.intersect(&req.caps);
    let reply = ConnectionReply {
        code,
        reason: match code {
            reply_code::OK => String::new(),
            reply_code::BAD_PIN => "配对码不正确".into(),
            reply_code::PROTOCOL_MISMATCH => format!("协议版本不匹配，本机 {PROTOCOL_VERSION}"),
            reply_code::BUSY => "设备忙".into(),
            _ => "已拒绝".into(),
        },
        name: inner.cfg.name.clone(),
        uid: inner.me.clone(),
        version: crate::VERSION.to_string(),
        protocol: PROTOCOL_VERSION,
        caps: negotiated,
        quality: *inner.quality.read(),
        screen: inner.screen,
    };
    if let Err(e) = wire.send(
        &MessageBase::of(msg::EXCHANGE_CONNECTION_REPLY, &reply).unwrap_or_else(|_| {
            MessageBase::master(
                msg::EXCHANGE_CONNECTION_REPLY,
                serde_json::json!({"code": reply_code::REJECTED}),
            )
        }),
    ) {
        log::warn!("host: 回复握手失败 {}", e);
        return;
    }
    if code != reply_code::OK {
        log::info!("host: 拒绝 {} -> code={}", req.name, code);
        inner.bus.emit(CastEvent::Error(reply.reason.clone()));
        return;
    }

    // ---- 注册会话 ----
    let device = DeviceInfo {
        device_id: req.uid.clone(),
        name: req.name.clone(),
        addr: peer.ip(),
        port: 0,
        media_port: 0,
        protocol: req.protocol,
        version: req.version.clone(),
        caps: req.caps,
        need_pin: false,
        busy: true,
        network: inner.cfg.network.clone(),
        last_seen_ms: now_ms(),
    };
    let (out_tx, out_rx) = mpsc::channel::<MessageBase>();
    let dev_id = req.uid.clone();
    {
        let mut s = inner.sessions.write();
        s.insert(
            dev_id.clone(),
            Session {
                device: device.clone(),
                out: out_tx,
                quality: reply.quality,
                stats: StatsReport::default(),
                gov: QualityGovernor::new(reply.quality.preset, crate::quality::DEFAULT_UP_NEED),
                last_seen_ms: now_ms(),
                started_ms: now_ms(),
            },
        );
    }
    inner.bus.emit(CastEvent::Connected {
        device: device.clone(),
        negotiated,
        quality: reply.quality,
    });
    inner
        .bus
        .emit(CastEvent::StateChanged(MirrorState::Streaming));
    log::info!("host: {} ({}) 已连接", req.name, peer);

    // ---- 控制循环 ----
    let mut last_hb = now_ms();
    let mut stopped_by_remote = false;
    while !inner.stop.load(Ordering::SeqCst) {
        while let Ok(m) = out_rx.try_recv() {
            if let Err(e) = wire.send(&m) {
                log::warn!("host: 发送失败 {}", e);
                stopped_by_remote = false;
                break;
            }
        }
        match wire.recv_timeout(Duration::from_millis(40)) {
            Ok(Some(m)) => {
                if !handle_incoming(&inner, &dev_id, m) {
                    stopped_by_remote = true;
                    break;
                }
            }
            Ok(None) => {
                if wire.is_eof() {
                    break;
                }
            }
            Err(e) => {
                log::warn!("host: 会话读取失败 {}", e);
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
        // 心跳超时保护：30 秒无任何消息视为掉线。
        let last_seen = inner
            .sessions
            .read()
            .get(&dev_id)
            .map(|s| s.last_seen_ms)
            .unwrap_or(now);
        if now.saturating_sub(last_seen) > 30_000 {
            log::warn!("host: {} 心跳超时", dev_id);
            break;
        }
    }

    let started = inner
        .sessions
        .read()
        .get(&dev_id)
        .map(|s| s.started_ms)
        .unwrap_or(0);
    inner.sessions.write().remove(&dev_id);
    inner
        .bus
        .emit(CastEvent::StateChanged(MirrorState::Disconnected));
    inner.bus.emit(CastEvent::Stopped {
        by_remote: stopped_by_remote,
    });
    // 会话结束后刷新公告中的 busy 状态。
    let busy = !inner.sessions.read().is_empty();
    if let Some(p) = inner.announce.write().as_mut() {
        p.busy = busy;
    }
    log::info!(
        "host: 会话结束 {} 持续 {}ms (by_remote={})",
        dev_id,
        now_ms().saturating_sub(started),
        stopped_by_remote
    );
}

/// 处理一条入站控制消息；返回 false 表示会话应结束。
fn handle_incoming(inner: &Arc<HostInner>, dev_id: &str, m: MessageBase) -> bool {
    let now = now_ms();
    {
        let mut s = inner.sessions.write();
        if let Some(sess) = s.get_mut(dev_id) {
            sess.last_seen_ms = now;
        }
    }
    match m.content.id {
        msg::HEARTBEAT => true,
        msg::STATS_REPORT => {
            if let Ok(st) = m.parse_body::<StatsReport>() {
                let mut new_q = None;
                {
                    let mut s = inner.sessions.write();
                    if let Some(sess) = s.get_mut(dev_id) {
                        sess.stats = st;
                        // 统一走 `sample_from_report`：早先这里也是手写字段，
                        // 于是「丢包率」在两个构造点各写死一次 0，改一个漏一个。
                        let sample = crate::quality::sample_from_report(&st);
                        new_q = sess.gov.observe(sample).map(|p| p.preset);
                        if let Some(p) = new_q {
                            sess.quality = p.profile();
                        }
                    }
                }
                inner.bus.emit(CastEvent::Stats(st));
                if let Some(p) = new_q {
                    let req = QualityRequest {
                        preset: p,
                        viewport: None,
                        prefer: None,
                    };
                    if let Ok(msg) = MessageBase::of(msg::QUALITY_REQUEST, &req) {
                        let s = inner.sessions.read();
                        if let Some(sess) = s.get(dev_id) {
                            let _ = sess.out.send(msg);
                        }
                    }
                }
            }
            true
        }
        msg::START_MIRROR => {
            // 被投屏端主动开始推送。
            inner
                .bus
                .emit(CastEvent::StateChanged(MirrorState::Streaming));
            true
        }
        msg::START_MIRROR_REQUEST => {
            let reply = rustynote_foundation::StartMirrorReply {
                code: reply_code::OK,
                reason: String::new(),
                answer: String::new(),
                candidates: Vec::new(),
                process_id: 0,
                lifespan: Some(rustynote_foundation::MirrorLifespan::default()),
            };
            if let Ok(mm) = MessageBase::of(msg::START_MIRROR_REPLY, &reply) {
                let s = inner.sessions.read();
                if let Some(sess) = s.get(dev_id) {
                    let _ = sess.out.send(mm);
                }
            }
            inner
                .bus
                .emit(CastEvent::StateChanged(MirrorState::Streaming));
            true
        }
        msg::REMOTE_INPUT => {
            // 开关**在网络层就生效**，而不是收下来再由上层丢：省掉无谓的解析与
            // 事件，也让对端知道自己被拒（原来 `REMOTE_INPUT_REPLY` 没人回过）。
            if !inner.allow_remote_input.load(Ordering::SeqCst) {
                reply_remote(&inner, dev_id, false, "disabled");
                return true;
            }
            if let Ok(input) = m.parse_body::<RemoteInput>() {
                inner.bus.emit(CastEvent::RemoteInput(input));
                // 接受了也回一句：对端才确认自己发的键真的生效了。
                reply_remote(&inner, dev_id, true, "");
            }
            true
        }
        msg::QUALITY_REQUEST => {
            if let Ok(q) = m.parse_body::<QualityRequest>() {
                let mut s = inner.sessions.write();
                if let Some(sess) = s.get_mut(dev_id) {
                    sess.quality = q.preset.profile();
                    sess.gov.set_preset(q.preset);
                }
            }
            true
        }
        msg::REQUEST_KEYFRAME => {
            // 观看端请求关键帧：转发给发送端所在会话（发送端会自持）。
            true
        }
        msg::DISCONNECT_REQUEST | msg::DEVICE_DISCONNECT => {
            log::info!("host: 对端 {} 请求断开", dev_id);
            false
        }
        other => {
            log::warn!("host: 未处理的消息 id={} from {}", other, dev_id);
            true
        }
    }
}

/// 同时服务的媒体源地址上限。
///
/// `media_loop` 里有**两张按源地址建的表**：`reasm`（每源一个重组器）与
/// `decs`（每源一个解码器，含 openh264 解码器实例）。两张都只 `or_insert_with`、
/// 从不删除，而**媒体走 UDP、源地址可伪造** —— 没有上限就能把内存撑起来。
///
/// 到上限时**整体清空重建**：两者都是无状态的（重组器按帧独立、解码器每帧独立解码），
/// 清空的代价只是丢掉正在拼的那一帧，下一帧会重新开始。
///
/// 取 8 而不是更小：正常投屏只有**一个**源（一台设备一条媒体流），
/// 8 是留给"上一个连接还没退干净、新连接已经上来"这种重连窗口的余量。
const MAX_PEERS: usize = 8;

fn media_loop(inner: Arc<HostInner>, sock: Option<Arc<UdpSocket>>) {
    let sock = match sock {
        Some(s) => s,
        None => return,
    };
    let mut reasm: HashMap<SocketAddr, Reassembler> = HashMap::new();
    let mut decs: HashMap<SocketAddr, (IntraDecoder, Option<H264Dec>)> = HashMap::new();
    let mut buf = vec![0u8; 65_536];
    let mut last_stat = now_ms();
    while !inner.stop.load(Ordering::SeqCst) {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                // 上限只对**新来的源**生效：已在服务的源继续用自己那份状态，
                // 否则一次洪泛会把正在投屏的那台设备也一起清掉。
                if !reasm.contains_key(&src) && reasm.len() >= MAX_PEERS {
                    log::warn!("host: 媒体源已达上限 {}，清空重建", MAX_PEERS);
                    reasm.clear();
                    decs.clear();
                }
                let r = reasm
                    .entry(src)
                    .or_insert_with(|| Reassembler::new(MAX_FRAME_BYTES))
                    .push(&buf[..n]);
                let frame = match r {
                    Some(f) => f,
                    None => continue,
                };
                let (intra, h264) = decs
                    .entry(src)
                    .or_insert_with(|| (IntraDecoder::new(), H264Dec::new().ok()));
                let decoded = if frame.intra {
                    intra.decode(&frame.data, frame.ts_ms as u64).map(Some)
                } else {
                    match h264.as_mut() {
                        Some(d) => d.decode(&frame.data),
                        None => Err(CastError::Unsupported("H.264 解码器不可用".into())),
                    }
                };
                match decoded {
                    Ok(Some(f)) => {
                        inner.bus.emit(CastEvent::Frame(DecodedFrame {
                            width: f.width,
                            height: f.height,
                            pixels: f.pixels,
                            ts_ms: frame.ts_ms as u64,
                            keyframe: frame.keyframe,
                        }));
                    }
                    Ok(None) => {}
                    Err(e) => {
                        log::warn!("host: 解码失败 {} -> 请求关键帧", e);
                        request_keyframe_from(&inner, src.ip());
                        inner.bus.emit(CastEvent::Error(e.to_string()));
                    }
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => log::warn!("host: 媒体收包失败 {}", e),
        }
        let now = now_ms();
        if now.saturating_sub(last_stat) >= 1_000 {
            last_stat = now;
            // 每秒下发一次关键帧请求检查：缓冲区积压过多说明网络抖动。
            for (src, r) in reasm.iter() {
                if r.pending() > 4 {
                    log::warn!("host: {} 重组积压 {} 帧，请求关键帧", src, r.pending());
                    request_keyframe_from(&inner, src.ip());
                }
            }
            reasm.retain(|_, r| !(r.lost() > 0 && r.pending() == 0));
        }
    }
}

/// 给某个设备回一句 `REMOTE_INPUT_REPLY`。
///
/// 这条消息之前在协议里有常量、却**从来没人发过**（对端发完反向控制只能靠猜）。
/// 现在接受与拒绝都回一句，对端能区分「生效了」和「被关了」。
///
/// 按 `dev_id` 找会话而不是按源 IP：`handle_incoming` 手上只有 `dev_id`，
/// 而且它比 IP 准——同一台机器换 IP 也还是同一个设备。
fn reply_remote(inner: &Arc<HostInner>, dev_id: &str, accepted: bool, reason: &str) {
    let Ok(r) = MessageBase::of(
        msg::REMOTE_INPUT_REPLY,
        &serde_json::json!({"accepted": accepted, "reason": reason}),
    ) else {
        return;
    };
    if let Some(sess) = inner.sessions.read().get(dev_id) {
        let _ = sess.out.send(r);
    }
}

fn request_keyframe_from(inner: &Arc<HostInner>, ip: IpAddr) {
    let sessions = inner.sessions.read();
    for sess in sessions.values() {
        if sess.device.addr == ip {
            if let Ok(m) = MessageBase::of(
                msg::REQUEST_KEYFRAME,
                &serde_json::json!({"reason": "loss"}),
            ) {
                let _ = sess.out.send(m);
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_generation_and_hash() {
        let p = gen_pin();
        assert_eq!(p.len(), 6);
        assert!(p.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(pin_hash(&p).len(), 64);
    }

    #[test]
    fn check_pin_ok_bad_empty() {
        let h = pin_hash("123456");
        assert!(check_pin(true, &h, "123456").is_ok());
        assert!(matches!(
            check_pin(true, &h, "654321"),
            Err(CastError::Pin(_))
        ));
        assert!(matches!(check_pin(true, &h, ""), Err(CastError::Pin(_))));
        assert!(matches!(check_pin(true, &h, "   "), Err(CastError::Pin(_))));
        // 不要求配对码时忽略内容
        assert!(check_pin(false, "", "").is_ok());
        assert!(check_pin(false, &h, "whatever").is_ok());
    }

    #[test]
    fn pin_trim_is_applied() {
        let h = pin_hash("123456");
        assert!(check_pin(true, &h, " 123456 ").is_ok());
    }

    #[test]
    fn remote_input_defaults_on_and_can_be_toggled_at_runtime() {
        assert!(
            HostConfig::default().allow_remote_input,
            "默认应允许反向控制（与桥接层的默认值一致）"
        );
        let cfg = HostConfig {
            name: "test-ri".into(),
            port: 0,
            media_port: 0,
            discovery_port: 0,
            ..Default::default()
        };
        let Ok(mut h) = CastHost::start(cfg) else {
            eprintln!("起不来（端口/环境限制），跳过");
            return;
        };
        assert!(h.allow_remote_input(), "启动后应是开着的");
        // 运行中关掉——这个开关以前只活在 app 快照里，cast 侧根本读不到
        h.set_allow_remote_input(false);
        assert!(!h.allow_remote_input(), "关掉之后 cast 侧要能读到");
        h.set_allow_remote_input(true);
        assert!(h.allow_remote_input());
        h.stop();
    }

    #[test]
    fn host_config_defaults() {
        let c = HostConfig::default();
        assert_eq!(c.port, DEFAULT_SIGNAL_PORT);
        assert_eq!(c.media_port, DEFAULT_MEDIA_PORT);
        assert_eq!(c.discovery_port, DEFAULT_DISCOVERY_PORT);
        assert!(c.need_pin);
        assert!(c.caps.video_h264);
        assert!(!c.name.is_empty());
    }

    #[test]
    fn host_start_on_ephemeral_port_then_stop() {
        let cfg = HostConfig {
            name: "test-host".into(),
            port: 0,
            media_port: 0,
            discovery_port: 0,
            need_pin: true,
            ..Default::default()
        };
        let mut h = match CastHost::start(cfg) {
            Ok(h) => h,
            Err(e) => {
                println!("host 启动失败（环境限制）：{e}");
                return;
            }
        };
        assert_ne!(h.port, 0);
        assert_eq!(h.pin().len(), 6);
        assert!(h.devices().is_empty());
        assert!(h.session_stats().is_empty());
        h.set_quality(rustynote_foundation::QualityPreset::Medium.profile());
        h.disconnect("nobody");
        h.stop();
    }
}
