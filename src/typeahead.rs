//! Explorer-style type-ahead: typing letters jumps to the next name that starts with them.
//!
//! * Letters typed within a second of each other form one prefix ("al" -> names starting "al").
//! * The same letter repeated ("aa") cycles through names starting with that letter.
//! * A single letter moves to the *next* match after the current one (wrapping around).

use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(1000);

#[derive(Debug, Default)]
pub struct TypeAhead {
    buf: String,
    last: Option<Instant>,
}

impl TypeAhead {
    /// True while a prefix is being typed (used so Space extends it instead of selecting).
    pub fn active(&self, now: Instant) -> bool {
        !self.buf.is_empty() && self.last.is_some_and(|t| now.duration_since(t) < TIMEOUT)
    }

    pub fn push(&mut self, text: &str, now: Instant) {
        if !self.active(now) {
            self.buf.clear();
        }
        self.buf.push_str(text);
        self.last = Some(now);
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.last = None;
    }

    /// Index of the row to move to. `focus` is the current row; `skip_current` says whether the
    /// current row is already a "landed" selection (then a single letter moves past it).
    pub fn find(&self, names: &[&str], focus: usize, skip_current: bool) -> Option<usize> {
        let n = names.len();
        if n == 0 || self.buf.is_empty() {
            return None;
        }
        let chars: Vec<char> = self.buf.to_lowercase().chars().collect();
        let repeated = chars.len() > 1 && chars.iter().all(|&c| c == chars[0]);
        let (needle, start) = if repeated {
            (chars[0].to_string(), focus + 1)
        } else if chars.len() == 1 && skip_current {
            (chars[0].to_string(), focus + 1)
        } else {
            (chars.iter().collect::<String>(), focus)
        };
        (0..n)
            .map(|i| (start + i) % n)
            .find(|&i| names[i].to_lowercase().starts_with(&needle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = ["mydir", "alpha.txt", "apple.txt", "Beta.md", "banana", "gamma"];

    fn typed(chars: &[&str], gap_ms: u64) -> (TypeAhead, Instant) {
        let mut t = TypeAhead::default();
        let mut now = Instant::now();
        for c in chars {
            t.push(c, now);
            now += Duration::from_millis(gap_ms);
        }
        (t, now)
    }

    #[test]
    fn first_letter_finds_first_match_from_an_empty_selection() {
        let (t, _) = typed(&["a"], 0);
        assert_eq!(t.find(&NAMES, 0, false), Some(1));
    }

    #[test]
    fn single_letter_moves_to_the_next_match_after_the_current_one() {
        let (t, _) = typed(&["a"], 0);
        assert_eq!(t.find(&NAMES, 1, true), Some(2)); // alpha -> apple
        assert_eq!(t.find(&NAMES, 2, true), Some(1)); // wraps back to alpha
    }

    #[test]
    fn typing_more_letters_refines_the_prefix_without_leaving_the_row() {
        let (t, _) = typed(&["a", "l"], 100);
        assert_eq!(t.find(&NAMES, 1, true), Some(1)); // "al" stays on alpha
        let (t, _) = typed(&["a", "p"], 100);
        assert_eq!(t.find(&NAMES, 1, true), Some(2)); // "ap" jumps to apple
    }

    #[test]
    fn same_letter_twice_cycles() {
        let (t, _) = typed(&["a", "a"], 100);
        assert_eq!(t.find(&NAMES, 1, true), Some(2));
        assert_eq!(t.find(&NAMES, 2, true), Some(1));
    }

    #[test]
    fn matching_ignores_case() {
        let (t, _) = typed(&["B"], 0);
        assert_eq!(t.find(&NAMES, 0, false), Some(3)); // Beta.md
        let (t, _) = typed(&["b", "a"], 100);
        assert_eq!(t.find(&NAMES, 3, true), Some(4)); // "ba" -> banana
    }

    #[test]
    fn prefix_resets_after_a_pause() {
        let mut t = TypeAhead::default();
        let t0 = Instant::now();
        t.push("a", t0);
        t.push("l", t0 + Duration::from_millis(200));
        assert!(t.active(t0 + Duration::from_millis(900)));
        // more than a second after the last key: the next letter starts a new prefix
        t.push("g", t0 + Duration::from_millis(1500));
        assert_eq!(t.find(&NAMES, 0, false), Some(5)); // "g", not "alg"
    }

    #[test]
    fn no_match_and_empty_inputs() {
        let (t, _) = typed(&["z"], 0);
        assert_eq!(t.find(&NAMES, 0, false), None);
        assert_eq!(t.find(&[], 0, false), None);
        assert_eq!(TypeAhead::default().find(&NAMES, 0, false), None);
    }

    #[test]
    fn active_expires_and_clear_resets() {
        let mut t = TypeAhead::default();
        let t0 = Instant::now();
        assert!(!t.active(t0));
        t.push("a", t0);
        assert!(t.active(t0 + Duration::from_millis(500)));
        assert!(!t.active(t0 + Duration::from_millis(1500)));
        t.clear();
        assert_eq!(t.find(&NAMES, 0, false), None);
    }
}
