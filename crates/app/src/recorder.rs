//! 录制：把画布帧序列编码成 H.264 并封装为 MP4。
//!
//! 早先这里只写 PNG 帧序列 + 一份让用户自己 `ffmpeg` 合成的 README，理由是
//! 「H.264 封装需要 muxer（本项目不引 FFmpeg）」。但 `openh264` 本来就在依赖里
//! （投屏在用），缺的只是一个 MP4 骨架——现在 `mp4.rs` 补上了，于是直接出片。
//!
//! 取舍：**每帧都强制关键帧**。白板断笔、涂抹造成的帧间差异大，全 I 帧能保证
//! 任意一帧都是干净的；代价是体积（10fps 全 I 帧大约每秒几十 KB，量级可接受）。
//! 录制在独立线程编码与写盘，主线程只做一次 `push_frame`。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::time::Instant;

use rustynote_cast::{annexb_to_nals, nals_to_avcc, CapturedFrame, H264Enc, VideoEncoder};

use crate::mp4;

/// 录制状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecorderState {
    pub active: bool,
    pub seconds: u32,
    pub frames: u32,
}

/// 默认帧率上限（超过就丢帧）。
///
/// 白板录制 10fps 足够——内容变化慢。但**录制投屏流**要用更高值：
/// 手机画面常有动画与手写，10fps 会一顿一顿。所以帧率是可配的，
/// 这个常量只当默认。
pub const MAX_FPS: u32 = 10;
/// 录制帧的最大长边（超过会等比缩小，避免文件爆炸）。
pub const MAX_EDGE: u32 = 1600;
/// 录制产物的文件名。
pub const OUTPUT_NAME: &str = "recording.mp4";

enum Msg {
    Frame {
        data: Vec<u8>,
        w: u32,
        h: u32,
        ts_ms: u64,
    },
    Finish,
}

/// 录制器。
pub struct Recorder {
    state: RecorderState,
    tx: Option<Sender<Msg>>,
    handle: Option<std::thread::JoinHandle<()>>,
    dir: Option<PathBuf>,
    started: Option<Instant>,
    last_ms: u64,
    /// 本次录制的帧率上限。`start` 时定下，之后不再变。
    fps: u32,
    /// 编码线程回传的进度（帧数 / 已编码毫秒），用于 UI 显示。
    progress: std::sync::Arc<std::sync::atomic::AtomicU32>,
    errors: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    app: String,
    file: String,
    started_unix_ms: u64,
    duration_ms: u64,
    fps_limit: u32,
    frames: u32,
    codec: String,
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    pub fn new() -> Self {
        Self {
            state: RecorderState {
                active: false,
                seconds: 0,
                frames: 0,
            },
            tx: None,
            handle: None,
            dir: None,
            started: None,
            last_ms: 0,
            fps: MAX_FPS,
            progress: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)),
            errors: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    pub fn state(&self) -> RecorderState {
        self.state
    }

    pub fn is_active(&self) -> bool {
        self.state.active
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// 产物路径（录制结束后才有意义）。
    pub fn output_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(OUTPUT_NAME))
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started
            .map(|s| s.elapsed().as_millis() as u64)
            .unwrap_or(0)
    }

    /// 是否到下一帧的时间（用于外壳决定是否抓帧）。第一帧立即可取。
    pub fn next_frame_due(&self) -> bool {
        if !self.state.active {
            return false;
        }
        if self.state.frames == 0 {
            return true;
        }
        let now = self.elapsed_ms();
        now.saturating_sub(self.last_ms) >= (1000 / self.fps.max(1) as u64).max(1)
    }

    /// 设定本次录制的帧率上限（在 `start` 之前调）。
    ///
    /// 白板录制用默认 10 就够；录制投屏流建议 15–20，否则手机上的动画
    /// 与手写会一顿一顿。
    pub fn set_fps(&mut self, fps: u32) {
        self.fps = fps.clamp(1, 60);
    }

    /// 本次录制的帧率上限。
    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// 开始录制。
    pub fn start(&mut self, dir: PathBuf) -> Result<(), String> {
        if self.state.active {
            return Ok(());
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建录制目录失败：{e}"))?;
        let (tx, rx) = channel::<Msg>();
        let d = dir.clone();
        let progress = self.progress.clone();
        let errors = self.errors.clone();
        let fps = self.fps;
        progress.store(0, std::sync::atomic::Ordering::Relaxed);
        errors.lock().map(|mut e| e.clear()).ok();

        let handle = std::thread::Builder::new()
            .name("rnote-record".into())
            .spawn(move || encode_loop(rx, d, progress, errors, fps))
            .map_err(|e| format!("启动录制线程失败：{e}"))?;

        self.tx = Some(tx);
        self.handle = Some(handle);
        self.dir = Some(dir);
        self.started = Some(Instant::now());
        self.last_ms = 0;
        self.state = RecorderState {
            active: true,
            seconds: 0,
            frames: 0,
        };
        log::info!("开始录制到 {:?}", self.dir);
        Ok(())
    }

    /// 推入一帧（从画布抓到的 RGBA）。过期即丢弃，不阻塞主线程。
    pub fn push_frame(&mut self, w: u32, h: u32, rgba: &[u8]) {
        if !self.state.active {
            return;
        }
        let now = self.elapsed_ms();
        if now.saturating_sub(self.last_ms) < (1000 / self.fps.max(1) as u64).max(1) {
            return;
        }
        if rgba.len() != (w as usize * h as usize * 4) {
            log::warn!("录制帧尺寸不匹配：{}x{} vs {}", w, h, rgba.len());
            return;
        }
        // 等比缩小到 MAX_EDGE 以内
        let (ow, oh, data) = if w.max(h) > MAX_EDGE {
            let k = MAX_EDGE as f32 / w.max(h) as f32;
            let nw = ((w as f32 * k).round() as u32).max(2);
            let nh = ((h as f32 * k).round() as u32).max(2);
            let bmp = rustynote_scene::Bitmap {
                width: w,
                height: h,
                rgba: rgba.to_vec(),
            };
            let s = bmp.scale_to(nw, nh);
            (nw, nh, s.rgba)
        } else {
            (w, h, rgba.to_vec())
        };
        if let Some(tx) = &self.tx {
            if tx
                .send(Msg::Frame {
                    data,
                    w: ow,
                    h: oh,
                    ts_ms: now,
                })
                .is_err()
            {
                if let Ok(mut e) = self.errors.lock() {
                    e.push("录制线程已退出".into());
                }
                self.state.active = false;
            } else {
                self.last_ms = now;
                self.state.frames += 1;
                self.state.seconds = (now / 1000) as u32;
            }
        }
    }

    /// 每帧刷新计时（即使没抓到帧也要更新时间显示）。
    pub fn tick(&mut self) {
        if self.state.active {
            self.state.seconds = (self.elapsed_ms() / 1000) as u32;
        }
    }

    /// 结束录制并等待落盘完成。返回产物目录。
    pub fn stop(&mut self) -> Option<PathBuf> {
        if !self.state.active {
            return self.dir.clone();
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Msg::Finish);
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.state.active = false;
        self.started = None;
        log::info!("录制结束，产物在 {:?}", self.dir);
        self.dir.clone()
    }

    pub fn errors(&self) -> Vec<String> {
        self.errors.lock().map(|e| e.clone()).unwrap_or_default()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// 编码线程：收帧 → 编 H.264 → 最后一次性封装 mp4 落盘。
///
/// 之所以把 mp4 攒到最后写：MP4 的 `moov` 在文件尾部，需要全部样本尺寸与时间
/// 才能算。白板录制的量级（几分钟 / 上千帧）攒在内存里没问题；要录很久的话，
/// 这里该改成「边写 mdat 边记偏移、最后回填 moov」——留作后续。
fn encode_loop(
    rx: std::sync::mpsc::Receiver<Msg>,
    dir: PathBuf,
    progress: std::sync::Arc<std::sync::atomic::AtomicU32>,
    errors: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    fps: u32,
) {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|x| x.as_millis() as u64)
        .unwrap_or(0);

    let q = rustynote_foundation::QualityPreset::High.profile();
    let mut enc = match H264Enc::new(q) {
        Ok(e) => e,
        Err(e) => {
            if let Ok(mut v) = errors.lock() {
                v.push(format!("H.264 编码器初始化失败：{e}"));
            }
            return;
        }
    };

    let mut samples: Vec<mp4::Sample> = Vec::new();
    let mut last_ts = 0u64;
    let mut dims = (0u32, 0u32);

    while let Ok(m) = rx.recv() {
        match m {
            Msg::Frame { data, w, h, ts_ms } => {
                // H.264 4:2:0 要求偶数宽高，先裁好再编码，这样记进 avc1 的尺寸
                // 就是我们真正编出来的尺寸。
                let ew = w & !1;
                let eh = h & !1;
                if ew < 2 || eh < 2 {
                    continue;
                }
                let px = if ew == w && eh == h {
                    data
                } else {
                    trim_even(&data, w as usize, ew as usize, eh as usize)
                };
                let frame = CapturedFrame::new(ew, eh, px, ts_ms);
                // 每帧强制关键帧：白板帧间差异大，全 I 帧让任意一帧都干净。
                let blocks = match enc.encode(&frame, true) {
                    Ok(b) => b,
                    Err(e) => {
                        if let Ok(mut v) = errors.lock() {
                            v.push(format!("编码失败：{e}"));
                        }
                        break;
                    }
                };
                let Some(stream) = blocks.into_iter().next() else {
                    continue; // 编码器判定本帧可跳过
                };
                let nals = annexb_to_nals(&stream);
                if nals.is_empty() {
                    continue;
                }
                let dur = if samples.is_empty() {
                    (1000 / fps.max(1) as u64).max(1) as u32
                } else {
                    (ts_ms.saturating_sub(last_ts)).max(1) as u32
                };
                samples.push(mp4::Sample {
                    data: nals_to_avcc(&nals),
                    dur_ms: dur,
                    keyframe: true,
                });
                last_ts = ts_ms;
                if dims.0 == 0 {
                    dims = (ew, eh);
                }
                progress.store(samples.len() as u32, std::sync::atomic::Ordering::Relaxed);
            }
            Msg::Finish => break,
        }
    }

    let (w, h) = dims;
    let (sps, pps) = match enc.sps_pps() {
        Some((s, p)) => (s.clone(), p.clone()),
        None => {
            if let Ok(mut v) = errors.lock() {
                v.push("没有拿到 SPS/PPS，无法封装 MP4".into());
            }
            return;
        }
    };
    if samples.is_empty() || w == 0 {
        if let Ok(mut v) = errors.lock() {
            v.push("没有编出任何帧".into());
        }
        return;
    }

    let bytes = mp4::build(w, h, &sps, &pps, &samples, mp4::ftyp_len() + 8);
    if let Err(e) = mp4::write_to(&dir.join(OUTPUT_NAME), &bytes) {
        if let Ok(mut v) = errors.lock() {
            v.push(format!("写 {OUTPUT_NAME} 失败：{e}"));
        }
        return;
    }

    let manifest = Manifest {
        format: "rustynote-recording".into(),
        version: 2,
        app: format!("RustyNote {}", rustynote_foundation::VERSION),
        file: OUTPUT_NAME.into(),
        started_unix_ms: started,
        duration_ms: last_ts,
        fps_limit: fps,
        frames: samples.len() as u32,
        codec: "h264/avc1".into(),
    };
    if let Ok(text) = serde_json::to_string_pretty(&manifest) {
        let _ = std::fs::write(dir.join("manifest.json"), text);
    }
    log::info!(
        "录制完成：{} 帧 {}x{} → {}",
        samples.len(),
        w,
        h,
        dir.join(OUTPUT_NAME).display()
    );
}

/// 裁掉最后一列 / 行，使宽高为偶数（H.264 4:2:0 的要求）。
fn trim_even(px: &[u8], src_w: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let s = y * src_w * 4;
        let d = y * w * 4;
        out[d..d + w * 4].copy_from_slice(&px[s..s + w * 4]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rn_rec_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn rate_limit_drops_frames() {
        let dir = tmpdir("b");
        let mut r = Recorder::new();
        r.start(dir.clone()).unwrap();
        for _ in 0..20 {
            r.push_frame(2, 2, &[1u8; 2 * 2 * 4]);
        }
        // 同一毫秒内只应接受 1 帧
        assert!(r.state().frames <= 1);
        r.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mismatched_buffer_is_rejected() {
        let dir = tmpdir("d");
        let mut r = Recorder::new();
        r.start(dir.clone()).unwrap();
        r.push_frame(8, 8, &[0u8; 16]);
        assert_eq!(r.state().frames, 0);
        r.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stop_without_start_is_safe() {
        let mut r = Recorder::new();
        assert!(r.stop().is_none());
        assert!(!r.is_active());
    }

    #[test]
    fn double_start_is_noop() {
        let dir = tmpdir("e");
        let mut r = Recorder::new();
        r.start(dir.clone()).unwrap();
        r.start(dir.clone()).unwrap();
        assert!(r.is_active());
        r.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn next_frame_due_logic() {
        let dir = tmpdir("f");
        let mut r = Recorder::new();
        assert!(!r.next_frame_due());
        r.start(dir.clone()).unwrap();
        assert!(r.next_frame_due());
        r.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trim_even_drops_odd_column_and_row() {
        // 3x3 → 2x2
        let px: Vec<u8> = (0..(3 * 3 * 4)).map(|i| i as u8).collect();
        let out = trim_even(&px, 3, 2, 2);
        assert_eq!(out.len(), 2 * 2 * 4);
        // 第一行前两个像素应保留
        assert_eq!(&out[0..8], &px[0..8]);
        // 第二行应取源的第 2 行（跳过被裁掉的那一列）
        assert_eq!(&out[8..16], &px[3 * 4..3 * 4 + 8]);
    }

    /// 端到端：真录一段，产物应是可被解析的 mp4。
    ///
    /// 这里只断言「文件存在、有 ftyp/mdat/moov、manifest 写对」；「是不是合法
    /// mp4」交给 CI 里的 `ffprobe` 判——那才是独立第三方证据。
    #[test]
    fn recording_produces_mp4_when_encoder_available() {
        if !rustynote_cast::H264Encoder::available() {
            eprintln!("openh264 不可用，跳过");
            return;
        }
        let dir = tmpdir("mp4");
        let mut r = Recorder::new();
        r.start(dir.clone()).unwrap();
        // 编几帧纯色（要有变化，否则编码器可能整帧跳过）
        for i in 0..4u8 {
            std::thread::sleep(std::time::Duration::from_millis(110));
            let w = 64u32;
            let h = 48u32;
            let mut px = vec![0u8; (w * h * 4) as usize];
            for (k, b) in px.iter_mut().enumerate() {
                *b = if (k / 4) % 4 == i as usize % 4 {
                    200
                } else {
                    40
                };
            }
            r.push_frame(w, h, &px);
        }
        let out = r.stop().unwrap();
        assert_eq!(out, dir);
        for e in r.errors() {
            eprintln!("录制错误：{e}");
        }

        let mp4_path = dir.join(OUTPUT_NAME);
        if !mp4_path.exists() {
            // 编码器可用但没出片，是**真失败**，要说出来
            panic!("应产出 {OUTPUT_NAME}，errors={:?}", r.errors());
        }
        let bytes = std::fs::read(&mp4_path).unwrap();
        assert!(bytes.len() > 100, "mp4 不该这么小：{} 字节", bytes.len());
        assert_eq!(&bytes[4..8], b"ftyp", "应以 ftyp 开头");
        assert!(bytes.windows(4).any(|w| w == b"moov"), "应含 moov");
        assert!(bytes.windows(4).any(|w| w == b"mdat"), "应含 mdat");

        let text = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(text.contains("rustynote-recording"));
        assert!(text.contains("recording.mp4"));
        assert!(text.contains("h264/avc1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
