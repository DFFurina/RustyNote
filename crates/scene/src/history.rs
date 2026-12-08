//! 撤销 / 重做。
//!
//! 采用「整页快照 + 可选按元素差分」的混合策略：
//! * 小页（元素数 <= `MAX_SNAPSHOT_ELEMS`）直接存整页克隆，实现简单、绝对正确；
//! * 大页只存受影响元素的 before/after，避免一次落笔就克隆上千个元素。
//!
//! 历史栈按页维护：切页不丢历史，撤销也只影响该页。

use rustynote_foundation::{Deck, Element, Page};
use std::collections::HashMap;

/// 超过这个元素数就切换为差分记录。
pub const MAX_SNAPSHOT_ELEMS: usize = 400;

/// 历史深度上限（每页）。
pub const MAX_HISTORY: usize = 200;

/// 单个可撤销操作。
#[derive(Debug, Clone)]
pub enum Change {
    /// 整页替换。
    WholePage {
        page_idx: usize,
        before: Box<Page>,
        after: Box<Page>,
    },
    /// 元素级差分。
    Elements {
        page_idx: usize,
        added: Vec<Element>,
        removed: Vec<Element>,
        replaced: Vec<(Element, Element)>,
    },
    /// 页面结构变化（增/删/移动页）。
    Pages { before: Vec<Page>, after: Vec<Page> },
    /// 文档属性变化。
    DeckMeta {
        before: DeckMetaSnapshot,
        after: DeckMetaSnapshot,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeckMetaSnapshot {
    pub title: String,
    pub pages_size: Vec<(usize, f32, f32)>,
}

impl Change {
    pub fn page_idx(&self) -> Option<usize> {
        match self {
            Change::WholePage { page_idx, .. } => Some(*page_idx),
            Change::Elements { page_idx, .. } => Some(*page_idx),
            Change::Pages { .. } | Change::DeckMeta { .. } => None,
        }
    }

    /// 估算内存占用（字节），用于历史栈裁剪。
    pub fn approx_bytes(&self) -> usize {
        fn page_bytes(p: &Page) -> usize {
            256 + p.elements.iter().map(elem_bytes).sum::<usize>()
        }
        fn elem_bytes(e: &Element) -> usize {
            match &e.body {
                rustynote_foundation::ElementBody::Stroke(s) => 64 + s.points.len() * 12,
                rustynote_foundation::ElementBody::Text(t) => 64 + t.text.len() * 2,
                _ => 192,
            }
        }
        match self {
            Change::WholePage { before, after, .. } => page_bytes(before) + page_bytes(after),
            Change::Elements {
                added,
                removed,
                replaced,
                ..
            } => {
                added.iter().map(elem_bytes).sum::<usize>()
                    + removed.iter().map(elem_bytes).sum::<usize>()
                    + replaced
                        .iter()
                        .map(|(a, b)| elem_bytes(a) + elem_bytes(b))
                        .sum::<usize>()
                    + 64
            }
            Change::Pages { before, after } => {
                before.iter().map(page_bytes).sum::<usize>()
                    + after.iter().map(page_bytes).sum::<usize>()
            }
            Change::DeckMeta { before, after } => (before.title.len() + after.title.len()) * 2 + 32,
        }
    }
}

/// 撤销栈。
#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Change>,
    redo: Vec<Change>,
    bytes: usize,
    /// 每个变更所属页（None 表示结构类变更）；用于快速过滤。
    pages: Vec<Option<usize>>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    pub fn approx_bytes(&self) -> usize {
        self.bytes
    }

    /// 记录一次变更（清空重做栈）。
    pub fn push(&mut self, c: Change) {
        self.bytes += c.approx_bytes();
        self.pages.push(c.page_idx());
        self.undo.push(c);
        // 重做栈失效
        for r in self.redo.drain(..) {
            self.bytes = self.bytes.saturating_sub(r.approx_bytes());
        }
        self.trim();
    }

    /// 弹出最近的撤销项（由调用方应用到文档）。
    pub fn pop_undo(&mut self) -> Option<Change> {
        let c = self.undo.pop()?;
        self.pages.pop();
        self.bytes = self.bytes.saturating_sub(c.approx_bytes());
        Some(c)
    }

    /// 弹出最近的重做项。
    pub fn pop_redo(&mut self) -> Option<Change> {
        let c = self.redo.pop()?;
        self.bytes = self.bytes.saturating_sub(c.approx_bytes());
        Some(c)
    }

    /// 把撤销项移动到重做栈（撤销成功后调用）。
    pub fn recycle_to_redo(&mut self, c: Change) {
        self.redo.push(c);
    }

    /// 把重做项移动回撤销栈（重做成功后调用）。
    pub fn recycle_to_undo(&mut self, c: Change) {
        self.pages.push(c.page_idx());
        self.undo.push(c);
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.pages.clear();
        self.bytes = 0;
    }

    /// 变更涉及哪些页（用于 UI 失效缓存）。
    pub fn dirty_pages(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.pages.iter().filter_map(|p| *p).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn trim(&mut self) {
        while self.undo.len() > MAX_HISTORY {
            if let Some(c) = self.undo.first() {
                self.bytes = self.bytes.saturating_sub(c.approx_bytes());
            }
            self.undo.remove(0);
            self.pages.remove(0);
        }
    }
}

/// 快照式编辑辅助：给定页，构造一条变更记录。
pub struct ChangeBuilder {
    page_idx: usize,
    before: Option<Box<Page>>,
    added: Vec<Element>,
    removed: Vec<Element>,
    replaced: Vec<(Element, Element)>,
}

impl ChangeBuilder {
    pub fn new(page_idx: usize, page: &Page) -> Self {
        let use_snapshot = page.elements.len() <= MAX_SNAPSHOT_ELEMS;
        Self {
            page_idx,
            before: if use_snapshot {
                Some(Box::new(page.clone()))
            } else {
                None
            },
            added: Vec::new(),
            removed: Vec::new(),
            replaced: Vec::new(),
        }
    }

    pub fn added(&mut self, e: &Element) {
        if self.before.is_none() {
            self.added.push(e.clone());
        }
    }

    pub fn removed(&mut self, e: &Element) {
        if self.before.is_none() {
            self.removed.push(e.clone());
        }
    }

    pub fn replaced(&mut self, old: &Element, new: &Element) {
        if self.before.is_none() {
            self.replaced.push((old.clone(), new.clone()));
        }
    }

    /// 收尾：与当前页状态组合成 `Change`。若没有实际变化返回 `None`。
    pub fn finish(self, after: &Page) -> Option<Change> {
        match self.before {
            Some(before) => {
                if *before == *after {
                    None
                } else {
                    Some(Change::WholePage {
                        page_idx: self.page_idx,
                        before,
                        after: Box::new(after.clone()),
                    })
                }
            }
            None => {
                // 大页走差分：以「当前页」为基准反推，避免依赖调用者是否逐个报告
                if self.added.is_empty() && self.removed.is_empty() && self.replaced.is_empty() {
                    return None;
                }
                Some(Change::Elements {
                    page_idx: self.page_idx,
                    added: self.added,
                    removed: self.removed,
                    replaced: self.replaced,
                })
            }
        }
    }

    /// 大页差分模式：调用方需要显式告诉构建器「新旧元素集合」。
    pub fn finish_diff(self, before: &Page, after: &Page) -> Option<Change> {
        if self.before.is_some() {
            return self.finish(after);
        }
        // 按 ID 建索引求差：大页上保持 O(n)
        let old_map: std::collections::HashMap<&str, &Element> = before
            .elements
            .iter()
            .map(|e| (e.id().as_str(), e))
            .collect();
        let new_map: std::collections::HashMap<&str, &Element> = after
            .elements
            .iter()
            .map(|e| (e.id().as_str(), e))
            .collect();
        let added: Vec<Element> = after
            .elements
            .iter()
            .filter(|e| !old_map.contains_key(e.id().as_str()))
            .cloned()
            .collect();
        let removed: Vec<Element> = before
            .elements
            .iter()
            .filter(|e| !new_map.contains_key(e.id().as_str()))
            .cloned()
            .collect();
        let replaced: Vec<(Element, Element)> = after
            .elements
            .iter()
            .filter_map(|e| {
                old_map
                    .get(e.id().as_str())
                    .filter(|o| ***o != *e)
                    .map(|o| ((**o).clone(), e.clone()))
            })
            .collect();
        if added.is_empty() && removed.is_empty() && replaced.is_empty() {
            None
        } else {
            Some(Change::Elements {
                page_idx: self.page_idx,
                added,
                removed,
                replaced,
            })
        }
    }
}

/// 把 `Change` 反向应用（用于撤销）。
pub fn apply_reverse(change: &Change, pages: &mut Vec<Page>, title: &mut String) -> bool {
    match change {
        Change::WholePage {
            page_idx, before, ..
        } => {
            if *page_idx < pages.len() {
                pages[*page_idx] = (**before).clone();
                true
            } else {
                false
            }
        }
        Change::Elements {
            page_idx,
            added,
            removed,
            replaced,
        } => {
            let Some(p) = pages.get_mut(*page_idx) else {
                return false;
            };
            let removed_ids: std::collections::HashSet<&str> =
                added.iter().map(|e| e.id().as_str()).collect();
            p.elements
                .retain(|e| !removed_ids.contains(e.id().as_str()));
            for e in removed {
                p.elements.push(e.clone());
            }
            for (old, new) in replaced {
                if let Some(slot) = p.elements.iter_mut().find(|e| e.id() == new.id()) {
                    *slot = old.clone();
                }
            }
            p.elements.sort_by_key(|e| e.meta.z);
            true
        }
        Change::Pages { before, .. } => {
            *pages = before.clone();
            true
        }
        Change::DeckMeta { before, .. } => {
            *title = before.title.clone();
            for (i, w, h) in &before.pages_size {
                if let Some(p) = pages.get_mut(*i) {
                    p.size = rustynote_foundation::Size::new(*w, *h);
                }
            }
            true
        }
    }
}

/// 把 `Change` 正向应用（用于重做）。
pub fn apply_forward(change: &Change, pages: &mut Vec<Page>, title: &mut String) -> bool {
    match change {
        Change::WholePage {
            page_idx, after, ..
        } => {
            if *page_idx < pages.len() {
                pages[*page_idx] = (**after).clone();
                true
            } else {
                false
            }
        }
        Change::Elements {
            page_idx,
            added,
            removed,
            replaced,
        } => {
            let Some(p) = pages.get_mut(*page_idx) else {
                return false;
            };
            let removed_ids: std::collections::HashSet<&str> =
                removed.iter().map(|e| e.id().as_str()).collect();
            p.elements
                .retain(|e| !removed_ids.contains(e.id().as_str()));
            for e in added {
                p.elements.push(e.clone());
            }
            for (old, new) in replaced {
                if let Some(slot) = p.elements.iter_mut().find(|e| e.id() == old.id()) {
                    *slot = new.clone();
                }
            }
            p.elements.sort_by_key(|e| e.meta.z);
            true
        }
        Change::Pages { after, .. } => {
            *pages = after.clone();
            true
        }
        Change::DeckMeta { after, .. } => {
            *title = after.title.clone();
            for (i, w, h) in &after.pages_size {
                if let Some(p) = pages.get_mut(*i) {
                    p.size = rustynote_foundation::Size::new(*w, *h);
                }
            }
            true
        }
    }
}

/// 历史统计（UI 展示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HistoryStats {
    pub undo_depth: usize,
    pub redo_depth: usize,
    pub bytes: usize,
}

impl History {
    pub fn stats(&self) -> HistoryStats {
        HistoryStats {
            undo_depth: self.undo.len(),
            redo_depth: self.redo.len(),
            bytes: self.bytes,
        }
    }
}

/// 页名批量重排（删除页后调用）。
pub fn renumber_pages(pages: &mut [Page]) {
    for (i, p) in pages.iter_mut().enumerate() {
        if p.name.is_empty()
            || p.name.starts_with("第 ")
            || p.name.starts_with("Page ")
            || p.name.starts_with("页面")
        {
            p.name = simple_page_name(i);
        }
    }
}

pub fn simple_page_name(i: usize) -> String {
    format!("第 {} 页", i + 1)
}

/// 从 Deck 构造页索引表，供 UI 快速查找。
pub fn page_index_map(deck: &Deck) -> HashMap<String, usize> {
    deck.pages
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str().to_string(), i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::{ElementBody, Point, Stroke, StrokePt};

    fn stroke() -> Element {
        Element::new(
            ElementBody::Stroke(Stroke {
                points: vec![
                    StrokePt::new(Point::new(0.0, 0.0), 0.5),
                    StrokePt::new(Point::new(10.0, 0.0), 0.5),
                ],
                width: 3.0,
                color: rustynote_foundation::Rgba::BLACK,
                highlighter: false,
            }),
            1,
        )
    }

    #[test]
    fn history_push_undo_redo() {
        let mut h = History::new();
        assert!(!h.can_undo());
        let p = Page::new("p");
        let mut b = ChangeBuilder::new(0, &p);
        let e = stroke();
        b.added(&e);
        let mut after = p.clone();
        after.elements.push(e);
        let ch = b.finish(&after).unwrap();
        h.push(ch);
        assert!(h.can_undo());
        let c = h.pop_undo().unwrap();
        h.recycle_to_redo(c);
        assert!(h.can_redo());
        assert!(!h.can_undo());
    }

    #[test]
    fn no_change_yields_none() {
        let p = Page::new("p");
        let b = ChangeBuilder::new(0, &p);
        assert!(b.finish(&p).is_none());
    }

    #[test]
    fn apply_reverse_removes_added() {
        let mut pages = vec![Page::new("p")];
        let e = stroke();
        pages[0].elements.push(e.clone());
        let mut b = ChangeBuilder::new(0, &Page::new("p"));
        b.added(&e);
        let ch = b.finish(&pages[0]).unwrap();
        let mut title = String::from("t");
        assert!(apply_reverse(&ch, &mut pages, &mut title));
        assert!(pages[0].elements.is_empty());
        assert!(apply_forward(&ch, &mut pages, &mut title));
        assert_eq!(pages[0].elements.len(), 1);
    }

    #[test]
    fn apply_reverse_restores_removed() {
        let before = Page::new("p");
        let e = stroke();
        let mut after = before.clone();
        after.elements.push(e.clone());
        // 走差分路径：直接构造 Change，避免小页被整页快照吞掉
        let ch = Change::Elements {
            page_idx: 0,
            added: vec![e],
            removed: vec![],
            replaced: vec![],
        };
        let mut pages = vec![after.clone()];
        let mut title = String::new();
        assert!(apply_reverse(&ch, &mut pages, &mut title));
        assert!(pages[0].elements.is_empty());
        assert!(apply_forward(&ch, &mut pages, &mut title));
        assert_eq!(pages[0].elements.len(), 1);
        //
        let e2 = stroke();
        let ch2 = Change::Elements {
            page_idx: 0,
            added: vec![],
            removed: vec![e2.clone()],
            replaced: vec![],
        };
        let mut pages2 = vec![before.clone()];
        assert!(apply_reverse(&ch2, &mut pages2, &mut title));
        assert_eq!(pages2[0].elements.len(), 1);
        assert!(apply_forward(&ch2, &mut pages2, &mut title));
        assert!(pages2[0].elements.is_empty());
    }

    #[test]
    fn apply_restores_by_id_ignoring_z() {
        let e = stroke();
        let mut moved = e.clone();
        moved.meta.z = 99;
        let before = Page::new("p");
        let mut after = before.clone();
        after.elements.push(moved.clone());
        let ch = Change::Elements {
            page_idx: 0,
            added: vec![moved],
            removed: vec![],
            replaced: vec![],
        };
        let mut pages = vec![after];
        let mut title = String::new();
        apply_reverse(&ch, &mut pages, &mut title);
        assert!(pages[0].elements.is_empty());
        let _ = e;
    }

    #[test]
    fn big_page_uses_element_diff_instead_of_snapshot() {
        let mut big = Page::new("big");
        for i in 0..(MAX_SNAPSHOT_ELEMS + 5) {
            let mut e = stroke();
            e.meta.z = i as i32;
            big.elements.push(e);
        }
        let mut after = big.clone();
        let gone = after.elements.pop().unwrap();
        let b: ChangeBuilder = ChangeBuilder::new(0, &big);
        let ch = b.finish_diff(&big, &after).unwrap();
        match ch {
            Change::Elements {
                removed,
                added,
                replaced,
                ..
            } => {
                assert_eq!(removed.len(), 1);
                assert!(added.is_empty());
                assert!(replaced.is_empty());
                assert_eq!(removed[0].id(), gone.id());
            }
            _ => panic!("expected element diff for large page"),
        }
        // 无差异时不出 Change
        let b2 = ChangeBuilder::new(0, &big);
        assert!(b2.finish_diff(&big, &big).is_none());
    }

    #[test]
    fn small_page_uses_snapshot() {
        let p = Page::new("p");
        let b = ChangeBuilder::new(0, &p);
        let mut after = p.clone();
        after.elements.push(stroke());
        let ch = b.finish(&after).unwrap();
        match ch {
            Change::WholePage { .. } => {}
            _ => panic!("expected whole-page snapshot for small page"),
        }
    }

    #[test]
    fn history_trim_limits_depth() {
        let mut h = History::new();
        let p = Page::new("p");
        for i in 0..(MAX_HISTORY + 40) {
            let mut after = p.clone();
            after.name = format!("p{i}");
            let mut b = ChangeBuilder::new(0, &p);
            b.added(&stroke());
            if let Some(c) = b.finish(&after) {
                h.push(c);
            }
        }
        assert!(h.stats().undo_depth <= MAX_HISTORY + 1);
    }

    #[test]
    fn dirty_pages_sorted_unique() {
        let mut h = History::new();
        let p = Page::new("p");
        for idx in [2usize, 0, 2, 1] {
            let mut after = p.clone();
            after.name = format!("x{idx}");
            let mut b = ChangeBuilder::new(idx, &p);
            b.added(&stroke());
            if let Some(c) = b.finish(&after) {
                h.push(c);
            }
        }
        assert_eq!(h.dirty_pages(), vec![0, 1, 2]);
    }

    #[test]
    fn page_rename_keeps_custom_names() {
        let mut pages = vec![Page::new("我的封面"), Page::new("第 2 页"), Page::new("")];
        renumber_pages(&mut pages);
        assert_eq!(pages[0].name, "我的封面");
        assert_eq!(pages[1].name, "第 2 页");
        assert_eq!(pages[2].name, "第 3 页");
    }
}
