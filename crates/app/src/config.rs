//! 应用配置：语言、主题、最近文件、窗口状态、投屏偏好。
//!
//! 存成一个 JSON 文件，读写在启动路径上（必须快，所以只是一个小文件的 IO，
//! 不做任何网络与目录扫描）。

use rustynote_ui::Lang;
use std::path::PathBuf;

/// 最近文件上限。
pub const MAX_RECENT: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub lang: Lang,
    pub dark: bool,
    pub fullscreen: bool,
    /// 窗口逻辑尺寸（None = 用屏幕的 80%）。
    pub window: Option<(f32, f32)>,
    pub recent: Vec<PathBuf>,
    pub last_open_dir: Option<PathBuf>,
    pub last_save_dir: Option<PathBuf>,
    pub record_dir: Option<PathBuf>,
    /// 启动时自动恢复上次课件。
    pub restore_last: bool,
    /// 自动保存间隔（秒，0 = 关闭）。
    pub autosave_secs: u32,
    pub cast: crate::cast_bridge::BridgeConfig,
    /// 上次使用的投屏画质。
    pub cast_quality: rustynote_foundation::QualityPreset,
    /// 是否在投屏面板展开时自动开启接收端。
    pub cast_auto_host: bool,
    /// 吸附容差（屏幕像素）。
    pub snap_tolerance: f32,
    /// 是否开启吸附。
    pub snap_enabled: bool,
    /// 是否开启压感。
    pub pressure_enabled: bool,
    /// 默认笔宽。
    pub pen_width: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lang: default_lang(),
            dark: false,
            fullscreen: false,
            window: None,
            recent: Vec::new(),
            last_open_dir: None,
            last_save_dir: None,
            record_dir: None,
            restore_last: false,
            autosave_secs: 120,
            cast: crate::cast_bridge::BridgeConfig::default(),
            cast_quality: rustynote_foundation::QualityPreset::High,
            cast_auto_host: true,
            snap_tolerance: 6.0,
            snap_enabled: true,
            pressure_enabled: true,
            pen_width: 3.0,
        }
    }
}

/// 按系统语言猜一个默认界面语言。
fn default_lang() -> Lang {
    // 不引平台特定 API，用环境变量即可覆盖绝大多数场景
    for k in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(k) {
            let v = v.to_ascii_lowercase();
            if v.contains("zh") {
                return Lang::Zh;
            }
            if !v.is_empty() {
                return Lang::En;
            }
        }
    }
    if cfg!(target_os = "windows") {
        Lang::Zh
    } else {
        Lang::En
    }
}

impl Config {
    /// 配置文件路径。
    pub fn path() -> PathBuf {
        rustynote_platform::app_config_file()
    }

    /// 从磁盘读；失败或不存在时返回默认值（不报错，保证启动不被配置拖慢/拖崩）。
    pub fn load() -> Self {
        let p = Self::path();
        let Ok(text) = std::fs::read_to_string(&p) else {
            return Self::default();
        };
        match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) => Self::from_json(&v),
            Err(e) => {
                log::warn!("配置解析失败，使用默认值：{e}");
                Self::default()
            }
        }
    }

    /// 写回磁盘（原子替换）。
    pub fn save(&self) -> std::io::Result<()> {
        let p = Self::path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(&self.to_json()).unwrap_or_else(|_| "{}".into());
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &p)?;
        Ok(())
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "version": 1,
            "lang": if self.lang == Lang::Zh { "zh" } else { "en" },
            "dark": self.dark,
            "fullscreen": self.fullscreen,
            "window": self.window.map(|(w, h)| vec![w, h]),
            "recent": self.recent.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            "last_open_dir": self.last_open_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
            "last_save_dir": self.last_save_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
            "record_dir": self.record_dir.as_ref().map(|p| p.to_string_lossy().to_string()),
            "restore_last": self.restore_last,
            "autosave_secs": self.autosave_secs,
            "cast_quality": quality_id(self.cast_quality),
            "cast_auto_host": self.cast_auto_host,
            "cast_need_pin": self.cast.need_pin,
            "cast_remote_input": self.cast.allow_remote_input,
            "cast_host_only": self.cast.host_only,
            "snap_tolerance": self.snap_tolerance,
            "snap_enabled": self.snap_enabled,
            "pressure_enabled": self.pressure_enabled,
            "pen_width": self.pen_width,
        })
    }

    fn from_json(v: &serde_json::Value) -> Self {
        let mut c = Self::default();
        if let Some(s) = v.get("lang").and_then(|x| x.as_str()) {
            c.lang = if s == "zh" { Lang::Zh } else { Lang::En };
        }
        c.dark = v.get("dark").and_then(|x| x.as_bool()).unwrap_or(c.dark);
        c.fullscreen = v
            .get("fullscreen")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if let Some(a) = v.get("window").and_then(|x| x.as_array()) {
            if a.len() == 2 {
                if let (Some(w), Some(h)) = (a[0].as_f64(), a[1].as_f64()) {
                    if w > 320.0 && h > 240.0 {
                        c.window = Some((w as f32, h as f32));
                    }
                }
            }
        }
        if let Some(a) = v.get("recent").and_then(|x| x.as_array()) {
            c.recent = a
                .iter()
                .filter_map(|x| x.as_str())
                .map(PathBuf::from)
                .filter(|p| p.exists())
                .take(MAX_RECENT)
                .collect();
        }
        c.last_open_dir = v
            .get("last_open_dir")
            .and_then(|x| x.as_str())
            .map(PathBuf::from)
            .filter(|p| p.exists());
        c.last_save_dir = v
            .get("last_save_dir")
            .and_then(|x| x.as_str())
            .map(PathBuf::from)
            .filter(|p| p.exists());
        c.record_dir = v
            .get("record_dir")
            .and_then(|x| x.as_str())
            .map(PathBuf::from);
        c.restore_last = v
            .get("restore_last")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        c.autosave_secs = v
            .get("autosave_secs")
            .and_then(|x| x.as_u64())
            .unwrap_or(120)
            .min(3600) as u32;
        if let Some(s) = v.get("cast_quality").and_then(|x| x.as_str()) {
            c.cast_quality = quality_from_id(s);
            c.cast.auto_start_quality = c.cast_quality;
        }
        c.cast_auto_host = v
            .get("cast_auto_host")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        c.cast.need_pin = v
            .get("cast_need_pin")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        c.cast.allow_remote_input = v
            .get("cast_remote_input")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        c.cast.host_only = v
            .get("cast_host_only")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        c.snap_tolerance = v
            .get("snap_tolerance")
            .and_then(|x| x.as_f64())
            .unwrap_or(6.0)
            .clamp(0.0, 40.0) as f32;
        c.snap_enabled = v
            .get("snap_enabled")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        c.pressure_enabled = v
            .get("pressure_enabled")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        c.pen_width = v
            .get("pen_width")
            .and_then(|x| x.as_f64())
            .unwrap_or(3.0)
            .clamp(0.5, 64.0) as f32;
        c
    }

    /// 记录一个最近打开的文件（去重、置顶、截断）。
    pub fn push_recent(&mut self, p: PathBuf) {
        self.recent.retain(|x| x != &p);
        self.recent.insert(0, p.clone());
        self.recent.truncate(MAX_RECENT);
        if let Some(dir) = p.parent() {
            self.last_open_dir = Some(dir.to_path_buf());
        }
    }

    /// 清理已经不存在的最近文件。
    pub fn prune_recent(&mut self) {
        self.recent.retain(|p| p.exists());
    }
}

fn quality_id(q: rustynote_foundation::QualityPreset) -> &'static str {
    use rustynote_foundation::QualityPreset as Q;
    match q {
        Q::Ultra => "ultra",
        Q::High => "high",
        Q::Medium => "medium",
        Q::Low => "low",
        Q::Minimal => "minimal",
    }
}

fn quality_from_id(s: &str) -> rustynote_foundation::QualityPreset {
    use rustynote_foundation::QualityPreset as Q;
    match s {
        "ultra" => Q::Ultra,
        "medium" => Q::Medium,
        "low" => Q::Low,
        "minimal" => Q::Minimal,
        _ => Q::High,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_json() {
        let mut c = Config::default();
        c.dark = true;
        c.lang = Lang::En;
        c.pen_width = 5.5;
        c.snap_tolerance = 12.0;
        c.cast_quality = rustynote_foundation::QualityPreset::Ultra;
        c.autosave_secs = 300;
        let j = c.to_json();
        let back = Config::from_json(&j);
        assert!(back.dark);
        assert_eq!(back.lang, Lang::En);
        assert!((back.pen_width - 5.5).abs() < 0.01);
        assert!((back.snap_tolerance - 12.0).abs() < 0.01);
        assert_eq!(
            back.cast_quality,
            rustynote_foundation::QualityPreset::Ultra
        );
        assert_eq!(back.autosave_secs, 300);
    }

    #[test]
    fn bad_values_are_clamped() {
        let j = serde_json::json!({
            "pen_width": 9999.0,
            "snap_tolerance": -5.0,
            "autosave_secs": 999999,
            "window": [10, 10],
        });
        let c = Config::from_json(&j);
        assert!(c.pen_width <= 64.0);
        assert!(c.snap_tolerance >= 0.0);
        assert!(c.autosave_secs <= 3600);
        assert!(c.window.is_none(), "过小的窗口尺寸应被忽略");
    }

    #[test]
    fn push_recent_dedups_and_truncates() {
        let mut c = Config::default();
        for i in 0..20 {
            c.push_recent(PathBuf::from(format!("/tmp/f{i}.rnote")));
        }
        assert_eq!(c.recent.len(), MAX_RECENT);
        assert_eq!(c.recent[0], PathBuf::from("/tmp/f19.rnote"));
        c.push_recent(PathBuf::from("/tmp/f19.rnote"));
        assert_eq!(c.recent.len(), MAX_RECENT);
        assert_eq!(c.recent[0], PathBuf::from("/tmp/f19.rnote"));
    }

    #[test]
    fn quality_ids_are_stable() {
        use rustynote_foundation::QualityPreset as Q;
        for q in Q::ALL {
            assert_eq!(quality_from_id(quality_id(q)), q);
        }
    }

    #[test]
    fn missing_json_fields_keep_defaults() {
        let c = Config::from_json(&serde_json::json!({}));
        assert_eq!(c.lang, Config::default().lang);
        assert!(c.snap_enabled);
    }

    #[test]
    fn config_path_is_absolute() {
        let p = Config::path();
        assert!(p.is_absolute());
        // 目录名按平台惯例：Windows / macOS 用 RustyNote，Linux 用小写 rustynote。
        // 这里比小写形式，别把某个平台的命名习惯写死进断言。
        assert!(
            p.to_string_lossy().to_lowercase().contains("rustynote"),
            "配置路径应落在应用自己的目录下，实际 {p:?}"
        );
        assert!(p.starts_with(rustynote_platform::config_dir()));
        assert_eq!(p.file_name().and_then(|s| s.to_str()), Some("config.json"));
    }
}
