//! Port of `beancount/core/distribution.py`.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Distribution {
    hist: BTreeMap<i32, usize>,
}

impl Distribution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn empty(&self) -> bool {
        self.hist.is_empty()
    }

    pub fn update(&mut self, value: i32) {
        *self.hist.entry(value).or_insert(0) += 1;
    }

    pub fn update_from(&mut self, other: &Distribution) {
        for (&value, &count) in &other.hist {
            *self.hist.entry(value).or_insert(0) += count;
        }
    }

    pub fn min(&self) -> Option<i32> {
        self.hist.keys().next().copied()
    }

    /// Count recorded for a single histogram bucket (0 if unseen). Used by the
    /// PyO3 `DisplayContext` snapshot round-trip in `parser/core_convert.rs`.
    pub fn bucket_count(&self, value: i32) -> Option<usize> {
        self.hist.get(&value).copied()
    }

    pub fn max(&self) -> Option<i32> {
        self.hist.keys().next_back().copied()
    }

    /// Upstream behavior: iterate the histogram in sorted-key order and return
    /// the LAST key whose count is >= max-count-so-far (`>= max_count`, not `>`).
    /// This means on ties, the LARGEST value wins.
    pub fn mode(&self) -> Option<i32> {
        if self.hist.is_empty() {
            return None;
        }
        let mut max_value = 0i32;
        let mut max_count = 0usize;
        for (&value, &count) in &self.hist {
            if count >= max_count {
                max_count = count;
                max_value = value;
            }
        }
        Some(max_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_distribution() {
        let d = Distribution::new();
        assert!(d.empty());
        assert_eq!(d.min(), None);
        assert_eq!(d.max(), None);
        assert_eq!(d.mode(), None);
    }

    #[test]
    fn single_sample() {
        let mut d = Distribution::new();
        d.update(3);
        assert_eq!(d.min(), Some(3));
        assert_eq!(d.max(), Some(3));
        assert_eq!(d.mode(), Some(3));
    }

    #[test]
    fn mode_tie_breaks_to_largest() {
        // Upstream: `if count >= max_count` => largest wins on tie.
        let mut d = Distribution::new();
        d.update(2);
        d.update(5);
        assert_eq!(d.mode(), Some(5));
    }

    #[test]
    fn mode_clear_winner() {
        let mut d = Distribution::new();
        d.update(2);
        d.update(2);
        d.update(5);
        assert_eq!(d.mode(), Some(2));
    }

    #[test]
    fn update_from_merges() {
        let mut a = Distribution::new();
        a.update(1);
        let mut b = Distribution::new();
        b.update(1);
        b.update(2);
        a.update_from(&b);
        assert_eq!(a.hist.get(&1), Some(&2));
        assert_eq!(a.hist.get(&2), Some(&1));
    }
}
