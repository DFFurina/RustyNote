//! 网络诊断与本机标识。

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

use rustynote_foundation::DEFAULT_DISCOVERY_PORT;

use crate::err::CastError;

/// 网络诊断结果，供 UI 展示与排错。
pub struct NetworkDiag {
    /// `(接口名, 地址, 是否可投屏)`；只含 IPv4，回环为 false。
    pub interfaces: Vec<(String, String, bool)>,
    /// 组播套接字可用性（热点 / 部分企业 Wi-Fi 会禁用组播）。
    pub multicast_ok: bool,
    /// 本机可用于投屏的 IPv4 地址（回环除外）。
    pub locals: Vec<IpAddr>,
}

/// 本机主机名；失败时返回 `localhost`。
pub fn host_name() -> String {
    match hostname::get() {
        Ok(s) => s.to_string_lossy().to_string(),
        Err(e) => {
            log::warn!("net: 读取主机名失败 {}", e);
            "localhost".to_string()
        }
    }
}

/// 本机稳定标识。machine-uid 失败时退化为「主机名 + 网卡地址」派生值。
pub fn machine_id() -> String {
    match machine_uid::get() {
        Ok(s) => s,
        Err(e) => {
            log::warn!("net: machine-uid 失败 {}，改用主机名派生", e);
            let mut h = [0u8; 8];
            use sha2::{Digest, Sha256};
            let mut d = Sha256::new();
            d.update(host_name().as_bytes());
            for ip in local_ipv4_list() {
                d.update(ip.octets());
            }
            let out = d.finalize();
            h.copy_from_slice(&out[..8]);
            format!("fallback-{}", hex16(&h))
        }
    }
}

fn hex16(b: &[u8; 8]) -> String {
    let mut s = String::with_capacity(16);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

/// 本机全部非回环 IPv4。
pub fn local_ipv4_list() -> Vec<Ipv4Addr> {
    match if_addrs::get_if_addrs() {
        Ok(list) => list
            .into_iter()
            .filter_map(|i| match i.addr {
                if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_unspecified() => {
                    Some(v4.ip)
                }
                _ => None,
            })
            .collect(),
        Err(e) => {
            log::warn!("net: 枚举网卡失败 {}", e);
            Vec::new()
        }
    }
}

/// 本机全部非回环地址（含 IPv6）。
pub fn local_ip_list() -> Vec<IpAddr> {
    match if_addrs::get_if_addrs() {
        Ok(list) => list
            .into_iter()
            .map(|i| i.addr.ip())
            .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
            .collect(),
        Err(e) => {
            log::warn!("net: 枚举网卡失败 {}", e);
            Vec::new()
        }
    }
}

/// 网络诊断：接口表、组播可用性、本机地址。
pub fn diagnose() -> NetworkDiag {
    let mut interfaces = Vec::new();
    match if_addrs::get_if_addrs() {
        Ok(list) => {
            for i in list {
                if let if_addrs::IfAddr::V4(v4) = &i.addr {
                    let usable = !v4.ip.is_loopback() && !v4.ip.is_unspecified() && i.is_oper_up();
                    interfaces.push((i.name.clone(), v4.ip.to_string(), usable));
                }
            }
        }
        Err(e) => log::warn!("net: 枚举网卡失败 {}", e),
    }
    NetworkDiag {
        interfaces,
        multicast_ok: multicast_available(),
        locals: local_ip_list(),
    }
}

/// 尝试绑定一个可加入组播的套接字，用于判断组播是否可用。
pub fn multicast_available() -> bool {
    match open_multicast_socket(0) {
        Ok(_) => true,
        Err(e) => {
            log::warn!("net: 组播不可用 {}", e);
            false
        }
    }
}

/// 打开发现用 UDP 套接字：复用地址、允许广播、加入组播组。
pub fn open_multicast_socket(port: u16) -> Result<UdpSocket, CastError> {
    use socket2::{Domain, Protocol, SockAddr, Socket, Type};

    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // SO_REUSEADDR 就够了：它允许在组播地址上重复 bind，
    // 也是「同一台机器起多个进程做回环测试」能跑通的原因。
    // 不再尝试 SO_REUSEPORT —— socket2 0.6 没有暴露 set_reuse_port，
    // 只有 Windows 走 cfg 分支才编译不到那句，非 Windows 会直接报错。
    s.set_reuse_address(true)?;
    s.set_broadcast(true)?;
    let bind_addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
    s.bind(&SockAddr::from(bind_addr))?;

    let group = group_v4();
    let mut joined = 0usize;
    for ip in local_ipv4_list() {
        match s.join_multicast_v4(&group, &ip) {
            Ok(()) => joined += 1,
            Err(e) => log::warn!("net: 在 {ip} 上加入组播失败 {}", e),
        }
    }
    if joined == 0 {
        // 兜底：不指定接口，交给系统默认路由。
        if let Err(e) = s.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED) {
            log::warn!("net: 默认接口加入组播失败 {}", e);
        }
    }
    let _ = s.set_multicast_loop_v4(true);
    let udp: UdpSocket = s.into();
    udp.set_nonblocking(true)?;
    Ok(udp)
}

/// 发现组播地址。
pub fn group_v4() -> Ipv4Addr {
    rustynote_foundation::DISCOVERY_MULTICAST
        .parse()
        .unwrap_or(Ipv4Addr::new(239, 255, 71, 10))
}

/// 绑定一个本地 UDP 端口（媒体通道用），不加入组播。
pub fn bind_udp(port: u16) -> Result<UdpSocket, CastError> {
    let s = UdpSocket::bind(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        port,
    )))?;
    Ok(s)
}

/// 默认发现端口。
pub fn default_discovery_port() -> u16 {
    DEFAULT_DISCOVERY_PORT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostname_and_machine_id_non_empty() {
        assert!(!host_name().is_empty());
        assert!(!machine_id().is_empty());
    }

    #[test]
    fn diagnose_shape() {
        let d = diagnose();
        for (name, addr, usable) in &d.interfaces {
            assert!(!name.is_empty());
            assert!(addr.parse::<IpAddr>().is_ok());
            assert!(!usable || addr != "127.0.0.1", "回环不应标记为可投屏");
        }
        for ip in &d.locals {
            assert!(!ip.is_loopback());
        }
    }

    #[test]
    fn group_is_multicast() {
        let g = group_v4();
        assert!(g.is_multicast(), "{g} 应为组播地址");
    }

    #[test]
    fn bind_udp_local_roundtrip() {
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = a.local_addr().unwrap();
        a.set_read_timeout(Some(std::time::Duration::from_millis(500)))
            .unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").unwrap();
        b.send_to(b"ping", addr).unwrap();
        let mut buf = [0u8; 8];
        let (n, _) = a.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"ping");
    }
}
