//! 设备表：发现到的对端设备以及 TTL 过期。

use std::collections::HashMap;
use std::net::IpAddr;

use rustynote_foundation::{Capabilities, DiscoverPacket};

/// 设备存活窗口（毫秒）。超过该时长未再收到广播即视为离线。
pub const DEVICE_TTL_MS: u64 = 6_000;

/// 供 UI 展示的设备快照。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceInfo {
    pub device_id: String,
    pub name: String,
    pub addr: IpAddr,
    pub port: u16,
    pub media_port: u16,
    pub protocol: u32,
    pub version: String,
    pub caps: Capabilities,
    pub need_pin: bool,
    pub busy: bool,
    pub network: String,
    pub last_seen_ms: u64,
}

impl DeviceInfo {
    /// 未超过 TTL 即认为在线。
    pub fn is_alive(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_seen_ms) < DEVICE_TTL_MS
    }

    /// 由发现包 + 源地址构造。
    pub fn from_packet(p: &DiscoverPacket, addr: IpAddr, now_ms: u64) -> Self {
        Self {
            device_id: p.device.clone(),
            name: p.name.clone(),
            addr,
            port: p.port,
            media_port: p.media_port,
            protocol: p.protocol,
            version: p.version.clone(),
            caps: p.caps,
            need_pin: p.need_pin,
            busy: p.busy,
            network: p.network.clone(),
            last_seen_ms: now_ms,
        }
    }
}

/// 设备表变更类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevChange {
    /// 新设备。
    New,
    /// 已知设备信息有更新（地址、状态、能力等变化）。
    Changed,
    /// 已知设备且内容一致（仅刷新时间）。
    Same,
}

/// 设备表。按 device_id 去重，只保留最近一次广播的内容。
#[derive(Default)]
pub struct DeviceTable {
    map: HashMap<String, DeviceInfo>,
}

impl DeviceTable {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    /// 写入或刷新一台设备。除 `last_seen_ms` 外的字段变化才视为 Changed。
    pub fn upsert(&mut self, mut d: DeviceInfo) -> DevChange {
        match self.map.get_mut(&d.device_id) {
            None => {
                self.map.insert(d.device_id.clone(), d);
                DevChange::New
            }
            Some(slot) => {
                let fresh = d.last_seen_ms;
                d.last_seen_ms = slot.last_seen_ms; // 时间差不参与“内容变化”判定
                let changed = *slot != d;
                d.last_seen_ms = fresh;
                *slot = d;
                if changed {
                    DevChange::Changed
                } else {
                    DevChange::Same
                }
            }
        }
    }

    /// 刷新指定设备的时间戳，不存在则忽略。
    pub fn touch(&mut self, id: &str, now_ms: u64) -> bool {
        match self.map.get_mut(id) {
            Some(d) => {
                d.last_seen_ms = now_ms;
                true
            }
            None => false,
        }
    }

    pub fn get(&self, id: &str) -> Option<&DeviceInfo> {
        self.map.get(id)
    }

    /// 列出全部设备，最近活跃在前。
    pub fn list(&self) -> Vec<DeviceInfo> {
        let mut v: Vec<DeviceInfo> = self.map.values().cloned().collect();
        v.sort_by(|a, b| {
            b.last_seen_ms
                .cmp(&a.last_seen_ms)
                .then(a.device_id.cmp(&b.device_id))
        });
        v
    }

    pub fn remove(&mut self, id: &str) -> Option<DeviceInfo> {
        self.map.remove(id)
    }

    /// 清理过期设备，返回被移除的 id 列表。
    pub fn expire(&mut self, now_ms: u64) -> Vec<String> {
        let dead: Vec<String> = self
            .map
            .values()
            .filter(|d| !d.is_alive(now_ms))
            .map(|d| d.device_id.clone())
            .collect();
        for id in &dead {
            self.map.remove(id);
        }
        dead
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::action;

    fn pkt(id: &str, name: &str) -> DiscoverPacket {
        DiscoverPacket {
            action: action::ANNOUNCE.to_string(),
            device: id.to_string(),
            name: name.to_string(),
            port: 47110,
            media_port: 47111,
            protocol: 1,
            version: "0.1.0".to_string(),
            caps: Capabilities::lan_default(),
            need_pin: false,
            busy: false,
            network: "Lab".to_string(),
        }
    }

    fn dev(id: &str, name: &str, now: u64) -> DeviceInfo {
        DeviceInfo::from_packet(&pkt(id, name), "127.0.0.1".parse().unwrap(), now)
    }

    #[test]
    fn upsert_new_changed_same() {
        let mut t = DeviceTable::new();
        assert_eq!(t.upsert(dev("a", "PC-A", 1000)), DevChange::New);
        assert_eq!(t.upsert(dev("a", "PC-A", 2000)), DevChange::Same);
        assert_eq!(t.upsert(dev("a", "PC-A2", 3000)), DevChange::Changed);
        assert_eq!(t.len(), 1);
        assert_eq!(t.get("a").unwrap().name, "PC-A2");
    }

    #[test]
    fn ttl_expire() {
        let mut t = DeviceTable::new();
        t.upsert(dev("a", "A", 1_000));
        t.upsert(dev("b", "B", 5_000));
        let dead = t.expire(1_000 + DEVICE_TTL_MS);
        assert_eq!(dead, vec!["a".to_string()]);
        assert_eq!(t.len(), 1);
        assert!(t.get("b").is_some());
    }

    #[test]
    fn alive_boundary() {
        let d = dev("a", "A", 1_000);
        assert!(d.is_alive(1_000));
        assert!(d.is_alive(1_000 + DEVICE_TTL_MS - 1));
        assert!(!d.is_alive(1_000 + DEVICE_TTL_MS));
    }

    #[test]
    fn touch_keeps_device_alive() {
        let mut t = DeviceTable::new();
        t.upsert(dev("a", "A", 0));
        assert!(t.touch("a", 5_000));
        assert!(!t.touch("zzz", 5_000));
        assert!(t.expire(5_000 + DEVICE_TTL_MS - 1).is_empty());
    }
}
