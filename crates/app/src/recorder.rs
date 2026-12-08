//! 录制：把画布帧序列写成 PNG 序列 + 索引清单。
//!
//! 为什么不是 MP4：H.264 封装需要 muxer（本项目不引 FFmpeg），而 PNG 序列
//! 无依赖、可被任何工具再合成；索引清单里带上每帧时间戳，方便后续转视频。
//! 录制在独立线程写盘，主线程只做一次 `push_frame`（拷贝一帧像素）。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::time::Instant;

/// 录制状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecorderState {
    pub active: bool,
    pub seconds: u32,
    pub frames: u32,
}

/// 帧率上限（超过就丢帧，白板场景 10fps 已够）。
pub const MAX_FPS: u32 = 10;
/// 录制帧的最大长边（超过会等比缩小，避免文件爆炸）。
pub const MAX_EDGE: u32 = 1600;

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
    frames: Vec<FrameMeta>,
    errors: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct FrameMeta {
    file: String,
    ts_ms: u64,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    app: String,
    started_unix_ms: u64,
    duration_ms: u64,
    fps_limit: u32,
    frames: Vec<FrameMeta>,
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
            frames: Vec::new(),
            errors: Vec::new(),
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
        now.saturating_sub(self.last_ms) >= (1000 / MAX_FPS as u64).max(1)
    }

    /// 开始录制。
    pub fn start(&mut self, dir: PathBuf) -> Result<(), String> {
        if self.state.active {
            return Ok(());
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("创建录制目录失败：{e}"))?;
        let (tx, rx) = channel::<Msg>();
        let d = dir.clone();
        let handle = std::thread::Builder::new()
            .name("rnote-record".into())
            .spawn(move || {
                let mut metas: Vec<FrameMeta> = Vec::new();
                let started = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|x| x.as_millis() as u64)
                    .unwrap_or(0);
                let mut last_ts = 0u64;
                while let Ok(m) = rx.recv() {
                    match m {
                        Msg::Frame { data, w, h, ts_ms } => {
                            let name = format!("f{:06}.png", metas.len());
                            let path = d.join(&name);
                            let bmp = rustynote_scene::Bitmap { width: w, height: h, rgba: data };
                            match bmp.encode_png() {
                                Ok(bytes) => {
                                    if std::fs::write(&path, bytes).is_ok() {
                                        metas.push(FrameMeta { file: name, ts_ms, width: w, height: h });
                                        last_ts = ts_ms;
                                    }
                                }
                                Err(e) => {
                                    log::warn!("录制帧编码失败：{e}");
                                }
                            }
                        }
                        Msg::Finish => {
                            let manifest = Manifest {
                                format: "rustynote-recording".into(),
                                version: 1,
                                app: format!("RustyNote {}", rustynote_foundation::VERSION),
                                started_unix_ms: started,
                                duration_ms: last_ts,
                                fps_limit: MAX_FPS,
                                frames: metas.clone(),
                            };
                            if let Ok(text) = serde_json::to_string_pretty(&manifest) {
                                let _ = std::fs::write(d.join("manifest.json"), text);
                            }
                            if let Ok(mut readme) = std::fs::File::create(d.join("README.txt")) {
                                let _ = readme.write_all(
                                    "RustyNote 录制产物：PNG 帧序列 + manifest.json（含每帧时间戳）。\n\
                                     用 ffmpeg 合成视频示例：\n\
                                     ffmpeg -framerate 10 -i f%06d.png -c:v libx264 -pix_fmt yuv420p out.mp4\n"
                                        .as_bytes(),
                                );
                            }
                            break;
                        }
                    }
                }
            })
            .map_err(|e| format!("启动录制线程失败：{e}"))?;
        self.tx = Some(tx);
        self.handle = Some(handle);
        self.dir = Some(dir);
        self.started = Some(Instant::now());
        self.last_ms = 0;
        self.frames.clear();
        self.errors.clear();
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
        if now.saturating_sub(self.last_ms) < (1000 / MAX_FPS as u64).max(1) {
            return;
        }
        if rgba.len() != (w as usize * h as usize * 4) {
            log::warn!("录制帧尺寸不匹配：{}x{} vs {}", w, h, rgba.len());
            return;
        }
        // 等比缩小到 MAX_EDGE 以内
        let (ow, oh, data) = if w.max(h) > MAX_EDGE {
            let k = MAX_EDGE as f32 / w.max(h) as f32;
            let nw = ((w as f32 * k).round() as u32).max(1);
            let nh = ((h as f32 * k).round() as u32).max(1);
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
                self.errors.push("录制线程已退出".into());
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

    pub fn errors(&self) -> &[String] {
        &self.errors
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.stop();
    }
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
    fn start_stop_writes_manifest() {
        let dir = tmpdir("a");
        let mut r = Recorder::new();
        r.start(dir.clone()).unwrap();
        assert!(r.is_active());
        r.push_frame(4, 4, &[10u8; 4 * 4 * 4]);
        // 强制跨过帧间隔
        std::thread::sleep(std::time::Duration::from_millis(120));
        r.push_frame(4, 4, &[20u8; 4 * 4 * 4]);
        let out = r.stop().unwrap();
        assert_eq!(out, dir);
        assert!(!r.is_active());
        assert!(dir.join("manifest.json").exists());
        assert!(dir.join("README.txt").exists());
        let text = std::fs::read_to_string(dir.join("manifest.json")).unwrap();
        assert!(text.contains("rustynote-recording"));
        assert!(text.contains("f000000.png"));
        let _ = std::fs::remove_dir_all(&dir);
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
    fn oversized_frame_is_scaled() {
        let dir = tmpdir("c");
        let mut r = Recorder::new();
        r.start(dir.clone()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let w = MAX_EDGE * 2;
        let h = 100u32;
        r.push_frame(w, h, &vec![0u8; (w * h * 4) as usize]);
        r.stop();
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".png"))
            .collect();
        assert_eq!(files.len(), 1);
        let bytes = std::fs::read(files[0].path()).unwrap();
        let bmp = rustynote_scene::Bitmap::decode_bytes(&bytes).unwrap();
        assert!(bmp.width <= MAX_EDGE, "w={}", bmp.width);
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
}
