# 通过 crates.io API 查询 crate 是否存在及最新版本（带限速与重试）
import json, sys, time, urllib.request, urllib.error

sys.stdout.reconfigure(encoding='utf-8')

CRATES = """winit wgpu egui egui-wgpu egui-winit egui_extras xcap scap screencapturekit
openh264 rav1e rav1d dav1d dav1d-sys vpx-encode symphonia cpal rusqlite resvg cosmic-text
parley swash tokio mdns-sd if-addrs netdev local-ip-address uuid zstd arboard rfd wry tao
pdfium-render image png quick-xml serde serde_json parking_lot directories tracing
tracing-subscriber tiny-skia fontdb notify crossbeam-channel flume bytes sha2 base64 rand
sysinfo tinyfiledialogs qrcode webrtc lonvia tiny_http axum zip tar brotli lz4_flex
objc2 core-graphics core-graphics-types windows windows-core libc num_cpus once_cell
bytemuck half glam kurbo lyon usvg raster-images bytesize argh clap indicatif
nv-flate2 flate2 miniz_oxide winit-input raw-window-handle dpi pixels softbuffer
skia-safe canvas pdfium sysinfo whoami machine-uid hostname base64ct rcgen rustls
webpki-roots tungstenite tokio-tungstenite serialport usb-enumeration wmi pnet
default-net ipnetwork socket2 libc x11rb wayland-client ash vulkano""".split()

def fetch(name):
    url = f"https://crates.io/api/v1/crates/{name}"
    req = urllib.request.Request(url, headers={
        'User-Agent': 'rustynote-research/0.1 (https://github.com/DFFurina/RustyNote)',
        'Accept': 'application/json',
    })
    for attempt in range(4):
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                d = json.loads(r.read().decode('utf-8'))
            c = d.get('crate', {})
            return {'ok': True, 'name': c.get('name'), 'max_stable': c.get('max_stable_version'),
                    'max': c.get('max_version'), 'downloads': c.get('downloads'),
                    'updated': c.get('updated_at', '')[:10], 'desc': (c.get('description') or '')[:90]}
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return {'ok': False, 'name': name, 'err': '404 not found'}
            time.sleep(2.0 * (attempt + 1))
        except Exception as e:
            time.sleep(2.0 * (attempt + 1))
    return {'ok': False, 'name': name, 'err': 'request failed'}

out = []
for i, c in enumerate(CRATES):
    r = fetch(c)
    out.append(r)
    flag = 'OK ' if r['ok'] else 'NO '
    print(f"[{i+1}/{len(CRATES)}] {flag}{c:<22} {r.get('max_stable') or r.get('err')}  {r.get('desc','')}")
    sys.stdout.flush()
    time.sleep(0.35)

json.dump(out, open('D:/RustyNote/analysis/crates_api.json', 'w', encoding='utf-8'), ensure_ascii=False, indent=1)
print("written analysis/crates_api.json")
