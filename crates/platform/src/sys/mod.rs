//! 平台实现分派：每个目标 os 一个文件，接口一致。

#[cfg(target_os = "windows")]
#[path = "win.rs"]
mod imp;

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod imp;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod imp;

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
#[path = "other.rs"]
mod imp;

pub(crate) use imp::*;

/// Unix 上用一个子进程持有休眠抑制（caffeinate / systemd-inhibit）。
#[cfg(unix)]
pub(crate) mod keeper {
    use std::process::{Child, Command};
    use std::sync::{Mutex, OnceLock};

    fn slot() -> &'static Mutex<Option<Child>> {
        static S: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(None))
    }

    /// 启动抑制进程，已存在则复用；外部工具缺失时退化为无操作。
    pub(crate) fn start(program: &str, args: &[&str]) -> Result<(), String> {
        let mut g = slot().lock().map_err(|e| format!("lock poisoned: {e}"))?;
        if g.is_some() {
            return Ok(());
        }
        match Command::new(program).args(args).spawn() {
            Ok(c) => {
                *g = Some(c);
                Ok(())
            }
            Err(e) => {
                log::warn!("{program} spawn failed: {e}");
                Ok(())
            }
        }
    }

    /// 结束抑制进程。
    pub(crate) fn stop() -> Result<(), String> {
        let mut g = slot().lock().map_err(|e| format!("lock poisoned: {e}"))?;
        if let Some(mut c) = g.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        Ok(())
    }
}
