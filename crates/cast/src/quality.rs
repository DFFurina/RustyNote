//! 画质自适应：依据接收端反馈与编码统计升降档位。
//!
//! 规则：**升档**需连续 N 个好样本；**降档**首个坏样本立即生效（安全方向优先）。

use rustynote_foundation::{QualityPreset, QualityProfile, StatsReport};

/// 一次评估样本。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Sample {
    /// 端到端延迟估计（毫秒）。
    pub latency_ms: u32,
    /// 丢包率（千分比）。
    pub loss_permille: u32,
    /// 编码耗时（微秒）。
    pub encode_us: u32,
    /// 实际帧率。
    ///
    /// **注意：`observe` 目前不使用它** —— 判据只有延迟 / 丢包 / 编码耗时。
    /// 保留是因为 `client.rs` 能填进真值（`q.fps`），将来若加「帧率过低也降档」
    /// 的规则时用得上。**别以为它在参与判定。**
    pub fps: u32,
}

/// 坏样本阈值：任一超限即视为网络吃紧。
pub const BAD_LATENCY_MS: u32 = 140;
pub const BAD_LOSS_PERMILLE: u32 = 25;
pub const BAD_ENCODE_US: u32 = 22_000;

/// 好样本阈值：全部满足才算好。
pub const GOOD_LATENCY_MS: u32 = 60;
pub const GOOD_LOSS_PERMILLE: u32 = 4;
pub const GOOD_ENCODE_US: u32 = 9_000;

/// 默认连续好样本数（达到即升一档）。
pub const DEFAULT_UP_NEED: u32 = 6;

/// 由统计上报构造样本。
pub fn sample_from_report(r: &StatsReport) -> Sample {
    // 丢包率由 `frames_sent` / `frames_dropped` 算出 —— 早先这里写死 0，
    // 于是 `BAD_LOSS_PERMILLE` / `GOOD_LOSS_PERMILLE` 两个阈值永远不生效。
    let total = r.frames_sent + r.frames_dropped;
    // 用 `checked_div` 而不是手写 `if total == 0`：两者等价，但后者会触发
    // `clippy::manual_checked_ops`（`-D warnings` 下就是编译错误）。
    let loss_permille = r
        .frames_dropped
        .saturating_mul(1000)
        .checked_div(total)
        .unwrap_or(0) as u32;
    Sample {
        latency_ms: r.latency_ms_est,
        loss_permille,
        encode_us: r.encode_us_avg,
        // `StatsReport` 里没有帧率字段，这里给 0。
        // 另外注意：**`observe` 目前不使用 `fps`**（判据只有延迟/丢包/编码耗时），
        // 这个字段留着是因为 `client.rs` 能填进真值、将来若加「帧率过低也降档」
        // 的规则时用得上 —— 但**现在它不参与任何判定**，别以为它在起作用。
        fps: 0,
    }
}

/// 档位调节器。
#[derive(Clone, Debug)]
pub struct QualityGovernor {
    idx: usize,
    up_need: u32,
    good: u32,
    last: Sample,
    changes: u64,
}

impl QualityGovernor {
    /// `start` 为初始档位，`up_need` 为升档所需连续好样本数（0 视为 1）。
    pub fn new(start: QualityPreset, up_need: u32) -> Self {
        Self {
            idx: preset_index(start),
            up_need: up_need.max(1),
            good: 0,
            last: Sample::default(),
            changes: 0,
        }
    }

    pub fn preset(&self) -> QualityPreset {
        QualityPreset::ALL[self.idx]
    }

    pub fn profile(&self) -> QualityProfile {
        self.preset().profile()
    }

    /// 连续好样本计数。
    pub fn good_streak(&self) -> u32 {
        self.good
    }

    /// 已发生的档位变化次数。
    pub fn changes(&self) -> u64 {
        self.changes
    }

    pub fn last_sample(&self) -> Sample {
        self.last
    }

    /// 外部（UI 手动选档）强制设定，重置计数。
    pub fn set_preset(&mut self, p: QualityPreset) {
        self.idx = preset_index(p);
        self.good = 0;
        self.changes += 1;
    }

    /// 观察一个样本；档位变化时返回新参数。
    ///
    /// `adaptive=false` 的档位（Ultra）只允许自动降档，不允许自动升档。
    pub fn observe(&mut self, s: Sample) -> Option<QualityProfile> {
        self.last = s;
        let bad = s.loss_permille > BAD_LOSS_PERMILLE
            || s.latency_ms > BAD_LATENCY_MS
            || s.encode_us > BAD_ENCODE_US;
        if bad {
            self.good = 0;
            if self.idx + 1 < QualityPreset::ALL.len() {
                self.idx += 1;
                self.changes += 1;
                let p = self.profile();
                log::info!(
                    "quality: 降档 -> {:?} (lat={} loss={} enc={})",
                    p.preset,
                    s.latency_ms,
                    s.loss_permille,
                    s.encode_us
                );
                return Some(p);
            }
            return None;
        }

        let good = s.loss_permille <= GOOD_LOSS_PERMILLE
            && s.latency_ms <= GOOD_LATENCY_MS
            && s.encode_us <= GOOD_ENCODE_US;
        if !good {
            self.good = 0;
            return None;
        }
        self.good += 1;
        if self.good < self.up_need || self.idx == 0 {
            return None;
        }
        // 升档需当前档位允许自适应。
        if !self.profile().adaptive {
            self.good = 0;
            return None;
        }
        self.idx -= 1;
        self.good = 0;
        self.changes += 1;
        let p = self.profile();
        log::info!("quality: 升档 -> {:?}", p.preset);
        Some(p)
    }
}

fn preset_index(p: QualityPreset) -> usize {
    QualityPreset::ALL.iter().position(|x| *x == p).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Sample {
        Sample {
            latency_ms: 20,
            loss_permille: 0,
            encode_us: 3000,
            fps: 60,
        }
    }

    fn bad() -> Sample {
        Sample {
            latency_ms: 300,
            loss_permille: 0,
            encode_us: 3000,
            fps: 60,
        }
    }

    #[test]
    fn downshift_immediate() {
        let mut g = QualityGovernor::new(QualityPreset::High, DEFAULT_UP_NEED);
        let p = g.observe(bad()).expect("首个坏样本应立即降档");
        assert_eq!(p.preset, QualityPreset::Medium);
        assert_eq!(g.preset(), QualityPreset::Medium);
    }

    #[test]
    fn upshift_needs_streak() {
        let mut g = QualityGovernor::new(QualityPreset::Medium, 4);
        for i in 0..3 {
            assert!(g.observe(good()).is_none(), "第 {} 个好样本不应升档", i + 1);
        }
        let p = g.observe(good()).expect("第 4 个好样本应升档");
        assert_eq!(p.preset, QualityPreset::High);
        assert_eq!(g.good_streak(), 0);
    }

    #[test]
    fn bad_sample_resets_streak() {
        let mut g = QualityGovernor::new(QualityPreset::Low, 3);
        let _ = g.observe(good());
        let _ = g.observe(bad()); // 立即降档且清零
        assert_eq!(g.good_streak(), 0);
        assert_eq!(g.preset(), QualityPreset::Minimal);
    }

    #[test]
    fn minimal_is_floor_and_ultra_is_ceiling() {
        let mut g = QualityGovernor::new(QualityPreset::Minimal, 1);
        assert!(g.observe(bad()).is_none());
        assert_eq!(g.preset(), QualityPreset::Minimal);

        let mut g = QualityGovernor::new(QualityPreset::Ultra, 1);
        assert!(g.observe(good()).is_none(), "Ultra 已是最优档，不再升");
        assert_eq!(g.preset(), QualityPreset::Ultra);
    }

    #[test]
    fn ultra_degrades_and_recovers() {
        let mut g = QualityGovernor::new(QualityPreset::Ultra, 1);
        let p = g.observe(bad()).unwrap();
        assert_eq!(p.preset, QualityPreset::High);
        // 回到好网后 HD(adaptive) 允许升档到 Ultra。
        let p = g.observe(good()).unwrap();
        assert_eq!(p.preset, QualityPreset::Ultra);
    }

    #[test]
    fn sample_from_stats_report() {
        let r = StatsReport {
            frames_sent: 10,
            frames_dropped: 0,
            bytes_sent: 100,
            encode_us_avg: 5000,
            capture_us_avg: 2000,
            latency_ms_est: 30,
            quality: Some(QualityPreset::High),
        };
        let s = sample_from_report(&r);
        assert_eq!(s.latency_ms, 30);
        assert_eq!(s.encode_us, 5000);
    }

    #[test]
    fn set_preset_resets_streak() {
        let mut g = QualityGovernor::new(QualityPreset::High, 3);
        let _ = g.observe(good());
        g.set_preset(QualityPreset::Low);
        assert_eq!(g.preset(), QualityPreset::Low);
        assert_eq!(g.good_streak(), 0);
    }
}
