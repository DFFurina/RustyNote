# 探测关键依赖是否可解析/可编译（决定投屏编解码与跨平台抓屏方案）
$ErrorActionPreference = 'Continue'
$env:CARGO_NET_GIT_FETCH_WITH_CLI = 'true'
$root = 'D:\RustyNote\probe2'
New-Item -ItemType Directory -Force -Path $root | Out-Null

$cands = @(
  'winit', 'wgpu', 'egui', 'egui-wgpu', 'egui-winit', 'egui_extras',
  'xcap', 'scap', 'screencapturekit', 'openh264', 'rav1e', 'rav1d', 'dav1d', 'dav1d-sys',
  'vpx-encode', 'symphonia', 'cpal', 'rusqlite', 'resvg', 'cosmic-text', 'parley', 'swash',
  'tokio', 'mdns-sd', 'if-addrs', 'netdev', 'local-ip-address', 'uuid', 'zstd', 'arboard',
  'rfd', 'wry', 'tao', 'pdfium-render', 'image', 'png', 'quick-xml', 'serde', 'serde_json',
  'parking_lot', 'directories', 'tracing', 'tracing-subscriber', 'tiny-skia', 'fontdb',
  'notify', 'crossbeam-channel', 'flume', 'bytes', 'sha2', 'base64', 'rand', 'sysinfo',
  'tinyfiledialogs', 'qr-code', 'qrcode', 'webrtc'
)
$results = @()
foreach ($c in $cands) {
  $d = Join-Path $root $c
  Remove-Item $d -Recurse -Force -ErrorAction SilentlyContinue
  New-Item -ItemType Directory -Force -Path $d | Out-Null
  Set-Content -Path (Join-Path $d 'Cargo.toml') -Encoding utf8 -Value @"
[package]
name = "probe_$($c -replace '[^a-zA-Z0-9_]','_')"
version = "0.1.0"
edition = "2021"

[dependencies]
$c = "*"
"@
  New-Item -ItemType Directory -Force -Path (Join-Path $d 'src') | Out-Null
  Set-Content -Path (Join-Path $d 'src\main.rs') -Encoding utf8 -Value 'fn main() {}'
  $out = & cargo generate-lockfile --manifest-path (Join-Path $d 'Cargo.toml') 2>&1
  $ok = $LASTEXITCODE -eq 0
  $ver = ''
  if ($ok) {
    $lf = Get-Content (Join-Path $d 'Cargo.lock') -Raw
    $m = [regex]::Match($lf, "name = `"$([regex]::Escape($c))`"\r?\nversion = `"([^`"]+)`"")
    if ($m.Success) { $ver = $m.Groups[1].Value }
  }
  $results += [pscustomobject]@{ crate = $c; ok = $ok; resolved = $ver }
  "{0,-22} ok={1} ver={2}" -f $c, $ok, $ver
  Remove-Item $d -Recurse -Force -ErrorAction SilentlyContinue
}
$results | ConvertTo-Json -Depth 3 | Set-Content 'D:\RustyNote\analysis\dep_probe.json' -Encoding utf8
'DONE'
