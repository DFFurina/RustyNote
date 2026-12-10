//! 本地环回端到端测试：同一台机上 Host 与 Client 完成握手、协商、推流、收帧。
//!
//! 全部使用 127.0.0.1 与临时端口，每步都有超时，避免在无桌面 / 受限环境挂死。

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use rustynote_cast::{
    CaptureSource, CastClient, CastEvent, CastHost, ClientConfig, DecodedFrame, DeviceInfo,
    HostConfig, VideoEncoder,
};
use rustynote_foundation::{
    msg, reply_code, Capabilities, CodecPreference, ConnectionReply, ConnectionRequest,
    MessageBase, MirrorState, PointerEvent, QualityPreset, QualityRequest, RemoteInput,
    PROTOCOL_VERSION,
};

fn host_cfg() -> HostConfig {
    HostConfig {
        name: "e2e-host".into(),
        port: 0,
        media_port: 0,
        discovery_port: 0,
        need_pin: true,
        // e2e 里有 `client.send_input(...)` 的用例，所以要开着——关掉的话
        // 宿主会在网络层回绝，那条用例就测不到「接受路径」了。
        allow_remote_input: true,
        caps: Capabilities::lan_default(),
        quality: QualityPreset::Medium.profile(),
        network: String::new(),
    }
}

/// 用裸 TCP 发一次「协议版本不匹配」的握手，返回宿主的应答消息。
///
/// 单独抽出来是为了让调用方可以重试：并发跑测试时宿主的 accept 线程
/// 可能还没挂上新连接，此时读会立刻 EOF，而不是超时。
fn try_mismatched_handshake(host: &CastHost) -> std::io::Result<MessageBase> {
    let s = TcpStream::connect(("127.0.0.1", host.port))?;
    s.set_read_timeout(Some(Duration::from_secs(15)))?;
    let mut rd = BufReader::new(s.try_clone()?);
    let req = ConnectionRequest {
        name: "old-client".into(),
        uid: "old-uid".into(),
        version: "0.0.1".into(),
        protocol: PROTOCOL_VERSION + 7,
        session_id: "s".into(),
        pin: host.pin().to_string(),
        caps: Capabilities::lan_default(),
    };
    let mut line = MessageBase::of(msg::EXCHANGE_CONNECTION, &req)
        .map_err(|e| std::io::Error::other(e.to_string()))?
        .to_json()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    line.push('\n');
    let mut w = s;
    w.write_all(line.as_bytes())?;

    let mut buf = String::new();
    rd.read_line(&mut buf)?;
    if buf.trim().is_empty() {
        return Err(std::io::Error::other("连接被过早关闭（EOF）"));
    }
    MessageBase::from_json(buf.trim()).map_err(|e| std::io::Error::other(e.to_string()))
}

fn dev_for(host: &CastHost) -> DeviceInfo {
    DeviceInfo {
        device_id: "e2e-host".into(),
        name: "e2e-host".into(),
        addr: "127.0.0.1".parse().unwrap(),
        port: host.port,
        media_port: host.media_port,
        protocol: PROTOCOL_VERSION,
        version: "0.1.0".into(),
        caps: Capabilities::lan_default(),
        need_pin: true,
        busy: false,
        network: String::new(),
        last_seen_ms: 0,
    }
}

/// 事件的简短描述，用于失败时诊断。
fn brief(e: &CastEvent) -> String {
    match e {
        CastEvent::Frame(f) => format!("Frame {}x{}", f.width, f.height),
        CastEvent::Stats(s) => format!(
            "Stats(sent={} enc={}us lat={}ms)",
            s.frames_sent, s.encode_us_avg, s.latency_ms_est
        ),
        CastEvent::Error(s) => format!("Error({s})"),
        CastEvent::StateChanged(s) => format!("State({s:?})"),
        CastEvent::Connected { .. } => "Connected".into(),
        CastEvent::Stopped { by_remote } => format!("Stopped(by_remote={by_remote})"),
        CastEvent::DeviceFound(d) => format!("DeviceFound({})", d.name),
        CastEvent::DeviceUpdated(d) => format!("DeviceUpdated({})", d.name),
        CastEvent::DeviceLost(id) => format!("DeviceLost({id})"),
        CastEvent::RemoteInput(_) => "RemoteInput".into(),
    }
}

/// 从事件通道里等一个满足条件的事件（其余事件写入日志）。
fn wait_event<F>(
    rx: &std::sync::mpsc::Receiver<CastEvent>,
    timeout: Duration,
    log: &mut Vec<String>,
    mut pred: F,
) -> Option<CastEvent>
where
    F: FnMut(&CastEvent) -> bool,
{
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(e) => {
                if pred(&e) {
                    return Some(e);
                }
                if log.len() < 24 {
                    log.push(brief(&e));
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
    None
}

/// 合成一帧确定性图案（不依赖真实抓屏）。
fn synth_frame(w: u32, h: u32) -> rustynote_cast::CapturedFrame {
    let mut px = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            px[i] = ((x * 3) % 251) as u8;
            px[i + 1] = ((y * 5) % 241) as u8;
            px[i + 2] = ((x + y) % 233) as u8;
            px[i + 3] = 255;
        }
    }
    rustynote_cast::CapturedFrame::new(w, h, px, 12345)
}

#[test]
fn loopback_media_pipeline_with_synthetic_frames() {
    let mut host = match CastHost::start(host_cfg()) {
        Ok(h) => h,
        Err(e) => {
            println!("host 启动失败（环境限制，跳过）：{e}");
            return;
        }
    };
    let host_ev = host.events();
    let mut log = Vec::new();

    let sock = std::net::UdpSocket::bind("127.0.0.1:0").expect("发送端套接字");
    let dst: std::net::SocketAddr = format!("127.0.0.1:{}", host.media_port).parse().unwrap();
    let f = synth_frame(320, 180);
    let mut enc = rustynote_cast::IntraLosslessEncoder::new(QualityPreset::Low.profile());

    // 关键帧 → 分片 → UDP（重发以抗丢包与调度抖动）
    let kf = enc.encode(&f, true).expect("编码关键帧");
    let key_payload = kf.concat();
    let key_pkts = rustynote_cast::split_frame(
        0,
        f.ts_ms as u32,
        rustynote_cast::FLAG_KEYFRAME | rustynote_cast::FLAG_INTRA,
        &key_payload,
    );
    let mut frame = None;
    for _ in 0..8 {
        for p in &key_pkts {
            sock.send_to(p, dst).expect("发送关键帧分片");
        }
        if let Some(ev) = wait_event(&host_ev, Duration::from_secs(4), &mut log, |e| e.is_frame()) {
            frame = Some(ev);
            break;
        }
    }
    match frame {
        Some(CastEvent::Frame(df)) => {
            assert_eq!((df.width, df.height), (320, 180), "解码尺寸应与源一致");
            assert_eq!(df.pixels, f.pixels, "帧内无损路径应逐像素一致");
            assert_eq!(df.ts_ms, f.ts_ms, "时间戳应随分片头传递");
            assert!(df.keyframe, "关键帧标记应保留");
        }
        other => panic!(
            "未收到关键帧（{:?}）；host 事件：{}",
            other,
            log.join(" | ")
        ),
    }

    // 增量帧：只改一小块
    let mut f2 = f.clone();
    f2.ts_ms = 22345;
    for y in 40..60usize {
        for x in 10..30usize {
            let i = (y * 320 + x) * 4;
            f2.pixels[i] = 9;
            f2.pixels[i + 1] = 200;
            f2.pixels[i + 2] = 77;
        }
    }
    let df = enc.encode(&f2, false).expect("编码增量帧");
    assert_eq!(df.len(), 1);
    let delta_payload = df.concat();
    let delta_pkts = rustynote_cast::split_frame(
        1,
        f2.ts_ms as u32,
        rustynote_cast::FLAG_INTRA,
        &delta_payload,
    );
    let mut frame = None;
    for _ in 0..8 {
        for p in &delta_pkts {
            sock.send_to(p, dst).expect("发送增量帧分片");
        }
        if let Some(ev) = wait_event(&host_ev, Duration::from_secs(4), &mut log, |e| e.is_frame()) {
            frame = Some(ev);
            break;
        }
    }
    match frame {
        Some(CastEvent::Frame(d)) => {
            assert_eq!(d.pixels, f2.pixels, "增量帧也应无损还原");
            assert_eq!(d.ts_ms, f2.ts_ms);
        }
        other => panic!(
            "未收到增量帧（{:?}）；host 事件：{}",
            other,
            log.join(" | ")
        ),
    }

    host.stop();
}

#[test]
fn loopback_media_pipeline_h264_when_available() {
    if !rustynote_cast::H264Encoder::available() {
        println!("openh264 不可用，跳过 H.264 环回");
        return;
    }
    let mut host = match CastHost::start(host_cfg()) {
        Ok(h) => h,
        Err(e) => {
            println!("host 启动失败（环境限制，跳过）：{e}");
            return;
        }
    };
    let host_ev = host.events();
    let mut log = Vec::new();

    let sock = std::net::UdpSocket::bind("127.0.0.1:0").expect("发送端套接字");
    let dst: std::net::SocketAddr = format!("127.0.0.1:{}", host.media_port).parse().unwrap();
    let f = synth_frame(320, 180);
    let mut enc = rustynote_cast::enc::h264::H264Enc::new(QualityPreset::Low.profile())
        .expect("H.264 编码器");

    let mut got = None;
    for i in 0..6u32 {
        let chunks = enc.encode(&f, true).expect("H.264 编码");
        if chunks.is_empty() {
            continue;
        }
        let payload = chunks.concat();
        for p in rustynote_cast::split_frame(
            i,
            f.ts_ms as u32,
            rustynote_cast::FLAG_KEYFRAME | rustynote_cast::FLAG_H264,
            &payload,
        ) {
            sock.send_to(&p, dst).expect("发送 H.264 分片");
        }
        if let Some(CastEvent::Frame(df)) =
            wait_event(&host_ev, Duration::from_secs(12), &mut log, |e| {
                e.is_frame()
            })
        {
            got = Some(df);
            break;
        }
    }
    match got {
        Some(df) => {
            assert_eq!((df.width, df.height), (320, 180));
            assert!(df.pixels.len() == 320 * 180 * 4);
        }
        None => panic!("H.264 环回未收到帧；host 事件：{}", log.join(" | ")),
    }
    host.stop();
}

#[test]
fn loopback_pin_reject_then_accept_and_stream() {
    let mut host = match CastHost::start(host_cfg()) {
        Ok(h) => h,
        Err(e) => {
            println!("host 启动失败（环境限制，跳过）：{e}");
            return;
        }
    };
    let host_ev = host.events();
    let pin = host.pin().to_string();
    assert_eq!(pin.len(), 6, "配对码应为 6 位");
    let dev = dev_for(&host);

    let ccfg = ClientConfig {
        name: "e2e-client".into(),
        uid: "e2e-uid".into(),
        discovery_port: 0,
        caps: Capabilities::lan_default(),
    };
    let mut client = CastClient::new(ccfg).expect("client 构造");
    let client_ev = client.events();
    let mut log: Vec<String> = Vec::new();

    // 1) 错误配对码必须被拒绝
    let wrong = if pin == "000000" { "000001" } else { "000000" };
    let bad = client.connect(&dev, wrong);
    assert!(bad.is_err(), "错误配对码应失败，实际 {bad:?}");
    assert!(!client.is_connected());
    assert!(pin != wrong);
    let failed = wait_event(&client_ev, Duration::from_secs(2), &mut log, |e| {
        matches!(e, CastEvent::StateChanged(MirrorState::Failed))
    });
    assert!(
        failed.is_some(),
        "配对失败应上报 Failed 状态；事件：{}",
        log.join(" | ")
    );

    // 2) 正确配对码应成功
    client.connect(&dev, &pin).expect("正确配对码应连接成功");
    assert!(client.is_connected());
    let negotiated = client.negotiated().expect("应有协商结果");
    assert!(negotiated.video_h264, "协商结果应保留共同能力");

    let connected = wait_event(&client_ev, Duration::from_secs(12), &mut log, |e| {
        matches!(e, CastEvent::Connected { .. })
    });
    assert!(
        connected.is_some(),
        "应收到 Connected 事件；事件：{}",
        log.join(" | ")
    );
    let host_connected = wait_event(&host_ev, Duration::from_secs(12), &mut log, |e| {
        matches!(e, CastEvent::Connected { .. })
    });
    assert!(
        host_connected.is_some(),
        "host 侧应收到 Connected 事件；事件：{}",
        log.join(" | ")
    );

    // 3) 推流（能抓屏才推；无显示器 / 无桌面环境只验证控制面）
    let displays = CaptureSource::list_displays();
    println!("显示器列表：{displays:?}");
    let probe_t = Instant::now();
    let can_capture = match CaptureSource::PrimaryDisplay.grab() {
        Ok(f) => {
            println!(
                "抓屏探测成功 {}x{} 耗时 {:?}",
                f.width,
                f.height,
                probe_t.elapsed()
            );
            true
        }
        Err(e) => {
            println!("抓屏探测失败：{e}（耗时 {:?}）", probe_t.elapsed());
            false
        }
    };
    if !can_capture {
        println!("当前环境无法抓屏，跳过媒体环回断言");
        let region = CaptureSource::Region {
            x: 0,
            y: 0,
            w: 64,
            h: 64,
        }
        .grab();
        println!(
            "区域抓屏诊断：{:?}",
            region
                .as_ref()
                .map(|f| (f.width, f.height))
                .map_err(|e| e.to_string())
        );
    } else {
        let q = QualityRequest {
            preset: QualityPreset::Low,
            viewport: Some((320, 240)),
            prefer: Some(CodecPreference::IntraLossless),
        };
        client
            .start_mirror(CaptureSource::PrimaryDisplay, q)
            .expect("开始投屏");

        // 30s 而不是 20s：这个测试在共享 CI runner 上偶发超时（实测过一次
        // `windows-latest` 失败、重跑即绿）。等待的是「编码 → 分片 → 网络 →
        // 组帧 → 解码」整条链，而 runner 上既有软件编码又有网络抖动。
        // 与其让它偶尔红一次，不如把余量给足——它要证的是**链路通**，
        // 不是**链路快**（性能另有 --bench-* 与 stats 断言）。
        let frame = wait_event(&host_ev, Duration::from_secs(30), &mut log, |e| {
            e.is_frame()
        });
        match frame {
            Some(CastEvent::Frame(f)) => check_frame(&f),
            other => panic!(
                "未收到帧事件（{:?}）；host 事件：{}；client 事件：{}",
                other,
                log.join(" | "),
                drain_brief(&client_ev).join(" | ")
            ),
        }
        // 接收端应能拿到统计
        let _ = wait_event(&host_ev, Duration::from_secs(6), &mut log, |e| {
            matches!(e, CastEvent::Stats(_))
        });

        // ---- 性能基线 ----
        //
        // 投屏是这个项目的重点，但此前**没有任何性能数字**——e2e 只证"链路通"，
        // 而 `StatsReport` 里其实一直有 `encode_us_avg` / `capture_us_avg` /
        // `latency_ms_est`。这里把它们打成**固定格式**，CI 日志里可 grep 成趋势。
        //
        // **断言只做结构性的，不设硬阈值。** 理由：共享 runner 的抖动很大
        // （本文件 405 行那次 20s 超时就是实例），硬阈值会把基准变成 flaky 测试。
        // 结构性断言能抓的是一类真问题：**统计没接上**（值恒为 0）。
        let stats = host.session_stats();
        assert!(!stats.is_empty(), "应登记会话统计");
        for (id, s) in &stats {
            println!(
                "[cast-e2e-bench] session={id} sent={} dropped={} bytes={} enc_us={} cap_us={} lat_ms={} quality={:?}",
                s.frames_sent,
                s.frames_dropped,
                s.bytes_sent,
                s.encode_us_avg,
                s.capture_us_avg,
                s.latency_ms_est,
                s.quality
            );
            assert!(s.frames_sent > 0, "应至少发过一帧（sent=0 说明统计没接上）");
            assert!(
                s.encode_us_avg > 0,
                "编码耗时应被记录；为 0 说明统计没接上，而不是\"编码很快\""
            );
        }
    }

    // 4) 反向输入 + 关键帧请求不报错
    client.request_keyframe();
    let input = RemoteInput::Pointer {
        event: PointerEvent::Down {
            x: 1.0,
            y: 2.0,
            button: 0,
            pressure: 0.5,
        },
    };
    client.send_input(input).expect("发送远端输入");
    let got_input = wait_event(&host_ev, Duration::from_secs(12), &mut log, |e| {
        matches!(e, CastEvent::RemoteInput(_))
    });
    assert!(
        got_input.is_some(),
        "host 应收到远端输入；事件：{}",
        log.join(" | ")
    );

    // 5) 断开
    host.disconnect("e2e-uid");
    let stopped = wait_event(&client_ev, Duration::from_secs(15), &mut log, |e| {
        matches!(e, CastEvent::Stopped { .. })
    });
    assert!(
        stopped.is_some(),
        "client 应收到 Stopped 事件；事件：{}",
        log.join(" | ")
    );

    client.stop();
    host.stop();
}

fn check_frame(f: &DecodedFrame) {
    assert!(f.width > 0 && f.height > 0, "帧尺寸应为正");
    assert_eq!(
        f.pixels.len(),
        f.width as usize * f.height as usize * 4,
        "RGBA8 长度应自洽"
    );
}

/// 排空已到达的事件并转成简短描述（诊断用）。
fn drain_brief(rx: &std::sync::mpsc::Receiver<CastEvent>) -> Vec<String> {
    let mut v = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if v.len() < 24 {
            v.push(brief(&e));
        }
    }
    v
}

#[test]
fn host_rejects_protocol_mismatch() {
    let mut host = match CastHost::start(host_cfg()) {
        Ok(h) => h,
        Err(e) => {
            println!("host 启动失败（环境限制，跳过）：{e}");
            return;
        }
    };

    // 绕过客户端封装，直接按协议发一个版本不匹配的握手。
    //
    // 整机负载高（`cargo test --workspace` 会并行跑多个测试二进制）时，
    // 宿主的 accept 线程可能还没把新连接挂上，读会立刻拿到 EOF；
    // 这里重试几次，比「一次失败」更贴近「宿主最终一定会应答」的真实语义。
    let mut last_err = String::new();
    let mut got: Option<MessageBase> = None;
    for attempt in 0..10u32 {
        match try_mismatched_handshake(&host) {
            Ok(m) => {
                got = Some(m);
                break;
            }
            Err(e) => {
                last_err = format!("{e}");
                std::thread::sleep(Duration::from_millis(120 + attempt as u64 * 60));
            }
        }
    }
    let m = got.unwrap_or_else(|| panic!("重试 10 次仍未收到握手应答：{last_err}"));
    assert_eq!(
        m.content.id,
        msg::EXCHANGE_CONNECTION_REPLY,
        "应答消息 id 应为连接应答"
    );
    let reply: ConnectionReply = m.parse_body().expect("应答应为 ConnectionReply");
    assert_eq!(
        reply.code,
        reply_code::PROTOCOL_MISMATCH,
        "协议不匹配应被拒绝"
    );
    assert!(!reply.reason.is_empty(), "应给出拒绝原因");

    // 被拒绝的连接不应留下会话。
    assert_eq!(host.session_count(), 0, "协议不匹配不应建立会话");
    host.stop();
}
