//! 纯函数小工具：配对二维码位图、设备排序。

/// 把二维码渲染成 RGBA8 位图（含 4 模块静默区）。
///
/// `scale` 是每个模块的像素数；返回 `(宽, 高, rgba8)`。
pub fn pairing_qr(content: &str, scale: u32) -> Result<(u32, u32, Vec<u8>), String> {
    if content.is_empty() {
        return Err("二维码内容为空".to_string());
    }
    if scale == 0 {
        return Err("scale 必须大于 0".to_string());
    }
    let code =
        qrcode::QrCode::new(content.as_bytes()).map_err(|e| format!("二维码编码失败: {e}"))?;
    let modules = code.width() as u32;
    let quiet = 4u32;
    let side = modules + quiet * 2;
    let pixels = side * scale;
    if pixels > 4096 {
        return Err(format!("二维码过大: {pixels}px，请减小 scale"));
    }
    let colors = code.to_colors();
    let mut out = vec![0u8; (pixels * pixels * 4) as usize];
    // 先铺白底（静默区），再画模块。
    for px in out.chunks_mut(4) {
        px[0] = 255;
        px[1] = 255;
        px[2] = 255;
        px[3] = 255;
    }
    for (i, c) in colors.iter().enumerate() {
        if c != &qrcode::Color::Dark {
            continue;
        }
        let mx = (i as u32) % modules;
        let my = (i as u32) / modules;
        let x0 = (mx + quiet) * scale;
        let y0 = (my + quiet) * scale;
        for y in y0..(y0 + scale).min(pixels) {
            for x in x0..(x0 + scale).min(pixels) {
                let o = ((y * pixels + x) * 4) as usize;
                out[o] = 0;
                out[o + 1] = 0;
                out[o + 2] = 0;
                out[o + 3] = 255;
            }
        }
    }
    Ok((pixels, pixels, out))
}

/// 设备列表排序：在线优先，其次按名字（再按 device_id）稳定排序，返回下标。
pub fn sort_devices(list: &[rustynote_cast::DeviceInfo]) -> Vec<usize> {
    let now = list.iter().map(|d| d.last_seen_ms).max().unwrap_or(0);
    let mut idx: Vec<usize> = (0..list.len()).collect();
    idx.sort_by(|a, b| {
        let da = &list[*a];
        let db = &list[*b];
        let alive_a = da.is_alive(now);
        let alive_b = db.is_alive(now);
        alive_b
            .cmp(&alive_a)
            .then_with(|| da.name.to_lowercase().cmp(&db.name.to_lowercase()))
            .then_with(|| da.device_id.cmp(&db.device_id))
    });
    idx
}

/// 配对二维码里的连接串（手机扫码后按此直连）。
pub fn pairing_content(ip: Option<&str>, port: u16, pin: &str, protocol: u32) -> String {
    format!(
        "rustynote://{}:{}/?pin={}&proto={}&v={}",
        ip.unwrap_or("0.0.0.0"),
        port,
        pin,
        protocol,
        rustynote_foundation::VERSION
    )
}
