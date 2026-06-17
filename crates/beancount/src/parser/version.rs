//! Port of `beancount/parser/version.py` — the human-readable version string.

/// Mirrors upstream `compute_version_string(beancount.__version__, …)`.
/// At v3.2.2 with no changeset baked in, the output is just `"Beancount 3.2.2"`.
pub const BEANCOUNT_VERSION: &str = "3.2.2";

pub const VERSION: &str = concat!(
    "Beancount ",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    ".",
    env!("CARGO_PKG_VERSION_PATCH"),
    "-rust"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_string_starts_with_beancount() {
        assert!(VERSION.starts_with("Beancount "));
    }
}
