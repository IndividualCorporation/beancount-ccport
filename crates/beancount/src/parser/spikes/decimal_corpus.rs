//! Spike (Task 2.2): prove `rust_decimal::Decimal` parses every number-looking
//! literal in `../beancount/examples/example.beancount`. If this passes, the
//! 28-29 significant-digit cap is enough for M1; if it fails, the roadmap's
//! `bigdecimal` fallback becomes urgent.

use rust_decimal::Decimal;
use std::path::Path;
use std::str::FromStr;

/// Returns the number of literals successfully parsed.
pub fn run(corpus: &Path) -> Result<usize, String> {
    let content = std::fs::read_to_string(corpus)
        .map_err(|e| format!("read {corpus:?}: {e}"))?;
    // Mirrors the flex lexer.l number rule:
    //   ([0-9]+|[0-9][0-9,]+[0-9])(\.[0-9]*)?
    let re = regex::Regex::new(r"(?:[0-9]+|[0-9][0-9,]+[0-9])(?:\.[0-9]*)?")
        .map_err(|e| format!("regex compile: {e}"))?;
    let mut count = 0usize;
    for m in re.find_iter(&content) {
        let raw = m.as_str().replace(',', "");
        Decimal::from_str(&raw).map_err(|e| format!("parse {raw:?}: {e}"))?;
        count += 1;
    }
    Ok(count)
}
