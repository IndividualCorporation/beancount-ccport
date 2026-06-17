//! Port of `beancount/core/flags.py`.

pub const FLAG_OKAY: char = '*';
pub const FLAG_WARNING: char = '!';
pub const FLAG_PADDING: char = 'P';
pub const FLAG_SUMMARIZE: char = 'S';
pub const FLAG_TRANSFER: char = 'T';
pub const FLAG_CONVERSIONS: char = 'C';
pub const FLAG_MERGING: char = 'M';

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_flags_distinct() {
        let flags = [
            FLAG_OKAY,
            FLAG_WARNING,
            FLAG_PADDING,
            FLAG_SUMMARIZE,
            FLAG_TRANSFER,
            FLAG_CONVERSIONS,
            FLAG_MERGING,
        ];
        let set: std::collections::HashSet<_> = flags.iter().collect();
        assert_eq!(set.len(), flags.len());
    }
}
