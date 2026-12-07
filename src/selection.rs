//! Windows-Explorer-style selection model over row indices.
//!
//! * `focus`  — the row with the keyboard focus rectangle.
//! * `anchor` — where a Shift-range starts.
//! * `set`    — the selected rows (may be empty even though a focus row exists).
//!
//! The model is index based and knows nothing about files; the view maps indices to names
//! when the list is rebuilt (see [`Selection::restore`]).

use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    focus: usize,
    anchor: usize,
    set: BTreeSet<usize>,
}

/// How a keyboard move treats the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveMode {
    /// Plain arrow: select only the target row.
    Replace,
    /// Shift+arrow: select the range from the anchor to the target.
    Extend,
    /// Ctrl+arrow: move the focus rectangle, leave the selection alone.
    FocusOnly,
}

impl Selection {
    pub fn focus(&self) -> usize {
        self.focus
    }
    #[cfg(test)]
    pub fn anchor(&self) -> usize {
        self.anchor
    }
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }
    pub fn len(&self) -> usize {
        self.set.len()
    }
    pub fn contains(&self, ix: usize) -> bool {
        self.set.contains(&ix)
    }
    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.set.iter().copied()
    }

    /// Click without modifiers.
    pub fn select_only(&mut self, ix: usize) {
        self.set.clear();
        self.set.insert(ix);
        self.focus = ix;
        self.anchor = ix;
    }

    /// Ctrl+click / Ctrl+Space: flip one row; it becomes the new anchor.
    pub fn toggle(&mut self, ix: usize) {
        if !self.set.remove(&ix) {
            self.set.insert(ix);
        }
        self.focus = ix;
        self.anchor = ix;
    }

    /// Shift+click: the range anchor..=ix replaces the selection; the anchor stays.
    pub fn extend_to(&mut self, ix: usize) {
        let (lo, hi) = (self.anchor.min(ix), self.anchor.max(ix));
        self.set = (lo..=hi).collect();
        self.focus = ix;
    }

    /// Ctrl+Shift+click: add the range anchor..=ix to what is already selected.
    pub fn add_range_to(&mut self, ix: usize) {
        let (lo, hi) = (self.anchor.min(ix), self.anchor.max(ix));
        self.set.extend(lo..=hi);
        self.focus = ix;
    }

    /// Move only the focus rectangle (Ctrl+arrow).
    pub fn focus_only(&mut self, ix: usize) {
        self.focus = ix;
    }

    pub fn select_all(&mut self, len: usize) {
        self.set = (0..len).collect();
        self.anchor = 0;
        self.focus = self.focus.min(len.saturating_sub(1));
    }

    /// Deselect everything but keep the focus row (Esc).
    pub fn clear(&mut self) {
        self.set.clear();
        self.anchor = self.focus;
    }

    /// Keyboard move by `delta` rows (negative = up), clamped to `0..len`.
    ///
    /// Like Explorer, the first arrow press with nothing selected selects the focus row itself
    /// instead of moving past it.
    pub fn step(&mut self, delta: isize, mode: MoveMode, len: usize) {
        if len == 0 {
            return;
        }
        let last = len - 1;
        let target = if self.set.is_empty() && mode == MoveMode::Replace {
            self.focus.min(last)
        } else {
            (self.focus as isize + delta).clamp(0, last as isize) as usize
        };
        self.jump(target, mode, len);
    }

    /// Keyboard move to an absolute row (Home / End).
    pub fn jump(&mut self, target: usize, mode: MoveMode, len: usize) {
        if len == 0 {
            return;
        }
        let target = target.min(len - 1);
        match mode {
            MoveMode::Replace => self.select_only(target),
            MoveMode::Extend => self.extend_to(target),
            MoveMode::FocusOnly => self.focus_only(target),
        }
    }

    /// Rebuild after the list changed: select `indices`, put the focus on `focus`.
    pub fn restore(&mut self, indices: impl IntoIterator<Item = usize>, focus: usize, len: usize) {
        self.set = indices.into_iter().filter(|&i| i < len).collect();
        self.focus = focus.min(len.saturating_sub(1));
        self.anchor = self.focus;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(items: &[usize]) -> Vec<usize> {
        items.to_vec()
    }
    fn picked(s: &Selection) -> Vec<usize> {
        s.indices().collect()
    }

    #[test]
    fn click_selects_one_and_sets_anchor() {
        let mut s = Selection::default();
        s.select_only(3);
        s.select_only(5);
        assert_eq!(picked(&s), sel(&[5]));
        assert_eq!((s.focus(), s.anchor()), (5, 5));
    }

    #[test]
    fn ctrl_click_toggles_without_losing_others() {
        let mut s = Selection::default();
        s.select_only(1);
        s.toggle(4);
        s.toggle(2);
        assert_eq!(picked(&s), sel(&[1, 2, 4]));
        s.toggle(2);
        assert_eq!(picked(&s), sel(&[1, 4]));
    }

    #[test]
    fn shift_click_selects_range_in_either_direction() {
        let mut s = Selection::default();
        s.select_only(5);
        s.extend_to(8);
        assert_eq!(picked(&s), sel(&[5, 6, 7, 8]));
        s.extend_to(2); // anchor stays at 5
        assert_eq!(picked(&s), sel(&[2, 3, 4, 5]));
        assert_eq!(s.anchor(), 5);
        assert_eq!(s.focus(), 2);
    }

    #[test]
    fn ctrl_shift_adds_range_to_existing() {
        let mut s = Selection::default();
        s.select_only(0);
        s.toggle(5); // anchor 5, {0,5}
        s.add_range_to(7);
        assert_eq!(picked(&s), sel(&[0, 5, 6, 7]));
    }

    #[test]
    fn arrow_replaces_and_first_press_selects_focus_row() {
        let mut s = Selection::default();
        s.step(1, MoveMode::Replace, 10); // nothing selected: selects row 0 itself
        assert_eq!(picked(&s), sel(&[0]));
        s.step(1, MoveMode::Replace, 10);
        assert_eq!(picked(&s), sel(&[1]));
        s.step(-5, MoveMode::Replace, 10); // clamps at the top
        assert_eq!(picked(&s), sel(&[0]));
    }

    #[test]
    fn shift_arrow_grows_and_shrinks_from_anchor() {
        let mut s = Selection::default();
        s.select_only(3);
        s.step(1, MoveMode::Extend, 10);
        s.step(1, MoveMode::Extend, 10);
        assert_eq!(picked(&s), sel(&[3, 4, 5]));
        s.step(-1, MoveMode::Extend, 10);
        assert_eq!(picked(&s), sel(&[3, 4]));
        s.step(-3, MoveMode::Extend, 10); // focus 4 -> 1, crossing the anchor at 3
        assert_eq!(picked(&s), sel(&[1, 2, 3]));
    }

    #[test]
    fn ctrl_arrow_moves_focus_only_then_space_toggles() {
        let mut s = Selection::default();
        s.select_only(2);
        s.step(2, MoveMode::FocusOnly, 10);
        assert_eq!((s.focus(), picked(&s)), (4, sel(&[2])));
        s.toggle(s.focus());
        assert_eq!(picked(&s), sel(&[2, 4]));
    }

    #[test]
    fn jump_home_end_and_empty_list() {
        let mut s = Selection::default();
        s.jump(usize::MAX, MoveMode::Replace, 4);
        assert_eq!(picked(&s), sel(&[3]));
        s.jump(0, MoveMode::Extend, 4);
        assert_eq!(picked(&s), sel(&[0, 1, 2, 3]));
        let mut e = Selection::default();
        e.step(1, MoveMode::Replace, 0);
        e.jump(3, MoveMode::Replace, 0);
        assert!(e.is_empty());
    }

    #[test]
    fn select_all_and_clear_keep_focus() {
        let mut s = Selection::default();
        s.select_only(2);
        s.select_all(5);
        assert_eq!(s.len(), 5);
        s.clear();
        assert!(s.is_empty());
        assert!(s.focus() < 5);
    }

    #[test]
    fn restore_after_list_changes() {
        let mut s = Selection::default();
        s.select_only(1);
        s.extend_to(7);
        s.restore([0, 2, 99], 2, 4); // 99 no longer exists
        assert_eq!(picked(&s), sel(&[0, 2]));
        assert_eq!(s.focus(), 2);
    }
}
