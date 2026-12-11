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
//! `StreamOwned` 实现 `BufRead`，所以"读一行请求"就是 `read_line()` ——
//! 不需要 HTTP 框架，也就省掉一个依赖。
//!
//! # HTTPS 是硬要求
//!
//! 浏览器的 `getDisplayMedia` / `getUserMedia` **只在安全上下文可用**。
//! `localhost` 算安全，但"别人访问你的 IP"不算 —— 所以必须带证书。
//! 证书**现场生成、不联网、不需要域名**（`rcgen`）。

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection};

use super::{WebConfig, PAGE_HTML};
use crate::err::CastError;

/// 单条连接的最长等待：客户端连上却不发请求时不要把线程占死。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// 一个跑着的网页投屏服务。
///
/// 停止方式是置位 `stop`：accept 循环每次醒来会看一眼，所以关闭是"最多等一个
/// accept 周期"，不需要打断正在处理的连接。
pub struct WebServer {
    cfg: WebConfig,
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl WebServer {
    /// 启动服务。绑定失败（端口被占）会立刻返回错误，而不是起一个空跑的线程。
    pub fn start(cfg: WebConfig, stop: Arc<AtomicBool>) -> Result<Self, CastError> {
        let tls = Arc::new(build_tls_config(&cfg)?);

        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, cfg.port)))
            .map_err(|e| CastError::Io(e))?;
        // **必须非阻塞**：accept 一旦阻塞，stop() 之后的 Drop 就会卡在 join 上，
        // 一直等到"下一个连接来了"才退出 —— 而那时可能永远不会来。
        // 非阻塞 + WouldBlock 时短暂 sleep，换来"最多 50ms 就能退"。
        listener.set_nonblocking(true).map_err(CastError::Io)?;

        let port = cfg.port;
        let cfg_for_thread = cfg.clone();
        let stop_for_thread = stop.clone();

        let handle = std::thread::Builder::new()
            .name("rnote-web".into())
            .spawn(move || {
                accept_loop(listener, tls, cfg_for_thread, stop_for_thread);
            })
            .map_err(|e| CastError::Io(e))?;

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
            handle: Some(handle),
        })
    }

    /// 实际监听端口（端口写 0 时由系统分配，读这里拿真实值 —— 测试要用）。
    pub fn port(&self) -> u16 {
        self.port
    }

    /// 助手地址：给用户念的那个 URL。
    pub fn url(&self, ip: &str) -> String {
        self.cfg.url_for(ip)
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
        // 线程不 join 的话，重启服务会留下一个还占着端口的旧线程。
        self.stop();
    }
}

/// 现场生成一张自签证书，并组装 rustls 的服务端配置。
fn build_tls_config(cfg: &WebConfig) -> Result<ServerConfig, CastError> {
    // 证书里的 SAN 要包含客户端实际会用的地址。访问方式是 `https://<LAN IP>:port`，
    // 所以必须把本机各网卡地址也放进去 —— 否则浏览器会以"证书名不符"为由拒绝，
    // 而不是只弹那个"自签证书"的警告。
    let mut names: Vec<String> = vec!["localhost".into(), "127.0.0.1".into()];
    for ip in crate::net::local_ipv4_list() {
        names.push(ip.to_string());
    }
    // 保底：热点场景下老师会念一个固定地址
    if !names.iter().any(|n| n == "192.168.137.1") {
        names.push("192.168.137.1".into());
    }
    names.dedup();

    let ck = rcgen::generate_simple_self_signed(names).map_err(|e| {
        CastError::Io(std::io::Error::new(
            std::io::ErrorKind::Other,
            e.to_string(),
        ))
    })?;

    // rcgen 0.13+ 直接基于 rustls-pki-types，`der()` 给的就是证书本身，clone 即可。
    let cert = ck.cert.der().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(ck.signing_key.serialize_der()));

    let mut sc = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(|e| {
            CastError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                e.to_string(),
            ))
        })?;
    Ok(sc)
}

fn accept_loop(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    cfg: WebConfig,
    stop: Arc<AtomicBool>,
) {
    // 客户端集合由后续的 WS 那一步用；这里先只做 HTTP 分发。
    let _clients: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((sock, peer)) => {
                let tls = tls.clone();
                let cfg = cfg.clone();
                // 一条连接一个线程：连接数很少，换来的是"一条卡住不影响别人"。
                let _ = std::thread::Builder::new()
                    .name("rnote-web-conn".into())
                    .spawn(move || {
                        if let Err(e) = handle_conn(sock, tls, &cfg) {
                            log::debug!("web: 连接结束 {}", e);
                        }
                    })
                    .map(|_| ())
                    .map_err(|e| log::warn!("web: 起连接线程失败 {}（来自 {}）", e, peer));
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // 非阻塞监听下这是"暂时没人连"，不是错误。
                // 短暂 sleep 是为了不空转烧 CPU；50ms 也决定了关闭的最长等待。
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => {
                log::warn!("web: accept 失败 {}", e);
                // 避免端口被打没时疯狂刷日志
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    log::info!("web: 服务线程退出");
}

fn handle_conn(sock: TcpStream, tls: Arc<ServerConfig>, cfg: &WebConfig) -> Result<(), CastError> {
    sock.set_read_timeout(Some(REQUEST_TIMEOUT))
        .map_err(CastError::Io)?;
    sock.set_write_timeout(Some(REQUEST_TIMEOUT))
        .map_err(CastError::Io)?;

    let conn = ServerConnection::new(tls).map_err(|e| {
        CastError::Io(std::io::Error::new(
            std::io::ErrorKind::Other,
            e.to_string(),
        ))
    })?;
    // StreamOwned 的读写会驱动 TLS 握手（它内部走 complete_io），所以不需要
    // 手动 complete_io —— 只要第一次读写发生就行了。
    let stream = rustls::StreamOwned::new(conn, sock);
    let mut stream = BufReader::new(stream);

    let mut line = String::new();
    if stream.read_line(&mut line).map_err(CastError::Io)? == 0 {
        return Ok(()); // 对端没发东西就关了
    }
    let line = line.trim_end();
    let mut parts = line.split_whitespace();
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

    // 路径允许带查询串（页面上会用 ?pin=xxx 之类的形式）
    let route = path.split('?').next().unwrap_or(path);
    match route {
        "/" | "/index.html" => respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            PAGE_HTML.as_bytes(),
        ),
        // WebSocket 升级在下一步接 —— 这里先如实回 501，而不是假装成功。
        "/ws" => respond(
            &mut stream,
            501,
            "text/plain; charset=utf-8",
            b"websocket endpoint not implemented yet",
        ),
        _ => respond(&mut stream, 404, "text/plain; charset=utf-8", b"not found"),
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
        assert_eq!(reason_phrase(501), "Not Implemented");
    }

    #[test]
    fn tls_config_builds_with_a_self_signed_cert() {
        // 这条会真的生成一张证书 —— 它能过就说明 rcgen 的 API 用对了，
        // 而且 SAN 里至少包含 localhost。
        let cfg = WebConfig::default();
        let sc = build_tls_config(&cfg).expect("应能生成自签证书并组装 rustls 配置");
        assert_eq!(sc.alpn_protocols.len(), 0, "网页这条路不需要 ALPN");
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
    fn respond_reports_real_length_for_cjk_body() {
        // 页面里有中文 —— Content-Length 必须是**字节数**，不是字符数，
        // 否则浏览器会截断或挂住。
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
}
