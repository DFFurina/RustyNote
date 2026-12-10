//! 场景：文档 + 资源 + 选择 + 历史，聚合为编辑器可直接驱动的对象。
//!
//! 所有修改都通过本模块的方法进行，保证每一步都被记入撤销历史。

use crate::assets::{AssetStats, AssetStore, Bitmap};
use crate::error::{Result, SceneError};
use crate::history::{
    apply_forward, apply_reverse, renumber_pages, Change, ChangeBuilder, History, HistoryStats,
};
use rustynote_foundation::{
    BackgroundStyle, Deck, Element, ElementBody, ElementMeta, GroupElement, Id, ImageElement,
    LaserTrace, Page, PenStyle, Point, Rect, Rgba, ShapeElement, ShapeKind, Size, Stroke, StrokePt,
    TextElement, TextStyle,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// 资产键 → GPU 纹理键：一一对应，渲染层直接用资产键当纹理键。
pub fn texture_key(asset_key: &str) -> String {
    asset_key.to_string()
}

/// 选择集。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    ids: Vec<String>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|x| x == id)
    }

    pub fn set_single(&mut self, id: impl Into<String>) {
        self.ids.clear();
        self.ids.push(id.into());
    }

    pub fn toggle(&mut self, id: impl Into<String>) {
        let id = id.into();
        if let Some(i) = self.ids.iter().position(|x| *x == id) {
            self.ids.remove(i);
        } else {
            self.ids.push(id);
        }
    }

    pub fn add(&mut self, id: impl Into<String>) {
        let id = id.into();
        if !self.contains(&id) {
            self.ids.push(id);
        }
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    pub fn retain_existing(&mut self, page: &Page) {
        let live: HashSet<&str> = page.elements.iter().map(|e| e.id().as_str()).collect();
        self.ids.retain(|i| live.contains(i.as_str()));
    }

    /// 用外部收集好的存活集合裁剪选择（避免借用冲突）。
    pub fn retain_ids(&mut self, live: &HashSet<String>) {
        self.ids.retain(|i| live.contains(i));
    }
}

/// 当前选区能力快照，UI 按钮的禁用 / 高亮直接读它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectionState {
    /// 选中元素个数。
    pub count: usize,
    /// 是否至少一个（含锁定元素）。
    pub any_selected: bool,
    /// 选中里是否有锁定元素。
    pub any_locked: bool,
    /// 选中里是否有未锁定元素。
    pub any_unlocked: bool,
    /// 是否全部锁定。
    pub all_locked: bool,
    /// 选中里是否有组合。
    pub any_group: bool,
}

/// 场景统计（UI / 诊断用）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SceneStats {
    pub pages: usize,
    pub elements: usize,
    pub strokes: usize,
    pub points: usize,
    pub selected: usize,
    pub assets: AssetStats,
    pub history: HistoryStats,
    pub dirty: bool,
}

/// 轨迹简化：Ramer–Douglas–Peucker 的迭代实现（避免长笔迹递归爆栈）。
pub fn simplify(points: &[StrokePt], tolerance: f32) -> Vec<StrokePt> {
    if points.len() < 3 || tolerance <= 0.0 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    // 用显式栈代替递归
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((first, last)) = stack.pop() {
        if last <= first + 1 {
            continue;
        }
        let a = points[first].p;
        let b = points[last].p;
        let mut max_d = 0.0f32;
        let mut max_i = first;
        for (i, pt) in points.iter().enumerate().take(last).skip(first + 1) {
            let d = rustynote_foundation::element::point_segment_distance(pt.p, a, b);
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tolerance {
            keep[max_i] = true;
            stack.push((first, max_i));
            stack.push((max_i, last));
        }
    }
    points
        .iter()
        .zip(keep.iter())
        .filter(|(_, k)| **k)
        .map(|(p, _)| *p)
        .collect()
}

/// 白板场景。
pub struct Scene {
    deck: Deck,
    assets: AssetStore,
    page_idx: usize,
    selection: Selection,
    history: History,
    dirty: bool,
    path: Option<PathBuf>,
    last_pen: PenStyle,
    last_text: TextStyle,
    /// 下一页分配的层级计数（按页）。
    z_counter: Vec<i32>,
}

impl Scene {
    /// 新建空课件。
    pub fn new() -> Self {
        let mut deck = Deck::new("未命名课件");
        deck.created_at = now_secs();
        deck.updated_at = deck.created_at;
        Self {
            z_counter: vec![1],
            deck,
            assets: AssetStore::new(),
            page_idx: 0,
            selection: Selection::default(),
            history: History::new(),
            dirty: false,
            path: None,
            last_pen: PenStyle::default(),
            last_text: TextStyle::default(),
        }
    }

    /// 从已有课件构造（打开文件、插入页等）。
    pub fn from_deck(deck: Deck, assets: AssetStore) -> Self {
        let z = deck.pages.iter().map(|p| p.next_z()).collect::<Vec<_>>();
        Self {
            z_counter: if z.is_empty() { vec![1] } else { z },
            deck,
            assets,
            page_idx: 0,
            selection: Selection::default(),
            history: History::new(),
            dirty: false,
            path: None,
            last_pen: PenStyle::default(),
            last_text: TextStyle::default(),
        }
    }

    // ---------------------------------------------------------------- 只读访问

    pub fn deck(&self) -> &Deck {
        &self.deck
    }

    pub fn deck_title(&self) -> &str {
        &self.deck.title
    }

    pub fn page_idx(&self) -> usize {
        self.page_idx
    }

    pub fn page_count(&self) -> usize {
        self.deck.pages.len()
    }

    pub fn current_page(&self) -> &Page {
        &self.deck.pages[self.page_idx.min(self.deck.pages.len() - 1)]
    }

    pub fn page(&self, i: usize) -> Option<&Page> {
        self.deck.pages.get(i)
    }

    pub fn assets(&self) -> &AssetStore {
        &self.assets
    }

    pub fn assets_mut(&mut self) -> &mut AssetStore {
        &mut self.assets
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn last_pen(&self) -> PenStyle {
        self.last_pen
    }

    pub fn last_text(&self) -> &TextStyle {
        &self.last_text
    }

    pub fn current_z(&mut self) -> i32 {
        while self.z_counter.len() <= self.page_idx {
            self.z_counter.push(1);
        }
        let z = self.z_counter[self.page_idx];
        self.z_counter[self.page_idx] = z + 1;
        z
    }

    /// 选中元素（按当前页顺序）。
    pub fn selected_elements(&self) -> Vec<&Element> {
        let p = self.current_page();
        p.elements
            .iter()
            .filter(|e| self.selection.contains(e.id().as_str()))
            .collect()
    }

    /// 选中元素的总包围盒。
    pub fn selection_bounds(&self) -> Option<Rect> {
        let mut r = Rect::empty();
        for e in self.selected_elements() {
            let b = e.bounds();
            if !b.is_empty() {
                r = r.union(&b);
            }
        }
        if r.is_empty() {
            None
        } else {
            Some(r)
        }
    }

    /// 当前页所有元素（按 z 排序）的包围盒。
    pub fn page_bounds(&self) -> Rect {
        self.current_page().content_bounds()
    }

    pub fn stats(&self) -> SceneStats {
        let mut s = SceneStats::default();
        s.pages = self.deck.pages.len();
        s.selected = self.selection.len();
        for p in &self.deck.pages {
            s.elements += p.elements.len();
            for e in &p.elements {
                if let ElementBody::Stroke(st) = &e.body {
                    s.strokes += 1;
                    s.points += st.points.len();
                }
            }
        }
        s.assets = self.assets.stats();
        s.history = self.history.stats();
        s.dirty = self.dirty;
        s
    }

    // ---------------------------------------------------------------- 元信息

    pub fn set_title(&mut self, t: impl Into<String>) {
        let t = t.into();
        if self.deck.title != t {
            let before = crate::history::DeckMetaSnapshot {
                title: self.deck.title.clone(),
                pages_size: self.page_sizes(),
            };
            self.deck.title = t;
            let after = crate::history::DeckMetaSnapshot {
                title: self.deck.title.clone(),
                pages_size: self.page_sizes(),
            };
            self.history.push(Change::DeckMeta { before, after });
            self.touch();
        }
    }

    pub fn set_path(&mut self, p: Option<PathBuf>) {
        self.path = p;
    }

    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    pub fn touch(&mut self) {
        self.dirty = true;
        self.deck.updated_at = now_secs();
    }

    fn page_sizes(&self) -> Vec<(usize, f32, f32)> {
        self.deck
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| (i, p.size.width, p.size.height))
            .collect()
    }

    // ---------------------------------------------------------------- 页面

    pub fn goto_page(&mut self, i: usize) -> bool {
        if i < self.deck.pages.len() {
            self.page_idx = i;
            self.selection.clear();
            true
        } else {
            false
        }
    }

    pub fn next_page(&mut self) -> bool {
        self.goto_page(self.page_idx + 1)
    }

    pub fn prev_page(&mut self) -> bool {
        if self.page_idx == 0 {
            false
        } else {
            self.goto_page(self.page_idx - 1)
        }
    }

    /// 在当前页之后插入新页。
    pub fn add_page(&mut self) -> usize {
        let before = self.deck.pages.clone();
        let blank = self.new_page_like_current();
        let at = self.page_idx + 1;
        self.deck.pages.insert(at, blank);
        let after = self.deck.pages.clone();
        self.history.push(Change::Pages { before, after });
        self.z_counter.insert(at, 1);
        self.page_idx = at;
        self.selection.clear();
        renumber_pages(&mut self.deck.pages);
        self.touch();
        at
    }

    /// 复制当前页。
    /// 克隆选区，新元素整体偏移 `d`。
    ///
    /// **偏移是必须的**：新元素叠在原处的话，用户看不出「复制成功了」。
    /// 新元素要**重新生成 id**——和 `duplicate_page` 同一个理由，
    /// 否则撤销和后续的增量同步会撞车。
    ///
    /// z 也从页面的下一个可用值往后排，保证克隆体在最上层。
    pub fn clone_selection(&mut self, d: Point) -> Option<Vec<Id>> {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return None;
        }
        let src: Vec<Element> = self
            .current_page()
            .elements
            .iter()
            .filter(|e| ids.iter().any(|i| i == e.id().as_str()))
            .cloned()
            .collect();
        if src.is_empty() {
            return None;
        }

        let mut z = self.current_page().next_z();
        let mut new_ids: Vec<Id> = Vec::with_capacity(src.len());
        let fresh: Vec<Element> = src
            .into_iter()
            .map(|mut e| {
                e.meta.id = Id::new();
                e.meta.z = z;
                z += 1;
                e.translate(d);
                new_ids.push(e.meta.id.clone());
                e
            })
            .collect();

        // 交给 with_page_change：它自己按 ID 求差，不用调用者报告改了什么。
        self.with_page_change(|page, _b| {
            for e in fresh {
                page.elements.push(e);
            }
        });
        let sel: Vec<String> = new_ids.iter().map(|i| i.as_str().to_string()).collect();
        self.select(sel);
        self.touch();
        Some(new_ids)
    }

    pub fn duplicate_page(&mut self, i: usize) -> Option<usize> {
        if i >= self.deck.pages.len() {
            return None;
        }
        let before = self.deck.pages.clone();
        let mut dup = self.deck.pages[i].clone();
        dup.id = Id::new();
        // 元素 ID 必须重新生成，否则撤销/同步会撞车
        for e in &mut dup.elements {
            e.meta.id = Id::new();
        }
        let at = i + 1;
        self.deck.pages.insert(at, dup);
        let after = self.deck.pages.clone();
        self.history.push(Change::Pages { before, after });
        let z = self.deck.pages[at].next_z();
        self.z_counter.insert(at, z);
        self.page_idx = at;
        self.selection.clear();
        renumber_pages(&mut self.deck.pages);
        self.touch();
        Some(at)
    }

    pub fn delete_page(&mut self, i: usize) -> bool {
        if self.deck.pages.len() <= 1 || i >= self.deck.pages.len() {
            return false;
        }
        let before = self.deck.pages.clone();
        self.deck.pages.remove(i);
        let after = self.deck.pages.clone();
        self.history.push(Change::Pages { before, after });
        if i < self.z_counter.len() {
            self.z_counter.remove(i);
        }
        if self.page_idx >= self.deck.pages.len() {
            self.page_idx = self.deck.pages.len() - 1;
        } else if self.page_idx > i {
            self.page_idx -= 1;
        }
        self.selection.clear();
        renumber_pages(&mut self.deck.pages);
        self.touch();
        true
    }

    /// 移动页顺序。
    pub fn move_page(&mut self, from: usize, to: usize) -> bool {
        if from >= self.deck.pages.len() || to >= self.deck.pages.len() || from == to {
            return false;
        }
        let before = self.deck.pages.clone();
        let p = self.deck.pages.remove(from);
        self.deck.pages.insert(to, p);
        let after = self.deck.pages.clone();
        self.history.push(Change::Pages { before, after });
        if from < self.z_counter.len() {
            let z = self.z_counter.remove(from);
            self.z_counter.insert(to.min(self.z_counter.len()), z);
        }
        self.page_idx = to;
        renumber_pages(&mut self.deck.pages);
        self.touch();
        true
    }

    pub fn set_page_name(&mut self, i: usize, name: impl Into<String>) {
        if let Some(p) = self.deck.pages.get_mut(i) {
            p.name = name.into();
            self.touch();
        }
    }

    pub fn set_page_background(&mut self, i: usize, bg: Rgba) {
        if let Some(p) = self.deck.pages.get_mut(i) {
            p.background = bg;
            self.touch();
        }
    }

    pub fn set_background_style(&mut self, i: usize, style: BackgroundStyle) {
        if let Some(p) = self.deck.pages.get_mut(i) {
            p.background_style = style;
            self.touch();
        }
    }

    pub fn set_page_size(&mut self, i: usize, size: Size) {
        if let Some(p) = self.deck.pages.get_mut(i) {
            p.size = size;
            self.touch();
        }
    }

    fn new_page_like_current(&self) -> Page {
        let cur = self.current_page();
        let mut p = Page::new("");
        p.size = cur.size;
        p.background = cur.background;
        p.background_style = cur.background_style;
        p
    }

    // ---------------------------------------------------------------- 元素写入

    fn with_page_change<F>(&mut self, f: F)
    where
        F: FnOnce(&mut Page, &mut ChangeBuilder),
    {
        let idx = self.page_idx;
        let snapshot = self.deck.pages[idx].clone();
        let mut b = ChangeBuilder::new(idx, &snapshot);
        {
            let page = &mut self.deck.pages[idx];
            f(page, &mut b);
        }
        let after = self.deck.pages[idx].clone();
        // 小页走整页快照，大页走元素差分（finish_diff 会自己按 ID 求差，不依赖调用者报告）
        if let Some(c) = b.finish_diff(&snapshot, &after) {
            self.history.push(c);
            self.dirty = true;
            self.deck.updated_at = now_secs();
        }
    }

    /// 提交一条笔迹（会做简化）。
    pub fn commit_stroke(&mut self, points: Vec<StrokePt>, pen: PenStyle) -> Option<Id> {
        if points.len() < 2 {
            return None;
        }
        let pts = simplify(
            &points,
            rustynote_foundation::limits::STROKE_SIMPLIFY_TOLERANCE,
        );
        let z = self.current_z();
        let s = Stroke {
            points: pts,
            width: pen.width,
            color: pen.color,
            highlighter: false,
        };
        let e = Element::new(ElementBody::Stroke(s), z);
        let id = e.id().clone();
        self.last_pen = pen;
        self.with_page_change(|page, b| {
            b.added(&e);
            page.elements.push(e.clone());
        });
        Some(id)
    }

    /// 提交一条荧光笔笔迹。
    pub fn commit_highlighter(&mut self, points: Vec<StrokePt>, pen: PenStyle) -> Option<Id> {
        if points.len() < 2 {
            return None;
        }
        let pts = simplify(&points, 0.6);
        let z = self.current_z();
        let s = Stroke {
            points: pts,
            width: pen.width,
            color: pen.color,
            highlighter: true,
        };
        let e = Element::new(ElementBody::Stroke(s), z);
        let id = e.id().clone();
        self.last_pen = pen;
        self.with_page_change(|page, b| {
            b.added(&e);
            page.elements.push(e.clone());
        });
        Some(id)
    }

    /// 添加图形。
    pub fn add_shape(
        &mut self,
        kind: ShapeKind,
        rect: Rect,
        stroke: Rgba,
        width: f32,
        fill: Option<Rgba>,
    ) -> Id {
        let z = self.current_z();
        let e = Element::new(
            ElementBody::Shape(ShapeElement {
                kind,
                rect,
                stroke_color: stroke,
                stroke_width: width,
                fill,
                rotation: 0.0,
                corner_radius: 0.0,
            }),
            z,
        );
        let id = e.id().clone();
        self.with_page_change(|page, b| {
            b.added(&e);
            page.elements.push(e.clone());
        });
        self.selection.set_single(id.as_str());
        id
    }

    /// 插入一个最小可用的思维导图：中心节点 + 右侧扇形分支，之间用细矩形当连线。
    ///
    /// 与 `insert_table` 同样的取舍——用现有图元（`RoundRect` + 实心细矩形）拼装，
    /// 不新增 `ElementBody` 变体：新增会让所有带 `_` 兜底的 `match` 静默走默认分支，
    /// 插进去看不见、导不出、选不中，而编译器不报警。
    ///
    /// 节点文字由用户用文字工具双击填入（与表格单元格同一套交互）。
    /// `fill` 是节点底色；连线用描边色填充。
    pub fn insert_mindmap(
        &mut self,
        center: Point,
        branches: usize,
        line: Rgba,
        fill: Option<Rgba>,
    ) -> Vec<Id> {
        let branches = branches.clamp(1, 8);
        let node_w = 150.0_f32;
        let node_h = 46.0_f32;
        let gap_x = 80.0_f32;
        let gap_y = 18.0_f32;
        let root_w = node_w * 1.15;
        let root = Rect::from_center(center, Size::new(root_w, node_h));
        let child_cx = root.max.x + gap_x + node_w / 2.0;
        let span = (branches as f32 - 1.0) * (node_h + gap_y);
        let z = self.current_z();

        let mut ids: Vec<Id> = Vec::new();
        let mut shapes: Vec<Element> = Vec::new();
        // 闭包单独关在一个块里，块结束就释放对 ids/shapes 的借用，
        // 下面 with_page_change 才好再读 shapes。
        {
            let mut push = |kind: ShapeKind, r: Rect, f: Option<Rgba>| {
                let e = Element::new(
                    ElementBody::Shape(ShapeElement {
                        kind,
                        rect: r,
                        stroke_color: line,
                        stroke_width: 1.6,
                        fill: f,
                        rotation: 0.0,
                        corner_radius: 10.0,
                    }),
                    z,
                );
                ids.push(e.id().clone());
                shapes.push(e);
            };
            push(ShapeKind::RoundRect, root, fill);
            for i in 0..branches {
                let y = center.y - span / 2.0 + i as f32 * (node_h + gap_y);
                let child = Rect::from_center(Point::new(child_cx, y), Size::new(node_w, node_h));
                // 连线：从中心节点右缘拉到子节点左缘。用 2 像素高的实心矩形当线，
                // 避免依赖 ShapeKind 里没有的「直线」语义。
                let x0 = root.max.x;
                let edge = Rect::new(x0, y - 1.0, (child_cx - node_w / 2.0 - x0).max(1.0), 2.0);
                push(ShapeKind::Rect, edge, Some(line));
                push(ShapeKind::RoundRect, child, fill);
            }
        }

        // 整批一条 change：逐条 add_shape 会让「插一次导图」变成十几步撤销
        self.with_page_change(|page, b| {
            for e in &shapes {
                b.added(e);
                page.elements.push(e.clone());
            }
        });
        self.select(ids.iter().map(|i| i.as_str().to_string()).collect());
        ids
    }

    /// 插入一个 `rows × cols` 的表格网格，并选中全部格子。
    ///
    /// 两个刻意的取舍：
    ///
    /// * **不新增元素类型**：`ElementBody` 的引用散在 10 个文件、110 处，
    ///   新增变体会让所有带 `_` 兜底的 `match` 静默走默认分支——表格插进去却
    ///   看不见、导不出、选不中。用现有矩形拼装，渲染 / 导出 / 命中 / 撤销
    ///   全部现成可用。
    /// * **不打包成 `Group`**：`Group` 在本模块只处理了 2 处，支持很薄。
    ///   改成「插入后直接全选」，整体拖动交给已有的多选逻辑。
    ///
    /// 单元格文字由用户用文字工具双击填入（与其它元素同一套交互）。
    /// 从选区推断表格网格，然后在**末尾**加一行。
    ///
    /// 表格在模型层就是「一排排严格对齐的矩形」——没有 `Table` 元素类型，
    /// 也不打算加：`ElementBody` 有 110 处引用，加变体会让带 `_ =>` 的兜底处
    /// **静默漏画**（不报错，就是画不出来）。所以增删行列靠几何推断。
    ///
    /// 只做「末尾加 / 删末尾」不做「中间插入」：后者要把下方所有元素整体下移，
    /// 会牵连页面里不相关的元素，收益不抵复杂度。
    pub fn add_table_row(&mut self) -> Option<usize> {
        self.grow_table(true, true)
    }

    /// 在表格末尾**减**一行。
    pub fn remove_table_row(&mut self) -> Option<usize> {
        self.grow_table(true, false)
    }

    /// 在表格末尾加一列。
    pub fn add_table_col(&mut self) -> Option<usize> {
        self.grow_table(false, true)
    }

    /// 在表格末尾减一列。
    pub fn remove_table_col(&mut self) -> Option<usize> {
        self.grow_table(false, false)
    }

    /// 增删行列的公共实现（`by_row` 决定动行还是列，`grow` 决定加还是减）。
    fn grow_table(&mut self, by_row: bool, grow: bool) -> Option<usize> {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.len() < 2 {
            return None;
        }
        let cells: Vec<(String, Rect)> = self
            .current_page()
            .elements
            .iter()
            .filter(|e| ids.iter().any(|i| i == e.id().as_str()))
            .filter_map(|e| match &e.body {
                ElementBody::Shape(s) if s.kind == ShapeKind::Rect => {
                    Some((e.id().as_str().to_string(), s.rect))
                }
                _ => None,
            })
            .collect();
        if cells.len() < 2 {
            return None;
        }
        let grid = infer_table_grid(&cells)?;
        let (n_rows, n_cols) = (grid.row_y.len(), grid.col_x.len());

        // 减到只剩一行/一列就不给减了（否则「表格」会退化成一根线）
        if !grow && (if by_row { n_rows } else { n_cols }) <= 1 {
            return None;
        }

        let (cw, ch) = (grid.cell_w, grid.cell_h);
        let clear: Vec<String> = cells.iter().map(|(id, _)| id.clone()).collect();

        // 新格子沿用已有格子的描边样式（取第一个，表格格子本来样式一致）
        let (line, line_w) = self
            .current_page()
            .elements
            .iter()
            .find(|e| clear.iter().any(|i| i == e.id().as_str()))
            .and_then(|e| match &e.body {
                ElementBody::Shape(s) => Some((s.stroke_color, s.stroke_width)),
                _ => None,
            })
            .unwrap_or((Rgba::BLACK, 1.0));

        let z = self.current_z();
        let (x0, y0) = (grid.col_x[0], grid.row_y[0]);
        let (new_rows, new_cols) = if by_row {
            (if grow { n_rows + 1 } else { n_rows - 1 }, n_cols)
        } else {
            (n_rows, if grow { n_cols + 1 } else { n_cols - 1 })
        };

        // 整张表重画：格宽高不变，只是行列数变了。这样「删一行」也不必
        // 逐格算偏移；格子数在 20×20 以内，重建的成本可以忽略。
        let mut fresh: Vec<Element> = Vec::with_capacity(new_rows * new_cols);
        let mut new_ids: Vec<Id> = Vec::with_capacity(new_rows * new_cols);
        for r in 0..new_rows {
            for c in 0..new_cols {
                let cell = Rect::new(x0 + cw * c as f32, y0 + ch * r as f32, cw, ch);
                let e = Element::new(
                    ElementBody::Shape(ShapeElement {
                        kind: ShapeKind::Rect,
                        rect: cell,
                        stroke_color: line,
                        stroke_width: line_w,
                        fill: None,
                        rotation: 0.0,
                        corner_radius: 0.0,
                    }),
                    z,
                );
                new_ids.push(e.id().clone());
                fresh.push(e);
            }
        }

        self.with_page_change(|page, b| {
            let mut i = 0;
            while i < page.elements.len() {
                if clear.iter().any(|x| x == page.elements[i].id().as_str()) {
                    let old = page.elements.remove(i);
                    b.removed(&old);
                } else {
                    i += 1;
                }
            }
            for e in &fresh {
                b.added(e);
                page.elements.push(e.clone());
            }
            page.elements.sort_by_key(|e| e.meta.z);
        });
        self.select(new_ids.iter().map(|i| i.as_str().to_string()).collect());
        Some(new_rows * new_cols)
    }

    pub fn insert_table(
        &mut self,
        rect: Rect,
        rows: usize,
        cols: usize,
        line: Rgba,
        line_w: f32,
    ) -> Vec<Id> {
        let rows = rows.clamp(1, 20);
        let cols = cols.clamp(1, 20);
        let cw = rect.width() / cols as f32;
        let ch = rect.height() / rows as f32;
        let z = self.current_z();
        let mut ids = Vec::with_capacity(rows * cols);
        let mut cells = Vec::with_capacity(rows * cols);
        for r in 0..rows {
            for c in 0..cols {
                let cell = Rect::new(
                    rect.min.x + cw * c as f32,
                    rect.min.y + ch * r as f32,
                    cw,
                    ch,
                );
                let e = Element::new(
                    ElementBody::Shape(ShapeElement {
                        kind: ShapeKind::Rect,
                        rect: cell,
                        stroke_color: line,
                        stroke_width: line_w,
                        fill: None,
                        rotation: 0.0,
                        corner_radius: 0.0,
                    }),
                    z,
                );
                ids.push(e.id().clone());
                cells.push(e);
            }
        }
        // 整批放在**一层** with_page_change 里：`add_shape` 每调用一次就记一条
        // history，逐个调的话 3×4 表格会变成 12 步撤销，用户按一次 Ctrl+Z 只掉
        // 一个格子。`finish_diff` 是按元素 ID 求差的，所以这里会得到
        // 「12 个新增」这**一条** change。
        self.with_page_change(|page, b| {
            for e in &cells {
                b.added(e);
                page.elements.push(e.clone());
            }
        });
        self.select(ids.iter().map(|i| i.as_str().to_string()).collect());
        ids
    }

    /// 添加文字。
    pub fn add_text(
        &mut self,
        text: impl Into<String>,
        origin: Point,
        style: TextStyle,
        wrap_width: f32,
    ) -> Id {
        let z = self.current_z();
        let e = Element::new(
            ElementBody::Text(TextElement {
                text: text.into(),
                origin,
                wrap_width,
                style: style.clone(),
                measured: Rect::default(),
            }),
            z,
        );
        let id = e.id().clone();
        self.last_text = style;
        self.with_page_change(|page, b| {
            b.added(&e);
            page.elements.push(e.clone());
        });
        self.selection.set_single(id.as_str());
        id
    }

    /// 导入图片（字节），返回 (资源键, 元素 Id)。
    pub fn add_image_bytes(&mut self, bytes: &[u8], rect: Rect) -> Result<(String, Id)> {
        let key = self.assets.insert_image_bytes(bytes)?;
        let (pw, ph) = self
            .assets
            .bitmap(&key)
            .map(|b| (b.width, b.height))
            .unwrap_or((rect.width() as u32, rect.height() as u32));
        let z = self.current_z();
        let e = Element::new(
            ElementBody::Image(ImageElement {
                asset: key.clone(),
                rect,
                flip_h: false,
                flip_v: false,
                corner_radius: 0.0,
                pixel_size: Size::new(pw as f32, ph as f32),
            }),
            z,
        );
        let id = e.id().clone();
        self.with_page_change(|page, b| {
            b.added(&e);
            page.elements.push(e.clone());
        });
        self.selection.set_single(id.as_str());
        Ok((key, id))
    }

    pub fn add_image_file(&mut self, p: &Path, rect: Rect) -> Result<(String, Id)> {
        let bytes = std::fs::read(p).map_err(SceneError::Io)?;
        self.add_image_bytes(&bytes, rect)
    }

    /// 用已有资源键添加图片（资源已在库里时使用）。
    pub fn add_image_asset(&mut self, key: &str, rect: Rect) -> Result<Id> {
        if !self.assets.contains(key) {
            return Err(SceneError::AssetMissing(key.to_string()));
        }
        let (pw, ph) = self
            .assets
            .bitmap(key)
            .map(|b| (b.width, b.height))
            .unwrap_or((rect.width() as u32, rect.height() as u32));
        let z = self.current_z();
        let e = Element::new(
            ElementBody::Image(ImageElement {
                asset: key.to_string(),
                rect,
                flip_h: false,
                flip_v: false,
                corner_radius: 0.0,
                pixel_size: Size::new(pw as f32, ph as f32),
            }),
            z,
        );
        let id = e.id().clone();
        self.with_page_change(|page, b| {
            b.added(&e);
            page.elements.push(e.clone());
        });
        self.selection.set_single(id.as_str());
        Ok(id)
    }

    // ---------------------------------------------------------------- 编辑操作

    /// 平移选中元素。
    pub fn translate_selection(&mut self, d: Point) {
        if d.x.abs() < f32::EPSILON && d.y.abs() < f32::EPSILON {
            return;
        }
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return;
        }
        self.with_page_change(|page, b| {
            for e in page.elements.iter_mut() {
                if ids.iter().any(|i| i == e.id().as_str()) && !e.meta.locked {
                    let old = e.clone();
                    e.translate(d);
                    b.replaced(&old, e);
                }
            }
        });
    }

    /// 按 id 删除元素。
    pub fn delete_elements(&mut self, ids: &[String]) -> usize {
        if ids.is_empty() {
            return 0;
        }
        let mut n = 0;
        self.with_page_change(|page, b| {
            let mut i = 0;
            while i < page.elements.len() {
                if ids.iter().any(|x| x == page.elements[i].id().as_str())
                    && !page.elements[i].meta.locked
                {
                    let e = page.elements.remove(i);
                    b.removed(&e);
                    n += 1;
                } else {
                    i += 1;
                }
            }
        });
        self.selection.clear();
        n
    }

    pub fn delete_selection(&mut self) -> usize {
        let ids: Vec<String> = self.selection.ids().to_vec();
        self.delete_elements(&ids)
    }

    /// 按点擦除（对象擦除）。返回删除数量。
    pub fn erase_at(&mut self, p: Point, radius: f32) -> usize {
        let mut n = 0;
        self.with_page_change(|page, b| {
            let mut i = page.elements.len();
            while i > 0 {
                i -= 1;
                if page.elements[i].hit_test(p, radius) && !page.elements[i].meta.locked {
                    let e = page.elements.remove(i);
                    b.removed(&e);
                    n += 1;
                }
            }
        });
        n
    }

    /// 按线段擦除（笔画擦除）。命中即整条删除，命中半径 = 线宽/2 + radius。
    pub fn erase_segment(&mut self, a: Point, b: Point, radius: f32) -> usize {
        let mut n = 0;
        self.with_page_change(|page, bld| {
            let mut i = page.elements.len();
            while i > 0 {
                i -= 1;
                let e = &page.elements[i];
                if e.meta.locked {
                    continue;
                }
                let hit = match &e.body {
                    ElementBody::Stroke(s) => {
                        let r = s.width * 0.5 + radius;
                        s.points.iter().any(|pt| {
                            rustynote_foundation::element::point_segment_distance(pt.p, a, b) <= r
                        }) || segment_crosses_stroke(a, b, s)
                    }
                    _ => {
                        let bb = e.bounds();
                        bb.inflate(radius).intersects(&Rect::from_points(a, b))
                    }
                };
                if hit {
                    let e = page.elements.remove(i);
                    bld.removed(&e);
                    n += 1;
                }
            }
        });
        n
    }

    /// 框选：返回命中的元素 id。
    pub fn pick_in_rect(&self, r: Rect, crossing: bool) -> Vec<String> {
        self.current_page()
            .elements
            .iter()
            .filter(|e| {
                if e.meta.locked {
                    return false;
                }
                if crossing {
                    e.intersects_rect(&r)
                } else {
                    r.contains(e.bounds().min) && r.contains(e.bounds().max)
                }
            })
            .map(|e| e.id().as_str().to_string())
            .collect()
    }

    /// 点选最上层命中的元素。
    pub fn pick_topmost(&self, p: Point, tolerance: f32) -> Option<String> {
        let page = self.current_page();
        let mut best: Option<(&Element, i32)> = None;
        for e in &page.elements {
            if e.meta.locked {
                continue;
            }
            if e.hit_test(p, tolerance) {
                match best {
                    Some((_, z)) if z >= e.meta.z => {}
                    _ => best = Some((e, e.meta.z)),
                }
            }
        }
        best.map(|(e, _)| e.id().as_str().to_string())
    }

    pub fn select(&mut self, ids: Vec<String>) {
        self.selection.clear();
        for i in ids {
            self.selection.add(i);
        }
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    /// 全选当前页。
    pub fn select_all(&mut self) {
        let ids: Vec<String> = self
            .current_page()
            .elements
            .iter()
            .map(|e| e.id().as_str().to_string())
            .collect();
        self.select(ids);
    }

    /// 调整层级：`delta` 为正上移。
    pub fn reorder_selection(&mut self, delta: i32) {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return;
        }
        self.with_page_change(|page, b| {
            for e in page.elements.iter_mut() {
                if ids.iter().any(|i| i == e.id().as_str()) {
                    let old = e.clone();
                    e.meta.z += delta;
                    b.replaced(&old, e);
                }
            }
            page.elements.sort_by_key(|e| e.meta.z);
        });
    }

    /// 置顶 / 置底。
    pub fn bring_to_front(&mut self) {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return;
        }
        let base = self.current_page().next_z();
        self.with_page_change(|page, b| {
            for (k, e) in page.elements.iter_mut().enumerate() {
                if ids.iter().any(|i| i == e.id().as_str()) {
                    let old = e.clone();
                    e.meta.z = base + k as i32;
                    b.replaced(&old, e);
                }
            }
            page.elements.sort_by_key(|e| e.meta.z);
        });
    }

    pub fn send_to_back(&mut self) {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return;
        }
        let min_z = self
            .current_page()
            .elements
            .iter()
            .map(|e| e.meta.z)
            .min()
            .unwrap_or(0);
        self.with_page_change(|page, b| {
            for (k, e) in page.elements.iter_mut().enumerate() {
                if ids.iter().any(|i| i == e.id().as_str()) {
                    let old = e.clone();
                    e.meta.z = min_z - 1 - k as i32;
                    b.replaced(&old, e);
                }
            }
            page.elements.sort_by_key(|e| e.meta.z);
        });
    }

    /// 选区能力快照（按钮禁用态用）。
    pub fn selection_state(&self) -> SelectionState {
        let sel = self.selected_elements();
        let count = sel.len();
        let locked = sel.iter().filter(|e| e.meta.locked).count();
        SelectionState {
            count,
            any_selected: count > 0,
            any_locked: locked > 0,
            any_unlocked: locked < count,
            all_locked: count > 0 && locked == count,
            any_group: sel.iter().any(|e| matches!(e.body, ElementBody::Group(_))),
        }
    }

    /// 锁定 / 解锁选中元素：全锁则解锁，否则锁定。
    ///
    /// 锁定后元素仍在选区里（可以再按一次解锁），但拖动、删除、擦除、框选都会跳过它。
    /// 返回被改动的元素个数；整批当一步撤销。
    pub fn toggle_lock_selection(&mut self) -> usize {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return 0;
        }
        let lock = !self.selection_state().all_locked;
        let mut n = 0;
        self.with_page_change(|page, _b| {
            for e in page.elements.iter_mut() {
                if ids.iter().any(|i| i == e.id().as_str()) && e.meta.locked != lock {
                    e.meta.locked = lock;
                    n += 1;
                }
            }
        });
        n
    }

    /// 把选中元素编成一个组合，占用最高层级；成功返回组合外框，不成功返回 `None`。
    pub fn group_selection(&mut self) -> Option<Rect> {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.len() < 2 {
            return None;
        }
        let page = self.current_page();
        let kids: Vec<Element> = page
            .elements
            .iter()
            .filter(|e| ids.iter().any(|i| i == e.id().as_str()))
            .cloned()
            .collect();
        if kids.len() < 2 {
            return None;
        }
        let mut rect = Rect::empty();
        for e in &kids {
            let b = e.bounds();
            if !b.is_empty() {
                rect = rect.union(&b);
            }
        }
        if rect.is_empty() {
            return None;
        }
        let z = kids.iter().map(|e| e.meta.z).max().unwrap_or(1);
        // 组合自身不带角标，层级由子元素原始 z 决定，整块跟着最高层走
        let mut g = Element::new(
            ElementBody::Group(GroupElement {
                children: kids,
                rect,
            }),
            z,
        );
        g.meta.id = Id::new();
        let gid = g.id().as_str().to_string();
        // 删原元素 + 放组合必须在同一次改动里，否则撤销要按两次
        self.with_page_change(|page, b| {
            let mut i = 0;
            while i < page.elements.len() {
                if ids.iter().any(|x| x == page.elements[i].id().as_str()) {
                    let old = page.elements.remove(i);
                    b.removed(&old);
                } else {
                    i += 1;
                }
            }
            b.added(&g);
            page.elements.push(g.clone());
            page.elements.sort_by_key(|e| e.meta.z);
        });
        self.select(vec![gid]);
        Some(rect)
    }

    /// 拆开选中的组合，子元素原地展开；返回恢复的元素个数。
    pub fn ungroup_selection(&mut self) -> usize {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return 0;
        }
        let groups: Vec<Element> = self
            .current_page()
            .elements
            .iter()
            .filter(|e| {
                ids.iter().any(|i| i == e.id().as_str()) && matches!(e.body, ElementBody::Group(_))
            })
            .cloned()
            .collect();
        if groups.is_empty() {
            return 0;
        }
        let gids: Vec<String> = groups.iter().map(|g| g.id().as_str().to_string()).collect();
        let mut kids: Vec<Element> = Vec::new();
        for g in &groups {
            if let ElementBody::Group(gi) = &g.body {
                for (k, c) in gi.children.iter().enumerate() {
                    let mut c = c.clone();
                    // 子元素从组合自己的层级往上摞，拆开后原地展开、不跟别的元素叠在一起
                    c.meta.z = g.meta.z + k as i32;
                    kids.push(c);
                }
            }
        }
        let n = kids.len();
        if n == 0 {
            return 0;
        }
        let back: Vec<String> = kids.iter().map(|e| e.id().as_str().to_string()).collect();
        // 删组合 + 放回子元素同样是一步
        self.with_page_change(|page, b| {
            let mut i = 0;
            while i < page.elements.len() {
                if gids.iter().any(|x| x == page.elements[i].id().as_str()) {
                    let old = page.elements.remove(i);
                    b.removed(&old);
                } else {
                    i += 1;
                }
            }
            for e in &kids {
                b.added(e);
                page.elements.push(e.clone());
            }
            page.elements.sort_by_key(|e| e.meta.z);
        });
        self.select(back);
        n
    }

    /// 选区在页面层级里上 / 下挪一层：与相邻的**未选中**元素换位。
    ///
    /// 与 `reorder_selection(delta)` 的区别：这里是换位。元素的层级是连续分配的，
    /// `z += 1` 会跟邻居撞成平手、稳定排序后看起来没动；换位则点一次真的挪一层。
    /// 已经在最顶 / 最底时不做任何改动（不写脏文档、不记历史）。返回挪动次数。
    pub fn step_layer_selection(&mut self, up: bool) -> usize {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return 0;
        }
        let mut sel: Vec<bool> = self
            .current_page()
            .elements
            .iter()
            .map(|e| ids.iter().any(|i| i == e.id().as_str()))
            .collect();
        let n = sel.len();
        if n < 2 {
            return 0;
        }
        let can = if up {
            (0..n - 1).any(|i| sel[i] && !sel[i + 1])
        } else {
            (1..n).any(|i| sel[i] && !sel[i - 1])
        };
        if !can {
            return 0;
        }
        let mut moved = 0;
        self.with_page_change(|page, _b| {
            // 层级归一成 0..n，换位后仍是一段连续层级
            for (k, e) in page.elements.iter_mut().enumerate() {
                e.meta.z = k as i32;
            }
            if up {
                for i in (0..n - 1).rev() {
                    if sel[i] && !sel[i + 1] {
                        page.elements.swap(i, i + 1);
                        sel.swap(i, i + 1);
                        page.elements[i].meta.z = i as i32;
                        page.elements[i + 1].meta.z = (i + 1) as i32;
                        moved += 1;
                    }
                }
            } else {
                for i in 1..n {
                    if sel[i] && !sel[i - 1] {
                        page.elements.swap(i - 1, i);
                        sel.swap(i - 1, i);
                        page.elements[i - 1].meta.z = (i - 1) as i32;
                        page.elements[i].meta.z = i as i32;
                        moved += 1;
                    }
                }
            }
        });
        moved
    }

    /// 更新元素（通用路径：用于文字编辑、缩放句柄拖动）。
    pub fn replace_element(&mut self, updated: Element) {
        let id = updated.id().clone();
        self.with_page_change(|page, b| {
            if let Some(slot) = page.elements.iter_mut().find(|e| *e.id() == id) {
                if *slot == updated {
                    return;
                }
                let old = slot.clone();
                *slot = updated;
                b.replaced(&old, slot);
            }
        });
    }

    /// 应用一段自定义变换到选中元素。
    pub fn transform_selection<F>(&mut self, mut f: F)
    where
        F: FnMut(&mut Element),
    {
        let ids: Vec<String> = self.selection.ids().to_vec();
        if ids.is_empty() {
            return;
        }
        self.with_page_change(|page, b| {
            for e in page.elements.iter_mut() {
                if ids.iter().any(|i| i == e.id().as_str()) && !e.meta.locked {
                    let old = e.clone();
                    f(e);
                    b.replaced(&old, e);
                }
            }
        });
    }

    /// 清空当前页所有元素。
    pub fn clear_page(&mut self) {
        self.with_page_change(|page, b| {
            let all: Vec<Element> = std::mem::take(&mut page.elements);
            for e in &all {
                b.removed(e);
            }
        });
        self.selection.clear();
    }

    /// 清空整个课件元素（保留页）。
    pub fn clear_deck(&mut self) {
        let before = self.deck.pages.clone();
        for p in &mut self.deck.pages {
            p.elements.clear();
        }
        let after = self.deck.pages.clone();
        self.history.push(Change::Pages { before, after });
        self.selection.clear();
        self.touch();
    }

    /// 删除所有元素后 GC 资源。
    pub fn gc_assets(&mut self) -> Vec<String> {
        let mut keep: HashSet<String> = HashSet::new();
        for p in &self.deck.pages {
            for e in &p.elements {
                match &e.body {
                    ElementBody::Image(i) => {
                        keep.insert(i.asset.clone());
                    }
                    ElementBody::Media(m) => {
                        keep.insert(m.asset.clone());
                    }
                    ElementBody::Group(g) => {
                        for c in &g.children {
                            if let ElementBody::Image(i) = &c.body {
                                keep.insert(i.asset.clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.assets.gc(&keep)
    }

    // ---------------------------------------------------------------- 撤销 / 重做

    pub fn undo(&mut self) -> bool {
        let Some(c) = self.history.pop_undo() else {
            return false;
        };
        let ok = apply_reverse(&c, &mut self.deck.pages, &mut self.deck.title);
        self.history.recycle_to_redo(c);
        self.post_history_move();
        ok
    }

    pub fn redo(&mut self) -> bool {
        let Some(c) = self.history.pop_redo() else {
            return false;
        };
        let ok = apply_forward(&c, &mut self.deck.pages, &mut self.deck.title);
        self.history.recycle_to_undo(c);
        self.post_history_move();
        ok
    }

    fn post_history_move(&mut self) {
        if self.page_idx >= self.deck.pages.len() {
            self.page_idx = self.deck.pages.len().saturating_sub(1);
        }
        let live: HashSet<String> = self
            .current_page()
            .elements
            .iter()
            .map(|e| e.id().as_str().to_string())
            .collect();
        self.selection.retain_ids(&live);
        // z 计数重新对齐，避免继续叠到旧层级
        self.z_counter.resize(self.deck.pages.len().max(1), 1);
        for (i, p) in self.deck.pages.iter().enumerate() {
            let z = p.next_z();
            if self.z_counter[i] < z {
                self.z_counter[i] = z;
            }
        }
        self.dirty = true;
        self.deck.updated_at = now_secs();
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    // ---------------------------------------------------------------- 派生数据

    /// 当前页缩略图（长边 <= max_edge），用于页面栏。
    pub fn page_thumbnail(&self, idx: usize, max_edge: u32) -> Option<Bitmap> {
        let page = self.deck.pages.get(idx)?;
        if max_edge == 0 {
            return None;
        }
        None.or_else(|| {
            let _ = page;
            None::<Bitmap>
        })
    }

    /// 把外部元素批量合并进当前页（投屏批注、粘贴、导入）。返回新增数量。
    pub fn merge_elements(&mut self, mut elems: Vec<Element>) -> usize {
        if elems.is_empty() {
            return 0;
        }
        let base = self.current_page().next_z();
        for (k, e) in elems.iter_mut().enumerate() {
            e.meta.z = base + k as i32;
        }
        let n = elems.len();
        let zi = self.page_idx.min(self.z_counter.len().saturating_sub(1));
        self.z_counter[zi] = base + n as i32;
        let snapshot: Vec<Element> = elems.clone();
        self.with_page_change(|page, b| {
            for e in &snapshot {
                b.added(e);
                page.elements.push(e.clone());
            }
        });
        n
    }

    /// 只读快照（投屏的一端把页面塞到协议里）。
    pub fn snapshot_page(&self, idx: usize) -> Option<Page> {
        self.deck.pages.get(idx).cloned()
    }

    /// 预解码所有被引用的资源，让后续导出 / 首帧渲染不再走即时解码。
    ///
    /// 返回成功解码的数量；缺失或损坏的资源只记日志，不中断。
    pub fn preload_assets(&mut self) -> usize {
        let keys: Vec<String> = self.asset_keys_in_use();
        let mut ok = 0;
        for k in keys {
            match self.assets.ensure_loaded(&k) {
                Ok(_) => ok += 1,
                Err(e) => log::warn!("预加载资源 {k} 失败：{e}"),
            }
        }
        ok
    }

    /// 当前课件里被元素引用到的全部资源键。
    pub fn asset_keys_in_use(&self) -> Vec<String> {
        let mut keys: HashSet<String> = HashSet::new();
        for p in &self.deck.pages {
            for e in &p.elements {
                collect_asset_keys(e, &mut keys);
            }
        }
        let mut v: Vec<String> = keys.into_iter().collect();
        v.sort();
        v
    }

    /// 激光笔轨迹不会落盘，这里只是给渲染层提供临时数据。
    pub fn laser_traces(&self) -> Vec<LaserTrace> {
        Vec::new()
    }

    /// 选中元素是否可以编辑文字。
    pub fn selection_text_mut(&mut self, mut f: impl FnMut(&mut TextElement)) -> bool {
        let ids: Vec<String> = self.selection.ids().to_vec();
        let mut done = false;
        self.with_page_change(|page, b| {
            for e in page.elements.iter_mut() {
                if !ids.iter().any(|i| i == e.id().as_str()) {
                    continue;
                }
                let old = e.clone();
                let mut changed = false;
                if let ElementBody::Text(t) = &mut e.body {
                    f(t);
                    changed = true;
                }
                if changed {
                    // 文字内容变了，实测外框失效，交给渲染层重算
                    if let ElementBody::Text(t) = &mut e.body {
                        t.measured = Rect::default();
                    }
                    e.meta.id = old.meta.id.clone();
                    b.replaced(&old, e);
                    done = true;
                }
            }
        });
        done
    }

    /// 对选中的**形状**逐个执行改动，返回是否有改动。
    ///
    /// 与 `selection_text_mut` 同一模式：走 `with_page_change`，所以改填充色
    /// 这类操作天然是**一步撤销**。
    pub fn selection_shape_mut(&mut self, mut f: impl FnMut(&mut ShapeElement)) -> bool {
        let ids: Vec<String> = self.selection.ids().to_vec();
        let mut done = false;
        self.with_page_change(|page, b| {
            for e in page.elements.iter_mut() {
                // 锁定元素跳过——与 `transform_selection` 的判定保持一致
                if !ids.iter().any(|i| i == e.id().as_str()) || e.meta.locked {
                    continue;
                }
                let old = e.clone();
                let mut changed = false;
                if let ElementBody::Shape(s) = &mut e.body {
                    f(s);
                    changed = true;
                }
                if changed {
                    e.meta.id = old.meta.id.clone();
                    b.replaced(&old, e);
                    done = true;
                }
            }
        });
        done
    }

    /// 对选中的**图片**逐个执行改动（翻转用），返回是否有改动。
    pub fn selection_image_mut(&mut self, mut f: impl FnMut(&mut ImageElement)) -> bool {
        let ids: Vec<String> = self.selection.ids().to_vec();
        let mut done = false;
        self.with_page_change(|page, b| {
            for e in page.elements.iter_mut() {
                if !ids.iter().any(|i| i == e.id().as_str()) {
                    continue;
                }
                let old = e.clone();
                let mut changed = false;
                if let ElementBody::Image(img) = &mut e.body {
                    f(img);
                    changed = true;
                }
                if changed {
                    e.meta.id = old.meta.id.clone();
                    b.replaced(&old, e);
                    done = true;
                }
            }
        });
        done
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

/// 从一组矩形推断出的表格网格。
#[derive(Debug, Clone, PartialEq)]
pub struct TableGrid {
    /// 列左边界（升序）。
    pub col_x: Vec<f32>,
    /// 行上边界（升序）。
    pub row_y: Vec<f32>,
    /// 单元格宽 / 高（取中位数：个别格子偏了也不会把整表带歪）。
    pub cell_w: f32,
    pub cell_h: f32,
}

/// 从「一组矩形」推断表格网格；不是一张规整的表就返回 `None`。
///
/// 依据是「同一列/行的格子左边界（上边界）严格相等」——格子由 `insert_table`
/// 用 `cw * c` / `ch * r` 算出来，天然满足。坐标落在 `tol` 内视为同一列/行
/// （容忍浮点误差）。另外要求 `行数 × 列数 == 格子数`，否则这堆矩形不成表。
pub fn infer_table_grid(cells: &[(String, Rect)]) -> Option<TableGrid> {
    let first = cells.first()?.1;
    let tol = (first.width().min(first.height()) * 0.25).max(1.0);
    let col_x = cluster(cells.iter().map(|(_, r)| r.min.x), tol)?;
    let row_y = cluster(cells.iter().map(|(_, r)| r.min.y), tol)?;
    if col_x.len() * row_y.len() != cells.len() {
        return None;
    }
    let mut ws: Vec<f32> = cells.iter().map(|(_, r)| r.width()).collect();
    let mut hs: Vec<f32> = cells.iter().map(|(_, r)| r.height()).collect();
    Some(TableGrid {
        col_x,
        row_y,
        cell_w: median(&mut ws),
        cell_h: median(&mut hs),
    })
}

/// 把一组坐标按容差聚成升序的几个「桶」。
fn cluster(vals: impl Iterator<Item = f32>, tol: f32) -> Option<Vec<f32>> {
    let mut v: Vec<f32> = vals.collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = vec![v[0]];
    for x in v.iter().skip(1) {
        let last = out.last().copied().unwrap_or(0.0);
        if (x - last).abs() > tol {
            out.push(*x);
        }
    }
    Some(out)
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v[v.len() / 2]
}

/// 两条线段是否与折线交叉（用于笔画擦除的穿线判定）。
fn segment_crosses_stroke(a: Point, b: Point, s: &Stroke) -> bool {
    for w in s.points.windows(2) {
        if rustynote_foundation::element::segments_intersect(a, b, w[0].p, w[1].p) {
            return true;
        }
    }
    false
}

/// 递归收集元素引用到的资源键（组合元素里的子元素也要算）。
fn collect_asset_keys(e: &Element, out: &mut HashSet<String>) {
    match &e.body {
        ElementBody::Image(i) => {
            out.insert(i.asset.clone());
        }
        ElementBody::Media(m) => {
            out.insert(m.asset.clone());
        }
        ElementBody::Group(g) => {
            for c in &g.children {
                collect_asset_keys(c, out);
            }
        }
        _ => {}
    }
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 便捷构造：给元素补齐 meta。
pub fn element_with_id(body: ElementBody, id: Id, z: i32) -> Element {
    Element {
        meta: ElementMeta {
            id,
            z,
            opacity: 1.0,
            locked: false,
            author: None,
        },
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustynote_foundation::Point;

    fn stroke_pts() -> Vec<StrokePt> {
        (0..20)
            .map(|i| StrokePt::new(Point::new(i as f32 * 5.0, (i % 3) as f32 * 2.0), 0.5))
            .collect()
    }

    #[test]
    fn commit_stroke_creates_element_and_undo() {
        let mut s = Scene::new();
        let id = s.commit_stroke(stroke_pts(), PenStyle::default()).unwrap();
        assert_eq!(s.current_page().elements.len(), 1);
        assert!(s.can_undo());
        assert!(s.undo());
        assert!(s.current_page().elements.is_empty());
        assert!(s.can_redo());
        assert!(s.redo());
        assert_eq!(s.current_page().elements.len(), 1);
        assert_eq!(s.current_page().elements[0].id().as_str(), id.as_str());
    }

    #[test]
    fn simplify_reduces_collinear_points() {
        let pts: Vec<StrokePt> = (0..50)
            .map(|i| StrokePt::new(Point::new(i as f32, 0.0), 0.5))
            .collect();
        let out = simplify(&pts, 0.4);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].p, Point::new(0.0, 0.0));
        assert_eq!(out[1].p, Point::new(49.0, 0.0));
    }

    #[test]
    fn simplify_keeps_corner() {
        let pts = vec![
            StrokePt::new(Point::new(0.0, 0.0), 0.5),
            StrokePt::new(Point::new(10.0, 0.0), 0.5),
            StrokePt::new(Point::new(10.0, 10.0), 0.5),
        ];
        assert_eq!(simplify(&pts, 0.4).len(), 3);
    }

    #[test]
    fn erase_at_hits_topmost_region() {
        let mut s = Scene::new();
        s.add_shape(
            ShapeKind::Rect,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rgba::BLACK,
            2.0,
            None,
        );
        assert_eq!(s.current_page().elements.len(), 1);
        assert_eq!(s.erase_at(Point::new(50.0, 50.0), 4.0), 1);
        assert!(s.current_page().elements.is_empty());
    }

    #[test]
    fn erase_segment_removes_crossed_stroke() {
        let mut s = Scene::new();
        s.commit_stroke(
            vec![
                StrokePt::new(Point::new(0.0, 50.0), 0.5),
                StrokePt::new(Point::new(100.0, 50.0), 0.5),
            ],
            PenStyle::default(),
        );
        assert_eq!(s.current_page().elements.len(), 1);
        // 竖切一刀
        let n = s.erase_segment(Point::new(50.0, 0.0), Point::new(50.0, 100.0), 2.0);
        assert_eq!(n, 1);
    }

    #[test]
    fn insert_mindmap_is_one_undo_step() {
        let mut s = Scene::new();
        let ids = s.insert_mindmap(Point::new(100.0, 100.0), 3, Rgba::BLACK, None);
        // 1 个中心节点 + 3 组（每条连线 + 每个子节点）
        assert_eq!(ids.len(), 7, "3 分支应有 7 个元素");
        assert_eq!(s.selection().ids().len(), 7, "插入后应全部选中");
        // 整张导图只占一步撤销，理由同表格
        assert!(s.undo());
        assert_eq!(s.stats().elements, 0, "一次撤销应清掉整张导图");
        assert!(s.redo());
        assert_eq!(s.stats().elements, 7, "重做应整张恢复");
    }

    #[test]
    fn insert_mindmap_clamps_branches() {
        let mut s = Scene::new();
        // 0 分支夹到 1：中心 + 连线 + 子节点
        let ids = s.insert_mindmap(Point::new(0.0, 0.0), 0, Rgba::BLACK, None);
        assert_eq!(ids.len(), 3);
        // 上限定为 8 分支：1 + 8×2
        let ids = s.insert_mindmap(Point::new(0.0, 0.0), 99, Rgba::BLACK, None);
        assert_eq!(ids.len(), 17);
    }

    #[test]
    fn infer_table_grid_reads_rows_and_cols() {
        let mut s = Scene::new();
        let ids = s.insert_table(Rect::new(0.0, 0.0, 300.0, 200.0), 3, 4, Rgba::BLACK, 1.0);
        let cells: Vec<(String, Rect)> = s
            .current_page()
            .elements
            .iter()
            .filter(|e| ids.iter().any(|i| i == e.id()))
            .filter_map(|e| match &e.body {
                ElementBody::Shape(sh) => Some((e.id().as_str().to_string(), sh.rect)),
                _ => None,
            })
            .collect();
        let g = infer_table_grid(&cells).expect("3×4 应当推断成表格");
        assert_eq!(g.col_x.len(), 4, "应有 4 列");
        assert_eq!(g.row_y.len(), 3, "应有 3 行");
        assert!((g.cell_w - 75.0).abs() < 0.5, "格宽 300/4=75");
        assert!((g.cell_h - 200.0 / 3.0).abs() < 0.5, "格高 200/3");
    }

    #[test]
    fn infer_table_grid_rejects_scattered_shapes() {
        // 三个互不对齐的矩形：聚类出的行列数乘不起来就等于格子数
        let cells = vec![
            ("a".to_string(), Rect::new(0.0, 0.0, 10.0, 10.0)),
            ("b".to_string(), Rect::new(37.0, 91.0, 10.0, 10.0)),
            ("c".to_string(), Rect::new(150.0, 4.0, 10.0, 10.0)),
        ];
        assert!(infer_table_grid(&cells).is_none(), "不是表格就该返回 None");
    }

    #[test]
    fn table_add_and_remove_row() {
        let mut s = Scene::new();
        let ids = s.insert_table(Rect::new(0.0, 0.0, 400.0, 300.0), 2, 2, Rgba::BLACK, 1.0);
        s.select(ids.iter().map(|i| i.as_str().to_string()).collect());
        let base = s.current_page().elements.len();
        assert_eq!(base, 4, "2×2 插入后应有 4 格");

        // 断言刻意用「关系」而不是精确格数：精确值依赖浮点聚类在平台间
        // 完全一致，而这条链路只需要证明「增真的增了、减真的减了」。
        assert_eq!(s.add_table_row(), Some(6), "2×2 加一行应是 3×2");
        let after_add = s.current_page().elements.len();
        assert!(
            after_add > base,
            "加行后格子应多于 {base}，实际 {after_add}"
        );
        assert_eq!(after_add, 6, "3×2 应是 6 格");

        assert_eq!(s.remove_table_row(), Some(4), "减一行应回到 2×2");
        let after_rm = s.current_page().elements.len();
        assert!(
            after_rm < after_add,
            "减行后格子应少于 {after_add}，实际 {after_rm}"
        );
        assert_eq!(after_rm, base, "减回后应与最初的 {base} 格一致");
    }

    #[test]
    fn table_wont_shrink_below_one_row() {
        let mut s = Scene::new();
        let ids = s.insert_table(Rect::new(0.0, 0.0, 200.0, 100.0), 1, 3, Rgba::BLACK, 1.0);
        s.select(ids.iter().map(|i| i.as_str().to_string()).collect());
        assert_eq!(s.remove_table_row(), None, "只剩一行时不该再减");
        assert_eq!(s.remove_table_col(), Some(2), "3 列减到 2 列");
    }

    #[test]
    fn insert_table_is_one_undo_step() {
        let mut s = Scene::new();
        let ids = s.insert_table(Rect::new(0.0, 0.0, 300.0, 200.0), 3, 4, Rgba::BLACK, 1.5);
        assert_eq!(ids.len(), 12, "3×4 应有 12 个格子");
        assert_eq!(s.selection().ids().len(), 12, "插入后应全部选中");
        assert_eq!(s.stats().elements, 12);

        // 整张表必须只占**一步**撤销：逐个 add_shape 的实现会变成 12 步，
        // 用户按一次 Ctrl+Z 只掉一个格子。
        assert!(s.undo());
        assert_eq!(s.stats().elements, 0, "一次撤销应清掉整张表");
        assert!(s.redo());
        assert_eq!(s.stats().elements, 12, "重做应整张恢复");

        // 格子铺满给定矩形且左上角互不重合（3×4 应该有 12 个不同交点）
        let mut mins: Vec<(i32, i32)> = s
            .current_page()
            .elements
            .iter()
            .map(|e| {
                let b = e.bounds();
                ((b.min.x * 10.0) as i32, (b.min.y * 10.0) as i32)
            })
            .collect();
        mins.sort_unstable();
        mins.dedup();
        assert_eq!(mins.len(), 12, "格子的左上角不该重合");
    }

    #[test]
    fn insert_table_clamps_extreme_sizes() {
        let mut s = Scene::new();
        // 0 行 0 列不该 panic，也不该产生空表
        let ids = s.insert_table(Rect::new(0.0, 0.0, 100.0, 100.0), 0, 0, Rgba::BLACK, 1.0);
        assert_eq!(ids.len(), 1, "0×0 会被夹到 1×1");
        // 超大值要夹到上限，否则一屏插进去几十万个矩形
        let ids = s.insert_table(
            Rect::new(0.0, 0.0, 100.0, 100.0),
            999,
            999,
            Rgba::BLACK,
            1.0,
        );
        assert_eq!(ids.len(), 400, "上限定为 20×20");
    }

    #[test]
    fn clone_selection_makes_new_ids_and_offsets() {
        use crate::scene::Scene;
        let mut s = Scene::new();
        s.clear_selection();
        let id = s.add_shape(
            ShapeKind::Rect,
            Rect::new(100.0, 100.0, 40.0, 40.0),
            rustynote_foundation::Rgba::BLACK,
            2.0,
            None,
        );
        s.select(vec![id.as_str().to_string()]);
        let before = s.current_page().elements.len();

        let d = Point::new(16.0, 16.0);
        let new_ids = s.clone_selection(d).expect("应当克隆成功");
        assert_eq!(new_ids.len(), 1);
        assert_ne!(new_ids[0], id, "克隆体必须是新 id，否则撤销会撞车");
        assert_eq!(s.current_page().elements.len(), before + 1);

        // 偏移生效：克隆体的边界应当整体挪了 d（Rect 用 min/max，没有 x/y）
        let sel = s.selection_bounds().expect("克隆后被选中，应能取到边界");
        assert!(
            (sel.min.x - (100.0 + 16.0)).abs() < 0.01 && (sel.min.y - (100.0 + 16.0)).abs() < 0.01,
            "克隆体应偏移 (16,16)，实际 min={:?}",
            (sel.min.x, sel.min.y)
        );
    }

    #[test]
    fn clone_selection_is_none_without_selection() {
        use crate::scene::Scene;
        let mut s = Scene::new();
        s.clear_selection();
        assert!(s.clone_selection(Point::new(8.0, 8.0)).is_none());
    }

    #[test]
    fn selection_translate_and_undo() {
        let mut s = Scene::new();
        let id = s.commit_stroke(stroke_pts(), PenStyle::default()).unwrap();
        s.select(vec![id.as_str().to_string()]);
        let before = s.current_page().elements[0].bounds();
        s.translate_selection(Point::new(30.0, -10.0));
        let after = s.current_page().elements[0].bounds();
        assert!((after.center().x - before.center().x - 30.0).abs() < 0.01);
        assert!(s.undo());
        let back = s.current_page().elements[0].bounds();
        assert!((back.center().x - before.center().x).abs() < 0.01);
    }

    #[test]
    fn pick_topmost_prefers_higher_z() {
        let mut s = Scene::new();
        s.add_shape(
            ShapeKind::Rect,
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rgba::BLACK,
            1.0,
            None,
        );
        let top = s.add_shape(
            ShapeKind::Rect,
            Rect::new(10.0, 10.0, 50.0, 50.0),
            Rgba::BLACK,
            1.0,
            None,
        );
        let hit = s.pick_topmost(Point::new(30.0, 30.0), 2.0).unwrap();
        assert_eq!(hit, top.as_str());
    }

    #[test]
    fn clear_selection_after_delete() {
        let mut s = Scene::new();
        let id = s.commit_stroke(stroke_pts(), PenStyle::default()).unwrap();
        s.select(vec![id.as_str().to_string()]);
        assert_eq!(s.selection().len(), 1);
        s.delete_selection();
        assert!(s.selection().is_empty());
    }

    #[test]
    fn page_navigation_and_add() {
        let mut s = Scene::new();
        assert_eq!(s.page_count(), 1);
        let at = s.add_page();
        assert_eq!(at, 1);
        assert_eq!(s.page_count(), 2);
        assert_eq!(s.page_idx(), 1);
        assert!(s.prev_page());
        assert_eq!(s.page_idx(), 0);
        assert!(!s.prev_page());
    }

    #[test]
    fn delete_last_page_refused() {
        let mut s = Scene::new();
        assert!(!s.delete_page(0));
    }

    #[test]
    fn duplicate_page_regenerates_ids() {
        let mut s = Scene::new();
        s.commit_stroke(stroke_pts(), PenStyle::default());
        let at = s.duplicate_page(0).unwrap();
        let a = s.page(0).unwrap().elements[0].id().clone();
        let b = s.page(at).unwrap().elements[0].id().clone();
        assert_ne!(a, b);
    }

    #[test]
    fn reorder_changes_z() {
        let mut s = Scene::new();
        let a = s.add_shape(
            ShapeKind::Rect,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rgba::BLACK,
            1.0,
            None,
        );
        let b = s.add_shape(
            ShapeKind::Ellipse,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            Rgba::BLACK,
            1.0,
            None,
        );
        s.select(vec![a.as_str().to_string()]);
        s.bring_to_front();
        let za = s
            .current_page()
            .elements
            .iter()
            .find(|e| e.id() == &a)
            .unwrap()
            .meta
            .z;
        let zb = s
            .current_page()
            .elements
            .iter()
            .find(|e| e.id() == &b)
            .unwrap()
            .meta
            .z;
        assert!(za > zb);
    }

    #[test]
    fn assets_gc_after_delete() {
        let mut s = Scene::new();
        let png = {
            let b = Bitmap {
                width: 4,
                height: 4,
                rgba: vec![9; 64],
            };
            b.encode_png().unwrap()
        };
        let (key, _id) = s
            .add_image_bytes(&png, Rect::new(0.0, 0.0, 40.0, 40.0))
            .unwrap();
        assert!(s.assets().contains(&key));
        s.delete_selection();
        let dead = s.gc_assets();
        assert_eq!(dead, vec![key]);
    }

    #[test]
    fn merge_elements_appends_with_new_z() {
        let mut s = Scene::new();
        s.commit_stroke(stroke_pts(), PenStyle::default());
        let e = Element::new(
            ElementBody::Shape(ShapeElement {
                kind: ShapeKind::Star,
                rect: Rect::new(0.0, 0.0, 20.0, 20.0),
                stroke_color: Rgba::BLACK,
                stroke_width: 1.0,
                fill: None,
                rotation: 0.0,
                corner_radius: 0.0,
            }),
            0,
        );
        assert_eq!(s.merge_elements(vec![e]), 1);
        let zs: Vec<i32> = s.current_page().elements.iter().map(|e| e.meta.z).collect();
        assert_eq!(zs.len(), 2);
        assert!(zs[1] > zs[0]);
    }

    #[test]
    fn stats_counts_strokes_and_points() {
        let mut s = Scene::new();
        s.commit_stroke(stroke_pts(), PenStyle::default());
        let st = s.stats();
        assert_eq!(st.strokes, 1);
        assert!(st.points >= 2);
        assert_eq!(st.pages, 1);
    }

    #[test]
    fn undo_across_page_structure() {
        let mut s = Scene::new();
        s.commit_stroke(stroke_pts(), PenStyle::default());
        s.add_page();
        assert_eq!(s.page_count(), 2);
        assert!(s.undo());
        assert_eq!(s.page_count(), 1);
        assert!(s.redo());
        assert_eq!(s.page_count(), 2);
    }

    #[test]
    fn text_mutation_records_history() {
        let mut s = Scene::new();
        let id = s.add_text("hello", Point::new(10.0, 10.0), TextStyle::default(), 200.0);
        s.select(vec![id.as_str().to_string()]);
        assert!(s.selection_text_mut(|t| t.text = "world".into()));
        match &s.current_page().elements[0].body {
            ElementBody::Text(t) => assert_eq!(t.text, "world"),
            _ => panic!(),
        }
        assert!(s.undo());
        match &s.current_page().elements[0].body {
            ElementBody::Text(t) => assert_eq!(t.text, "hello"),
            _ => panic!(),
        }
    }

    #[test]
    fn clear_page_undoable() {
        let mut s = Scene::new();
        s.commit_stroke(stroke_pts(), PenStyle::default());
        s.clear_page();
        assert!(s.current_page().elements.is_empty());
        assert!(s.undo());
        assert_eq!(s.current_page().elements.len(), 1);
    }

    #[test]
    fn move_page_reorders() {
        let mut s = Scene::new();
        s.set_page_name(0, "A");
        s.add_page();
        s.set_page_name(1, "B");
        assert_eq!(s.page(0).unwrap().name, "A");
        assert_eq!(s.page(1).unwrap().name, "B");
        // 把第 0 页（A）移到末尾
        assert_eq!(s.page_idx(), 1);
        assert!(s.move_page(0, 1));
        assert_eq!(s.page(0).unwrap().name, "B");
        assert_eq!(s.page(1).unwrap().name, "A");
        assert_eq!(s.page_idx(), 1);
        // 撤销恢复顺序
        assert!(s.undo());
        assert_eq!(s.page(0).unwrap().name, "A");
    }

    /// 页面上放 n 个 10×10 的矩形，返回它们的 id。
    fn shapes(s: &mut Scene, n: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                s.add_shape(
                    ShapeKind::Rect,
                    Rect::new(i as f32 * 20.0, 0.0, 10.0, 10.0),
                    Rgba::BLACK,
                    1.0,
                    None,
                )
                .as_str()
                .to_string()
            })
            .collect()
    }

    #[test]
    fn selection_state_reflects_selection() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 2);
        // `add_shape` 会顺手选中刚建的元素（保住「画完就能继续操作它」的手感），
        // 所以要先清掉，才能验证「什么都没选中」这个状态。
        s.clear_selection();
        let st = s.selection_state();
        assert!(!st.any_selected && st.count == 0);
        s.select(ids.clone());
        let st = s.selection_state();
        assert_eq!(st.count, 2);
        assert!(st.any_selected && st.any_unlocked && !st.any_locked && !st.all_locked);
        assert!(!st.any_group);
        s.clear_selection();
        assert!(!s.selection_state().any_selected);
    }

    #[test]
    fn lock_selection_toggles_and_is_undoable() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 2);
        s.select(ids.clone());
        assert_eq!(s.toggle_lock_selection(), 2, "应锁住两个元素");
        assert!(s.selection_state().all_locked);
        // 锁定状态记进历史，撤销能回到未锁
        assert!(s.undo());
        assert!(!s.selection_state().all_locked);
        assert!(s.redo());
        // 全锁时再按一次是解锁
        s.select(ids);
        assert_eq!(s.toggle_lock_selection(), 2, "应解锁两个元素");
        assert!(!s.selection_state().any_locked);
    }

    #[test]
    fn locked_element_ignores_drag_and_delete() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 1);
        s.select(ids.clone());
        s.toggle_lock_selection();
        let before = s.current_page().elements[0].bounds();
        s.select(ids.clone());
        s.translate_selection(Point::new(500.0, 500.0));
        assert_eq!(
            s.current_page().elements[0].bounds(),
            before,
            "锁定后不应被拖动"
        );
        assert_eq!(s.delete_selection(), 0, "锁定后不应被删除");
        assert_eq!(s.current_page().elements.len(), 1);
    }

    #[test]
    fn group_selection_collapses_and_undoes() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 3);
        s.select(ids.clone());
        let rect = s.group_selection().expect("应能编组");
        assert_eq!(s.current_page().elements.len(), 1, "三个元素应收成一个组合");
        assert!(matches!(
            s.current_page().elements[0].body,
            ElementBody::Group(_)
        ));
        let gid = s.current_page().elements[0].id().as_str().to_string();
        assert_eq!(s.selection().ids().to_vec(), vec![gid.clone()]);
        assert!(s.selection_state().any_group);
        // 外框等于三个矩形（20 步距）的并集
        assert_eq!(rect, Rect::new(0.0, 0.0, 50.0, 10.0));
        assert!(s.undo());
        assert_eq!(s.current_page().elements.len(), 3, "撤销应拆回三个元素");
        assert!(s.redo());
        assert_eq!(s.current_page().elements.len(), 1);
    }

    #[test]
    fn group_selection_needs_two_elements() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 1);
        s.select(ids);
        assert!(s.group_selection().is_none(), "单个元素不该成组");
        s.clear_selection();
        assert!(s.group_selection().is_none());
        assert_eq!(s.current_page().elements.len(), 1);
    }

    #[test]
    fn group_translates_children() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 2);
        s.select(ids);
        s.group_selection().unwrap();
        s.translate_selection(Point::new(30.0, 40.0));
        match &s.current_page().elements[0].body {
            ElementBody::Group(g) => {
                // 两个 10×10 并列 20 步距 -> 外框 30×10，平移 (30,40) 后原点跟着走
                assert_eq!(g.rect, Rect::new(30.0, 40.0, 30.0, 10.0));
                assert_eq!(g.children[0].bounds().min, Point::new(30.0, 40.0));
            }
            _ => panic!("应是组合"),
        }
    }

    #[test]
    fn ungroup_restores_children_with_z_order() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 2);
        s.select(ids.clone());
        s.group_selection().unwrap();
        let n = s.ungroup_selection();
        assert_eq!(n, 2, "应拆回两个子元素");
        assert_eq!(s.current_page().elements.len(), 2);
        assert_eq!(s.selection().ids().len(), 2, "拆开后子元素应被选中");
        assert!(!s.selection_state().any_group);
        let zs: Vec<i32> = s.current_page().elements.iter().map(|e| e.meta.z).collect();
        assert!(zs[0] < zs[1], "子元素层级应按原顺序排好: {zs:?}");
        // 取消编组也是一步撤销
        assert!(s.undo());
        assert!(matches!(
            s.current_page().elements[0].body,
            ElementBody::Group(_)
        ));
    }

    #[test]
    fn ungroup_without_group_is_noop() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 2);
        s.select(ids);
        assert_eq!(s.ungroup_selection(), 0, "没有组合时不该改动任何东西");
        assert_eq!(s.current_page().elements.len(), 2);
    }

    #[test]
    fn step_layer_swaps_adjacent_layers() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 3);
        // 层级是连续的 1/2/3：`z += 1` 会跟邻居撞成平手，看起来没动；换位必须真的换
        s.select(vec![ids[1].clone()]);
        assert_eq!(s.step_layer_selection(true), 1);
        let order: Vec<String> = s
            .current_page()
            .elements
            .iter()
            .map(|e| e.id().as_str().to_string())
            .collect();
        assert_eq!(order[2], ids[1], "上移一层应换到上一层");
        assert!(s.undo());
        s.select(vec![ids[1].clone()]);
        assert_eq!(s.step_layer_selection(false), 1);
        let order: Vec<String> = s
            .current_page()
            .elements
            .iter()
            .map(|e| e.id().as_str().to_string())
            .collect();
        assert_eq!(order[0], ids[1], "下移一层应换到下一层");
        // 已在最底 / 最顶：不动页面、不多记历史
        let h0 = s.stats().history;
        assert_eq!(s.step_layer_selection(false), 0, "最底再往下应无动作");
        assert_eq!(s.stats().history, h0, "无动作时不该多记一步历史");
        s.select(vec![ids[2].clone()]);
        assert_eq!(s.step_layer_selection(true), 0, "最顶再往上应无动作");
        assert_eq!(s.stats().history, h0, "无动作时不该多记一步历史");
    }

    #[test]
    fn z_order_moves_keep_all_elements() {
        let mut s = Scene::new();
        let ids = shapes(&mut s, 3);
        let sorted = |s: &Scene| {
            let mut ok = true;
            let z: Vec<i32> = s.current_page().elements.iter().map(|e| e.meta.z).collect();
            for i in 1..z.len() {
                ok &= z[i - 1] <= z[i];
            }
            ok
        };
        s.select(vec![ids[0].clone()]);
        s.bring_to_front();
        assert!(sorted(&s), "置顶后仍应按 z 排好");
        let front = s
            .current_page()
            .elements
            .iter()
            .max_by_key(|e| e.meta.z)
            .unwrap()
            .id()
            .as_str()
            .to_string();
        assert_eq!(front, ids[0]);
        s.select(vec![ids[0].clone()]);
        s.send_to_back();
        assert!(sorted(&s), "置底后仍应按 z 排好");
        let back = s
            .current_page()
            .elements
            .iter()
            .min_by_key(|e| e.meta.z)
            .unwrap()
            .id()
            .as_str()
            .to_string();
        assert_eq!(back, ids[0]);
        assert_eq!(s.current_page().elements.len(), 3, "层级操作不该丢元素");
        s.select(vec![ids[2].clone()]);
        s.reorder_selection(-1);
        assert_eq!(s.current_page().elements.len(), 3);
        assert!(s.undo());
        assert_eq!(s.current_page().elements.len(), 3);
    }
}
