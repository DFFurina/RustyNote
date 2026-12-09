//! 最小 MP4（ISO/IEC 14496-12）封装：把 H.264 码流写成能播的 `.mp4`。
//!
//! 为什么自己写而不是引 FFmpeg：录制这条链路只需要「H.264 裸流 → MP4」这一件事，
//! 而 `openh264` 已经在依赖里（投屏编码在用）。为它拖进一整套 FFmpeg 不划算，
//! 而 MP4 的骨架是**定长 box 的嵌套**，写到「能被播放器打开」的程度是可控的。
//!
//! ## 范围与取舍
//!
//! - **AVC（H.264）单轨视频，无音频**。投屏音频在 macOS 上本来也拿不到系统声音
//!   （Apple 不允许，需要用户装虚拟声卡），所以先不做。
//! - **每帧都当关键帧**（`stss` 里列全部帧）。白板录制的帧间冗余本来就大，
//!   先保证「一定能播」，再谈体积。
//! - **先写 `mdat`、最后写 `moov`**。这样不必回填偏移，`stco` 可以先算后写。
//! - 时间基固定 **1000 刻度/秒**，于是 `stts` 里的 delta 就是毫秒直读。
//!
//! ## 校验方式
//!
//! box 是纯字节拼装，所以单元测试直接查字节（长度前缀、box 类型、`stsz` 里
//! 的样本数）；端到端则交给 CI 里的 `ffprobe` 去判「是不是合法 mp4」。
#![allow(dead_code)]

use std::io::Write;

/// 时间基：1000 刻度/秒（于是 stts 的 delta 就是毫秒）。
pub const TIMESCALE: u32 = 1000;

/// 一帧编码后的数据（AVCC 格式：每个 NAL 前面是 4 字节大端长度）。
pub struct Sample {
    pub data: Vec<u8>,
    /// 该帧在轨上的时长（毫秒）。
    pub dur_ms: u32,
    /// 是否关键帧（IDR）。
    pub keyframe: bool,
}

/// 拼一个 box：4 字节长度 + 4 字节类型 + 负载。
///
/// 长度按 ISO/IEC 14496-12 是**含头**的（8 + 负载），这是最容易写错的一处。
fn box_bytes(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + payload.len());
    v.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(payload);
    v
}

fn u16b(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}

fn u32b(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// `fullbox`：box 里多一个 1 字节版本 + 3 字节 flags。
fn fullbox(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(4 + payload.len());
    p.push(version);
    p.extend_from_slice(&flags.to_be_bytes()[1..]); // 低 3 字节
    p.extend_from_slice(payload);
    box_bytes(kind, &p)
}

/// `ftyp`：声明是 `isom` 家族、并用 `avc1` 作为兼容品牌。
fn ftyp() -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(b"isom");
    p.extend_from_slice(&u32b(0x200)); // minor version
    p.extend_from_slice(b"isom");
    p.extend_from_slice(b"iso2");
    p.extend_from_slice(b"avc1");
    p.extend_from_slice(b"mp41");
    box_bytes(b"ftyp", &p)
}

/// `mvhd`：整片的总时长。
fn mvhd(dur_ms: u32) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(0)); // creation_time
    p.extend_from_slice(&u32b(0)); // modification_time
    p.extend_from_slice(&u32b(TIMESCALE));
    p.extend_from_slice(&u32b(dur_ms));
    p.extend_from_slice(&u32b(0x0001_0000)); // rate 1.0
    p.extend_from_slice(&u16b(0x0100)); // volume 1.0
    p.extend_from_slice(&[0u8; 10]); // reserved
    p.extend_from_slice(&unity_matrix());
    p.extend_from_slice(&[0u8; 24]); // pre_defined
    p.extend_from_slice(&u32b(2)); // next_track_ID
    fullbox(b"mvhd", 0, 0, &p)
}

fn unity_matrix() -> [u8; 36] {
    let mut m = [0u8; 36];
    let vals: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
    for (i, v) in vals.iter().enumerate() {
        m[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    m
}

/// `tkhd`：轨头。宽高用 16.16 定点。
fn tkhd(dur_ms: u32, w: u32, h: u32) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(0)); // creation
    p.extend_from_slice(&u32b(0)); // modification
    p.extend_from_slice(&u32b(1)); // track_ID
    p.extend_from_slice(&u32b(0)); // reserved
    p.extend_from_slice(&u32b(dur_ms));
    p.extend_from_slice(&[0u8; 8]); // reserved
    p.extend_from_slice(&u16b(0)); // layer
    p.extend_from_slice(&u16b(0)); // alternate_group
    p.extend_from_slice(&u16b(0)); // volume（视频轨为 0）
    p.extend_from_slice(&u16b(0)); // reserved
    p.extend_from_slice(&unity_matrix());
    p.extend_from_slice(&u32b(w << 16));
    p.extend_from_slice(&u32b(h << 16));
    // flags: enabled(1) | in_movie(2) | in_preview(4)
    fullbox(b"tkhd", 0, 0x7, &p)
}

fn mdhd(dur_ms: u32) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(0));
    p.extend_from_slice(&u32b(0));
    p.extend_from_slice(&u32b(TIMESCALE));
    p.extend_from_slice(&u32b(dur_ms));
    p.extend_from_slice(&u16b(0x55c4)); // language "und"
    p.extend_from_slice(&u16b(0));
    fullbox(b"mdhd", 0, 0, &p)
}

fn hdlr() -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(0)); // pre_defined
    p.extend_from_slice(b"vide"); // handler_type
    p.extend_from_slice(&[0u8; 12]); // reserved
    p.extend_from_slice(b"VideoHandler\0");
    fullbox(b"hdlr", 0, 0, &p)
}

fn vmhd() -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u16b(0)); // graphicsmode
    p.extend_from_slice(&[0u8; 6]); // opcolor
    fullbox(b"vmhd", 0, 1, &p)
}

/// `dref`：只有一个「自身包含」条目。
fn dinf() -> Vec<u8> {
    let entry = fullbox(b"url ", 0, 1, &[]); // flags=1 → 数据就在本文件
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(1)); // entry_count
    p.extend_from_slice(&entry);
    box_bytes(b"dinf", &fullbox(b"dref", 0, 0, &p))
}

/// `avcC`：AVCDecoderConfigurationRecord，装 SPS/PPS。
fn avcc(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut p = vec![
        1,                                    // configurationVersion
        sps.first().copied().unwrap_or(0x42), // AVCProfileIndication
        sps.get(1).copied().unwrap_or(0),     // profile_compatibility
        sps.get(2).copied().unwrap_or(0x1e),  // AVCLevelIndication
        0xff,                                 // 4 字节长度前缀（lengthSizeMinusOne = 3）
        0xe1,                                 // numOfSPS = 1（高 3 位保留）
    ];
    p.extend_from_slice(&u16b(sps.len() as u16));
    p.extend_from_slice(sps);
    p.push(1); // numOfPPS
    p.extend_from_slice(&u16b(pps.len() as u16));
    p.extend_from_slice(pps);
    box_bytes(b"avcC", &p)
}

/// `avc1`：视频样本条目（内嵌 `avcC`）。
fn avc1(w: u32, h: u32, sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&[0u8; 6]); // reserved
    p.extend_from_slice(&u16b(1)); // data_reference_index
    p.extend_from_slice(&[0u8; 16]); // pre_defined + reserved
    p.extend_from_slice(&u16b(w as u16));
    p.extend_from_slice(&u16b(h as u16));
    p.extend_from_slice(&u32b(0x0048_0000)); // horizresolution 72dpi
    p.extend_from_slice(&u32b(0x0048_0000)); // vertresolution
    p.extend_from_slice(&u32b(0)); // reserved
    p.extend_from_slice(&u16b(1)); // frame_count
    p.extend_from_slice(&[0u8; 32]); // compressorname
    p.extend_from_slice(&u16b(0x0018)); // depth
    p.extend_from_slice(&u16b(0xffff)); // pre_defined = -1
    p.extend_from_slice(&avcc(sps, pps));
    box_bytes(b"avc1", &p)
}

fn stsd(w: u32, h: u32, sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(1)); // entry_count
    p.extend_from_slice(&avc1(w, h, sps, pps));
    fullbox(b"stsd", 0, 0, &p)
}

/// `stts`：时间 → 样本。连续相同 delta 会合并成一条记录。
fn stts(samples: &[Sample]) -> Vec<u8> {
    let mut runs: Vec<(u32, u32)> = Vec::new(); // (count, delta)
    for s in samples {
        match runs.last_mut() {
            Some((n, d)) if *d == s.dur_ms => *n += 1,
            _ => runs.push((1, s.dur_ms)),
        }
    }
    let mut entries = Vec::new();
    for (n, d) in &runs {
        entries.extend_from_slice(&u32b(*n));
        entries.extend_from_slice(&u32b(*d));
    }
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(runs.len() as u32));
    p.extend_from_slice(&entries);
    fullbox(b"stts", 0, 0, &p)
}

fn stsc() -> Vec<u8> {
    // 所有样本都在 chunk 1、每 chunk 1 个样本 → 一条记录
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(1));
    p.extend_from_slice(&u32b(1)); // first_chunk
    p.extend_from_slice(&u32b(1)); // samples_per_chunk
    p.extend_from_slice(&u32b(1)); // sample_description_index
    fullbox(b"stsc", 0, 0, &p)
}

fn stsz(samples: &[Sample]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(0)); // sample_size=0 → 每样本尺寸在表里
    p.extend_from_slice(&u32b(samples.len() as u32));
    for s in samples {
        p.extend_from_slice(&u32b(s.data.len() as u32));
    }
    fullbox(b"stsz", 0, 0, &p)
}

fn stss(samples: &[Sample]) -> Vec<u8> {
    let keys: Vec<u32> = samples
        .iter()
        .enumerate()
        .filter(|(_, s)| s.keyframe)
        .map(|(i, _)| i as u32 + 1)
        .collect();
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(keys.len() as u32));
    for k in keys {
        p.extend_from_slice(&u32b(k));
    }
    fullbox(b"stss", 0, 0, &p)
}

/// `stco`：每帧一个 chunk，偏移是它在 `mdat` 里的绝对位置。
fn stco(offsets: &[u32]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&u32b(offsets.len() as u32));
    for o in offsets {
        p.extend_from_slice(&u32b(*o));
    }
    fullbox(b"stco", 0, 0, &p)
}

fn stbl(w: u32, h: u32, sps: &[u8], pps: &[u8], samples: &[Sample], offsets: &[u32]) -> Vec<u8> {
    let mut p = Vec::new();
    p.extend_from_slice(&stsd(w, h, sps, pps));
    p.extend_from_slice(&stts(samples));
    p.extend_from_slice(&stss(samples));
    p.extend_from_slice(&stsc());
    p.extend_from_slice(&stsz(samples));
    p.extend_from_slice(&stco(offsets));
    box_bytes(b"stbl", &p)
}

/// 组装整片。
///
/// `mdat_payload_start` 是 `mdat` 里第一个**负载字节**在整个文件里的偏移；
/// 因为 `ftyp` 与 `mdat` 的头都是定长（`ftyp` 变长、`mdat` 头 8 字节），
/// 调用方要把每个样本在文件里的绝对位置算好传进来。
pub fn build(
    w: u32,
    h: u32,
    sps: &[u8],
    pps: &[u8],
    samples: &[Sample],
    mdat_payload_start: u32,
) -> Vec<u8> {
    // 每个样本一个 chunk，偏移依次累加
    let mut offsets = Vec::with_capacity(samples.len());
    let mut cur = mdat_payload_start;
    for s in samples {
        offsets.push(cur);
        cur += s.data.len() as u32;
    }
    let dur_ms: u32 = samples.iter().map(|s| s.dur_ms).sum();

    let stbl_box = stbl(w, h, sps, pps, samples, &offsets);
    let mut minf_payload = vmhd();
    minf_payload.extend_from_slice(&dinf());
    minf_payload.extend_from_slice(&stbl_box);
    let minf = box_bytes(b"minf", &minf_payload);

    let mut mdia_payload = mdhd(dur_ms);
    mdia_payload.extend_from_slice(&hdlr());
    mdia_payload.extend_from_slice(&minf);
    let mdia = box_bytes(b"mdia", &mdia_payload);

    let mut trak_payload = tkhd(dur_ms, w, h);
    trak_payload.extend_from_slice(&mdia);
    let trak = box_bytes(b"trak", &trak_payload);

    let mut moov_payload = mvhd(dur_ms);
    moov_payload.extend_from_slice(&trak);
    let moov = box_bytes(b"moov", &moov_payload);

    // mdat：8 字节头 + 全部样本数据
    let mut mdat = Vec::new();
    let body_len: usize = samples.iter().map(|s| s.data.len()).sum();
    mdat.extend_from_slice(&((body_len + 8) as u32).to_be_bytes());
    mdat.extend_from_slice(b"mdat");
    for s in samples {
        mdat.extend_from_slice(&s.data);
    }

    let mut out = ftyp();
    out.extend_from_slice(&mdat);
    out.extend_from_slice(&moov);
    out
}

/// 把组装好的字节写盘。
pub fn write_to(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)
}

/// `ftyp` 的长度。调用方算 `mdat` 负载起点时要用（`ftyp` 是变长的，
/// 所以不能假定它 24 字节——虽然当前实现恰好是）。
pub fn ftyp_len() -> u32 {
    ftyp().len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(n: usize, key: bool) -> Sample {
        Sample {
            data: vec![0xab; n],
            dur_ms: 100,
            keyframe: key,
        }
    }

    /// 因为 mdat 紧跟在 ftyp 后面，所以负载起点 = ftyp_len + 8。
    /// 与样本内容无关，所以不带参数。
    fn payload_start() -> u32 {
        ftyp_len() + 8
    }

    #[test]
    fn box_length_includes_its_header() {
        let b = box_bytes(b"abcd", &[1, 2, 3]);
        assert_eq!(b.len(), 11);
        assert_eq!(&b[0..4], &11u32.to_be_bytes(), "长度应含 8 字节头");
        assert_eq!(&b[4..8], b"abcd");
        assert_eq!(&b[8..], &[1, 2, 3]);
    }

    #[test]
    fn build_produces_expected_top_level_boxes() {
        let samples = vec![sample(10, true), sample(4, false), sample(6, false)];
        let bytes = build(
            64,
            48,
            &[0x67, 0x42, 0x1e],
            &[0x68, 1],
            &samples,
            payload_start(),
        );

        // 顶层三个 box 依次是 ftyp / mdat / moov，且长度自洽
        let mut off = 0usize;
        let mut kinds = Vec::new();
        while off + 8 <= bytes.len() {
            let len = u32::from_be_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
            let kind = String::from_utf8_lossy(&bytes[off + 4..off + 8]).to_string();
            kinds.push(kind);
            assert!(len >= 8, "box 长度不可能小于 8");
            off += len;
        }
        assert_eq!(off, bytes.len(), "box 长度应首尾相接、正好盖住整个文件");
        assert_eq!(kinds, vec!["ftyp", "mdat", "moov"]);
    }

    #[test]
    fn stsz_lists_every_sample_size() {
        let samples = vec![sample(10, true), sample(4, false), sample(6, false)];
        let b = stsz(&samples);
        // fullbox 头 12 字节（8 box + 4 version/flags）之后：sample_size(4) + count(4)
        let count = u32::from_be_bytes(b[16..20].try_into().unwrap());
        assert_eq!(count, 3, "样本数应为 3");
        let sizes: Vec<u32> = (0..3)
            .map(|i| u32::from_be_bytes(b[20 + i * 4..24 + i * 4].try_into().unwrap()))
            .collect();
        assert_eq!(sizes, vec![10, 4, 6]);
    }

    #[test]
    fn stts_merges_identical_durations() {
        let samples = vec![sample(1, true), sample(1, false), sample(1, false)];
        let b = stts(&samples);
        let entries = u32::from_be_bytes(b[12..16].try_into().unwrap());
        assert_eq!(entries, 1, "三段相同时长应合并成一条记录");
        let count = u32::from_be_bytes(b[16..20].try_into().unwrap());
        assert_eq!(count, 3);
    }

    #[test]
    fn stss_only_lists_keyframes() {
        let samples = vec![sample(1, true), sample(1, false), sample(1, true)];
        let b = stss(&samples);
        let n = u32::from_be_bytes(b[12..16].try_into().unwrap());
        assert_eq!(n, 2);
        let ids: Vec<u32> = (0..2)
            .map(|i| u32::from_be_bytes(b[16 + i * 4..20 + i * 4].try_into().unwrap()))
            .collect();
        assert_eq!(ids, vec![1, 3], "样本号从 1 开始");
    }

    #[test]
    fn stco_offsets_follow_sample_sizes() {
        let samples = vec![sample(10, true), sample(4, false)];
        let start = payload_start();
        let b = build(8, 8, &[1, 2, 3], &[4], &samples, start);
        // 在 moov 里找 stco，抽出偏移（偏移 4 字节、count 4 字节）
        let pos = b.windows(4).position(|w| w == b"stco").expect("应有 stco");
        let count = u32::from_be_bytes(b[pos + 8..pos + 12].try_into().unwrap());
        assert_eq!(count, 2);
        let o0 = u32::from_be_bytes(b[pos + 12..pos + 16].try_into().unwrap());
        let o1 = u32::from_be_bytes(b[pos + 16..pos + 20].try_into().unwrap());
        assert_eq!(o0, start, "首帧偏移应等于 mdat 负载起点");
        assert_eq!(o1, start + 10, "次帧偏移应加上首帧长度");
    }

    #[test]
    fn avcc_declares_four_byte_length_prefix() {
        let b = avcc(&[0x67, 0x42, 0x1e, 0x05], &[0x68, 0xce]);
        // box 头 8 字节后：version, profile, compat, level, lengthSizeMinusOne
        assert_eq!(b[8], 1, "configurationVersion");
        assert_eq!(b[12], 0xff, "lengthSizeMinusOne 应为 3（4 字节长度）");
        assert_eq!(b[13], 0xe1, "numOfSPS 应为 1");
        let sps_len = u16::from_be_bytes(b[14..16].try_into().unwrap());
        assert_eq!(sps_len, 4);
    }
}
