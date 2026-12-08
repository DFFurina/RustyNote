//! 页面缩略图缓存。
//!
//! 缩略图走 CPU 软渲染，单页成本约几毫秒，但如果一次生成几十页会卡住首帧。
//! 这里的策略是「按需 + 限速」：外壳每帧最多问一次 `due()`，只生成一页，
//! 离当前页越近优先级越高。
#![allow(dead_code)] // 刻意保留的公开 API 面（外壳当前未全部调用，测试与后续功能会用）

use std::collections::HashMap;

/// 单张缩略图。
#[derive(Debug, Clone, PartialEq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    /// RGBA8。
    pub rgba: Vec<u8>,
    /// 生成时的文档版本号，用于判断是否过期。
    pub version: u64,
}

/// 缓存策略。
#[derive(Debug, Clone, Copy)]
pub struct ThumbPolicy {
    /// 缩略图长边像素。
    pub max_edge: u32,
    /// 两页之间的最小间隔（毫秒），避免抢占渲染帧。
    pub min_interval_ms: u64,
    /// 最多保留多少页缩略图。
    pub capacity: usize,
    /// 只生成当前页前后多少页（超出按需）。
    pub window: usize,
}

impl Default for ThumbPolicy {
    fn default() -> Self {
        Self {
            max_edge: 160,
            min_interval_ms: 24,
            capacity: 96,
            window: 12,
        }
    }
}

/// 缩略图缓存。
pub struct ThumbCache {
    policy: ThumbPolicy,
    /// 页索引 → 缩略图。
    map: HashMap<usize, Thumb>,
    /// 文档版本（任何修改都自增）。
    version: u64,
    /// 各页的已生成版本。
    page_version: HashMap<usize, u64>,
    /// 上一次生成时间。
    last_gen_ms: u64,
    /// 当前页（生成优先级）。
    current: usize,
    /// 是否需要全部重算（换课件时）。
    all_dirty: bool,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbCache {
    pub fn new() -> Self {
        Self::with_policy(ThumbPolicy::default())
    }

    pub fn with_policy(policy: ThumbPolicy) -> Self {
        Self {
            policy,
            map: HashMap::new(),
            version: 1,
            page_version: HashMap::new(),
            last_gen_ms: 0,
            current: 0,
            all_dirty: true,
        }
    }

    pub fn policy(&self) -> ThumbPolicy {
        self.policy
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// 标记某页过期。
    pub fn invalidate(&mut self, page: usize) {
        self.version = self.version.wrapping_add(1);
        self.page_version.remove(&page);
    }

    /// 全部过期（换课件 / 页面结构变化）。
    pub fn reset(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.map.clear();
        self.page_version.clear();
        self.all_dirty = true;
    }

    /// 设置当前页（影响生成优先级）。
    pub fn touch(&mut self, page: usize) {
        self.current = page;
    }

    /// 某页是否需要重算。
    pub fn needs(&self, page: usize) -> bool {
        if self.all_dirty {
            return true;
        }
        match self.page_version.get(&page) {
            Some(v) => *v != self.version,
            None => true,
        }
    }

    /// 已缓存的缩略图。
    pub fn get(&self, page: usize) -> Option<&Thumb> {
        self.map.get(&page)
    }

    /// 限速地给出「下一张该生成的页」。
    pub fn due(&mut self, page_count: usize, now_ms: u64) -> Option<usize> {
        if page_count == 0 {
            return None;
        }
        if now_ms.saturating_sub(self.last_gen_ms) < self.policy.min_interval_ms {
            return None;
        }
        // 当前页优先，然后向两侧扩散，只在前 window 页内自动生成
        let mut candidates: Vec<usize> = Vec::new();
        candidates.push(self.current);
        for d in 1..=self.policy.window {
            if self.current >= d {
                candidates.push(self.current - d);
            }
            if self.current + d < page_count {
                candidates.push(self.current + d);
            }
        }
        // 其它页也要有缩略图（否则滚动看不到），但排在后面
        for i in 0..page_count {
            if !candidates.contains(&i) {
                candidates.push(i);
            }
        }
        let hit = candidates
            .into_iter()
            .find(|p| *p < page_count && self.needs(*p));
        if hit.is_some() {
            self.last_gen_ms = now_ms;
        }
        hit
    }

    /// 写入生成的缩略图。
    pub fn put(&mut self, page: usize, width: u32, height: u32, rgba: Vec<u8>) {
        self.map.insert(
            page,
            Thumb {
                width,
                height,
                rgba,
                version: self.version,
            },
        );
        self.page_version.insert(page, self.version);
        self.all_dirty = false;
        self.trim();
    }

    /// 超容量时清理离当前页最远的。
    fn trim(&mut self) {
        if self.map.len() <= self.policy.capacity {
            return;
        }
        let cur = self.current;
        let mut keys: Vec<usize> = self.map.keys().copied().collect();
        keys.sort_by_key(|k| (k.abs_diff(cur), *k));
        let keep: std::collections::HashSet<usize> =
            keys.into_iter().take(self.policy.capacity).collect();
        self.map.retain(|k, _| keep.contains(k));
    }

    /// 估算内存占用。
    pub fn bytes(&self) -> u64 {
        self.map.values().map(|t| t.rgba.len() as u64).sum()
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(c: &mut ThumbCache, pages: &[usize], now: u64) {
        for p in pages {
            c.put(*p, 2, 2, vec![0u8; 16]);
        }
        let _ = now;
    }

    #[test]
    fn first_use_marks_all_dirty() {
        let c = ThumbCache::new();
        assert!(c.needs(0));
        assert!(c.needs(50));
    }

    #[test]
    fn put_clears_dirty_for_page() {
        let mut c = ThumbCache::new();
        c.put(0, 4, 4, vec![1u8; 64]);
        assert!(!c.needs(0));
        assert!(c.needs(1));
    }

    #[test]
    fn invalidate_marks_dirty() {
        let mut c = ThumbCache::new();
        c.put(0, 4, 4, vec![1u8; 64]);
        c.invalidate(0);
        assert!(c.needs(0));
    }

    #[test]
    fn reset_clears_everything() {
        let mut c = ThumbCache::new();
        c.put(0, 4, 4, vec![1u8; 64]);
        c.reset();
        assert!(c.is_empty());
        assert!(c.needs(0));
    }

    #[test]
    fn due_is_rate_limited() {
        let mut c = ThumbCache::with_policy(ThumbPolicy {
            min_interval_ms: 100,
            ..Default::default()
        });
        c.touch(0);
        assert_eq!(c.due(5, 1000), Some(0));
        assert_eq!(c.due(5, 1050), None);
        c.put(0, 2, 2, vec![0u8; 16]);
        assert_eq!(c.due(5, 1200), Some(1));
    }

    #[test]
    fn due_prioritizes_current_page() {
        let mut c = ThumbCache::with_policy(ThumbPolicy {
            min_interval_ms: 0,
            window: 0,
            ..Default::default()
        });
        c.touch(7);
        assert_eq!(c.due(20, 100), Some(7));
    }

    #[test]
    fn due_returns_none_when_all_done() {
        let mut c = ThumbCache::with_policy(ThumbPolicy {
            min_interval_ms: 0,
            ..Default::default()
        });
        for i in 0..3 {
            c.put(i, 2, 2, vec![0u8; 16]);
        }
        assert_eq!(c.due(3, 100), None);
    }

    #[test]
    fn due_handles_empty_document() {
        let mut c = ThumbCache::new();
        assert_eq!(c.due(0, 1000), None);
    }

    #[test]
    fn trim_keeps_near_pages() {
        let mut c = ThumbCache::with_policy(ThumbPolicy {
            capacity: 4,
            min_interval_ms: 0,
            window: 99,
            ..Default::default()
        });
        c.touch(10);
        for i in 0..20 {
            c.put(i, 2, 2, vec![0u8; 16]);
        }
        assert!(c.len() <= 4);
        assert!(c.get(10).is_some(), "当前页必须保留");
    }

    #[test]
    fn bytes_counts_everything() {
        let mut c = ThumbCache::new();
        c.put(0, 4, 4, vec![0u8; 64]);
        c.put(1, 4, 4, vec![0u8; 64]);
        assert_eq!(c.bytes(), 128);
    }

    #[test]
    fn version_increments() {
        let mut c = ThumbCache::new();
        let v0 = c.version();
        c.invalidate(3);
        assert!(c.version() > v0);
    }

    #[test]
    fn filled_cache_reports_len() {
        let mut c = ThumbCache::new();
        fill(&mut c, &[0, 1, 2], 0);
        assert_eq!(c.len(), 3);
    }
}
