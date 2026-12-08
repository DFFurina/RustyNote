//! 主机标识、运行环境与网卡地址。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::net::{IpAddr, UdpSocket};

/// 主机名，取不到时返回 "unknown-host"。
pub fn hostname() -> String {
    if let Ok(n) = hostname::get() {
        let s = n.to_string_lossy().trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    if let Some(s) = sysinfo::System::host_name() {
        if !s.trim().is_empty() {
            return s;
        }
    }
    log::warn!("hostname unavailable");
    "unknown-host".to_string()
}

/// 稳定机器码：优先 machine-uid，失败回退到机器信息哈希（16 位十六进制）。
pub fn machine_id() -> String {
    match machine_uid::get() {
        Ok(s) if !s.trim().is_empty() => return s.trim().to_string(),
        Ok(_) => log::warn!("machine-uid returned empty id"),
        Err(e) => log::warn!("machine-uid failed: {e}"),
    }
    fallback_machine_id()
}

fn fallback_machine_id() -> String {
    // 无 sha2 依赖：用标准库默认哈希器拼一段稳定的机器指纹
    let mut h = DefaultHasher::new();
    hostname().hash(&mut h);
    std::env::consts::OS.hash(&mut h);
    std::env::consts::ARCH.hash(&mut h);
    sysinfo::System::cpu_arch().hash(&mut h);
    total_memory_mb().hash(&mut h);
    cpu_count().hash(&mut h);
    let brand = sysinfo::System::new_all()
        .cpus()
        .first()
        .map(|c| c.brand().to_string())
        .unwrap_or_default();
    brand.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// 系统名："windows" / "macos" / "linux" / 其它目标三元组里的 os 字段。
pub fn os_name() -> &'static str {
    std::env::consts::OS
}

/// CPU 架构名，例如 "x86_64" / "aarch64"。
pub fn arch() -> &'static str {
    std::env::consts::ARCH
}

/// 逻辑 CPU 数量，至少 1。
pub fn cpu_count() -> usize {
    let n = sysinfo::System::new_all().cpus().len();
    if n > 0 {
        n
    } else {
        std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(1)
    }
}

/// 物理内存总量（MB）。
pub fn total_memory_mb() -> u64 {
    sysinfo::System::new_all().total_memory() / (1024 * 1024)
}

/// 非回环 IPv4 地址表（去重）。
pub fn local_ipv4_list() -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = Vec::new();
    for ip in crate::sys::local_ipv4_list() {
        let ip = IpAddr::V4(ip);
        if !is_usable(&ip) || out.contains(&ip) {
            continue;
        }
        out.push(ip);
    }
    out
}

/// 默认出口 IP：UDP connect 只做路由选择，不实际发包。
pub fn default_route_ip() -> Option<IpAddr> {
    let sock = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => {
            log::warn!("bind udp socket failed: {e}");
            return None;
        }
    };
    if let Err(e) = sock.connect("8.8.8.8:80") {
        log::warn!("udp connect failed: {e}");
        return None;
    }
    let ip = sock.local_addr().ok()?.ip();
    if is_usable(&ip) {
        Some(ip)
    } else {
        None
    }
}

/// 排除回环、未指定、链路本地与多播地址。
fn is_usable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_unspecified()
                && !v4.is_link_local()
                && !v4.is_multicast()
                && !v4.is_broadcast()
        }
        IpAddr::V6(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostname_and_machine_id_are_non_empty() {
        assert!(!hostname().trim().is_empty());
        let id = machine_id();
        assert!(!id.trim().is_empty());
        assert_eq!(id, machine_id(), "机器码应稳定");
    }

    #[test]
    fn os_and_arch_are_known_strings() {
        let os = os_name();
        assert!(
            matches!(os, "windows" | "macos" | "linux"),
            "unexpected os: {os}"
        );
        assert!(!arch().is_empty());
    }

    #[test]
    fn cpu_and_memory_are_plausible() {
        assert!(cpu_count() >= 1);
        assert!(total_memory_mb() > 0, "应能读到物理内存");
    }

    #[test]
    fn local_ipv4_list_filters_loopback() {
        for ip in local_ipv4_list() {
            assert!(matches!(ip, IpAddr::V4(_)), "只返回 IPv4: {ip}");
            assert!(!ip.is_loopback(), "不能包含回环: {ip}");
            assert!(!ip.is_unspecified(), "不能包含 0.0.0.0: {ip}");
        }
        assert!(!is_usable(&IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)));
        assert!(!is_usable(&IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)));
        assert!(!is_usable(&IpAddr::V4(std::net::Ipv4Addr::new(
            169, 254, 1, 1
        ))));
        assert!(is_usable(&IpAddr::V4(std::net::Ipv4Addr::new(
            192, 168, 1, 2
        ))));
    }

    #[test]
    fn default_route_ip_is_never_loopback() {
        if let Some(ip) = default_route_ip() {
            assert!(!ip.is_loopback());
            assert!(is_usable(&ip));
        }
    }
}
