//! 单元测试：排序稳定性、双语完整性、主题令牌、默认值、二维码、弹层输出。

use crate::i18n::{quality_label, Extra, Lang, TextKey};
use crate::mirror::MirrorPanelState;
use crate::qr::{pairing_content, pairing_qr, sort_devices};
use crate::state::{CanvasLayout, HostInfo, RecorderState, UiState};
use crate::theme::Theme;
use crate::{UiAction, UiOutput};

use rustynote_foundation::{
    action, Capabilities, DiscoverPacket, MirrorState, QualityPreset, Rgba,
};

// ---------------------------------------------------------------------------
// 文案
// ---------------------------------------------------------------------------

#[test]
fn text_keys_bilingual_non_empty() {
    for k in TextKey::ALL {
        assert!(!k.zh().is_empty(), "中文文案缺失: {k:?}");
        assert!(!k.en().is_empty(), "英文文案缺失: {k:?}");
        assert!(!k.text(Lang::Zh).is_empty());
        assert!(!k.text(Lang::En).is_empty());
    }
    assert_eq!(TextKey::ALL.len(), 88);
}

#[test]
fn text_keys_distinct_enough() {
    // 少量文案天然同形（Save / Save、配对码 / Pin），只要求整体足够有区分度。
    let mut zh = std::collections::HashSet::new();
    let mut en = std::collections::HashSet::new();
    for k in TextKey::ALL {
        zh.insert(k.zh());
        en.insert(k.en());
    }
    assert!(zh.len() >= 80, "中文文案区分度不足: {}", zh.len());
    assert!(en.len() >= 80, "英文文案区分度不足: {}", en.len());
}

#[test]
fn lang_switch_changes_output() {
    let k = TextKey::NewDeck;
    assert_eq!(Lang::Zh.t(k), "新建课件");
    assert_ne!(Lang::Zh.t(k), Lang::En.t(k));
    assert_eq!(Lang::Zh.swapped(), Lang::En);
    assert_eq!(Lang::En.swapped(), Lang::Zh);
    assert_eq!(Lang::default(), Lang::Zh);
}

#[test]
fn extra_text_bilingual_and_quality_labels() {
    for e in [
        Extra::Exporting,
        Extra::DataDir,
        Extra::Shortcuts,
        Extra::Preview,
        Extra::Auto,
        Extra::HotspotOff,
        // 顶栏插入项用的，2026-12 新增
        Extra::Image,
        Extra::Table,
        Extra::MindMap,
        Extra::FontUp,
        Extra::FontDown,
        Extra::Bold,
        Extra::Italic,
        Extra::Underline,
        Extra::AlignLeft,
        Extra::AlignCenter,
        Extra::AlignRight,
        Extra::ManualIp,
        Extra::ManualIpHint,
        Extra::Connect,
        Extra::Fill,
        Extra::NoFill,
        Extra::FlipH,
        Extra::FlipV,
        Extra::PageSize,
        Extra::CaptureDisplay,
        Extra::PrimaryDisplay,
        Extra::AddRow,
        Extra::DelRow,
        Extra::AddCol,
        Extra::DelCol,
        // 工具栏层级 / 锁定 / 编组用的，2026-12 新增
        Extra::BringToFront,
        Extra::SendToBack,
        Extra::RaiseLayer,
        Extra::LowerLayer,
        Extra::Lock,
        Extra::Unlock,
        Extra::Group,
        Extra::Ungroup,
        Extra::SelectionHint,
        Extra::LockHint,
        Extra::UnlockHint,
        Extra::GroupHint,
        Extra::UngroupHint,
        Extra::UngroupHintZero,
    ] {
        assert!(!e.zh().is_empty());
        assert!(!e.en().is_empty());
        assert_ne!(e.zh(), e.en());
    }
    // 层级 / 编组的四个按钮文案必须能区分开，否则用户分不清方向
    assert_eq!(Extra::BringToFront.zh(), "置顶");
    assert_eq!(Extra::SendToBack.zh(), "置底");
    assert_eq!(Extra::RaiseLayer.zh(), "上移一层");
    assert_eq!(Extra::LowerLayer.zh(), "下移一层");
    assert_eq!(Extra::Group.zh(), "编组");
    assert_eq!(Extra::Ungroup.zh(), "取消编组");
    // 带 {} 的提示串必须留出可替换的位置
    for e in [Extra::LockHint, Extra::UnlockHint, Extra::GroupHint] {
        assert!(e.zh().contains("{}"), "{e:?} 中文缺占位符");
        assert!(e.en().contains("{}"), "{e:?} 英文缺占位符");
    }
    for q in QualityPreset::ALL {
        assert!(!quality_label(Lang::Zh, q).is_empty());
        assert!(!quality_label(Lang::En, q).is_empty());
        assert_ne!(quality_label(Lang::Zh, q), quality_label(Lang::En, q));
    }
    assert_eq!(QualityPreset::ALL.len(), 5);
}

// ---------------------------------------------------------------------------
// 主题
// ---------------------------------------------------------------------------

#[test]
fn theme_tokens_valid() {
    for t in [Theme::light(), Theme::dark()] {
        assert!(
            t.sanity_check().is_empty(),
            "令牌非法: {:?}",
            t.sanity_check()
        );
        assert!(t.radius > 0.0 && t.radius < 64.0);
        assert!(t.font > t.font_small);
        assert!(t.toolbar_h > t.topbar_h * 1.2);
        assert!(t.narrow_w > t.mirror_w);
    }
    assert!(!Theme::default().dark);
    assert!(!Theme::light().dark && Theme::dark().dark);
}

#[test]
fn theme_light_dark_differ() {
    let l = Theme::light();
    let d = Theme::dark();
    assert_ne!(l.bg, d.bg);
    assert_ne!(l.fg, d.fg);
    assert!(d.fg.r() > d.bg.r(), "深色主题文字应比深色底亮");
    assert!(l.bg.r() > l.fg.r(), "浅色主题底色应比文字亮");
}

#[test]
fn theme_color_alpha_opaque() {
    let t = Theme::light();
    for c in [t.panel, t.accent, t.danger, t.ok, t.warn] {
        assert_eq!(c.a(), 255);
    }
}

// ---------------------------------------------------------------------------
// 投屏面板与状态默认值
// ---------------------------------------------------------------------------

#[test]
fn mirror_panel_defaults() {
    let m = MirrorPanelState::default();
    assert_eq!(m.state, MirrorState::Idle);
    assert!(m.pin.is_empty());
    assert_eq!(m.quality, QualityPreset::High);
    assert!(m.auto_quality);
    assert!(!m.allow_remote_input);
    assert!(m.host_only);
    assert!(m.packet_loss_hint.is_none());
    assert!(m.stats.is_none());
    assert!(m.connected_device.is_none());
    assert_eq!(m.device_count, 0);
    assert!(m.preview.is_none());
}

#[test]
fn ui_state_defaults_and_setters() {
    let mut st = UiState::new(Lang::En, true);
    assert_eq!(st.lang(), Lang::En);
    assert!(st.dark());
    assert_eq!(st.canvas_area(), CanvasLayout::default());
    assert!(!st.mirror_open());
    assert!(!st.settings_open());
    assert!(st.thumbnails.is_empty());
    assert!(st.host_only());
    assert!(!st.start_on_boot());

    st.set_lang(Lang::Zh);
    st.set_dark(false);
    st.set_busy(Some("导出中".to_string()));
    st.set_data_dir(Some("D:/RustyNote/data".to_string()));
    st.set_host_info(
        Some("PC".to_string()),
        Some("192.168.1.10".to_string()),
        47110,
    );
    assert_eq!(st.lang(), Lang::Zh);
    assert!(!st.dark());
    assert_eq!(st.busy(), Some("导出中"));
    st.set_busy(None);
    assert_eq!(st.busy(), None);
    assert!(!st.theme().dark);
}

#[test]
fn recorder_state_default_is_idle() {
    let r = RecorderState::default();
    assert!(!r.active);
    assert_eq!(r.seconds, 0);
}

#[test]
fn host_info_default_empty() {
    let h = HostInfo::default();
    assert!(h.name.is_none());
    assert!(h.ip.is_none());
    assert_eq!(h.port, 0);
}

// ---------------------------------------------------------------------------
// 输出
// ---------------------------------------------------------------------------

#[test]
fn ui_output_take_clears_actions_keeps_flags() {
    let mut out = UiOutput {
        actions: vec![UiAction::Undo, UiAction::AddPage],
        wants_pointer_capture: true,
        cursor_changed: true,
        wants_drag: true,
    };
    let acts = out.take();
    assert_eq!(acts.len(), 2);
    assert!(out.actions.is_empty());
    assert!(out.wants_pointer_capture && out.cursor_changed && out.wants_drag);

    let all = out.take_all();
    assert!(all.wants_drag);
    assert!(!out.wants_drag && !out.wants_pointer_capture && out.is_empty());
}

#[test]
fn ui_output_push_if_skips_nothing() {
    let mut out = UiOutput::default();
    out.push_if(UiAction::Nothing);
    out.push_if(UiAction::Redo);
    assert_eq!(out.actions, vec![UiAction::Redo]);
}

// ---------------------------------------------------------------------------
// 二维码
// ---------------------------------------------------------------------------

#[test]
fn pairing_qr_shape_and_pixels() {
    let (w, h, px) =
        pairing_qr("rustynote://192.168.1.10:47110/?pin=1234", 4).expect("二维码应生成");
    assert_eq!(w, h);
    assert!(w > 0 && px.len() == (w * h * 4) as usize);
    // 四角是静默区，必须是白色。
    let corner = 0usize;
    assert_eq!(&px[corner..corner + 4], &[255, 255, 255, 255]);
    // 全图不能只有白色。
    let dark = px.chunks(4).filter(|p| p[0] == 0 && p[3] == 255).count();
    assert!(dark > 0, "二维码应含黑色模块");
    assert!(dark < (w * h) as usize / 2, "黑色模块不应超过一半");
    assert_eq!(px.chunks(4).count(), (w * h) as usize);
}

#[test]
fn pairing_qr_rejects_bad_input() {
    assert!(pairing_qr("", 4).is_err());
    assert!(pairing_qr("abc", 0).is_err());
    assert!(pairing_qr(&"x".repeat(4000), 2).is_err());
}

/// 热点开着时二维码必须用**热点地址**：对端是连到这个热点上的，
/// 用局域网地址会把它引到另一个网段去（两边不互通，连不上）。
#[test]
fn pairing_content_prefers_hotspot_address() {
    use rustynote_cast::HotspotInfo;
    let mut st = UiState::new(Lang::Zh, false);
    st.set_host_info(None, Some("192.168.1.9".to_string()), 47110);
    let devices: Vec<rustynote_cast::DeviceInfo> = Vec::new();
    let mut p = ctx_for(&devices);

    p.hotspot = None;
    let lan = st.pairing_content(&p);
    assert!(lan.contains("192.168.1.9"), "没热点时用局域网地址：{lan}");

    p.hotspot = Some(HotspotInfo {
        ssid: "RustyNote-x".into(),
        password: String::new(),
        active: true,
        ip: Some("192.168.137.1".parse().unwrap()),
    });
    let hs = st.pairing_content(&p);
    assert!(hs.contains("192.168.137.1"), "热点开着时要用热点地址：{hs}");
    assert!(!hs.contains("192.168.1.9"), "不该再出现局域网地址：{hs}");
}

#[test]
fn pairing_content_has_endpoint() {
    let s = pairing_content(Some("10.0.0.5"), 47110, "987654", 1);
    assert!(s.contains("10.0.0.5"));
    assert!(s.contains(":47110"));
    assert!(s.contains("pin=987654"));
    assert!(s.contains("proto=1"));
    let none = pairing_content(None, 47110, "", 1);
    assert!(none.contains("0.0.0.0"));
}

// ---------------------------------------------------------------------------
// 设备排序
// ---------------------------------------------------------------------------

fn pkt(id: &str, name: &str) -> DiscoverPacket {
    DiscoverPacket {
        action: action::ANNOUNCE.to_string(),
        device: id.to_string(),
        name: name.to_string(),
        port: 47110,
        media_port: 47111,
        protocol: 1,
        version: "0.1.0".to_string(),
        caps: Capabilities::lan_default(),
        need_pin: false,
        busy: false,
        network: "Lab".to_string(),
    }
}

fn dev(id: &str, name: &str, now: u64) -> rustynote_cast::DeviceInfo {
    rustynote_cast::DeviceInfo::from_packet(&pkt(id, name), "127.0.0.1".parse().unwrap(), now)
}

#[test]
fn sort_devices_online_first_name_order() {
    // 最新广播时间作为“现在”，只有最旧的会过期。
    let list = vec![
        dev("c", "zeta", 1_000),
        dev("a", "Alpha", 9_000),
        dev("b", "beta", 9_500),
    ];
    let idx = sort_devices(&list);
    // Alpha、beta 在线（名字在前），zeta 已离线排最后。
    assert_eq!(idx, vec![1, 2, 0], "在线优先 + 名字排序: {idx:?}");
    let now = 9_500u64;
    assert!(list[idx[0]].is_alive(now));
    assert!(!list[idx[2]].is_alive(now));
}

#[test]
fn sort_devices_is_stable_and_total() {
    let list = vec![
        dev("b", "same", 5_000),
        dev("a", "same", 5_000),
        dev("c", "Same", 5_000),
    ];
    let idx = sort_devices(&list);
    assert_eq!(idx.len(), list.len());
    // 名字相同（忽略大小写）时按 device_id 升序，保证确定性。
    assert_eq!(idx, vec![1, 0, 2]);
    let again = sort_devices(&list);
    assert_eq!(again, idx);
    // 空列表不 panic。
    assert!(sort_devices(&[]).is_empty());
}

#[test]
fn sort_devices_matches_online_grouping() {
    // TTL 是 6s，间隔要大于它才算离线。
    let list = vec![dev("old", "Old", 100), dev("new", "New", 7_000)];
    let idx = sort_devices(&list);
    assert_eq!(idx[0], 1);
    let now = 7_000;
    assert!(list[idx[0]].is_alive(now));
    assert!(!list[idx[1]].is_alive(now));
}

// ---------------------------------------------------------------------------
// 颜色与几何小工具
// ---------------------------------------------------------------------------

#[test]
fn color32_roundtrip_keeps_rgb() {
    for hex in [0x000000u32, 0xFFFFFF, 0x1E7BE0, 0xF5A623] {
        let c = Rgba::from_hex(hex);
        let e = crate::toolbar::to_color32(c);
        let back = crate::toolbar::from_color32(e);
        assert_eq!(back.to_hex(), hex, "颜色往返失真: #{hex:06X}");
        assert!(crate::toolbar::same_rgba(back, c));
    }
}

#[test]
fn fit_into_keeps_aspect() {
    let f = crate::pages::fit_into(egui::Vec2::new(1600.0, 900.0), egui::Vec2::new(96.0, 54.0));
    assert!((f.x - 96.0).abs() < 0.01 && (f.y - 54.0).abs() < 0.01);
    let g = crate::pages::fit_into(egui::Vec2::new(100.0, 100.0), egui::Vec2::new(40.0, 80.0));
    assert!((g.x - 40.0).abs() < 0.01 && (g.y - 40.0).abs() < 0.01);
    let z = crate::pages::fit_into(egui::Vec2::ZERO, egui::Vec2::new(10.0, 10.0));
    assert_eq!(z, egui::Vec2::ZERO);
}

#[test]
fn mirror_state_colors_distinct() {
    let t = Theme::light();
    let s = MirrorState::Streaming;
    let d = MirrorState::Failed;
    assert_eq!(crate::mirror::state_color(s, &t), t.ok);
    assert_eq!(crate::mirror::state_color(d, &t), t.danger);
    assert_ne!(
        crate::mirror::state_color(s, &t),
        crate::mirror::state_color(d, &t)
    );
    let (txt, _) = crate::mirror::state_badge(Lang::Zh, MirrorState::Degraded, &t);
    assert_eq!(txt, "弱网降级");
}

#[test]
fn panel_placement_switches_on_narrow() {
    let t = Theme::light();
    assert_eq!(
        crate::mirror::placement(1600.0, &t),
        crate::mirror::PanelPlacement::Right
    );
    assert_eq!(
        crate::mirror::placement(800.0, &t),
        crate::mirror::PanelPlacement::Bottom
    );
}

#[test]
fn recoverable_errors_are_not_terminal() {
    use crate::mirror::{is_recoverable, primary_action, primary_label};
    // 抓屏失败 / 断开：主按钮给「重试」而不是「停止投屏」，且标为可恢复。
    assert!(is_recoverable(MirrorState::Failed));
    assert!(is_recoverable(MirrorState::Disconnected));
    assert!(!is_recoverable(MirrorState::Streaming));
    assert!(!is_recoverable(MirrorState::Degraded));
    assert_eq!(primary_label(Lang::Zh, MirrorState::Failed), "重试");
    assert_eq!(primary_label(Lang::En, MirrorState::Failed), "Retry");
    assert_eq!(primary_label(Lang::Zh, MirrorState::Idle), "投屏");
    assert_eq!(primary_label(Lang::Zh, MirrorState::Streaming), "停止投屏");
    assert_eq!(primary_label(Lang::Zh, MirrorState::Degraded), "停止投屏");
    assert_eq!(primary_action(MirrorState::Failed), UiAction::CastStart);
    assert_eq!(
        primary_action(MirrorState::Disconnected),
        UiAction::CastStart
    );
    assert_eq!(primary_action(MirrorState::Streaming), UiAction::CastStop);
    assert_eq!(primary_action(MirrorState::Idle), UiAction::CastStart);
}

// ---------------------------------------------------------------------------
// 端到端：无窗口环境下整帧跑一遍
// ---------------------------------------------------------------------------

fn ctx_for<'a>(devices: &'a [rustynote_cast::DeviceInfo]) -> crate::UiCtx<'a> {
    use rustynote_foundation::{BackgroundStyle, PenStyle, ShapeKind, Tool};
    crate::UiCtx {
        lang: Lang::Zh,
        theme_dark: false,
        tool: Tool::Pen,
        pen: PenStyle::default(),
        shape: ShapeKind::Rect,
        bg: BackgroundStyle::Plain,
        page_bg: Rgba::WHITE,
        zoom: 1.0,
        page: 1,
        page_count: 3,
        present: false,
        fullscreen: false,
        settings_open: true,
        recent: Vec::new(),
        restore_last: false,
        mirror: MirrorPanelState {
            state: MirrorState::Streaming,
            pin: "246813".into(),
            stats: Some(Default::default()),
            ..Default::default()
        },
        can_undo: true,
        can_redo: false,
        has_selection: true,
        can_group: true,
        can_ungroup: false,
        can_lock: true,
        can_unlock: false,
        all_locked: false,
        devices,
        hotspot: None,
        toast: Some(("已保存".to_string(), 2.5)),
        recorder: RecorderState {
            active: true,
            seconds: 65,
        },
        dirty: true,
        file_name: Some("demo.rynote".to_string()),
        text_size: 32.0,
        text_bold: false,
        text_italic: false,
        text_underline: false,
        text_align: rustynote_foundation::TextAlign::Left,
        shape_fill: None,
    }
}

#[test]
fn show_runs_headless_and_reports_canvas() {
    let devices = vec![dev("a", "Alpha", 1_000), dev("b", "Beta", 900)];
    let params = ctx_for(&devices);
    let ctx = egui::Context::default();
    let mut st = UiState::new(Lang::Zh, false);
    st.set_mirror_open(true);
    st.set_settings_open(true);
    st.set_busy(Some("导出 PNG".to_string()));
    st.set_host_info(
        Some("Teacher-PC".to_string()),
        Some("192.168.1.20".to_string()),
        47110,
    );

    let wide = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1440.0, 900.0));
    let mut actions = 0usize;
    for _ in 0..3 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(wide),
                ..Default::default()
            },
            |ctx| {
                actions += st.show(ctx, &params).actions.len();
            },
        );
    }
    let _ = actions;
    let c = st.canvas_area();
    assert!(c.w > 0.0 && c.h > 0.0, "中央画布区域应有尺寸: {c:?}");
    // 投屏面板(344) + 页面栏(132) 都不占中央；上下还要让出标题栏与工具栏。
    assert!(c.w < wide.width() - 400.0);
    assert!(c.h < wide.height() - 60.0);

    // 窄窗口：投屏面板走底部抽屉分支，画布宽度只被页面栏吃掉。
    let narrow = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(760.0, 700.0));
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(narrow),
            ..Default::default()
        },
        |ctx| {
            st.show(ctx, &params);
        },
    );
    let c2 = st.canvas_area();
    assert!(c2.w > 600.0, "窄窗口下画布不应被投屏面板挤爆: {c2:?}");

    // 演示态：无 chrome，画布应铺满。
    let mut present = ctx_for(&devices);
    present.present = true;
    let _ = ctx.run(
        egui::RawInput {
            screen_rect: Some(narrow),
            ..Default::default()
        },
        |ctx| {
            st.show(ctx, &present);
        },
    );
    let c3 = st.canvas_area();
    assert!(c3.w > narrow.width() - 1.0, "演示态画布应铺满: {c3:?}");
}
