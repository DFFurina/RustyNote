//! 离线热点控制：Windows 用 netsh 承载网络，macOS 用 Internet Sharing，Linux 用 nmcli。
//!
//! 全部通过外部命令封装实现，失败返回明确错误；不访问公网。

use std::net::IpAddr;
use std::process::Command;

use crate::err::CastError;
use crate::net;

/// 热点信息。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HotspotInfo {
    pub ssid: String,
    pub password: String,
    pub active: bool,
    pub ip: Option<IpAddr>,
}

/// 热点控制器。
pub struct HotspotController;

impl HotspotController {
    /// 当前平台是否具备可控热点能力。
    pub fn available() -> bool {
        platform::available()
    }

    /// 读取当前热点状态；未开启或不可用时返回 None。
    pub fn current() -> Option<HotspotInfo> {
        platform::current()
    }

    /// 开启热点。
    pub fn enable(ssid: &str, password: &str) -> Result<HotspotInfo, CastError> {
        if ssid.is_empty() {
            return Err(CastError::Hotspot("SSID 不能为空".into()));
        }
        if password.len() < 8 {
            return Err(CastError::Hotspot("密码至少 8 位".into()));
        }
        platform::enable(ssid, password)
    }

    /// 关闭热点。
    pub fn disable() -> Result<(), CastError> {
        platform::disable()
    }

    /// 热点不可用时的**具体原因**，用来在界面上给出可执行的替代路径。
    ///
    /// 为什么需要它：Windows 从 1809 起移除了 `netsh wlan hostednetwork`
    /// （移动热点改由系统设置 / WinRT 提供），所以 `available()` 在多数现代
    /// 机器上恒为 false。只说「不支持」，用户没法办；得告诉他改用什么。
    ///
    /// WinRT 那条路（`NetworkOperatorTetheringManager`）本 crate **没有走**：
    /// `windows` 0.62 只生成了它的实例方法，**没有**静态工厂
    /// `GetTetheringManagerForCurrentApp`，拿不到 manager 对象就调不了
    /// `StartTetheringAsync`，手写 WinRT ABI 的代价高于收益。
    pub fn unavailable_reason() -> Option<String> {
        // 只有 Windows 需要解释「为什么不可用」——mac/Linux 的判断本来就够直接
        // （看命令在不在）。按 cfg 分支，省得给另外三个 platform 文件各塞一个空实现。
        // 两个块都是**尾表达式**，别写 `return`（clippy 的 needless_return 会拦）。
        #[cfg(windows)]
        {
            platform::unavailable_reason()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

/// 运行外部命令，返回合并输出；退出码非 0 视为失败。
pub fn run(cmd: &str, args: &[&str]) -> Result<String, CastError> {
    let out = spawn(cmd, args)?;
    if !out.0 {
        return Err(CastError::Hotspot(format!(
            "{cmd} {} 失败：{}",
            args.join(" "),
            out.1.trim()
        )));
    }
    Ok(out.1)
}

/// 运行外部命令但不检查退出码；命令本身不存在返回 None。
pub fn run_soft(cmd: &str, args: &[&str]) -> Option<String> {
    spawn(cmd, args).ok().map(|(_, s)| s)
}

fn spawn(cmd: &str, args: &[&str]) -> Result<(bool, String), CastError> {
    let mut c = Command::new(cmd);
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW：避免弹出控制台窗口。
        c.creation_flags(0x0800_0000);
    }
    let out = c
        .output()
        .map_err(|e| CastError::Hotspot(format!("无法执行 {cmd}：{e}")))?;
    let mut s = String::from_utf8_lossy(&out.stdout).to_string();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), s))
}

/// 从 netsh `show hostednetwork` 输出中解析 `(SSID, 是否已启动)`。
pub fn parse_hostednetwork(text: &str) -> (Option<String>, Option<bool>) {
    let mut ssid = None;
    let mut active = None;
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let (k, v) = match l.split_once(':') {
            Some(kv) => kv,
            None => continue,
        };
        let key = k.trim().to_lowercase();
        let val = v.trim().trim_matches('"').to_string();
        let vlow = val.to_lowercase();
        if key.starts_with("ssid") {
            if !val.is_empty() {
                ssid = Some(val);
            }
            continue;
        }
        if key.contains("status") || key.contains("状态") {
            let started = vlow.contains("started")
                || vlow.contains("已启动")
                || vlow.contains("正在运行")
                || vlow.contains("running");
            let stopped = vlow.contains("not started")
                || vlow.contains("未启动")
                || vlow.contains("已停止")
                || vlow.contains("stopped");
            active = Some(started && !stopped);
        }
    }
    (ssid, active)
}

/// 从 nmcli 连接表里找出热点连接名（`NAME:TYPE` 每行一条）。
pub fn parse_nmcli_hotspot(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split(':');
        let name = it.next().unwrap_or("").trim();
        let ty = it.next().unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        if ty.starts_with("802-11-wireless") || ty == "wifi" {
            let n = name.to_lowercase();
            if n.contains("hotspot") || n.contains("ap") || name.contains("热点") {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// 热点地址推断：优先使用大网段地址（NetworkManager 热点默认 10.42.0.1）。
fn guess_hotspot_ip() -> Option<IpAddr> {
    let locals = net::local_ip_list();
    locals
        .iter()
        .find(|ip| ip.to_string().starts_with("10.42."))
        .or_else(|| {
            locals.iter().find(|ip| {
                ip.to_string().starts_with("192.168.137.")
                    || ip.to_string().starts_with("192.168.0.1")
            })
        })
        .copied()
}

#[cfg(windows)]
mod platform {
    use super::*;

    pub fn available() -> bool {
        match run_soft("netsh", &["wlan", "show", "hostednetwork"]) {
            Some(out) => {
                let l = out.to_lowercase();
                let unsupported = l.contains("not supported")
                    || l.contains("不支持")
                    || l.contains("服务尚未启动")
                    || l.contains("service is not running");
                !unsupported
            }
            None => false,
        }
    }

    /// Windows 上的具体原因：分开「系统已移除该功能」与「服务没起来」两种，
    /// 因为两者的出路不同（前者只能用手机热点/系统设置，后者修服务即可）。
    pub fn unavailable_reason() -> Option<String> {
        let out = run_soft("netsh", &["wlan", "show", "hostednetwork"])?;
        classify_hostednetwork(&out)
    }

    /// 从 `netsh wlan show hostednetwork` 的输出判断开不了热点的原因（纯函数）。
    pub fn classify_hostednetwork(text: &str) -> Option<String> {
        let l = text.to_lowercase();
        if l.contains("not supported") || l.contains("不支持") {
            return Some(
                "这台 Windows 已移除 netsh 承载网络（1809 起移动热点改由系统设置提供）。\
                 替代做法：① 用手机开热点、让两台设备接入同一网络；② 或在「设置 → \
                 网络和 Internet → 移动热点」里手动打开。之后在本机投屏面板的\
                 「直连地址」里填对方 IP 即可连上（那条路不依赖自动发现）。"
                    .to_string(),
            );
        }
        if l.contains("服务尚未启动") || l.contains("service is not running") {
            return Some(
                "WLAN AutoConfig 服务没在运行，承载网络起不来。可以在「服务」里启动它，\
                 或直接用手机热点 + 手输 IP 直连。"
                    .to_string(),
            );
        }
        None
    }

    pub fn current() -> Option<HotspotInfo> {
        let out = run_soft("netsh", &["wlan", "show", "hostednetwork"])?;
        let (ssid, active) = parse_hostednetwork(&out);
        let active = active?;
        Some(HotspotInfo {
            ssid: ssid.unwrap_or_else(|| "RustyNote".to_string()),
            password: String::new(),
            active,
            ip: if active { guess_hotspot_ip() } else { None },
        })
    }

    pub fn enable(ssid: &str, password: &str) -> Result<HotspotInfo, CastError> {
        run(
            "netsh",
            &[
                "wlan",
                "set",
                "hostednetwork",
                "mode=allow",
                &format!("ssid={ssid}"),
                &format!("key={password}"),
            ],
        )?;
        run("netsh", &["wlan", "start", "hostednetwork"])?;
        Ok(HotspotInfo {
            ssid: ssid.to_string(),
            password: password.to_string(),
            active: true,
            ip: guess_hotspot_ip(),
        })
    }

    pub fn disable() -> Result<(), CastError> {
        run("netsh", &["wlan", "stop", "hostednetwork"])?;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;

    const PLIST: &str = "/Library/Preferences/SystemConfiguration/com.apple.nat.plist";

    pub fn available() -> bool {
        run_soft("/usr/sbin/networksetup", &["-listallhardwareports"]).is_some()
    }

    pub fn current() -> Option<HotspotInfo> {
        // 互联网共享会创建 bridge100。
        let out = run_soft("/sbin/ifconfig", &["bridge100"])?;
        let active = out.contains("inet ");
        let ip = if active { guess_hotspot_ip() } else { None };
        let ssid = run_soft("/usr/sbin/networksetup", &["-getairportnetwork", "en0"])
            .and_then(|s| s.split(':').nth(1).map(|v| v.trim().to_string()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "RustyNote".to_string());
        Some(HotspotInfo {
            ssid,
            password: String::new(),
            active,
            ip,
        })
    }

    pub fn enable(ssid: &str, password: &str) -> Result<HotspotInfo, CastError> {
        // Apple 未提供关闭 / 开启互联网共享的官方命令，这里尽力用 PlistBuddy 改写并重载服务。
        run(
            "sudo",
            &[
                "-n",
                "/usr/libexec/PlistBuddy",
                "-c",
                "set :NAT:Enabled 1",
                PLIST,
            ],
        )?;
        let _ = run_soft(
            "sudo",
            &[
                "-n",
                "/usr/libexec/PlistBuddy",
                "-c",
                &format!("set :NAT:AirPort:NetworkName {ssid}"),
                PLIST,
            ],
        );
        run(
            "sudo",
            &["-n", "launchctl", "stop", "com.apple.InternetSharing"],
        )?;
        run(
            "sudo",
            &["-n", "launchctl", "start", "com.apple.InternetSharing"],
        )?;
        Ok(HotspotInfo {
            ssid: ssid.to_string(),
            password: password.to_string(),
            active: true,
            ip: guess_hotspot_ip(),
        })
    }

    pub fn disable() -> Result<(), CastError> {
        run(
            "sudo",
            &[
                "-n",
                "/usr/libexec/PlistBuddy",
                "-c",
                "set :NAT:Enabled 0",
                PLIST,
            ],
        )?;
        run(
            "sudo",
            &["-n", "launchctl", "stop", "com.apple.InternetSharing"],
        )?;
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use super::*;

    const CONN: &str = "Hotspot";

    pub fn available() -> bool {
        run_soft("nmcli", &["--version"]).is_some()
    }

    pub fn current() -> Option<HotspotInfo> {
        let out = run_soft(
            "nmcli",
            &["-t", "-f", "NAME,TYPE", "connection", "show", "--active"],
        )?;
        let name = parse_nmcli_hotspot(&out)?;
        let active = !name.is_empty();
        Some(HotspotInfo {
            ssid: name,
            password: String::new(),
            active,
            ip: if active { guess_hotspot_ip() } else { None },
        })
    }

    pub fn enable(ssid: &str, password: &str) -> Result<HotspotInfo, CastError> {
        run(
            "nmcli",
            &[
                "device", "wifi", "hotspot", "ssid", ssid, "password", password,
            ],
        )?;
        let _ = run_soft(
            "nmcli",
            &[
                "connection",
                "modify",
                CONN,
                "connection.autoconnect",
                "yes",
            ],
        );
        Ok(HotspotInfo {
            ssid: ssid.to_string(),
            password: password.to_string(),
            active: true,
            ip: guess_hotspot_ip(),
        })
    }

    pub fn disable() -> Result<(), CastError> {
        // **不能写死连接名**：`nmcli device wifi hotspot` 创建的连接叫什么由
        // NetworkManager 决定（"Hotspot" / "hotspot-1" / "Hotspot-2" …），
        // 同名已存在时它会自己加后缀。写死 "Hotspot" 会「能开、关不掉」。
        //
        // 所以先按真实名字找（`current()` 走的也是这条解析），找不到再回退到
        // 约定名——回退是为了兼容极老的 NetworkManager，那里确实叫 "Hotspot"。
        let name = current().map(|h| h.ssid).filter(|s| !s.is_empty());
        let target = name.as_deref().unwrap_or(CONN);
        run("nmcli", &["connection", "down", target])?;
        Ok(())
    }
}

#[cfg(not(any(windows, unix)))]
mod platform {
    use super::*;

    pub fn available() -> bool {
        false
    }

    pub fn current() -> Option<HotspotInfo> {
        None
    }

    pub fn enable(_ssid: &str, _password: &str) -> Result<HotspotInfo, CastError> {
        Err(CastError::Unsupported("当前平台无热点控制实现".into()))
    }

    pub fn disable() -> Result<(), CastError> {
        Err(CastError::Unsupported("当前平台无热点控制实现".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 现代 Windows 上热点开不起来是常态，界面必须说清「为什么」和「怎么办」，
    /// 否则用户只看到「不支持」就只能干等。这里把三种输出钉住。
    #[cfg(windows)]
    #[test]
    fn classify_hostednetwork_explains_why_and_what_to_do() {
        use super::platform::classify_hostednetwork;
        let reason = classify_hostednetwork("not supported").expect("应给出原因");
        assert!(reason.contains("已移除"), "要点明系统已移除该功能");
        assert!(reason.contains("直连地址"), "要给出替代路径");

        let reason = classify_hostednetwork("服务尚未启动").expect("应给出原因");
        assert!(reason.contains("WLAN AutoConfig"), "要指名服务名");

        // 正常输出（承载网络真的可用）不该判成故障
        assert!(classify_hostednetwork("    Status                  : Started\n").is_none());
    }

    #[test]
    fn parse_hostednetwork_english() {
        let s = "Hosted network status\n----------------------------------------\n    Status                  : Started\n    SSID name               : \"RustyNote\"\n    Max number of clients   : 100\n";
        let (ssid, active) = parse_hostednetwork(s);
        assert_eq!(ssid.as_deref(), Some("RustyNote"));
        assert_eq!(active, Some(true));
    }

    #[test]
    fn parse_hostednetwork_chinese_stopped() {
        let s = "承载网络状态\n---------------------------------------------------------\n    状态                       : 未启动\n    SSID 名称                 : \"教室热点\"\n    最大客户端数      : 100\n";
        let (ssid, active) = parse_hostednetwork(s);
        assert_eq!(ssid.as_deref(), Some("教室热点"));
        assert_eq!(active, Some(false));
    }

    #[test]
    fn parse_hostednetwork_garbage() {
        let (ssid, active) = parse_hostednetwork("no key value lines here");
        assert_eq!(ssid, None);
        assert_eq!(active, None);
    }

    #[test]
    fn parse_nmcli_hotspot_line() {
        let s = "Hotspot:802-11-wireless\nWired connection 1:ethernet\n";
        assert_eq!(parse_nmcli_hotspot(s).as_deref(), Some("Hotspot"));
        assert_eq!(parse_nmcli_hotspot("eth0:ethernet\n"), None);
        assert_eq!(parse_nmcli_hotspot(""), None);
    }

    #[test]
    fn enable_validates_arguments() {
        assert!(matches!(
            HotspotController::enable("", "12345678"),
            Err(CastError::Hotspot(_))
        ));
        assert!(matches!(
            HotspotController::enable("AP", "123"),
            Err(CastError::Hotspot(_))
        ));
    }

    #[test]
    fn available_and_current_do_not_panic() {
        let a = HotspotController::available();
        let c = HotspotController::current();
        println!("hotspot available={a} current={c:?}");
        if let Some(info) = c {
            assert!(info.active || !info.active);
        }
    }

    #[test]
    fn run_missing_command_reports_error() {
        let e = run("rustynote-no-such-cmd", &["--x"]);
        assert!(matches!(e, Err(CastError::Hotspot(_))));
        assert!(run_soft("rustynote-no-such-cmd", &["--x"]).is_none());
    }
}
