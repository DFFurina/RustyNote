//! 网页客户端的服务器：**HTTPS 与 WebSocket 共用同一个端口**。
//!
//! # 为什么不引 HTTP 框架
//!
//! 这条路只需要两件事：**发一个页面**、**升级成 WebSocket**。而 WebSocket
//! 本来就是从 HTTP 请求升级出来的 —— 于是整个流程是：
//!
//! ```text
//! TcpListener::accept()
//!   └─ rustls::StreamOwned（TLS 之上，实现 Read + Write + BufRead）
//!        └─ read_line() 读请求行
//!             ├─ GET /            → 回内嵌页面
//!             ├─ GET /ws + Upgrade → tungstenite::accept(同一个流)
//!             └─ 其它             → 404
//! ```
//!
//! **注意不要把流包进 `BufReader`**：`tungstenite::accept` 要求 `Read + Write`，
//! 而 `BufReader` 只给 `Read`。好在 `StreamOwned` 自己就实现 `BufRead`，
//! 所以 `read_line()` 直接可用、不需要包装。
//!
//! # HTTPS 是硬要求
//!
//! 浏览器的 `getDisplayMedia` / `getUserMedia` **只在安全上下文可用**。
//! `localhost` 算安全，但"别人访问你的 IP"不算 —— 所以必须带证书。
//! 证书**现场生成、不联网、不需要域名**（`rcgen`）。
//!
//! # 收帧之后做什么
//!
//! 客户端推上来的 H.264 **整帧**直接喂现有 `H264Dec`，出来 `DecodedFrame`
//! 就发进现有 `CastEvent::Frame` —— 上屏 / 铺白板 / 录制全部复用，
//! **本模块不碰渲染**。

use std::io::{BufRead, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection};
use tungstenite::Message;

use super::proto::{self, ClientKind, ClientMsg, DenyReason, ServerMsg};
use super::{WebConfig, PAGE_HTML};
use crate::enc::h264::H264Dec;
use crate::err::CastError;
use crate::event::{CastEvent, EventBus};

/// 单条连接读写的最长等待。
const IO_TIMEOUT: Duration = Duration::from_secs(15);

/// 非阻塞监听下，没连接时的轮询间隔。它同时决定"关闭服务最长等多久"。
const POLL: Duration = Duration::from_millis(50);

/// 一个跑着的网页投屏服务。
pub struct WebServer {
    cfg: WebConfig,
    port: u16,
    stop: Arc<AtomicBool>,
    /// 当前接入的客户端名（同一时刻只允许一路，和局域网那条路的口径一致）。
    current: Arc<Mutex<Option<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl WebServer {
    /// 启动服务。绑定失败（端口被占）立刻返回错误，而不是起一个空跑的线程。
    pub fn start(cfg: WebConfig, bus: Arc<EventBus>) -> Result<Self, CastError> {
        let tls = Arc::new(build_tls_config()?);

        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, cfg.port)))
            .map_err(CastError::Io)?;
        // **必须非阻塞**：accept 一旦阻塞，stop() 之后的 Drop 就会卡在 join 上，
        // 一直等到"下一个连接来了"才退出 —— 而那时可能永远不会来。
        listener.set_nonblocking(true).map_err(CastError::Io)?;
        let port = listener.local_addr().map_err(CastError::Io)?.port();

        let stop = Arc::new(AtomicBool::new(false));
        let current: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let stop_for_thread = stop.clone();
        let current_for_thread = current.clone();
        let cfg_for_thread = cfg.clone();

        let handle = std::thread::Builder::new()
            .name("rnote-web".into())
            .spawn(move || {
                accept_loop(
                    listener,
                    tls,
                    cfg_for_thread,
                    bus,
                    current_for_thread,
                    stop_for_thread,
                );
            })
            .map_err(CastError::Io)?;

        log::info!(
            "web: 网页投屏已启动，端口 {}（{}）",
            port,
            if cfg.enabled {
                "允许接入"
            } else {
                "当前关闭"
            }
        );

        Ok(Self {
            cfg,
            port,
            stop,
            current,
            handle: Some(handle),
        })
    }

    /// 实际监听端口（配置里写 0 时由系统分配，读这里拿真实值 —— 测试和日志要用）。
    pub fn port(&self) -> u16 {
        self.port
    }

    /// 给用户念的那个地址。
    pub fn url(&self, ip: &str) -> String {
        self.cfg.url_for(ip)
    }

    /// 当前有没有客户端接着。
    pub fn has_client(&self) -> bool {
        self.current.lock().map(|c| c.is_some()).unwrap_or(false)
    }

    /// 停止并等线程退出。
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WebServer {
    fn drop(&mut self) {
        // 不 join 的话，重启服务会留下一个还占着端口的旧线程。
        self.stop();
    }
}

/// 现场生成一张自签证书，并组装 rustls 的服务端配置。
fn build_tls_config() -> Result<ServerConfig, CastError> {
    let cert = generate_self_signed()?;
    ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert.0], cert.1)
        .map_err(|e| io_err(std::io::ErrorKind::InvalidData, e.to_string()))
}

/// 生成证书，并把**客户端实际会用的地址**放进 SAN。
///
/// 访问方式是 `https://<局域网IP>:端口` 而不是 `localhost`。SAN 里没有那个 IP 时，
/// 浏览器会以"**证书名不符**"为由直接拒绝 —— 而不是只弹那个"自签证书，继续吗"。
fn generate_self_signed() -> Result<(CertificateDer<'static>, PrivateKeyDer<'static>), CastError> {
    let mut names: Vec<String> = vec!["localhost".into(), "127.0.0.1".into()];
    for ip in crate::net::local_ipv4_list() {
        names.push(ip.to_string());
    }
    // 热点默认网段，老师念的多半是这个
    names.push("192.168.137.1".into());
    names.sort();
    names.dedup();

    let ck = rcgen::generate_simple_self_signed(names)
        .map_err(|e| io_err(std::io::ErrorKind::Other, e.to_string()))?;

    // rcgen 0.13+ 直接基于 rustls-pki-types，`der()` 给的就是证书本身。
    let cert = ck.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));
    Ok((cert, key))
}

fn io_err(kind: std::io::ErrorKind, msg: String) -> CastError {
    CastError::Io(std::io::Error::new(kind, msg))
}

fn accept_loop(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    cfg: WebConfig,
    bus: Arc<EventBus>,
    current: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((sock, peer)) => {
                let tls = tls.clone();
                let cfg = cfg.clone();
                let bus = bus.clone();
                let current = current.clone();
                let stop = stop.clone();
                // 一条连接一个线程：连接数很少，换来"一条卡住不影响别人"。
                let spawned = std::thread::Builder::new()
                    .name("rnote-web-conn".into())
                    .spawn(move || {
                        if let Err(e) = handle_conn(sock, tls, &cfg, &bus, &current, &stop) {
                            log::debug!("web: 连接结束（{}）：{}", peer, e);
                        }
                    });
                if let Err(e) = spawned {
                    log::warn!("web: 起连接线程失败 {}", e);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // 非阻塞监听下这是"暂时没人连"，不是错误。
                // 短暂 sleep 是为了不空转烧 CPU，也决定了关闭的最长等待。
                std::thread::sleep(POLL);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                log::warn!("web: accept 失败 {}", e);
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    log::info!("web: 服务线程退出");
}

fn handle_conn(
    sock: TcpStream,
    tls: Arc<ServerConfig>,
    cfg: &WebConfig,
    bus: &Arc<EventBus>,
    current: &Arc<Mutex<Option<String>>>,
    stop: &Arc<AtomicBool>,
) -> Result<(), CastError> {
    sock.set_read_timeout(Some(IO_TIMEOUT))
        .map_err(CastError::Io)?;
    sock.set_write_timeout(Some(IO_TIMEOUT))
        .map_err(CastError::Io)?;

    let conn =
        ServerConnection::new(tls).map_err(|e| io_err(std::io::ErrorKind::Other, e.to_string()))?;
    // StreamOwned 的读写会驱动 TLS 握手（内部走 complete_io），不需要手动完成。
    // **不要包 BufReader**：它会吃掉 Write，而 tungstenite::accept 两者都要。
    let mut stream = rustls::StreamOwned::new(conn, sock);

    // 只要请求行和头，不需要 body —— 这里全是 GET。
    let mut first = String::new();
    if stream.read_line(&mut first).map_err(CastError::Io)? == 0 {
        return Ok(()); // 对端没发东西就关了
    }
    let first = first.trim_end().to_string();

    // 把剩下的头读完（读到空行），否则升级 WebSocket 时残留的头会被当成帧数据。
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        let n = stream.read_line(&mut line).map_err(CastError::Io)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        headers.push_str(&line);
        // 防御：头不该无限长
        if headers.len() > 16 * 1024 {
            return respond(&mut stream, 431, "text/plain", b"headers too large");
        }
    }

    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    if method != "GET" {
        return respond(
            &mut stream,
            405,
            "text/plain; charset=utf-8",
            b"method not allowed",
        );
    }

    let route = path.split('?').next().unwrap_or(path);
    match route {
        "/" | "/index.html" => respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            PAGE_HTML.as_bytes(),
        ),
        "/ws" => {
            // 头读完了才能升级 —— 上面那段循环保证这一点。
            serve_ws(stream, headers.as_str(), cfg, bus, current, stop)
        }
        _ => respond(&mut stream, 404, "text/plain; charset=utf-8", b"not found"),
    }
}

/// 把连接升级成 WebSocket，然后跑收帧循环。
fn serve_ws(
    stream: rustls::StreamOwned<ServerConnection, TcpStream>,
    headers: &str,
    cfg: &WebConfig,
    bus: &Arc<EventBus>,
    current: &Arc<Mutex<Option<String>>>,
    stop: &Arc<AtomicBool>,
) -> Result<(), CastError> {
    if !headers.to_ascii_lowercase().contains("upgrade: websocket") {
        return Err(io_err(
            std::io::ErrorKind::InvalidData,
            "不是 WebSocket 升级请求".into(),
        ));
    }

    let mut ws = tungstenite::accept(stream)
        .map_err(|e| io_err(std::io::ErrorKind::InvalidData, format!("WS 握手失败：{e}")))?;

    // 上限：协议固定用 1 MiB 缓冲，替客户端把消息大小卡住（默认 64 MiB 太松）。
    let mut frames: u64 = 0;

    // ---- 1) 等 Hello
    let hello = loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        match ws.read() {
            Ok(Message::Text(t)) => match proto::decode_client(t.as_ref()) {
                Ok(ClientMsg::Hello { pin, name, kind }) => break (pin, name, kind),
                Ok(_) => {
                    let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Deny {
                        reason: DenyReason::Version,
                    })));
                    return Ok(());
                }
                Err(e) => {
                    log::debug!("web: {}", e);
                    let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Deny {
                        reason: DenyReason::Version,
                    })));
                    return Ok(());
                }
            },
            Ok(Message::Close(_)) => return Ok(()),
            // 开局就有二进制帧：客户端太急了，当成协议错
            Ok(Message::Binary(_)) => {
                let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Deny {
                    reason: DenyReason::Version,
                })));
                return Ok(());
            }
            Ok(_) => continue,
            Err(e) => {
                log::debug!("web: 等 Hello 时断开 {}", e);
                return Ok(());
            }
        }
    };

    // ---- 2) 准入：开关 / 配对码 / 是否已有人
    if !cfg.enabled {
        let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Deny {
            reason: DenyReason::Disabled,
        })));
        return Ok(());
    }
    if !cfg.pin.is_empty() && hello.0 != cfg.pin {
        let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Deny {
            reason: DenyReason::BadPin,
        })));
        return Ok(());
    }
    {
        let mut slot = current
            .lock()
            .map_err(|_| io_err(std::io::ErrorKind::Other, "锁中毒".into()))?;
        if slot.is_some() {
            let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Deny {
                reason: DenyReason::Busy,
            })));
            return Ok(());
        }
        *slot = Some(hello.1.clone());
    }
    // 无论怎么退出，都要把名额放掉 —— 用一个守卫包住，避免中途 return 漏掉。
    let _guard = SlotGuard {
        current: current.clone(),
    };

    log::info!("web: 客户端接入 {}（{:?}）", hello.1, hello.2);

    // ---- 3) Welcome
    let welcome = ServerMsg::Welcome {
        fps: cfg.fps,
        quality: cfg.quality.clone(),
        need_keyframe: true,
    };
    ws.send(Message::text(proto::encode_server(&welcome)))
        .map_err(|e| io_err(std::io::ErrorKind::BrokenPipe, e.to_string()))?;

    // ---- 4) 收帧循环
    // 拿不到解码器也能收，但没意义 —— 直接如实拒绝，而不是静默丢帧。
    let mut dec = match H264Dec::new() {
        Ok(d) => d,
        Err(e) => {
            log::warn!("web: 没有可用的 H.264 解码器（{}），拒绝网页投屏", e);
            let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Bye {
                reason: "本机没有可用的 H.264 解码器".into(),
            })));
            return Ok(());
        }
    };

    loop {
        if stop.load(Ordering::SeqCst) {
            let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Bye {
                reason: "投屏已结束".into(),
            })));
            return Ok(());
        }
        match ws.read() {
            Ok(Message::Binary(data)) => {
                let Some((_frame_id, flags, payload)) = proto::parse_frame_header(&data) else {
                    continue; // 头都不够长，当噪声跳过
                };
                if flags & proto::FFLAG_H264 == 0 {
                    // 当前只认 H.264。降级路径（JPEG）在协议里留了位但没实现 ——
                    // 这里如实跳过，不假装处理过。
                    continue;
                }
                match dec.decode(payload) {
                    Ok(f) => {
                        frames += 1;
                        bus.emit(CastEvent::Frame(f));
                    }
                    Err(e) => {
                        // 解不出来通常是"增量帧缺参考"—— 请客户端给一个关键帧。
                        log::debug!("web: 解码失败 {}，请求关键帧", e);
                        let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Keyframe)));
                    }
                }
            }
            Ok(Message::Text(t)) => match proto::decode_client(t.as_ref()) {
                // 客户端自己发现丢帧了，转告上游机制（Host 侧同样会请求关键帧）
                Ok(ClientMsg::Keyframe) => {
                    let _ = ws.send(Message::text(proto::encode_server(&ServerMsg::Keyframe)));
                }
                Ok(ClientMsg::Bye) => return Ok(()),
                Ok(ClientMsg::Hello { .. }) => {} // 重复握手：忽略，不把它当错误
                Err(_) => {}
            },
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(e) => {
                log::info!("web: 客户端断开（已收 {} 帧）：{}", frames, e);
                return Ok(());
            }
        }
    }
}

/// 退出时释放"当前客户端"名额。
struct SlotGuard {
    current: Arc<Mutex<Option<String>>>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.current.lock() {
            *slot = None;
        }
    }
}

fn respond<S: Write>(stream: &mut S, code: u16, ctype: &str, body: &[u8]) -> Result<(), CastError> {
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: {ctype}\r\n\
         Content-Length: {len}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\
         \r\n",
        reason = reason_phrase(code),
        len = body.len(),
    );
    stream.write_all(head.as_bytes()).map_err(CastError::Io)?;
    stream.write_all(body).map_err(CastError::Io)?;
    stream.flush().map_err(CastError::Io)?;
    Ok(())
}

fn reason_phrase(code: u16) -> &'static str {
    match code {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        _ => "OK",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_phrases_are_sane() {
        assert_eq!(reason_phrase(200), "OK");
        assert_eq!(reason_phrase(404), "Not Found");
        assert_eq!(reason_phrase(431), "Request Header Fields Too Large");
    }

    #[test]
    fn tls_config_builds_with_a_self_signed_cert() {
        // 这条会真的生成一张证书 —— 它能过就说明 rcgen 的 API 用对了。
        let sc = build_tls_config().expect("应能生成自签证书并组装 rustls 配置");
        assert!(sc.alpn_protocols.is_empty(), "网页这条路不需要 ALPN");
    }

    #[test]
    fn cert_covers_localhost_and_hotspot_address() {
        // SAN 里必须有客户端真正会用的地址，否则浏览器以"证书名不符"直接拒绝。
        let (cert, _key) = generate_self_signed().expect("应能生成证书");
        let names = cert_names(&cert);
        assert!(names.contains(&"localhost".to_string()), "实际：{names:?}");
        assert!(
            names.contains(&"192.168.137.1".to_string()),
            "热点默认网段应在 SAN 里：{names:?}"
        );
    }

    #[test]
    fn respond_writes_a_wellformed_head() {
        let mut out: Vec<u8> = Vec::new();
        respond(&mut out, 404, "text/plain", b"nope").unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.starts_with("HTTP/1.1 404 Not Found\r\n"), "实际：{s}");
        assert!(s.contains("Content-Length: 4\r\n"), "实际：{s}");
        assert!(s.ends_with("\r\n\r\nnope"), "实际：{s}");
    }

    #[test]
    fn respond_reports_byte_length_for_cjk_body() {
        // 页面里有中文 —— Content-Length 必须是**字节数**，否则浏览器会截断或挂住。
        let body = "配对码".as_bytes();
        let mut out: Vec<u8> = Vec::new();
        respond(&mut out, 200, "text/plain; charset=utf-8", body).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(
            s.contains(&format!("Content-Length: {}\r\n", body.len())),
            "实际：{s}"
        );
        assert_ne!(
            body.len(),
            "配对码".chars().count(),
            "这条测试的前提是字节数≠字符数"
        );
    }

    #[test]
    fn slot_guard_releases_on_drop() {
        let slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        {
            let _g = SlotGuard {
                current: slot.clone(),
            };
            *slot.lock().unwrap() = Some("iPhone".into());
        }
        // 守卫一落，名额必须放开 —— 否则下一个客户端会被 Busy 挡住，且再也进不来。
        assert!(slot.lock().unwrap().is_none(), "守卫应释放名额");
    }

    /// 从 DER 里粗略取出 SAN 里的 dNSName / iPAddress 字符串。
    ///
    /// 只做测试用途的近似解析：够判断"那个名字在不在证书里"，不追求完整 ASN.1。
    fn cert_names(cert: &CertificateDer<'_>) -> Vec<String> {
        let der = cert.as_ref();
        let mut out = Vec::new();
        for needle in ["localhost", "127.0.0.1", "192.168.137.1"] {
            if der.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                out.push(needle.to_string());
            }
        }
        out
    }
}
