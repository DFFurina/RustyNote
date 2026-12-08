//! 事件类型：投屏会话向外暴露的统一事件流。

use rustynote_foundation::{Capabilities, MirrorState, QualityProfile, RemoteInput, StatsReport};

use crate::device::DeviceInfo;
/// 解码后的一帧（RGBA8）。
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub ts_ms: u64,
    pub keyframe: bool,
}

/// 投屏事件。
#[derive(Clone, Debug, PartialEq)]
pub enum CastEvent {
    /// 新设备上线。
    DeviceFound(DeviceInfo),
    /// 设备离线（TTL 过期或主动断开）。
    DeviceLost(String),
    /// 已在线设备信息更新。
    DeviceUpdated(DeviceInfo),
    /// 连接建立并完成能力 / 画质协商。
    Connected {
        device: DeviceInfo,
        negotiated: Capabilities,
        quality: QualityProfile,
    },
    /// 会话状态变化。
    StateChanged(MirrorState),
    /// 收到并解码出的一帧。
    Frame(DecodedFrame),
    /// 对端统计上报。
    Stats(StatsReport),
    /// 收到远端输入事件（反向控制）。
    RemoteInput(RemoteInput),
    /// 非致命错误。
    Error(String),
    /// 会话结束；`by_remote` 表示对端主动结束。
    Stopped { by_remote: bool },
}

impl CastEvent {
    /// 事件是否携带设备信息。
    pub fn device_id(&self) -> Option<&str> {
        match self {
            CastEvent::DeviceFound(d) | CastEvent::DeviceUpdated(d) => Some(&d.device_id),
            CastEvent::Connected { device, .. } => Some(&device.device_id),
            CastEvent::DeviceLost(id) => Some(id),
            _ => None,
        }
    }

    /// 是否为帧事件。
    pub fn is_frame(&self) -> bool {
        matches!(self, CastEvent::Frame(_))
    }
}

/// 事件总线：支持多次订阅，无订阅者时缓存非帧事件。
#[derive(Default)]
pub struct EventBus {
    subs: parking_lot::Mutex<Vec<std::sync::mpsc::Sender<CastEvent>>>,
    backlog: parking_lot::Mutex<std::collections::VecDeque<CastEvent>>,
}

/// 无订阅者时最多缓存的事件数。
pub const BACKLOG_MAX: usize = 256;

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// 发布事件。帧事件体量大，无订阅者时直接丢弃。
    pub fn emit(&self, e: CastEvent) {
        let mut subs = self.subs.lock();
        subs.retain(|s| s.send(e.clone()).is_ok());
        if subs.is_empty() && !e.is_frame() {
            let mut b = self.backlog.lock();
            if b.len() >= BACKLOG_MAX {
                b.pop_front();
            }
            b.push_back(e);
        }
    }

    /// 订阅事件流。历史积压会先补齐。
    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<CastEvent> {
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let mut b = self.backlog.lock();
            for e in b.drain(..) {
                let _ = tx.send(e);
            }
        }
        self.subs.lock().push(tx);
        rx
    }

    /// 当前订阅者数量。
    pub fn subscribers(&self) -> usize {
        self.subs.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str) -> DeviceInfo {
        DeviceInfo {
            device_id: id.into(),
            name: id.into(),
            addr: "127.0.0.1".parse().unwrap(),
            port: 1,
            media_port: 2,
            protocol: 1,
            version: "0.1.0".into(),
            caps: Capabilities::default(),
            need_pin: false,
            busy: false,
            network: String::new(),
            last_seen_ms: 0,
        }
    }

    #[test]
    fn bus_delivers_to_multiple_subscribers() {
        let b = EventBus::new();
        let r1 = b.subscribe();
        let r2 = b.subscribe();
        b.emit(CastEvent::DeviceFound(dev("a")));
        assert!(matches!(
            r1.recv_timeout(std::time::Duration::from_millis(200))
                .unwrap(),
            CastEvent::DeviceFound(_)
        ));
        assert!(matches!(
            r2.recv_timeout(std::time::Duration::from_millis(200))
                .unwrap(),
            CastEvent::DeviceFound(_)
        ));
        assert_eq!(b.subscribers(), 2);
    }

    #[test]
    fn backlog_replays_for_late_subscriber() {
        let b = EventBus::new();
        b.emit(CastEvent::DeviceLost("x".into()));
        let r = b.subscribe();
        assert!(matches!(
            r.recv_timeout(std::time::Duration::from_millis(200))
                .unwrap(),
            CastEvent::DeviceLost(_)
        ));
    }

    #[test]
    fn frame_events_are_not_backlogged() {
        let b = EventBus::new();
        b.emit(CastEvent::Frame(DecodedFrame {
            width: 1,
            height: 1,
            pixels: vec![0; 4],
            ts_ms: 1,
            keyframe: true,
        }));
        let r = b.subscribe();
        assert!(r.try_recv().is_err(), "帧事件不应进入积压");
    }

    #[test]
    fn dropped_subscriber_is_removed() {
        let b = EventBus::new();
        let r = b.subscribe();
        drop(r);
        b.emit(CastEvent::DeviceLost("y".into()));
        assert_eq!(b.subscribers(), 0);
    }
}
