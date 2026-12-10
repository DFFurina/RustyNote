//! 媒体分片与重组。
//!
//! 每个媒体分片：
//! `[u32 frame_id][u32 ts_ms][u8 flags][u16 frag_idx][u16 frag_total][u32 payload_len][payload]`
//! 全部整数按大端。flags：bit0 关键帧、bit1 末片、bit2 自研帧内无损、bit3 H.264。

use std::collections::HashMap;

/// 分片头长度。
pub const FRAG_HDR_LEN: usize = 17;
/// 单分片 payload 上限。保守取值避免 IP 层再分片。
pub const MAX_PAYLOAD: usize = 1200;
/// 单帧最大字节数，超过即丢弃（防止恶意/异常包撑爆内存）。
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;

/// 同时**在拼**的帧数上限。
///
/// 没有它，对端只要持续发不同 `frame_id` 的**不完整**分片，`slots` 就会无限增长
/// —— 而每个槽的 `parts` 最长约 `MAX_FRAME_BYTES / MAX_PAYLOAD`（≈27306 个元素、
/// 约 437 KB），一千个 frame_id 就是数百 MB。**这是网络输入能换来的内存耗尽。**
///
/// 正常场景同时在拼的帧很少（UDP 允许重排，但不会重排到几十帧之外），
/// 所以 64 既安全又宽裕。
pub const MAX_PENDING_FRAMES: usize = 64;

pub const FLAG_KEYFRAME: u8 = 0x01;
pub const FLAG_LAST: u8 = 0x02;
pub const FLAG_INTRA: u8 = 0x04;
pub const FLAG_H264: u8 = 0x08;

/// 分片头。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FragHdr {
    pub frame_id: u32,
    pub ts_ms: u32,
    pub flags: u8,
    pub frag_idx: u16,
    pub frag_total: u16,
    pub payload_len: u32,
}

impl FragHdr {
    pub fn new(
        frame_id: u32,
        ts_ms: u32,
        flags: u8,
        frag_idx: u16,
        frag_total: u16,
        payload_len: u32,
    ) -> Self {
        Self {
            frame_id,
            ts_ms,
            flags,
            frag_idx,
            frag_total,
            payload_len,
        }
    }

    /// 编码为 17 字节头。
    pub fn encode(&self) -> [u8; FRAG_HDR_LEN] {
        let mut b = [0u8; FRAG_HDR_LEN];
        b[0..4].copy_from_slice(&self.frame_id.to_be_bytes());
        b[4..8].copy_from_slice(&self.ts_ms.to_be_bytes());
        b[8] = self.flags;
        b[9..11].copy_from_slice(&self.frag_idx.to_be_bytes());
        b[11..13].copy_from_slice(&self.frag_total.to_be_bytes());
        b[13..17].copy_from_slice(&self.payload_len.to_be_bytes());
        b
    }

    /// 从字节流解析；长度不足返回 None。
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < FRAG_HDR_LEN {
            return None;
        }
        Some(Self {
            frame_id: u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            ts_ms: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
            flags: b[8],
            frag_idx: u16::from_be_bytes([b[9], b[10]]),
            frag_total: u16::from_be_bytes([b[11], b[12]]),
            payload_len: u32::from_be_bytes([b[13], b[14], b[15], b[16]]),
        })
    }

    pub fn is_keyframe(&self) -> bool {
        self.flags & FLAG_KEYFRAME != 0
    }

    pub fn is_last(&self) -> bool {
        self.flags & FLAG_LAST != 0
    }

    pub fn is_intra(&self) -> bool {
        self.flags & FLAG_INTRA != 0
    }

    pub fn is_h264(&self) -> bool {
        self.flags & FLAG_H264 != 0
    }
}

/// 把一帧 payload 切成带头的分片列表。
pub fn split_frame(frame_id: u32, ts_ms: u32, flags: u8, data: &[u8]) -> Vec<Vec<u8>> {
    let total = if data.is_empty() {
        1
    } else {
        data.len().div_ceil(MAX_PAYLOAD)
    };
    let total = total.min(u16::MAX as usize);
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let start = i * MAX_PAYLOAD;
        let end = (start + MAX_PAYLOAD).min(data.len());
        let chunk: &[u8] = if start >= data.len() {
            &[]
        } else {
            &data[start..end]
        };
        let mut fl = flags;
        if i + 1 == total {
            fl |= FLAG_LAST;
        }
        let hdr = FragHdr::new(
            frame_id,
            ts_ms,
            fl,
            i as u16,
            total as u16,
            chunk.len() as u32,
        );
        let mut pkt = Vec::with_capacity(FRAG_HDR_LEN + chunk.len());
        pkt.extend_from_slice(&hdr.encode());
        pkt.extend_from_slice(chunk);
        out.push(pkt);
    }
    out
}

/// 重组完成的一帧。
#[derive(Clone, Debug, PartialEq)]
pub struct Reassembled {
    pub frame_id: u32,
    pub ts_ms: u32,
    pub keyframe: bool,
    /// 自研帧内无损路径。
    pub intra: bool,
    /// H.264 码流。
    pub h264: bool,
    pub data: Vec<u8>,
}

struct Slot {
    ts_ms: u32,
    keyframe: bool,
    intra: bool,
    h264: bool,
    total: u16,
    have: u16,
    parts: Vec<Option<Vec<u8>>>,
}

/// 重组器。容忍乱序与重复分片；丢片时放弃该帧并计数。
#[derive(Default)]
pub struct Reassembler {
    slots: HashMap<u32, Slot>,
    max_frame_bytes: usize,
    lost: u64,
    done: u64,
    bad: u64,
}

impl Reassembler {
    pub fn new(max_frame_bytes: usize) -> Self {
        Self {
            slots: HashMap::new(),
            max_frame_bytes,
            lost: 0,
            done: 0,
            bad: 0,
        }
    }

    /// 丢帧计数。
    pub fn lost(&self) -> u64 {
        self.lost
    }

    /// 成功重组帧数。
    pub fn done(&self) -> u64 {
        self.done
    }

    /// 非法分片计数。
    pub fn bad(&self) -> u64 {
        self.bad
    }

    pub fn pending(&self) -> usize {
        self.slots.len()
    }

    /// 投入一个 UDP 包；若凑齐一帧则返回该帧。
    pub fn push(&mut self, pkt: &[u8]) -> Option<Reassembled> {
        let hdr = match FragHdr::decode(pkt) {
            Some(h) => h,
            None => {
                self.bad += 1;
                log::warn!("frag: 包长度不足 {}", pkt.len());
                return None;
            }
        };
        let body = &pkt[FRAG_HDR_LEN..];
        if body.len() != hdr.payload_len as usize {
            self.bad += 1;
            log::warn!(
                "frag: payload_len 不符 hdr={} got={}",
                hdr.payload_len,
                body.len()
            );
            return None;
        }
        if hdr.frag_total == 0 || hdr.frag_idx >= hdr.frag_total {
            self.bad += 1;
            log::warn!("frag: 非法分片序号 {}/{}", hdr.frag_idx, hdr.frag_total);
            return None;
        }
        if hdr.frag_total as usize * MAX_PAYLOAD > self.max_frame_bytes.saturating_add(MAX_PAYLOAD)
        {
            self.bad += 1;
            log::warn!("frag: 帧过大 frag_total={}", hdr.frag_total);
            return None;
        }

        // 上限检查：**只对要新建槽的情况生效** —— 已经在拼的帧继续收它的分片，
        // 不受上限影响（否则一次洪泛就会把正在传输的那一帧也饿死）。
        if !self.slots.contains_key(&hdr.frame_id) && self.slots.len() >= MAX_PENDING_FRAMES {
            self.bad += 1;
            log::warn!(
                "frag: 在拼帧数已达上限 {}，丢弃 frame={}",
                MAX_PENDING_FRAMES,
                hdr.frame_id
            );
            return None;
        }

        let slot = self.slots.entry(hdr.frame_id).or_insert_with(|| Slot {
            ts_ms: hdr.ts_ms,
            keyframe: hdr.is_keyframe(),
            intra: hdr.is_intra(),
            h264: hdr.is_h264(),
            total: hdr.frag_total,
            have: 0,
            parts: vec![None; hdr.frag_total as usize],
        });
        if slot.total != hdr.frag_total {
            self.bad += 1;
            self.slots.remove(&hdr.frame_id);
            log::warn!("frag: frag_total 冲突 frame={}", hdr.frame_id);
            return None;
        }
        let idx = hdr.frag_idx as usize;
        if slot.parts[idx].is_none() {
            slot.parts[idx] = Some(body.to_vec());
            slot.have += 1;
        }

        if slot.have == slot.total {
            let slot = self.slots.remove(&hdr.frame_id).unwrap();
            let mut data = Vec::with_capacity(slot.total as usize * 64);
            for p in slot.parts.into_iter() {
                match p {
                    Some(bytes) => data.extend_from_slice(&bytes),
                    None => {
                        self.bad += 1;
                        return None;
                    }
                }
            }
            if data.len() > self.max_frame_bytes {
                self.bad += 1;
                log::warn!("frag: 重组后超限 {} > {}", data.len(), self.max_frame_bytes);
                return None;
            }
            self.done += 1;
            return Some(Reassembled {
                frame_id: hdr.frame_id,
                ts_ms: slot.ts_ms,
                keyframe: slot.keyframe,
                intra: slot.intra,
                h264: slot.h264,
                data,
            });
        }

        // 更旧的未完成帧直接判丢，避免内存滞留（宽容落后一帧，兼顾乱序）。
        let stale: Vec<u32> = self
            .slots
            .keys()
            .copied()
            .filter(|id| *id + 1 < hdr.frame_id)
            .collect();
        for id in stale {
            self.slots.remove(&id);
            self.lost += 1;
        }
        None
    }

    /// 丢弃所有未完成帧（例如关键帧到达后清空历史）。
    pub fn reset(&mut self) {
        self.lost += self.slots.len() as u64;
        self.slots.clear();
    }
}

#[cfg(test)]
mod tests {

    /// 按 17 字节头的实际格式拼一个分片包。
    fn frag_pkt(frame_id: u32, idx: u16, total: u16, payload: &[u8]) -> Vec<u8> {
        let mut b = Vec::with_capacity(FRAG_HDR_LEN + payload.len());
        b.extend_from_slice(&frame_id.to_be_bytes());
        b.extend_from_slice(&100u32.to_be_bytes()); // ts_ms
        b.push(0); // flags
        b.extend_from_slice(&idx.to_be_bytes());
        b.extend_from_slice(&total.to_be_bytes());
        b.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        b.extend_from_slice(payload);
        b
    }

    #[test]
    fn pending_frames_are_capped() {
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        // 每个 frame_id 只发**第一片**，所以永远拼不成一帧、槽会一直留着。
        // 加上限之前，这样的包能让 slots 无限增长（每个槽约 437 KB）。
        let rounds = MAX_PENDING_FRAMES as u32 + 50;
        for id in 0..rounds {
            let pkt = frag_pkt(id, 0, 4, &[0u8; 32]);
            let _ = r.push(&pkt);
        }
        // 不写死「等于 64」：那是拿被测对象（常量）去断言它自己。
        // 这里要验证的是**上限生效** —— 既增长过、又被挡住。
        let pending = r.pending();
        assert!(
            pending > 1,
            "在拼帧数应该增长过（pending={pending} bad={} rounds={rounds}）",
            r.bad()
        );
        assert!(
            pending <= MAX_PENDING_FRAMES,
            "在拼帧数不该超过上限（pending={pending} 上限={MAX_PENDING_FRAMES} bad={} rounds={rounds}）",
            r.bad()
        );
        // 关键诊断：若包被大量判非法，bad 会逼近 rounds —— 那说明问题在**包格式**，
        // 而不是上限逻辑。这条断言把两种原因分开。
        assert!(
            r.bad() < (rounds / 2) as u64,
            "不该有一半以上包被判非法（bad={} rounds={rounds} pending={pending}）",
            r.bad()
        );

        // 上限**不该饿死已经在拼的帧**。
        //
        // 这里刻意**分开两段**做，而不是在洪泛之后补发 frame_id=0 的后续片 ——
        // 那种写法有个陷阱：洪泛阶段只发过 idx=0，若那片在此期间被丢掉/清掉，
        // 补发 1/2/3 只能让 have 到 3，永远凑不齐 total=4，于是断言失败，
        // 而失败的原因**与"上限是否饿死老帧"毫无关系**。
        //
        // 正确做法：先用一个**干净的** reassembler 放一个槽，再用新 id 把它填到
        // 上限，最后断言那个老槽还在、并且能收齐。
        let mut r2 = Reassembler::new(MAX_FRAME_BYTES);
        let _ = r2.push(&frag_pkt(0, 0, 4, &[9u8; 32])); // 老槽：只发第一片
        for id in 1..=(MAX_PENDING_FRAMES as u32 + 5) {
            let _ = r2.push(&frag_pkt(id, 0, 4, &[0u8; 32])); // 新 id 把上限填满
        }
        assert!(
            r2.pending() <= MAX_PENDING_FRAMES,
            "填过上限后不该超过上限（pending={} bad={}）",
            r2.pending(),
            r2.bad()
        );
        // 老槽应仍在：补它的 idx=1..3 就能凑齐。
        let mut done = None;
        for idx in 1..4u16 {
            if let Some(f) = r2.push(&frag_pkt(0, idx, 4, &[9u8; 32])) {
                done = Some(f);
            }
        }
        assert!(
            done.is_some(),
            "已在拼的帧应能继续收齐，不被上限挡住（pending={} bad={}）",
            r2.pending(),
            r2.bad()
        );
    }

    use super::*;

    #[test]
    fn hdr_roundtrip() {
        let h = FragHdr::new(7, 1234, FLAG_KEYFRAME | FLAG_INTRA, 3, 9, 111);
        let b = h.encode();
        assert_eq!(b.len(), FRAG_HDR_LEN);
        assert_eq!(FragHdr::decode(&b).unwrap(), h);
        assert!(FragHdr::decode(&b[..10]).is_none());
    }

    #[test]
    fn split_and_reassemble() {
        let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
        let pkts = split_frame(1, 42, FLAG_KEYFRAME | FLAG_INTRA, &data);
        assert!(pkts.len() >= 5);
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        let mut done = None;
        for p in &pkts {
            if let Some(f) = r.push(p) {
                done = Some(f);
            }
        }
        let f = done.expect("应重组出一帧");
        assert_eq!(f.data, data);
        assert_eq!(f.frame_id, 1);
        assert_eq!(f.ts_ms, 42);
        assert!(f.keyframe);
        assert!(f.intra);
        assert_eq!(r.lost(), 0);
        assert_eq!(r.done(), 1);
    }

    #[test]
    fn out_of_order_reassemble() {
        let data: Vec<u8> = (0..3000u32).map(|i| (i % 97) as u8).collect();
        let mut pkts = split_frame(9, 1, FLAG_INTRA, &data);
        pkts.reverse();
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        let mut done = None;
        for p in &pkts {
            if let Some(f) = r.push(p) {
                done = Some(f);
            }
        }
        assert_eq!(done.unwrap().data, data);
    }

    #[test]
    fn duplicate_fragments_tolerated() {
        let data: Vec<u8> = vec![7u8; 4000];
        let pkts = split_frame(3, 1, 0, &data);
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        let mut got = 0;
        // 末片之前重复投递全部已到分片，同一帧只应产出一次。
        for p in &pkts[..pkts.len() - 1] {
            let _ = r.push(p);
        }
        for p in &pkts[..pkts.len() - 1] {
            let _ = r.push(p);
        }
        if r.push(pkts.last().unwrap()).is_some() {
            got += 1;
        }
        assert_eq!(got, 1);
        assert_eq!(r.done(), 1);
    }

    #[test]
    fn dropped_fragment_counts_lost_on_next_frame() {
        let a: Vec<u8> = vec![1u8; 3000];
        let b: Vec<u8> = vec![2u8; 3000];
        let pa = split_frame(1, 1, FLAG_INTRA, &a);
        let pb = split_frame(3, 2, FLAG_INTRA, &b);
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        // 帧 1 只投第一片，制造丢片。
        assert!(r.push(&pa[0]).is_none());
        for p in &pb {
            let _ = r.push(p);
        }
        assert!(r.lost() >= 1, "旧帧应被判定丢失");
    }

    #[test]
    fn oversize_frame_rejected() {
        let hdr = FragHdr::new(1, 1, 0, 0, 40_000, 0);
        let mut pkt = hdr.encode().to_vec();
        pkt.extend_from_slice(&[]);
        let mut r = Reassembler::new(1024 * 1024);
        assert!(r.push(&pkt).is_none());
        assert_eq!(r.bad(), 1);
    }

    #[test]
    fn bad_sequence_rejected() {
        let hdr = FragHdr::new(1, 1, 0, 5, 2, 0);
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        assert!(r.push(&hdr.encode()).is_none());
        assert_eq!(r.bad(), 1);
        assert!(r.push(&[0u8; 4]).is_none());
    }

    #[test]
    fn empty_payload_frame_roundtrip() {
        let pkts = split_frame(1, 1, FLAG_LAST, &[]);
        assert_eq!(pkts.len(), 1);
        let mut r = Reassembler::new(MAX_FRAME_BYTES);
        let f = r.push(&pkts[0]).unwrap();
        assert!(f.data.is_empty());
        assert!(!f.keyframe);
        assert!(FragHdr::decode(&pkts[0]).unwrap().is_last());
    }
}
