//! macOS 实现。
//!
//! 显示器：core-graphics 的 CGDisplay（active_displays / bounds / pixels_wide / display_mode）
//! 取几何、物理像素与刷新率，scale = 物理宽 / 逻辑宽；光标：CGEvent::location；
//! 休眠抑制：caffeinate 子进程（objc2 无 IOKit 绑定，IOPMAssertion 需额外 IOKit 接口）；
//! 自启动：~/Library/LaunchAgents/com.dffurina.rustynote.plist；
//! 本机 IPv4：ifconfig 输出解析（libc 不是本 target 的依赖）。

use crate::display::DisplayInfo;
use core_graphics::display::CGDisplay;
use core_graphics::event::CGEvent;
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn displays() -> Vec<DisplayInfo> {
    let ids = match CGDisplay::active_displays() {
        Ok(v) => v,
        Err(_) => {
            log::warn!("CGDisplay::active_displays failed");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        let d = CGDisplay::new(*id);
        let b = d.bounds();
        let pw = d.pixels_wide() as u32;
        let ph = d.pixels_high() as u32;
        let lw = b.size.width.max(1.0);
        let scale = (pw as f64 / lw * 4.0).round() as f32 / 4.0;
        let refresh_hz = d
            .display_mode()
            .map(|m| m.refresh_rate())
            .filter(|r| *r >= 1.0)
            .map(|r| r.round() as u32);
        out.push(DisplayInfo {
            id: i as u32,
            name: if d.is_builtin() {
                "Built-in Display".to_string()
            } else {
                format!("Display {}", i + 1)
            },
            x: b.origin.x.round() as i32,
            y: b.origin.y.round() as i32,
            width: pw.max(b.size.width.max(0.0) as u32),
            height: ph.max(b.size.height.max(0.0) as u32),
            scale: if scale > 0.0 { scale } else { 1.0 },
            primary: d.is_main(),
            refresh_hz,
        });
    }
    out
}

pub(crate) fn cursor_position() -> Option<(f64, f64)> {
    let src = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    let ev = CGEvent::new(src).ok()?;
    let p = ev.location();
    Some((p.x, p.y))
}

pub(crate) fn prevent_sleep(prevent: bool) -> Result<(), String> {
    if !prevent {
        return super::keeper::stop();
    }
    // -w <pid>：本进程退出后 caffeinate 自行结束
    let pid = std::process::id().to_string();
    super::keeper::start("caffeinate", &["-dimsu", "-w", pid.as_str()])
}

pub(crate) fn open_in_file_manager(p: &Path) -> Result<(), String> {
    let path = p.display().to_string();
    if p.is_dir() {
        spawn("open", &[path])
    } else {
        spawn("open", &["-R".to_string(), path])
    }
}

pub(crate) fn open_url(u: &str) -> Result<(), String> {
    spawn("open", &[u.to_string()])
}

fn spawn(program: &str, args: &[String]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}

fn plist_path() -> Option<PathBuf> {
    let b = directories::BaseDirs::new()?;
    Some(
        b.home_dir()
            .join("Library/LaunchAgents/com.dffurina.rustynote.plist"),
    )
}

pub(crate) fn autostart_enabled() -> bool {
    plist_path().map(|p| p.is_file()).unwrap_or(false)
}

pub(crate) fn set_autostart(on: bool) -> Result<(), String> {
    let p = plist_path().ok_or_else(|| "no home dir".to_string())?;
    if !on {
        if !p.exists() {
            return Ok(());
        }
        return std::fs::remove_file(&p).map_err(|e| format!("remove plist: {e}"));
    }
    if let Some(dir) = p.parent() {
        crate::paths::ensure_dir(dir).map_err(|e| format!("mkdir: {e}"))?;
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>Label</key><string>com.dffurina.rustynote</string>\n\
         \x20 <key>ProgramArguments</key><array><string>{}</string></array>\n\
         \x20 <key>RunAtLoad</key><true/>\n\
         </dict>\n\
         </plist>\n",
        exe.display()
    );
    std::fs::write(&p, xml).map_err(|e| format!("write plist: {e}"))
}

pub(crate) fn font_dirs() -> Vec<PathBuf> {
    let mut v = vec![
        PathBuf::from("/System/Library/Fonts"),
        PathBuf::from("/System/Library/Fonts/Supplemental"),
        PathBuf::from("/Library/Fonts"),
    ];
    if let Some(b) = directories::BaseDirs::new() {
        v.push(b.home_dir().join("Library/Fonts"));
    }
    v
}

pub(crate) fn cjk_font_files() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/Supplemental/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/System/Library/Fonts/STHeiti Medium.ttc",
        "/Library/Fonts/Arial Unicode.ttf",
        "/System/Library/Fonts/Supplemental/Songti.ttc",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Some(b) = directories::BaseDirs::new() {
        v.push(b.home_dir().join("Library/Fonts/PingFang.ttc"));
    }
    v
}

pub(crate) fn local_ipv4_list() -> Vec<Ipv4Addr> {
    // 无 libc 依赖：解析 ifconfig 输出（en0/en1/bridge* 等）
    let out = match Command::new("/sbin/ifconfig").arg("-a").output() {
        Ok(o) => o,
        Err(_) => match Command::new("ifconfig").arg("-a").output() {
            Ok(o) => o,
            Err(e) => {
                log::warn!("ifconfig spawn failed: {e}");
                return Vec::new();
            }
        },
    };
    if !out.status.success() {
        log::warn!("ifconfig exited with {}", out.status);
        return Vec::new();
    }
    crate::parse::parse_ifconfig_inet(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_candidates_are_absolute() {
        for p in cjk_font_files() {
            assert!(p.is_absolute(), "{}", p.display());
        }
    }

    #[test]
    fn ifconfig_parse_is_wired() {
        let _ = local_ipv4_list();
    }
}
