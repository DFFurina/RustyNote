//! 网页 / iOS 客户端投屏入口。
//!
//! 与局域网那条路（`disc` + `wire` + `frag`）**并列**：
//!
//! * 局域网那条：**装了 RustyNote 的设备之间互投**（桌面 ↔ 桌面）
//! * 本模块：**任何设备用浏览器投进来**
//!
//! 为什么要有这条：课堂里让学生装 App 是不现实的，**开网页是现实的**。
//!
//! iOS 是例外 —— 系统不允许网页录屏（`getDisplayMedia` 在 iPhone 上不可用），
//! 所以 iPhone 单独做一个客户端（ReplayKit）。**但它和网页共用本模块的协议
//! 与接收路径**，Host 侧只有一条解码路径。

pub mod proto;
pub mod server;

/// 默认端口。HTTPS 与 WebSocket **共用同一个端口**（WS 就是 HTTP 升级出来的）。
///
/// 与局域网投屏那三个端口（47110 信令 / 47111 媒体 / 47112 发现）不冲突：
/// 那些是设备间互投，这个是给浏览器用的。选 47180 是为了三者在同一段里，
/// 便于写防火墙规则。
pub const DEFAULT_WEB_PORT: u16 = 47180;

/// 内嵌的客户端页面。
///
/// **不落盘、不联网取** —— 老师电脑只要能起服务就能把页面发出去，
/// 这符合"离线可用"的前提。
pub const PAGE_HTML: &str = include_str!("page.html");

/// 网页客户端入口的配置。
#[derive(Debug, Clone)]
pub struct WebConfig {
    /// 监听端口。
    pub port: u16,
    /// 配对码。**与局域网投屏共用同一个**，老师只需念一个码。
    pub pin: String,
    /// 是否允许网页投屏。
    ///
    /// **默认关闭**：老师要主动开。否则电脑一开服务，同一个网络里谁都能投上来。
    pub enabled: bool,
    /// 目标帧率上限，握手时告诉客户端。
    pub fps: u32,
    /// 档位名，握手时告诉客户端（与 `QualityPreset` 的 Debug 名一致）。
    pub quality: String,
}

impl Default for WebConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_WEB_PORT,
            pin: String::new(),
            enabled: false,
            fps: 15,
            quality: "High".into(),
        }
    }
}

impl WebConfig {
    /// 拼出给用户念的访问地址（局域网 IP + 端口）。
    pub fn url_for(&self, ip: &str) -> String {
        format!("https://{ip}:{}", self.port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_disabled_and_uses_the_documented_port() {
        let c = WebConfig::default();
        // 默认必须是关的：开了就等于同一个网络里谁都能投上来
        assert!(!c.enabled, "网页投屏默认应关闭");
        assert_eq!(c.port, DEFAULT_WEB_PORT);
        assert_eq!(DEFAULT_WEB_PORT, 47180);
    }

    #[test]
    fn page_is_embedded_and_nonempty() {
        // 页面是 include_str! 进来的 —— 它必须在编译期内嵌，不能是运行期读文件
        assert!(PAGE_HTML.len() > 500, "内嵌页面不该是空的");
        assert!(PAGE_HTML.contains("<!DOCTYPE html>"));
        assert!(PAGE_HTML.contains("getDisplayMedia"), "页面里应有录屏入口");
        assert!(PAGE_HTML.contains("getUserMedia"), "页面里应有摄像头入口");
    }

    #[test]
    fn page_says_ios_limitation_out_loud() {
        // iPhone 不能录屏这条，要在**页面上**告诉用户，而不是等它点了才报错
        assert!(
            PAGE_HTML.contains("iPhone") || PAGE_HTML.contains("系统不允许"),
            "页面应说明 iPhone 的限制"
        );
    }

    #[test]
    fn url_uses_https() {
        let c = WebConfig::default();
        let u = c.url_for("192.168.1.5");
        // 必须是 https —— getDisplayMedia 只在安全上下文可用
        assert!(u.starts_with("https://"), "实际：{u}");
        assert!(u.contains("192.168.1.5"));
    }
}
