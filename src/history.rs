//! Back / forward navigation history (browser-style).

use std::path::PathBuf;

const LIMIT: usize = 100;

#[derive(Debug, Default)]
pub struct NavHistory {
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
}

impl NavHistory {
    /// The user navigated from `from` to somewhere new: remember `from`, drop the forward list.
    pub fn visit(&mut self, from: PathBuf) {
        if self.back.last() != Some(&from) {
            self.back.push(from);
            if self.back.len() > LIMIT {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    #[cfg(test)]
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }
    #[cfg(test)]
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Go back from `current`; returns the folder to show.
    pub fn back(&mut self, current: PathBuf) -> Option<PathBuf> {
        let target = self.back.pop()?;
        self.forward.push(current);
        Some(target)
    }

    /// Go forward from `current`; returns the folder to show.
    pub fn forward(&mut self, current: PathBuf) -> Option<PathBuf> {
        let target = self.forward.pop()?;
        self.back.push(current);
        Some(target)
    }

    /// A back/forward step failed (folder gone): put the entry back so history stays consistent.
    pub fn undo_back(&mut self, target: PathBuf) {
        self.forward.pop();
        self.back.push(target);
    }
    pub fn undo_forward(&mut self, target: PathBuf) {
        self.back.pop();
        self.forward.push(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn back_and_forward_walk_the_trail() {
        let mut h = NavHistory::default();
        h.visit(p("a")); // a -> b
        h.visit(p("b")); // b -> c
        assert_eq!(h.back(p("c")), Some(p("b")));
        assert_eq!(h.back(p("b")), Some(p("a")));
        assert_eq!(h.back(p("a")), None);
        assert_eq!(h.forward(p("a")), Some(p("b")));
        assert_eq!(h.forward(p("b")), Some(p("c")));
        assert_eq!(h.forward(p("c")), None);
    }

    #[test]
    fn new_visit_clears_forward() {
        let mut h = NavHistory::default();
        h.visit(p("a"));
        assert_eq!(h.back(p("b")), Some(p("a")));
        assert!(h.can_forward());
        h.visit(p("a")); // went somewhere else from a
        assert!(!h.can_forward());
    }

    #[test]
    fn repeated_visit_of_same_folder_is_not_duplicated() {
        let mut h = NavHistory::default();
        h.visit(p("a"));
        h.visit(p("a"));
        assert_eq!(h.back(p("b")), Some(p("a")));
        assert!(!h.can_back());
    }

    #[test]
    fn history_is_capped() {
        let mut h = NavHistory::default();
        for i in 0..250 {
            h.visit(p(&i.to_string()));
        }
        let mut n = 0;
        let mut cur = p("x");
        while let Some(prev) = h.back(cur.clone()) {
            cur = prev;
            n += 1;
        }
        assert_eq!(n, LIMIT);
    }

    #[test]
    fn failed_step_can_be_reverted() {
        let mut h = NavHistory::default();
        h.visit(p("a"));
        let t = h.back(p("b")).unwrap();
        h.undo_back(t);
        assert!(h.can_back());
        assert!(!h.can_forward());
    }
}
