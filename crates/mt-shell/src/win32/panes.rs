//! Binary split-pane tree and per-tab state for Windows multi-pane layout.

use mt_gpu::{Renderer, TabActivity};

pub type PaneId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug)]
pub struct SplitDividerLayout {
    pub path: Vec<bool>,
    pub axis: SplitAxis,
    pub rect: [f64; 4],
    pub parent_rect: [f64; 4],
}

pub enum PaneNode {
    Leaf(PaneId),
    Split {
        axis: SplitAxis,
        ratio: f64,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

pub struct WinPane {
    pub id: PaneId,
    pub renderer: Renderer,
    pub rect: [f64; 4],
}

pub struct WinTab {
    pub id: u64,
    pub label: String,
    pub shell: Option<String>,
    pub custom_title: Option<String>,
    pub color: Option<u32>,
    pub panes: Vec<WinPane>,
    pub tree: PaneNode,
    pub focused: PaneId,
    pub zoomed: bool,
    next_pane_id: PaneId,
}

impl WinTab {
    pub fn new(id: u64, label: String, shell: Option<String>, first_renderer: Renderer) -> Self {
        let pane_id = 1;
        Self {
            id,
            label,
            shell,
            custom_title: None,
            color: None,
            panes: vec![WinPane {
                id: pane_id,
                renderer: first_renderer,
                rect: [0.0; 4],
            }],
            tree: PaneNode::Leaf(pane_id),
            focused: pane_id,
            zoomed: false,
            next_pane_id: pane_id + 1,
        }
    }

    pub fn from_restored(
        id: u64,
        label: String,
        shell: Option<String>,
        custom_title: Option<String>,
        color: Option<u32>,
        zoomed: bool,
        focused: PaneId,
        tree: PaneNode,
        panes: Vec<WinPane>,
    ) -> Self {
        let max_id = panes.iter().map(|p| p.id).max().unwrap_or(1);
        let zoomed = zoomed && panes.len() > 1;
        let focused = if panes.iter().any(|p| p.id == focused) {
            focused
        } else {
            panes.first().map_or(1, |p| p.id)
        };
        Self {
            id,
            label,
            shell,
            custom_title,
            color,
            panes,
            tree,
            focused,
            zoomed,
            next_pane_id: max_id + 1,
        }
    }

    pub fn focused_pane(&self) -> &WinPane {
        self.panes
            .iter()
            .find(|p| p.id == self.focused)
            .unwrap_or(&self.panes[0])
    }

    pub fn focused_pane_mut(&mut self) -> &mut WinPane {
        let focused = self.focused;
        if let Some(idx) = self.panes.iter().position(|p| p.id == focused) {
            &mut self.panes[idx]
        } else {
            &mut self.panes[0]
        }
    }

    pub fn pane(&self, id: PaneId) -> Option<&WinPane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut WinPane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    pub fn visible_pane_ids(&self) -> Vec<PaneId> {
        if self.zoomed || self.panes.len() <= 1 {
            return vec![self.focused];
        }
        let mut out = Vec::with_capacity(self.panes.len());
        self.tree.collect_leaves(&mut out);
        out
    }

    /// Recomputes every visible pane rectangle inside `body_rect`, resizes its renderer
    /// without window header chrome, and returns divider hit/draw layouts.
    pub fn layout(&mut self, body_rect: [f64; 4], scale: f64) -> Vec<SplitDividerLayout> {
        let snapped = [
            body_rect[0].round(),
            body_rect[1].round(),
            body_rect[2].round().max(1.0),
            body_rect[3].round().max(1.0),
        ];
        if self.zoomed || self.panes.len() <= 1 {
            let focused = self.focused;
            if let Some(pane) = self.pane_mut(focused) {
                pane.rect = snapped;
                pane.renderer
                    .resize_with_header(snapped[2], snapped[3], scale, false);
            }
            return Vec::new();
        }

        let mut leaf_rects = Vec::with_capacity(self.panes.len());
        let mut dividers = Vec::new();
        let mut path = Vec::new();
        self.tree.layout_node(
            snapped,
            scale,
            &mut path,
            &mut leaf_rects,
            &mut dividers,
        );
        for (id, rect) in leaf_rects {
            if let Some(pane) = self.pane_mut(id) {
                pane.rect = rect;
                pane.renderer
                    .resize_with_header(rect[2], rect[3], scale, false);
            }
        }
        dividers
    }

    /// Splits the focused pane along `axis` and moves focus to the new sibling pane.
    pub fn split_focused(&mut self, axis: SplitAxis, mut new_renderer: Renderer) -> PaneId {
        self.zoomed = false;
        let old_id = self.focused;
        let new_id = self.next_pane_id;
        self.next_pane_id += 1;
        new_renderer.resize_with_header(1.0, 1.0, 1.0, false);
        let _ = self.tree.split_leaf(old_id, axis, new_id);
        self.panes.push(WinPane {
            id: new_id,
            renderer: new_renderer,
            rect: [0.0; 4],
        });
        self.focused = new_id;
        new_id
    }

    /// Removes `id` and collapses its parent split to the surviving sibling. Returns
    /// `false` if `id` is the only remaining pane in this tab.
    pub fn remove_pane(&mut self, id: PaneId) -> bool {
        if self.panes.len() <= 1 {
            return false;
        }
        let Some(pos) = self.panes.iter().position(|p| p.id == id) else {
            return true;
        };
        let replacement_focus = self.tree.remove_leaf(id);
        self.panes.remove(pos);
        if self.panes.len() <= 1 {
            self.zoomed = false;
        }
        if self.focused == id || self.pane(self.focused).is_none() {
            self.focused = replacement_focus
                .filter(|fid| self.pane(*fid).is_some())
                .unwrap_or_else(|| self.panes[0].id);
        }
        true
    }

    pub fn set_divider_ratio(&mut self, path: &[bool], ratio: f64) {
        self.tree.set_ratio(path, ratio.clamp(0.1, 0.9));
    }

    pub fn equalize_splits(&mut self) {
        self.tree.equalize();
    }

    pub fn resize_focused(&mut self, dir: NavDirection, step: f64) -> bool {
        if self.zoomed || self.panes.len() <= 1 {
            return false;
        }
        let (axis, delta) = match dir {
            NavDirection::Left => (SplitAxis::Vertical, -step),
            NavDirection::Right => (SplitAxis::Vertical, step),
            NavDirection::Up => (SplitAxis::Horizontal, -step),
            NavDirection::Down => (SplitAxis::Horizontal, step),
        };
        self.tree.adjust_nearest(self.focused, axis, delta).1
    }

    pub fn pane_at(&self, pt: [f64; 2]) -> Option<PaneId> {
        for id in self.visible_pane_ids() {
            if let Some(pane) = self.pane(id)
                && rect_contains(pane.rect, pt)
            {
                return Some(id);
            }
        }
        None
    }

    pub fn hit_test_divider(
        dividers: &[SplitDividerLayout],
        pt: [f64; 2],
        scale: f64,
    ) -> Option<usize> {
        let slop = 4.0 * scale;
        dividers.iter().position(|div| {
            let expanded = match div.axis {
                SplitAxis::Vertical => [
                    div.rect[0] - slop,
                    div.rect[1],
                    div.rect[2] + 2.0 * slop,
                    div.rect[3],
                ],
                SplitAxis::Horizontal => [
                    div.rect[0],
                    div.rect[1] - slop,
                    div.rect[2],
                    div.rect[3] + 2.0 * slop,
                ],
            };
            rect_contains(expanded, pt)
        })
    }

    pub fn navigate(&self, dir: NavDirection) -> Option<PaneId> {
        if self.zoomed || self.panes.len() <= 1 {
            return None;
        }
        let cur = self.focused_pane().rect;
        let fcx = cur[0] + cur[2] * 0.5;
        let fcy = cur[1] + cur[3] * 0.5;

        let mut best: Option<(i8, i64, i64, PaneId)> = None;
        for id in self.visible_pane_ids() {
            if id == self.focused {
                continue;
            }
            let Some(cand) = self.pane(id) else { continue };
            let r = cand.rect;
            let cx = r[0] + r[2] * 0.5;
            let cy = r[1] + r[3] * 0.5;
            let (in_dir, main_dist, perp_dist, overlap) = match dir {
                NavDirection::Left => (
                    cx < fcx - 0.5,
                    fcx - cx,
                    (cy - fcy).abs(),
                    ranges_overlap(cur[1], cur[1] + cur[3], r[1], r[1] + r[3]),
                ),
                NavDirection::Right => (
                    cx > fcx + 0.5,
                    cx - fcx,
                    (cy - fcy).abs(),
                    ranges_overlap(cur[1], cur[1] + cur[3], r[1], r[1] + r[3]),
                ),
                NavDirection::Up => (
                    cy < fcy - 0.5,
                    fcy - cy,
                    (cx - fcx).abs(),
                    ranges_overlap(cur[0], cur[0] + cur[2], r[0], r[0] + r[2]),
                ),
                NavDirection::Down => (
                    cy > fcy + 0.5,
                    cy - fcy,
                    (cx - fcx).abs(),
                    ranges_overlap(cur[0], cur[0] + cur[2], r[0], r[0] + r[2]),
                ),
            };
            if !in_dir {
                continue;
            }
            let key = (
                if overlap { 0 } else { 1 },
                main_dist.round() as i64,
                perp_dist.round() as i64,
            );
            if best.is_none_or(|b| key < (b.0, b.1, b.2)) {
                best = Some((key.0, key.1, key.2, id));
            }
        }
        best.map(|b| b.3)
    }

    pub fn cycle_focus(&self, delta: isize) -> Option<PaneId> {
        let visible = self.visible_pane_ids();
        if visible.len() <= 1 {
            return None;
        }
        let pos = visible.iter().position(|&id| id == self.focused).unwrap_or(0);
        let next = (pos as isize + delta).rem_euclid(visible.len() as isize) as usize;
        Some(visible[next])
    }

    pub fn sync_focus_states(&mut self, now: f64) {
        let multi = self.panes.len() > 1 && !self.zoomed;
        let focused = self.focused;
        for pane in &mut self.panes {
            let is_focused = !multi || pane.id == focused;
            pane.renderer.set_pane_focused(is_focused, now);
        }
    }

    pub fn display_title(&self) -> String {
        if let Some(custom) = self
            .custom_title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return custom.to_owned();
        }
        let pane = self.focused_pane();
        pane.renderer
            .title()
            .or_else(|| pane.renderer.tab_title())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.label)
            .to_owned()
    }

    pub fn tab_activity(&self) -> TabActivity {
        let focused_act = self.focused_pane().renderer.tab_activity().activity;
        if !matches!(focused_act, TabActivity::Idle) {
            return focused_act;
        }
        let mut fallback = TabActivity::Idle;
        for pane in &self.panes {
            if pane.id == self.focused {
                continue;
            }
            let act = pane.renderer.tab_activity().activity;
            if matches!(act, TabActivity::Progress(_)) {
                return act;
            }
            if matches!(fallback, TabActivity::Idle) && !matches!(act, TabActivity::Idle) {
                fallback = act;
            }
        }
        fallback
    }
}

impl PaneNode {
    fn first_leaf(&self) -> PaneId {
        match self {
            Self::Leaf(id) => *id,
            Self::Split { first, .. } => first.first_leaf(),
        }
    }

    fn collect_leaves(&self, out: &mut Vec<PaneId>) {
        match self {
            Self::Leaf(id) => out.push(*id),
            Self::Split { first, second, .. } => {
                first.collect_leaves(out);
                second.collect_leaves(out);
            }
        }
    }

    fn split_leaf(&mut self, target: PaneId, axis: SplitAxis, new_id: PaneId) -> bool {
        match self {
            Self::Leaf(id) if *id == target => {
                *self = Self::Split {
                    axis,
                    ratio: 0.5,
                    first: Box::new(Self::Leaf(target)),
                    second: Box::new(Self::Leaf(new_id)),
                };
                true
            }
            Self::Leaf(_) => false,
            Self::Split { first, second, .. } => {
                first.split_leaf(target, axis, new_id)
                    || second.split_leaf(target, axis, new_id)
            }
        }
    }

    fn remove_leaf(&mut self, target: PaneId) -> Option<PaneId> {
        let Self::Split { first, second, .. } = self else {
            return None;
        };
        if matches!(first.as_ref(), Self::Leaf(id) if *id == target) {
            let sibling = std::mem::replace(second.as_mut(), Self::Leaf(0));
            let focus = sibling.first_leaf();
            *self = sibling;
            return Some(focus);
        }
        if matches!(second.as_ref(), Self::Leaf(id) if *id == target) {
            let sibling = std::mem::replace(first.as_mut(), Self::Leaf(0));
            let focus = sibling.first_leaf();
            *self = sibling;
            return Some(focus);
        }
        first.remove_leaf(target).or_else(|| second.remove_leaf(target))
    }

    fn set_ratio(&mut self, path: &[bool], ratio: f64) {
        let Self::Split {
            ratio: r,
            first,
            second,
            ..
        } = self
        else {
            return;
        };
        let Some((&branch, rest)) = path.split_first() else {
            *r = ratio;
            return;
        };
        if !branch {
            first.set_ratio(rest, ratio);
        } else {
            second.set_ratio(rest, ratio);
        }
    }

    fn equalize(&mut self) {
        if let Self::Split {
            ratio,
            first,
            second,
            ..
        } = self
        {
            *ratio = 0.5;
            first.equalize();
            second.equalize();
        }
    }

    fn adjust_nearest(&mut self, target: PaneId, want_axis: SplitAxis, delta: f64) -> (bool, bool) {
        match self {
            Self::Leaf(id) => (*id == target, false),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let (found, adjusted) = first.adjust_nearest(target, want_axis, delta);
                if found {
                    return if !adjusted && *axis == want_axis {
                        *ratio = (*ratio + delta).clamp(0.1, 0.9);
                        (true, true)
                    } else {
                        (true, adjusted)
                    };
                }
                let (found, adjusted) = second.adjust_nearest(target, want_axis, delta);
                if found {
                    return if !adjusted && *axis == want_axis {
                        *ratio = (*ratio + delta).clamp(0.1, 0.9);
                        (true, true)
                    } else {
                        (true, adjusted)
                    };
                }
                (false, false)
            }
        }
    }

    fn layout_node(
        &self,
        rect: [f64; 4],
        scale: f64,
        path: &mut Vec<bool>,
        leaves: &mut Vec<(PaneId, [f64; 4])>,
        dividers: &mut Vec<SplitDividerLayout>,
    ) {
        match self {
            Self::Leaf(id) => leaves.push((*id, rect)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let divider_px = (1.0 * scale).round().max(1.0);
                let (first_rect, div_rect, second_rect) = match axis {
                    SplitAxis::Vertical => {
                        let min_w = 140.0 * scale;
                        let (w1, w2) = split_span(rect[2], divider_px, *ratio, min_w);
                        (
                            [rect[0], rect[1], w1, rect[3]],
                            [rect[0] + w1, rect[1], divider_px, rect[3]],
                            [rect[0] + w1 + divider_px, rect[1], w2, rect[3]],
                        )
                    }
                    SplitAxis::Horizontal => {
                        let min_h = 80.0 * scale;
                        let (h1, h2) = split_span(rect[3], divider_px, *ratio, min_h);
                        (
                            [rect[0], rect[1], rect[2], h1],
                            [rect[0], rect[1] + h1, rect[2], divider_px],
                            [rect[0], rect[1] + h1 + divider_px, rect[2], h2],
                        )
                    }
                };
                dividers.push(SplitDividerLayout {
                    path: path.clone(),
                    axis: *axis,
                    rect: div_rect,
                    parent_rect: rect,
                });
                path.push(false);
                first.layout_node(first_rect, scale, path, leaves, dividers);
                path.pop();
                path.push(true);
                second.layout_node(second_rect, scale, path, leaves, dividers);
                path.pop();
            }
        }
    }
}

fn split_span(total: f64, divider_px: f64, ratio: f64, min_pane: f64) -> (f64, f64) {
    let avail = (total - divider_px).max(2.0);
    let min_each = min_pane.min(avail * 0.45);
    let first = (avail * ratio)
        .round()
        .clamp(min_each, (avail - min_each).max(min_each))
        .max(1.0);
    let second = (avail - first).max(1.0);
    (first, second)
}

fn rect_contains(r: [f64; 4], pt: [f64; 2]) -> bool {
    pt[0] >= r[0] && pt[0] < r[0] + r[2] && pt[1] >= r[1] && pt[1] < r[1] + r[3]
}

fn ranges_overlap(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    a0.max(b0) < a1.min(b1)
}
