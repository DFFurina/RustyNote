//! 平台命令输出的纯文本解析，集中在这里便于三平台共用与单测。

use std::net::Ipv4Addr;

/// 从 `xrandr --query` / sysfs 得到的显示器几何。
#[derive(Clone, Debug, PartialEq)]
pub struct RawDisplay {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
    pub refresh_hz: Option<u32>,
}

/// 解析 `xrandr --query` 输出，只取已连接的输出。
pub fn parse_xrandr(text: &str) -> Vec<RawDisplay> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let mut it = line.split_whitespace();
        let Some(name) = it.next() else { continue };
        if it.next() != Some("connected") {
            continue;
        }
        let mut geo = None;
        let mut primary = false;
        for tok in line.split_whitespace().skip(2) {
            if tok == "primary" {
                primary = true;
            } else if let Some(g) = parse_geometry(tok) {
                geo = Some(g);
            }
        }
        let Some((w, h, x, y)) = geo else { continue };
        let refresh_hz = lines.get(i + 1).and_then(|next| parse_current_rate(next));
        out.push(RawDisplay {
            name: name.to_string(),
            x,
            y,
            w,
            h,
            primary,
            refresh_hz,
        });
    }
    out
}

/// 解析 `1920x1080+0+0` 形式的位置尺寸。
fn parse_geometry(t: &str) -> Option<(u32, u32, i32, i32)> {
    let (wh, pos) = t.split_once('+')?;
    let (w, h) = wh.split_once('x')?;
    let (xs, ys) = pos.split_once('+').unwrap_or((pos, "0"));
    Some((
        w.parse().ok()?,
        h.parse().ok()?,
        xs.parse().ok()?,
        ys.parse().ok()?,
    ))
}

/// 从模式行里取带 `*`（当前模式）的刷新率，例如 `   1920x1080     60.00*+  59.94`。
fn parse_current_rate(line: &str) -> Option<u32> {
    for tok in line.split_whitespace().skip(1) {
        // 形如 `60.02*+`：* 是当前模式，+ 是推荐模式
        if !tok.contains('*') {
            continue;
        }
        let num: String = tok
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let hz: f32 = num.parse().ok()?;
        if hz >= 1.0 {
            return Some(hz.round() as u32);
        }
    }
    None
}

/// 解析 `/sys/class/drm/<connector>/modes` 首行，例如 `1920x1080`。
pub fn parse_sysfs_mode(text: &str) -> Option<(u32, u32)> {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let (w, h) = first.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// 解析 `ifconfig` 输出里的 IPv4 地址（跳过 inet6）。
pub fn parse_ifconfig_inet(text: &str) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("inet ") {
            if let Some(ip) = rest.split_whitespace().next().and_then(|s| s.parse().ok()) {
                out.push(ip);
            }
        }
    }
    out
}

/// 解析 `reg query` 输出里的第一个 REG_DWORD（支持 0x 十六进制）。
pub fn parse_reg_dword(text: &str) -> Option<u32> {
    for line in text.lines() {
        if !line.to_ascii_uppercase().contains("REG_DWORD") {
            continue;
        }
        let v = line.split_whitespace().last()?.trim();
        let n = match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => v.parse().ok()?,
        };
        return Some(n);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const XRANDR: &str = "\
Screen 0: minimum 320 x 200, current 3840 x 1080, maximum 16384 x 16384
eDP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 344mm x 193mm
   1920x1080     60.02*+  59.97    59.96
DP-1 connected 1920x1080+1920+0 (normal left inverted right x axis y axis) 521mm x 293mm
   1920x1080     75.00*+  60.00
HDMI-1 disconnected (normal left inverted right x axis y axis)
";

    #[test]
    fn xrandr_parses_connected_only() {
        let v = parse_xrandr(XRANDR);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "eDP-1");
        assert_eq!((v[0].x, v[0].y, v[0].w, v[0].h), (0, 0, 1920, 1080));
        assert!(v[0].primary);
        assert_eq!(v[0].refresh_hz, Some(60));
        assert_eq!((v[1].x, v[1].y), (1920, 0));
        assert!(!v[1].primary);
        assert_eq!(v[1].refresh_hz, Some(75));
    }

    #[test]
    fn xrandr_ignores_garbage() {
        assert!(parse_xrandr("").is_empty());
        assert!(parse_xrandr("not a display line\n").is_empty());
        assert!(parse_geometry("521mm").is_none());
        assert_eq!(
            parse_geometry("2560x1440+100+50"),
            Some((2560, 1440, 100, 50))
        );
        // 只有 +（推荐）没有 *（当前）时不取刷新率
        assert_eq!(parse_current_rate("   1280x720      60.00+  50.00"), None);
        assert_eq!(parse_current_rate("   1280x720      59.94*+"), Some(60));
    }

    #[test]
    fn sysfs_mode_parses_first_line() {
        assert_eq!(
            parse_sysfs_mode("\n1920x1080\n1280x720\n"),
            Some((1920, 1080))
        );
        assert_eq!(parse_sysfs_mode(""), None);
    }

    #[test]
    fn ifconfig_inet_lines() {
        let text = "\
lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> mtu 16384
\tinet 127.0.0.1 netmask 0xff000000
en0: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500
\tinet 192.168.1.23 netmask 0xffffff00 broadcast 192.168.1.255
\tinet6 fe80::1%en0 prefixlen 64 scopeid 0x4
";
        let v = parse_ifconfig_inet(text);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].to_string(), "127.0.0.1");
        assert_eq!(v[1].to_string(), "192.168.1.23");
    }

    #[test]
    fn reg_dword_hex_and_dec() {
        let hex = "HKEY_CURRENT_USER\\Control Panel\\Desktop\n    LogPixels    REG_DWORD    0x78\n";
        assert_eq!(parse_reg_dword(hex), Some(120));
        let dec = "    LogPixels    REG_DWORD    0x90\n";
        assert_eq!(parse_reg_dword(dec), Some(144));
        assert_eq!(parse_reg_dword("no dword here"), None);
    }
}
