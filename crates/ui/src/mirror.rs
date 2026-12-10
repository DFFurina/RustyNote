//! 投屏面板：状态、配对码 + 二维码、设备列表、画质、实时统计、离线热点、预览。
//!
//! 面板只画内容，放右侧抽屉还是底部抽屉由 `state::show` 决定。

use egui::{Color32, Rect, RichText, Sense, Ui, Vec2};

use rustynote_foundation::{Capabilities, MirrorState, QualityPreset, StatsReport};

use crate::action::{UiAction, UiOutput};
use crate::i18n::{mirror_label, quality_label, Extra, TextKey};
use crate::icons;
use crate::state::{UiCtx, UiState};
use crate::theme::Theme;
use crate::widgets;

/// 投屏面板的全部状态（app 持有并存真）。
#[derive(Debug, Clone, PartialEq)]
pub struct MirrorPanelState {
    pub state: MirrorState,
    pub pin: String,
    pub quality: QualityPreset,
    pub auto_quality: bool,
    pub allow_remote_input: bool,
    pub host_only: bool,
    /// 弱网 / 组播不可用提示；也可承载可恢复错误文案（如抓屏失败仍在重试）。
    /// UI 只把它当警告展示，绝不因此在 UI 侧判定会话已死。
    pub packet_loss_hint: Option<String>,
    pub stats: Option<StatsReport>,
    pub connected_device: Option<String>,
    pub device_count: usize,
    /// 热点**开不了的原因**（None = 可用，或平台没给解释）。有值时界面不再显示
    /// 「开启热点」按钮——那台机器按了必然失败，不如直接说清楚替代路径。
    pub hotspot_reason: Option<String>,
    /// 缩略画面（接收到的首帧），RGBA8。
    pub preview: Option<(u32, u32, Vec<u8>)>,
    /// 是否正在录制投屏流。
    pub recording_stream: bool,
}

impl Default for MirrorPanelState {
    fn default() -> Self {
        Self {
            state: MirrorState::Idle,
            pin: String::new(),
            quality: QualityPreset::High,
            auto_quality: true,
            allow_remote_input: false,
            host_only: true,
            packet_loss_hint: None,
            stats: None,
            connected_device: None,
            device_count: 0,
            hotspot_reason: None,
            preview: None,
            recording_stream: false,
        }
    }
}

/// 状态徽标文案与颜色。
pub fn state_badge(lang: crate::i18n::Lang, s: MirrorState, t: &Theme) -> (&'static str, Color32) {
    let col = state_color(s, t);
    (mirror_label(lang, s), col)
}

/// 状态颜色。
pub fn state_color(s: MirrorState, t: &Theme) -> Color32 {
    match s {
        MirrorState::Idle => t.fg_dim,
        MirrorState::WaitingDevice => t.warn,
        MirrorState::Handshaking | MirrorState::Negotiating => t.warn,
        MirrorState::Streaming => t.ok,
        MirrorState::Degraded => t.warn,
        MirrorState::Disconnected => t.fg_dim,
        MirrorState::Failed => t.danger,
    }
}

/// 是否为「可恢复」状态：UI 只作警告提示，不判死会话（发送端会自行重试）。
pub fn is_recoverable(s: MirrorState) -> bool {
    matches!(s, MirrorState::Failed | MirrorState::Disconnected)
}

/// 主按钮文案：可恢复错误给「重试」，投屏中/协商中给「停止投屏」。
pub fn primary_label(lang: crate::i18n::Lang, s: MirrorState) -> &'static str {
    match s {
        MirrorState::Idle => TextKey::Cast.text(lang),
        MirrorState::Failed | MirrorState::Disconnected => Extra::Retry.text(lang),
        _ => TextKey::CastStop.text(lang),
    }
}

/// 主按钮动作。
pub fn primary_action(s: MirrorState) -> UiAction {
    match s {
        MirrorState::Idle | MirrorState::Failed | MirrorState::Disconnected => UiAction::CastStart,
        _ => UiAction::CastStop,
    }
}

/// 画面板内容。
pub fn show(ui: &mut Ui, t: &Theme, p: &UiCtx<'_>, out: &mut UiOutput, st: &mut UiState) {
    let lang = p.lang;

    // ---- 标题行 ----
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(lang.t(TextKey::Cast))
                .color(t.fg)
                .size(t.font_title)
                .strong(),
        );
        let (txt, col) = state_badge(lang, p.mirror.state, t);
        widgets::badge(ui, t, txt, col);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_btn(
                ui,
                t,
                t.row_h,
                icons::close,
                false,
                true,
                lang.t(TextKey::Close),
            )
            .clicked()
            {
                st.mirror_open = false;
            }
            if widgets::icon_btn(
                ui,
                t,
                t.row_h,
                icons::refresh,
                false,
                true,
                lang.t(TextKey::CastDevices),
            )
            .clicked()
            {
                out.push(UiAction::CastRefreshDevices);
            }
            let label = primary_label(lang, p.mirror.state);
            if ui.button(label).clicked() {
                out.push(primary_action(p.mirror.state));
            }
        });
    });

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // ---- 配对码 + 二维码 ----
            widgets::section(ui, t, lang.t(TextKey::CastPin));
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let pin = if p.mirror.pin.is_empty() {
                        "----"
                    } else {
                        p.mirror.pin.as_str()
                    };
                    ui.label(
                        RichText::new(pin)
                            .color(t.accent)
                            .size(t.font_pin)
                            .monospace()
                            .strong(),
                    );
                    widgets::kv(
                        ui,
                        t,
                        Extra::LocalIp.text(lang),
                        st.host_info.ip.as_deref().unwrap_or("-"),
                    );
                    widgets::kv(
                        ui,
                        t,
                        TextKey::DeviceName.text(lang),
                        st.host_info.name.as_deref().unwrap_or("RustyNote"),
                    );
                    widgets::kv(
                        ui,
                        t,
                        TextKey::LanMode.text(lang),
                        &format!(":{}", st.host_info.port),
                    );
                    let proto = format!(
                        "v{} / {} {}",
                        rustynote_foundation::PROTOCOL_VERSION,
                        lang.t(TextKey::Version),
                        rustynote_foundation::VERSION
                    );
                    widgets::kv(ui, t, TextKey::ProtocolVersion.text(lang), &proto);

                    // 直连兜底：写不出二维码就把地址贴出来让用户手输。
                    let qr_content = st.pairing_content(p);
                    if st.pin_input.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(lang.t(TextKey::Pin))
                                    .color(t.fg_dim)
                                    .size(t.font_small),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut st.pin_input)
                                    .hint_text(Extra::PinInputHint.text(lang))
                                    .desired_width(120.0)
                                    .char_limit(8),
                            );
                            if ui.button(lang.t(TextKey::Confirm)).clicked() {
                                let dev = st.selected_device.clone();
                                if let Some(id) = dev {
                                    out.push(UiAction::CastConnect(id, st.pin_input.clone()));
                                }
                            }
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}: {}",
                                    lang.t(TextKey::Pin),
                                    st.pin_input
                                ))
                                .color(t.fg_dim)
                                .size(t.font_small),
                            );
                            if ui.button(lang.t(TextKey::Cancel)).clicked() {
                                st.pin_input.clear();
                                st.selected_device = None;
                            }
                        });
                    }
                    let _ = qr_content;

                    // 直连兜底：教室 / 企业 WiFi 常把多播与广播关掉，那时上面
                    // 那套自动发现收不到**任何**设备，二维码也扫不出东西来，
                    // 只能手输对方地址。`manual:` 前缀是 core 侧约定的直连通道。
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(Extra::ManualIp.text(lang))
                                .color(t.fg_dim)
                                .size(t.font_small),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut st.manual_ip)
                                .hint_text(Extra::ManualIpHint.text(lang))
                                .desired_width(130.0)
                                .char_limit(16),
                        );
                        if ui.button(Extra::Connect.text(lang)).clicked() {
                            let ip = st.manual_ip.trim().to_string();
                            if !ip.is_empty() {
                                out.push(UiAction::CastConnect(
                                    format!("manual:{ip}"),
                                    st.pin_input.clone(),
                                ));
                            }
                        }
                    });
                });
                // 二维码：内容不变就不重建纹理。
                let content = st.pairing_content(p);
                let tex = st.qr_texture(ui.ctx(), &content);
                let side = (t.thumb_w * 1.6).min(ui.available_width().max(80.0));
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
                match tex {
                    Some(tex) => {
                        ui.painter().rect_filled(rect, t.corner(), Color32::WHITE);
                        let inner = rect.shrink(6.0);
                        ui.painter().image(
                            tex.id(),
                            inner,
                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    None => {
                        ui.painter().rect_filled(rect, t.corner(), t.hover);
                        icons::qr(ui.painter(), rect.shrink(12.0), t.fg_dim);
                    }
                }
            });

            // 提示行：弱网/组播提示，或可恢复错误（如抓屏失败）。
            // 抓屏失败这类错误发送端每 200ms 重试，因此这里只提示、不判死会话。
            if p.mirror.packet_loss_hint.is_some() || is_recoverable(p.mirror.state) {
                let col = if p.mirror.state == MirrorState::Failed {
                    t.danger
                } else {
                    t.warn
                };
                ui.horizontal_wrapped(|ui| {
                    if let Some(hint) = &p.mirror.packet_loss_hint {
                        widgets::chip(ui, t, hint, col);
                    }
                    if is_recoverable(p.mirror.state) {
                        widgets::chip(ui, t, Extra::Recovering.text(lang), t.fg_dim);
                        if ui.button(Extra::Retry.text(lang)).clicked() {
                            out.push(UiAction::CastStart);
                        }
                    }
                });
            }

            // ---- 设备列表 ----
            widgets::section(ui, t, lang.t(TextKey::CastDevices));
            let now = now_ms(p);
            let mut online = 0usize;
            for d in p.devices {
                if d.is_alive(now) {
                    online += 1;
                }
            }
            ui.horizontal(|ui| {
                widgets::chip(
                    ui,
                    t,
                    &format!("{} {}", Extra::DevicesOnline.text(lang), online),
                    t.ok,
                );
                let offline = p.devices.len().saturating_sub(online);
                if offline > 0 {
                    widgets::chip(
                        ui,
                        t,
                        &format!("{} {}", Extra::DevicesOffline.text(lang), offline),
                        t.fg_dim,
                    );
                }
            });

            if p.devices.is_empty() {
                ui.label(
                    RichText::new(lang.t(TextKey::NoDeviceFound))
                        .color(t.fg_dim)
                        .size(t.font_small),
                );
            } else {
                // 在线在前、名字稳定排序，与 `sort_devices` 保持一致。
                for idx in crate::qr::sort_devices(p.devices) {
                    let d = &p.devices[idx];
                    let alive = d.is_alive(now);
                    device_row(ui, t, p, out, st, d, alive, now);
                }
            }

            // ---- 画质 ----
            widgets::section(ui, t, lang.t(TextKey::CastQuality));
            ui.horizontal_wrapped(|ui| {
                for q in QualityPreset::ALL {
                    if ui
                        .selectable_label(p.mirror.quality == q, quality_label(lang, q))
                        .clicked()
                    {
                        out.push(UiAction::CastSetQuality(q));
                    }
                }
            });
            let profile = p.mirror.quality.profile();
            let mut auto = p.mirror.auto_quality;
            if widgets::toggle(ui, t, &mut auto, lang.t(TextKey::AutoQuality)) {
                // 自动档只影响本地展示偏好，画质请求由显式档位下发。
                st.auto_quality_local = auto;
            }
            ui.horizontal(|ui| {
                widgets::kv(
                    ui,
                    t,
                    Extra::TargetFps.text(lang),
                    &format!("{}", profile.fps),
                );
                widgets::kv(
                    ui,
                    t,
                    "最大分辨率",
                    &format!("{}x{}", profile.max_width, profile.max_height),
                );
                if profile.lossless {
                    widgets::chip(ui, t, "lossless", t.ok);
                }
            });

            // ---- 实时统计 ----
            widgets::section(ui, t, lang.t(TextKey::CastStats));
            let now_t = ui.input(|i| i.time);
            let (fps, kbps) = st.sample_stats(now_t, p.mirror.stats);
            ui.horizontal(|ui| {
                widgets::kv(
                    ui,
                    t,
                    TextKey::CastLatency.text(lang),
                    &format!(
                        "{} ms",
                        p.mirror.stats.map(|s| s.latency_ms_est).unwrap_or(0)
                    ),
                );
                widgets::kv(ui, t, TextKey::CastFps.text(lang), &format!("{fps:.1}"));
                widgets::kv(
                    ui,
                    t,
                    TextKey::CastBitrate.text(lang),
                    &format!("{kbps:.0} kbps"),
                );
            });
            if let Some(s) = p.mirror.stats {
                let fps_frac = if profile.fps > 0 {
                    (fps / profile.fps as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let loss_frac = if s.frames_sent + s.frames_dropped > 0 {
                    s.frames_dropped as f32 / (s.frames_sent + s.frames_dropped) as f32
                } else {
                    0.0
                };
                widgets::bar(ui, t, fps_frac, t.ok, ui.available_width());
                widgets::bar(ui, t, loss_frac, t.danger, ui.available_width());
                ui.horizontal(|ui| {
                    widgets::kv(
                        ui,
                        t,
                        Extra::DropLoss.text(lang),
                        &format!("{} / {}", s.frames_dropped, s.frames_sent),
                    );
                    widgets::kv(
                        ui,
                        t,
                        Extra::EncodeTime.text(lang),
                        &format!("{} us", s.encode_us_avg),
                    );
                    widgets::kv(
                        ui,
                        t,
                        Extra::CaptureTime.text(lang),
                        &format!("{} us", s.capture_us_avg),
                    );
                });
            } else {
                ui.label(
                    RichText::new(lang.t(TextKey::CastWaiting))
                        .color(t.fg_dim)
                        .size(t.font_small),
                );
            }

            // ---- 离线热点 ----
            widgets::section(ui, t, lang.t(TextKey::CastOffline));
            match p.hotspot.as_ref() {
                Some(h) => {
                    ui.horizontal(|ui| {
                        widgets::badge(
                            ui,
                            t,
                            if h.active {
                                lang.t(TextKey::CastStreaming)
                            } else {
                                Extra::HotspotOff.text(lang)
                            },
                            if h.active { t.ok } else { t.fg_dim },
                        );
                        widgets::chip(ui, t, &h.ssid, t.accent);
                        if let Some(ip) = h.ip {
                            widgets::chip(ui, t, &ip.to_string(), t.fg_dim);
                        }
                    });
                    if h.active && !h.password.is_empty() {
                        widgets::kv(ui, t, "密码", &h.password);
                    }
                    if ui.button(lang.t(TextKey::CastHotspotDisable)).clicked() {
                        out.push(UiAction::CastToggleHotspot(false));
                    }
                }
                None => {
                    ui.label(
                        RichText::new(Extra::HotspotOff.text(lang))
                            .color(t.fg_dim)
                            .size(t.font_small),
                    );
                    match p.mirror.hotspot_reason.as_deref() {
                        // 这台机器根本开不了热点（现代 Windows 已移除承载网络）：
                        // 把原因和替代路径摆出来，而不是继续给一个按了必然失败的按钮。
                        Some(reason) => {
                            ui.label(RichText::new(reason).color(t.warn).size(t.font_small));
                        }
                        None => {
                            if ui.button(lang.t(TextKey::CastHotspotEnable)).clicked() {
                                out.push(UiAction::CastToggleHotspot(true));
                            }
                        }
                    }
                }
            }
            // ---- 抓屏目标显示器 ----
            if st.displays.len() > 1 {
                widgets::section(ui, t, Extra::CaptureDisplay.text(lang));
                let mut pick = st.selected_display;
                ui.horizontal_wrapped(|ui| {
                    // 「主显示器」= 不指定，交给系统
                    if ui
                        .selectable_label(pick.is_none(), Extra::PrimaryDisplay.text(lang))
                        .clicked()
                    {
                        pick = None;
                    }
                    for (id, name, w, h) in st.displays.clone() {
                        let label = format!("{name} ({w}×{h})");
                        if ui.selectable_label(pick == Some(id), label).clicked() {
                            pick = Some(id);
                        }
                    }
                });
                if pick != st.selected_display {
                    st.selected_display = pick;
                    out.push(UiAction::CastSetDisplay(pick));
                }
            }

            let mut host_only = st.host_only;
            if widgets::toggle(ui, t, &mut host_only, lang.t(TextKey::HostOnly)) {
                st.host_only = host_only;
            }

            // ---- 反向控制 ----
            widgets::section(ui, t, lang.t(TextKey::CastRemoteInput));
            let mut allow = p.mirror.allow_remote_input;
            if widgets::toggle(ui, t, &mut allow, lang.t(TextKey::CastAllowInput)) {
                out.push(UiAction::CastToggleRemoteInput(allow));
            }
            ui.label(
                RichText::new(if p.mirror.allow_remote_input {
                    Extra::RemoteInputOn.text(lang)
                } else {
                    Extra::RemoteInputOff.text(lang)
                })
                .color(t.fg_dim)
                .size(t.font_small),
            );

            // ---- 预览 ----
            widgets::section(ui, t, Extra::Preview.text(lang));
            let w = ui.available_width();
            let ph = w * 9.0 / 16.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, ph), Sense::hover());
            match st.preview_texture(ui.ctx(), p) {
                Some(tex) => {
                    ui.painter().rect_filled(rect, t.corner(), Color32::BLACK);
                    ui.painter().image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => {
                    ui.painter().rect_filled(rect, t.corner(), t.hover);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        Extra::Preview.text(lang),
                        egui::FontId::new(t.font, egui::FontFamily::Proportional),
                        t.fg_dim,
                    );
                }
            }
            // 把画面搬上白板。原软件的投屏有独立全屏窗口，我们没有第二窗口；
            // 但「铺到白板上」反而更贴近课堂用法——老师要的是能在画面上圈画。
            // 没有帧时按钮禁用（别做个按了没反应的按钮）。
            if widgets::text_btn(
                ui,
                t,
                Extra::InsertCastFrame.text(lang),
                false,
                p.mirror.preview.is_some(),
                Extra::InsertCastFrame.text(lang),
            )
            .clicked()
            {
                out.push(UiAction::InsertCastFrame);
            }
            // 录制投屏流：录的是**屏幕上真看到的画面**（收到的那一帧）。
            // 用独立录制器，不和白板录制抢——老师可能一边讲课录制一边投屏。
            if widgets::text_btn(
                ui,
                t,
                if p.mirror.recording_stream {
                    Extra::StopStreamRecord.text(lang)
                } else {
                    Extra::StartStreamRecord.text(lang)
                },
                p.mirror.recording_stream,
                p.mirror.state == MirrorState::Streaming,
                Extra::StreamRecordTip.text(lang),
            )
            .clicked()
            {
                out.push(UiAction::CastToggleStreamRecord(!p.mirror.recording_stream));
            }

            // ---- 底部动作：网络诊断 ----
            ui.add_space(t.gap);
            ui.horizontal(|ui| {
                if ui.button(TextKey::NetworkDiag.text(lang)).clicked() {
                    out.push(UiAction::CastRefreshDevices);
                }
                if let Some(dev) = &p.mirror.connected_device {
                    widgets::chip(ui, t, dev, t.accent);
                }
            });
            ui.add_space(t.gap);
        });
}

fn device_row(
    ui: &mut Ui,
    t: &Theme,
    p: &UiCtx<'_>,
    out: &mut UiOutput,
    st: &mut UiState,
    d: &rustynote_cast::DeviceInfo,
    alive: bool,
    now: u64,
) {
    let lang = p.lang;
    let frame = widgets::card_frame(t);
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&d.name)
                    .color(if alive { t.fg } else { t.fg_dim })
                    .size(t.font),
            );
            if !d.network.is_empty() {
                widgets::chip(ui, t, &d.network, t.accent);
            }
            if d.busy {
                widgets::chip(ui, t, lang.t(TextKey::CastStreaming), t.warn);
            }
            if !alive {
                let ago = now.saturating_sub(d.last_seen_ms) / 1000;
                widgets::chip(
                    ui,
                    t,
                    &format!("{} {}s", Extra::DevicesOffline.text(lang), ago),
                    t.fg_dim,
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if alive {
                    let need_pin = d.need_pin;
                    if ui.button(lang.t(TextKey::Cast)).clicked() {
                        st.selected_device = Some(d.device_id.clone());
                        if need_pin && st.pin_input.is_empty() {
                            // 需要配对码：先选中设备，等用户在上面输入。
                            st.mirror_open = true;
                        } else {
                            out.push(UiAction::CastConnect(
                                d.device_id.clone(),
                                st.pin_input.clone(),
                            ));
                        }
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            widgets::kv(ui, t, "地址", &format!("{}:{}", d.addr, d.port));
            widgets::kv(ui, t, "媒体", &format!("{}", d.media_port));
            widgets::kv(ui, t, TextKey::Version.text(lang), &d.version);
            widgets::kv(
                ui,
                t,
                TextKey::ProtocolVersion.text(lang),
                &format!("{}", d.protocol),
            );
            if d.need_pin {
                widgets::chip(ui, t, lang.t(TextKey::Pin), t.warn);
            }
        });
        caps_row(ui, t, d.caps);
    });
}

fn caps_row(ui: &mut Ui, t: &Theme, caps: Capabilities) {
    ui.horizontal_wrapped(|ui| {
        let items: [(&str, bool); 4] = [
            ("H264", caps.video_h264),
            ("AV1", caps.video_av1),
            ("lossless", caps.video_lossless),
            ("remote", caps.remote_input),
        ];
        for (name, on) in items {
            widgets::chip(ui, t, name, if on { t.ok } else { t.fg_dim });
        }
        if caps.scene_sync {
            widgets::chip(ui, t, "scene-sync", t.fg_dim);
        }
        if caps.record {
            widgets::chip(ui, t, "record", t.fg_dim);
        }
    });
}

/// 设备表“现在”的参考点：取最新一次广播时间，保证离线判定与排序一致。
pub fn now_ms(p: &UiCtx<'_>) -> u64 {
    p.devices.iter().map(|d| d.last_seen_ms).max().unwrap_or(0)
}

/// 面板布局模式：窄窗口自动改底部抽屉。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelPlacement {
    Right,
    Bottom,
}

pub fn placement(width: f32, t: &Theme) -> PanelPlacement {
    if width < t.narrow_w {
        PanelPlacement::Bottom
    } else {
        PanelPlacement::Right
    }
}
