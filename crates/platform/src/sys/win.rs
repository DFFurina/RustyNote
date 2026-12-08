//! Windows 实现。
//!
//! 显示器：EnumDisplayMonitors + GetMonitorInfoW + GetDpiForMonitor（取不到 DPI 时退到
//! 注册表 LogPixels，兜底 GetSystemMetrics）；光标：GetCursorPos；
//! 休眠抑制：SetThreadExecutionState（手工声明，避免引入 Win32_System_Power feature）；
//! 自启动：HKCU\...\Run 注册表键，通过 `reg` 命令读写；
//! 本机 IPv4：GetAdaptersInfo + IP_ADAPTER_INFO（该结构不需要 WinSock feature）。

use crate::display::DisplayInfo;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW, ENUM_CURRENT_SETTINGS,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::NetworkManagement::IpHelper::{GetAdaptersInfo, IP_ADAPTER_INFO};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CMONITORS, SM_CXSCREEN, SM_CYSCREEN,
};

/// MONITORINFOF_PRIMARY。
const MONITORINFOF_PRIMARY: u32 = 1;

/// 枚举回调的载体。
struct EnumCtx {
    out: Vec<DisplayInfo>,
}

unsafe extern "system" fn monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    unsafe {
        let ctx = &mut *(data.0 as *mut EnumCtx);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
            return BOOL(1);
        }
        let rc = mi.monitorInfo.rcMonitor;
        let end = mi
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(mi.szDevice.len());
        let name = String::from_utf16_lossy(&mi.szDevice[..end]);
        let id = ctx.out.len() as u32;
        ctx.out.push(DisplayInfo {
            id,
            name: if name.is_empty() {
                format!("Display {id}")
            } else {
                name.clone()
            },
            x: rc.left,
            y: rc.top,
            width: (rc.right - rc.left).max(0) as u32,
            height: (rc.bottom - rc.top).max(0) as u32,
            scale: dpi_of(hmon) as f32 / 96.0,
            primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            refresh_hz: refresh_of(&name),
        });
        BOOL(1)
    }
}

fn dpi_of(hmon: HMONITOR) -> u32 {
    let (mut x, mut y) = (0u32, 0u32);
    match unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => x,
        _ => 96,
    }
}

fn refresh_of(name: &str) -> Option<u32> {
    if name.is_empty() {
        return None;
    }
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut dm = DEVMODEW::default();
    dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) };
    // 0 / 1 表示"硬件默认"，不当作真实刷新率
    if ok.as_bool() && dm.dmDisplayFrequency > 1 {
        Some(dm.dmDisplayFrequency)
    } else {
        None
    }
}

pub(crate) fn displays() -> Vec<DisplayInfo> {
    let mut ctx = EnumCtx { out: Vec::new() };
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(monitor_cb),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        )
    };
    if !ok.as_bool() || ctx.out.is_empty() {
        log::warn!("EnumDisplayMonitors failed, falling back to GetSystemMetrics");
        return fallback_displays();
    }
    // 进程不是 DPI 感知时所有显示器都会报 96，用注册表 LogPixels 兜底
    if ctx.out.iter().all(|d| (d.scale - 1.0).abs() < 1e-3) {
        if let Some(dpi) = registry_dpi() {
            if dpi > 96 {
                for d in &mut ctx.out {
                    d.scale = dpi as f32 / 96.0;
                }
            }
        }
    }
    ctx.out
}

fn fallback_displays() -> Vec<DisplayInfo> {
    let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(0) as u32;
    let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(0) as u32;
    let n = unsafe { GetSystemMetrics(SM_CMONITORS) }.max(1) as u32;
    let scale = registry_dpi().map(|d| d as f32 / 96.0).unwrap_or(1.0);
    (0..n)
        .map(|i| DisplayInfo {
            id: i,
            name: format!("Display {i}"),
            x: w as i32 * i as i32,
            y: 0,
            width: w,
            height: h,
            scale,
            primary: i == 0,
            refresh_hz: None,
        })
        .collect()
}

/// HKCU\Control Panel\Desktop 的 LogPixels（96 = 100%）。
fn registry_dpi() -> Option<u32> {
    let out = Command::new("reg")
        .args(["query", r"HKCU\Control Panel\Desktop", "/v", "LogPixels"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    crate::parse::parse_reg_dword(&String::from_utf8_lossy(&out.stdout))
}

pub(crate) fn cursor_position() -> Option<(f64, f64)> {
    let mut p = POINT::default();
    match unsafe { GetCursorPos(&mut p) } {
        Ok(()) => Some((p.x as f64, p.y as f64)),
        Err(e) => {
            log::warn!("GetCursorPos failed: {e}");
            None
        }
    }
}

const ES_CONTINUOUS: u32 = 0x8000_0000;
const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

// 手工声明：windows crate 里该函数在 Win32_System_Power 之下，本 crate 未启用该 feature。
#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(flags: u32) -> u32;
}

pub(crate) fn prevent_sleep(prevent: bool) -> Result<(), String> {
    let flags = if prevent {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // 必须在同一线程持续生效，调用方负责在线程存活期内保持 prevent 状态
    let prev = unsafe { SetThreadExecutionState(flags) };
    if prev == 0 {
        Err("SetThreadExecutionState failed".to_string())
    } else {
        Ok(())
    }
}

pub(crate) fn open_in_file_manager(p: &Path) -> Result<(), String> {
    if p.is_dir() {
        spawn("explorer", &[p.display().to_string()])
    } else {
        spawn("explorer", &[format!("/select,{}", p.display())])
    }
}

pub(crate) fn open_url(u: &str) -> Result<(), String> {
    // 走 rundll32 避免 cmd 对 URL 里 & 的转义问题
    spawn(
        "rundll32",
        &["url.dll,FileProtocolHandler".to_string(), u.to_string()],
    )
}

fn spawn(program: &str, args: &[String]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "RustyNote";

pub(crate) fn autostart_enabled() -> bool {
    match Command::new("reg")
        .args(["query", RUN_KEY, "/v", RUN_VALUE])
        .output()
    {
        Ok(o) => o.status.success(),
        Err(e) => {
            log::warn!("reg query failed: {e}");
            false
        }
    }
}

pub(crate) fn set_autostart(on: bool) -> Result<(), String> {
    if !on && !autostart_enabled() {
        return Ok(());
    }
    let out = if on {
        let exe = std::env::current_exe()
            .map_err(|e| format!("current_exe: {e}"))?
            .display()
            .to_string();
        Command::new("reg")
            .args([
                "add", RUN_KEY, "/v", RUN_VALUE, "/t", "REG_SZ", "/d", &exe, "/f",
            ])
            .output()
    } else {
        Command::new("reg")
            .args(["delete", RUN_KEY, "/v", RUN_VALUE, "/f"])
            .output()
    };
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("reg exited with {}", o.status)),
        Err(e) => Err(format!("reg spawn failed: {e}")),
    }
}

pub(crate) fn font_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(PathBuf::from(w).join("Fonts"));
    }
    v.push(PathBuf::from(r"C:\Windows\Fonts"));
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        v.push(PathBuf::from(la).join(r"Microsoft\Windows\Fonts"));
    }
    v.dedup();
    v
}

pub(crate) fn cjk_font_files() -> Vec<PathBuf> {
    const FILES: [&str; 10] = [
        "msyh.ttc",
        "msyhbd.ttc",
        "msyhl.ttc",
        "msjh.ttc",
        "simhei.ttf",
        "simsun.ttc",
        "simkai.ttf",
        "simfang.ttf",
        "Deng.ttf",
        "DengXian.ttf",
    ];
    let dirs = font_dirs();
    let mut v = Vec::new();
    for d in &dirs {
        for f in FILES {
            v.push(d.join(f));
        }
    }
    v
}

pub(crate) fn local_ipv4_list() -> Vec<Ipv4Addr> {
    let mut size: u32 = 0;
    // 第一次调用只为拿缓冲大小
    unsafe { GetAdaptersInfo(None, &mut size) };
    if size == 0 {
        log::warn!("GetAdaptersInfo size probe failed");
        return Vec::new();
    }
    // 用 u64 缓冲保证指针对齐
    let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
    let mut size2 = (buf.len() * 8) as u32;
    let rc = unsafe { GetAdaptersInfo(Some(buf.as_mut_ptr() as *mut IP_ADAPTER_INFO), &mut size2) };
    if rc != 0 {
        log::warn!("GetAdaptersInfo failed: {rc}");
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut cur = buf.as_ptr() as *const IP_ADAPTER_INFO;
    let mut guard = 0;
    while !cur.is_null() && guard < 256 {
        guard += 1;
        let adapter = unsafe { &*cur };
        let mut addr: *const windows::Win32::NetworkManagement::IpHelper::IP_ADDR_STRING =
            &adapter.IpAddressList;
        let mut g2 = 0;
        while !addr.is_null() && g2 < 64 {
            g2 += 1;
            let s = unsafe { &*addr };
            let txt = cstr_i8(&s.IpAddress.String);
            if let Ok(ip) = txt.parse::<Ipv4Addr>() {
                out.push(ip);
            }
            addr = s.Next;
        }
        cur = adapter.Next;
    }
    out
}

/// 把 [i8; 16] 的 NUL 结尾字符串转成 String。
fn cstr_i8(buf: &[i8; 16]) -> String {
    let bytes: Vec<u8> = buf
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).to_string()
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
    fn cstr_from_i8_handles_nul() {
        let mut buf = [0i8; 16];
        for (i, b) in b"192.168.1.9".iter().enumerate() {
            buf[i] = *b as i8;
        }
        assert_eq!(cstr_i8(&buf), "192.168.1.9");
    }

    #[test]
    fn local_ipv4_probe_does_not_panic() {
        for ip in local_ipv4_list() {
            assert!(!ip.is_loopback());
        }
    }
}
