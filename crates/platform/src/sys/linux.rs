//! Linux 实现。
//!
//! 显示器：优先 `xrandr --query`，失败（Wayland / 无 X）时读 `/sys/class/drm/<连接器>/modes`，
//! 缩放系数取 GDK_SCALE 环境变量；光标：xdotool 子进程，无工具时返回 None；
//! 休眠抑制：systemd-inhibit 子进程；自启动：~/.config/autostart/*.desktop；
//! 本机 IPv4：libc getifaddrs。

use crate::display::DisplayInfo;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// GDK_SCALE（1..4），无设置时为 1.0。
fn gdk_scale() -> f32 {
    std::env::var("GDK_SCALE")
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|s| (1.0..=4.0).contains(s))
        .unwrap_or(1.0)
}

pub(crate) fn displays() -> Vec<DisplayInfo> {
    if let Some(v) = xrandr_displays() {
        return v;
    }
    let v = drm_displays();
    if v.is_empty() {
        log::warn!("no display found via xrandr or /sys/class/drm");
    }
    v
}

fn xrandr_displays() -> Option<Vec<DisplayInfo>> {
    let out = Command::new("xrandr").arg("--query").output().ok()?;
    if !out.status.success() {
        log::warn!("xrandr exited with {}", out.status);
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let raw = crate::parse::parse_xrandr(&text);
    if raw.is_empty() {
        return None;
    }
    let scale = gdk_scale();
    let mut v: Vec<DisplayInfo> = raw
        .into_iter()
        .enumerate()
        .map(|(i, r)| DisplayInfo {
            id: i as u32,
            name: r.name,
            x: r.x,
            y: r.y,
            width: r.w,
            height: r.h,
            scale,
            primary: r.primary,
            refresh_hz: r.refresh_hz,
        })
        .collect();
    if !v.iter().any(|d| d.primary) {
        if let Some(d) = v.first_mut() {
            d.primary = true;
        }
    }
    Some(v)
}

fn drm_displays() -> Vec<DisplayInfo> {
    let mut out = Vec::new();
    let root = Path::new("/sys/class/drm");
    let entries = match std::fs::read_dir(root) {
        Ok(e) => e,
        Err(e) => {
            log::warn!("read_dir {root:?} failed: {e}");
            return out;
        }
    };
    let scale = gdk_scale();
    let mut x_cursor = 0i32;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        // 只取 cardN-<连接器>，跳过 cardN 与 renderD*
        if !name.starts_with("card") || !name.contains('-') {
            continue;
        }
        let dir = e.path();
        let status = std::fs::read_to_string(dir.join("status")).unwrap_or_default();
        if status.trim() != "connected" {
            continue;
        }
        let modes = std::fs::read_to_string(dir.join("modes")).unwrap_or_default();
        let Some((w, h)) = crate::parse::parse_sysfs_mode(&modes) else {
            continue;
        };
        let id = out.len() as u32;
        out.push(DisplayInfo {
            id,
            name: name
                .split_once('-')
                .map(|(_, c)| c.to_string())
                .unwrap_or(name),
            x: x_cursor,
            y: 0,
            width: w,
            height: h,
            scale,
            primary: id == 0,
            refresh_hz: None,
        });
        x_cursor += w as i32;
    }
    out
}

/// 光标位置：X11 下用 xdotool，取不到返回 None。
pub(crate) fn cursor_position() -> Option<(f64, f64)> {
    let out = Command::new("xdotool")
        .arg("getmouselocation")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut x = None;
    let mut y = None;
    for tok in text.split_whitespace() {
        if let Some(v) = tok.strip_prefix("x:") {
            x = v.parse::<f64>().ok();
        } else if let Some(v) = tok.strip_prefix("y:") {
            y = v.parse::<f64>().ok();
        }
    }
    match (x, y) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => {
            log::debug!("xdotool output not parseable: {text}");
            None
        }
    }
}

pub(crate) fn prevent_sleep(prevent: bool) -> Result<(), String> {
    if !prevent {
        return super::keeper::stop();
    }
    super::keeper::start(
        "systemd-inhibit",
        &[
            "--what=idle:sleep",
            "--why=RustyNote presenting",
            "--mode=block",
            "sleep",
            "infinity",
        ],
    )
}

pub(crate) fn open_in_file_manager(p: &Path) -> Result<(), String> {
    let target = if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent().unwrap_or(Path::new(".")).to_path_buf()
    };
    spawn("xdg-open", &[target.display().to_string()])
}

pub(crate) fn open_url(u: &str) -> Result<(), String> {
    spawn("xdg-open", &[u.to_string()])
}

fn spawn(program: &str, args: &[String]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}

fn desktop_file() -> Option<PathBuf> {
    let b = directories::BaseDirs::new()?;
    Some(b.config_dir().join("autostart/rustynote.desktop"))
}

pub(crate) fn autostart_enabled() -> bool {
    desktop_file().map(|p| p.is_file()).unwrap_or(false)
}

pub(crate) fn set_autostart(on: bool) -> Result<(), String> {
    let p = desktop_file().ok_or_else(|| "no config dir".to_string())?;
    if !on {
        if !p.exists() {
            return Ok(());
        }
        return std::fs::remove_file(&p).map_err(|e| format!("remove desktop file: {e}"));
    }
    if let Some(dir) = p.parent() {
        crate::paths::ensure_dir(dir).map_err(|e| format!("mkdir: {e}"))?;
    }
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let body = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=RustyNote\n\
         Comment=RustyNote whiteboard\n\
         Exec={}\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::write(&p, body).map_err(|e| format!("write desktop file: {e}"))
}

pub(crate) fn font_dirs() -> Vec<PathBuf> {
    let mut v = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        PathBuf::from("/usr/share/fonts/truetype"),
    ];
    if let Some(b) = directories::BaseDirs::new() {
        v.push(b.home_dir().join(".local/share/fonts"));
        v.push(b.home_dir().join(".fonts"));
    }
    v
}

pub(crate) fn cjk_font_files() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
        "/usr/share/fonts/truetype/arphic/ukai.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    // 发行版路径各异，再问一次 fontconfig
    for pat in ["sans-serif:lang=zh-cn", "sans-serif:lang=zh"] {
        if let Some(p) = fc_match(pat) {
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

fn fc_match(pattern: &str) -> Option<PathBuf> {
    let out = Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

pub(crate) fn local_ipv4_list() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
        log::warn!("getifaddrs failed");
        return out;
    }
    let mut cur = ifap;
    let mut guard = 0;
    while !cur.is_null() && guard < 512 {
        guard += 1;
        unsafe {
            let ifa = &*cur;
            if !ifa.ifa_addr.is_null() {
                let sa = &*ifa.ifa_addr;
                let up = ifa.ifa_flags & libc::IFF_UP as u32 != 0;
                if up && sa.sa_family as i32 == libc::AF_INET {
                    let sin = ifa.ifa_addr as *const libc::sockaddr_in;
                    out.push(Ipv4Addr::from(u32::from_be((*sin).sin_addr.s_addr)));
                }
            }
            cur = ifa.ifa_next;
        }
    }
    unsafe { libc::freeifaddrs(ifap) };
    out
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
    fn gdk_scale_is_sane() {
        let s = gdk_scale();
        assert!((1.0..=4.0).contains(&s));
    }
}
