//! 设备发现：UDP 组播 + 广播双通道，完全离线。
//!
//! 教师端（Host）周期广播 `ANNOUNCE`，被投屏端（Client）周期广播 `DISCOVER`；
//! Host 收到 `DISCOVER` 立即单播回 `ANNOUNCE`，因此组播被禁用的热点环境也能靠广播兜住。

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use parking_lot::RwLock;
use rustynote_foundation::{action, Capabilities, DiscoverPacket, DEFAULT_DISCOVERY_PORT};

use crate::capture::now_ms;
use crate::device::{DevChange, DeviceInfo, DeviceTable};
use crate::err::CastError;
use crate::event::{CastEvent, EventBus};
use crate::net;

/// 广播周期（毫秒）。
pub const INTERVAL_MS: u64 = 900;
/// 套接字读超时，决定线程退出粒度。
pub const POLL_MS: u64 = 60;
/// TTL 清理周期。
pub const EXPIRE_MS: u64 = 500;

/// 发现服务上下文。
pub struct DiscoveryCtx {
    /// 共享设备表。
    pub table: Arc<RwLock<DeviceTable>>,
    /// 事件总线。
    pub bus: Arc<EventBus>,
    /// 本机设备 ID，用于过滤自己发出的包。
    pub me: String,
    /// 广播周期。
    pub interval_ms: u64,
    /// 本机公告内容；`Some` 表示本机是被投屏端（Host）。
    pub announce: Option<Arc<RwLock<Option<DiscoverPacket>>>>,
    /// 作为 Client 时随发现请求一起广播的自身能力。
    pub client_caps: Capabilities,
    /// 作为 Client 时的显示名。
    pub client_name: String,
}

/// 发现服务。持有收发线程，`stop` 后线程退出。
pub struct Discovery {
    sock: Arc<UdpSocket>,
    stop: Arc<AtomicBool>,
    th: Option<JoinHandle<()>>,
    port: u16,
}

impl Discovery {
    /// 绑定发现端口并启动收发线程。
    pub fn start(port: u16, ctx: DiscoveryCtx) -> Result<Self, CastError> {
        let sock = net::open_multicast_socket(port)?;
        sock.set_nonblocking(false)?;
        sock.set_read_timeout(Some(Duration::from_millis(POLL_MS)))?;
        let sock = Arc::new(sock);
        let stop = Arc::new(AtomicBool::new(false));
        let th = {
            let sock = sock.clone();
            let stop = stop.clone();
            std::thread::Builder::new()
                .name("cast-disc".into())
                .spawn(move || run(sock, stop, ctx))
                .map_err(CastError::Io)?
        };
        Ok(Self {
            sock,
            stop,
            th: Some(th),
            port,
        })
    }

    /// 本机绑定的发现端口。
    pub fn port(&self) -> u16 {
        self.sock
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(self.port)
    }

    /// 立即广播一次公告（Host 用）。
    pub fn announce_now(&self, p: &DiscoverPacket) {
        send_packet(&self.sock, p, &targets(self.port()));
    }

    /// 立即发一次发现请求（Client 用）。
    pub fn request_now(&self, me: &ClientId) {
        let p = request_packet(me);
        send_packet(&self.sock, &p, &targets(self.port()));
    }

    /// 停止线程。
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.th.take() {
            if t.join().is_err() {
                log::warn!("disc: 发现线程 panic");
            }
        }
    }
}

/// 发现请求方的标识。
pub struct ClientId {
    pub device: String,
    pub name: String,
    pub caps: Capabilities,
    pub protocol: u32,
    pub version: String,
}

/// 构造 Client 侧发现请求包。
pub fn request_packet(c: &ClientId) -> DiscoverPacket {
    DiscoverPacket {
        action: action::DISCOVER.to_string(),
        device: c.device.clone(),
        name: c.name.clone(),
        port: 0,
        media_port: 0,
        protocol: c.protocol,
        version: c.version.clone(),
        caps: c.caps,
        need_pin: false,
        busy: false,
        network: String::new(),
    }
}

/// 构造 Host 侧公告包。
#[allow(clippy::too_many_arguments)]
pub fn announce_packet(
    device: &str,
    name: &str,
    port: u16,
    media_port: u16,
    caps: Capabilities,
    need_pin: bool,
    busy: bool,
    network: &str,
) -> DiscoverPacket {
    DiscoverPacket {
        action: action::ANNOUNCE.to_string(),
        device: device.to_string(),
        name: name.to_string(),
        port,
        media_port,
        protocol: rustynote_foundation::PROTOCOL_VERSION,
        version: crate::VERSION.to_string(),
        caps,
        need_pin,
        busy,
        network: network.to_string(),
    }
}

/// 发送目标集合：组播 + 受限广播 + 各接口子网广播。
pub fn targets(port: u16) -> Vec<SocketAddr> {
    let mut v = vec![
        SocketAddr::new(IpAddr::V4(net::group_v4()), port),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port),
    ];
    if let Ok(list) = if_addrs::get_if_addrs() {
        for i in list {
            if let if_addrs::IfAddr::V4(v4) = &i.addr {
                if let Some(b) = v4.broadcast {
                    if !v4.ip.is_loopback() {
                        v.push(SocketAddr::new(IpAddr::V4(b), port));
                    }
                }
            }
        }
    }
    v.sort_by_key(|a| a.to_string());
    v.dedup();
    v
}

fn send_packet(sock: &UdpSocket, p: &DiscoverPacket, addrs: &[SocketAddr]) {
    let data = match serde_json::to_vec(p) {
        Ok(d) => d,
        Err(e) => {
            log::warn!("disc: 序列化发现包失败 {}", e);
            return;
        }
    };
    for a in addrs {
        if let Err(e) = sock.send_to(&data, a) {
            log::warn!("disc: 发送到 {} 失败 {}", a, e);
        }
    }
}

fn local_port(sock: &UdpSocket) -> u16 {
    sock.local_addr()
        .map(|a| a.port())
        .unwrap_or(DEFAULT_DISCOVERY_PORT)
}

fn run(sock: Arc<UdpSocket>, stop: Arc<AtomicBool>, ctx: DiscoveryCtx) {
    let mut buf = [0u8; 4096];
    let mut last_ann = 0u64;
    let mut last_exp = 0u64;
    while !stop.load(Ordering::SeqCst) {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => handle_packet(&buf[..n], src, &ctx, &sock),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => log::warn!("disc: 收包失败 {}", e),
        }
        let now = now_ms();
        if now.saturating_sub(last_ann) >= ctx.interval_ms {
            last_ann = now;
            let port = local_port(&sock);
            match ctx.announce.as_ref().and_then(|a| a.read().clone()) {
                Some(p) => send_packet(&sock, &p, &targets(port)),
                None => {
                    let id = ClientId {
                        device: ctx.me.clone(),
                        name: ctx.client_name.clone(),
                        caps: ctx.client_caps,
                        protocol: rustynote_foundation::PROTOCOL_VERSION,
                        version: crate::VERSION.to_string(),
                    };
                    send_packet(&sock, &request_packet(&id), &targets(port));
                }
            }
        }
        if now.saturating_sub(last_exp) >= EXPIRE_MS {
            last_exp = now;
            let dead = {
                let mut t = ctx.table.write();
                t.expire(now)
            };
            for id in dead {
                log::info!("disc: 设备离线 {}", id);
                ctx.bus.emit(CastEvent::DeviceLost(id));
            }
        }
    }
}

/// 处理一个收到的发现包。
pub fn handle_packet(data: &[u8], src: SocketAddr, ctx: &DiscoveryCtx, sock: &UdpSocket) {
    let p: DiscoverPacket = match serde_json::from_slice(data) {
        Ok(p) => p,
        Err(e) => {
            log::warn!("disc: 解析发现包失败 {}", e);
            return;
        }
    };
    if p.device == ctx.me {
        return;
    }
    if p.action == action::DISCOVER {
        // 对方在找接收端：本机若是 Host 就立刻单播应答。
        if let Some(ann) = ctx.announce.as_ref().and_then(|a| a.read().clone()) {
            send_packet(sock, &ann, &[SocketAddr::new(src.ip(), src.port())]);
        }
        return;
    }
    absorb(&ctx.table, &ctx.bus, &p, src.ip(), now_ms());
}

/// 把公告包写入设备表并按需产生事件。
pub fn absorb(
    table: &RwLock<DeviceTable>,
    bus: &EventBus,
    p: &DiscoverPacket,
    addr: IpAddr,
    now: u64,
) -> Option<DeviceInfo> {
    let d = DeviceInfo::from_packet(p, addr, now);
    let change = {
        let mut t = table.write();
        t.upsert(d.clone())
    };
    match change {
        DevChange::New => {
            log::info!("disc: 发现设备 {} ({})", d.name, d.addr);
            bus.emit(CastEvent::DeviceFound(d.clone()));
            Some(d)
        }
        DevChange::Changed => {
            bus.emit(CastEvent::DeviceUpdated(d.clone()));
            Some(d)
        }
        DevChange::Same => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(me: &str) -> (DiscoveryCtx, Arc<EventBus>, Arc<RwLock<DeviceTable>>) {
        let bus = Arc::new(EventBus::new());
        let table = Arc::new(RwLock::new(DeviceTable::new()));
        (
            DiscoveryCtx {
                table: table.clone(),
                bus: bus.clone(),
                me: me.to_string(),
                interval_ms: INTERVAL_MS,
                announce: None,
                client_caps: Capabilities::lan_default(),
                client_name: "TestClient".into(),
            },
            bus,
            table,
        )
    }

    #[test]
    fn targets_include_group_and_broadcast() {
        let t = targets(47112);
        let s: Vec<String> = t.iter().map(|a| a.to_string()).collect();
        assert!(s.iter().any(|x| x.starts_with("239.255.71.10:")), "{s:?}");
        assert!(s.iter().any(|x| x.starts_with("255.255.255.255:")), "{s:?}");
        let mut u = s.clone();
        u.sort();
        u.dedup();
        assert_eq!(u.len(), s.len());
    }

    #[test]
    fn absorb_found_then_updated() {
        let (_c, bus, table) = ctx("me");
        let rx = bus.subscribe();
        let p = announce_packet(
            "other",
            "PC-B",
            47110,
            47111,
            Capabilities::lan_default(),
            true,
            false,
            "Lab",
        );
        let d = absorb(&table, &bus, &p, "10.0.0.5".parse().unwrap(), 1000).expect("新设备应返回");
        assert_eq!(d.name, "PC-B");
        assert_eq!(d.addr.to_string(), "10.0.0.5");
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(200)).unwrap(),
            CastEvent::DeviceFound(_)
        ));
        // 内容不变 -> 无事件
        assert!(absorb(&table, &bus, &p, "10.0.0.5".parse().unwrap(), 1200).is_none());
        assert!(rx.try_recv().is_err());
        // 时间戳应被刷新
        assert_eq!(table.read().get("other").unwrap().last_seen_ms, 1200);
        // busy 变化 -> 更新事件
        let mut p2 = p.clone();
        p2.busy = true;
        assert!(absorb(&table, &bus, &p2, "10.0.0.5".parse().unwrap(), 1400).is_some());
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(200)).unwrap(),
            CastEvent::DeviceUpdated(_)
        ));
    }

    #[test]
    fn request_packet_shape() {
        let id = ClientId {
            device: "c1".into(),
            name: "Phone".into(),
            caps: Capabilities::lan_default(),
            protocol: 1,
            version: "0.1.0".into(),
        };
        let p = request_packet(&id);
        assert_eq!(p.action, action::DISCOVER);
        assert_eq!(p.device, "c1");
        let s = serde_json::to_string(&p).unwrap();
        assert!(s.contains("RustyNote_Discover"));
    }

    #[test]
    fn announce_packet_roundtrip() {
        let p = announce_packet(
            "d1",
            "Teacher",
            47110,
            47111,
            Capabilities::lan_default(),
            true,
            false,
            "SSID",
        );
        let s = serde_json::to_string(&p).unwrap();
        let back: DiscoverPacket = serde_json::from_str(&s).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.protocol, rustynote_foundation::PROTOCOL_VERSION);
    }

    #[test]
    fn own_packet_ignored() {
        let (c, bus, table) = ctx("self-id");
        let rx = bus.subscribe();
        let p = announce_packet(
            "self-id",
            "Me",
            1,
            2,
            Capabilities::lan_default(),
            false,
            false,
            "",
        );
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let data = serde_json::to_vec(&p).unwrap();
        handle_packet(&data, "127.0.0.1:1".parse().unwrap(), &c, &sock);
        assert_eq!(table.read().len(), 0);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn garbage_packet_is_ignored() {
        let (c, _bus, table) = ctx("me");
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        handle_packet(b"{not json", "127.0.0.1:1".parse().unwrap(), &c, &sock);
        handle_packet(b"", "127.0.0.1:1".parse().unwrap(), &c, &sock);
        assert_eq!(table.read().len(), 0);
    }

    #[test]
    fn discovery_thread_answers_discover() {
        let bus = Arc::new(EventBus::new());
        let table = Arc::new(RwLock::new(DeviceTable::new()));
        let ann = Arc::new(RwLock::new(Some(announce_packet(
            "host-t",
            "Teacher",
            47110,
            47111,
            Capabilities::lan_default(),
            false,
            false,
            "Lab",
        ))));
        let ctx = DiscoveryCtx {
            table,
            bus,
            me: "host-t".into(),
            // 拉长周期：本测试只验证收包应答路径，不受周期广播干扰。
            interval_ms: 100_000,
            announce: Some(ann),
            client_caps: Capabilities::lan_default(),
            client_name: "c".into(),
        };
        let mut d = match Discovery::start(0, ctx) {
            Ok(d) => d,
            Err(e) => {
                println!("发现服务启动失败（环境限制，跳过）：{e}");
                return;
            }
        };
        let port = d.port();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let id = ClientId {
            device: "cli".into(),
            name: "Phone".into(),
            caps: Capabilities::lan_default(),
            protocol: rustynote_foundation::PROTOCOL_VERSION,
            version: "0.1".into(),
        };
        let req = serde_json::to_vec(&request_packet(&id)).unwrap();
        let mut got: Option<DiscoverPacket> = None;
        for _ in 0..8 {
            sock.send_to(&req, ("127.0.0.1", port)).unwrap();
            let mut buf = [0u8; 2048];
            if let Ok((n, _)) = sock.recv_from(&mut buf) {
                if let Ok(p) = serde_json::from_slice::<DiscoverPacket>(&buf[..n]) {
                    got = Some(p);
                    break;
                }
            }
        }
        let p = got.expect("运行中的发现服务应单播应答 DISCOVER");
        assert_eq!(p.device, "host-t");
        assert_eq!(p.action, action::ANNOUNCE);
        d.stop();
    }

    #[test]
    fn discovery_thread_absorbs_announce() {
        let bus = Arc::new(EventBus::new());
        let rx = bus.subscribe();
        let table = Arc::new(RwLock::new(DeviceTable::new()));
        let ctx = DiscoveryCtx {
            table: table.clone(),
            bus,
            me: "me-1".into(),
            interval_ms: 100_000,
            announce: None,
            client_caps: Capabilities::lan_default(),
            client_name: "c".into(),
        };
        let mut d = match Discovery::start(0, ctx) {
            Ok(d) => d,
            Err(e) => {
                println!("发现服务启动失败（环境限制，跳过）：{e}");
                return;
            }
        };
        let port = d.port();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let ann = announce_packet(
            "peer-1",
            "PC-B",
            47110,
            47111,
            Capabilities::lan_default(),
            true,
            false,
            "Lab",
        );
        let data = serde_json::to_vec(&ann).unwrap();
        let mut found = false;
        for _ in 0..8 {
            sock.send_to(&data, ("127.0.0.1", port)).unwrap();
            if let Ok(CastEvent::DeviceFound(d)) = rx.recv_timeout(Duration::from_millis(300)) {
                assert_eq!(d.name, "PC-B");
                found = true;
                break;
            }
        }
        assert!(found, "应把公告包写入设备表并上报 DeviceFound");
        assert_eq!(table.read().get("peer-1").map(|x| x.port), Some(47110));
        d.stop();
    }

    #[test]
    fn discover_packet_with_host_announce_replies() {
        let bus = Arc::new(EventBus::new());
        let table = Arc::new(RwLock::new(DeviceTable::new()));
        let ann = Arc::new(RwLock::new(Some(announce_packet(
            "host-1",
            "Teacher",
            47110,
            47111,
            Capabilities::lan_default(),
            false,
            false,
            "Lab",
        ))));
        // host 侧套接字：收到 DISCOVER 时应单播回 ANNOUNCE
        let host_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        host_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let host_port = host_sock.local_addr().unwrap().port();
        let ctx = DiscoveryCtx {
            table,
            bus,
            me: "host-1".into(),
            interval_ms: INTERVAL_MS,
            announce: Some(ann),
            client_caps: Capabilities::lan_default(),
            client_name: "C".into(),
        };
        let client_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        client_sock
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let id = ClientId {
            device: "client-9".into(),
            name: "Phone".into(),
            caps: Capabilities::lan_default(),
            protocol: rustynote_foundation::PROTOCOL_VERSION,
            version: "0.1.0".into(),
        };
        let req = serde_json::to_vec(&request_packet(&id)).unwrap();
        let src = client_sock.local_addr().unwrap();
        handle_packet(&req, src, &ctx, &host_sock);

        let mut buf = [0u8; 2048];
        let (_n, from) = client_sock.recv_from(&mut buf).expect("应收到单播应答");
        assert_eq!(from.port(), host_port);
        let back: DiscoverPacket = serde_json::from_slice(&buf[.._n]).unwrap();
        assert_eq!(back.device, "host-1");
        assert_eq!(back.action, action::ANNOUNCE);
    }
}
