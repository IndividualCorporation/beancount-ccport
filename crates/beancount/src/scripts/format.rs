//! Port of `beancount/scripts/format.py`.

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashMap;
use std::hash::Hash;

const NUMBER_RE: &str = r"[-+]?\s*[\d,]+(?:\.\d*)?";
const PARENTHESIZED_BINARY_OP_RE: &str =
    r"\([-+]?\s*[\d,]+(?:\.\d*)?\s*[-+*/]\s*[-+]?\s*[\d,]+(?:\.\d*)?\)";
const ACCOUNT_RE: &str =
    r"(?:[\p{Lu}][\p{L}\p{Nd}\-]*)(?::[\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*)+";
const CURRENCY_RE: &str =
    r"[A-Z][A-Z0-9'\._\-]*[A-Z0-9]?\b|/[A-Z0-9'\._\-]*[A-Z](?:[A-Z0-9'\._\-]*[A-Z0-9])?";

static LINE_RE: Lazy<Regex> = Lazy::new(|| {
    let pat = format!(
        r#"^(^\d[^";]*?|\s+{account})\s+({paren}|{num})\s+((?:{cur})\b.*)"#,
        account = ACCOUNT_RE,
        paren = PARENTHESIZED_BINARY_OP_RE,
        num = NUMBER_RE,
        cur = CURRENCY_RE,
    );
    Regex::new(&pat).expect("LINE_RE compiles")
});

static POSTING_INDENT_RE: Lazy<Regex> = Lazy::new(|| {
    let pat = format!(r"^([ \t]+)({}.*)", ACCOUNT_RE);
    Regex::new(&pat).expect("POSTING_INDENT_RE compiles")
});

static WS_NORMALIZE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[ \t\n]+").expect("WS_NORMALIZE_RE compiles"));

/// Returns the most frequent element. On a tie, returns the largest element
/// (matches upstream's `sorted(counts.items())` tie-break).
pub fn compute_most_frequent<T: Eq + Hash + Ord + Clone>(items: &[T]) -> Option<T> {
    if items.is_empty() {
        return None;
    }
    let mut freq: HashMap<T, usize> = HashMap::new();
    for item in items {
        *freq.entry(item.clone()).or_insert(0) += 1;
    }
    let mut counts: Vec<(usize, T)> = freq.into_iter().map(|(k, v)| (v, k)).collect();
    counts.sort();
    counts.pop().map(|(_, t)| t)
}

fn normalize_indent_whitespace(
    match_pairs: Vec<(String, Option<String>, Option<String>)>,
) -> Vec<(String, Option<String>, Option<String>)> {
    let widths: Vec<usize> = match_pairs
        .iter()
        .filter_map(|(prefix, _, _)| {
            POSTING_INDENT_RE
                .captures(prefix)
                .map(|c| c.get(1).unwrap().as_str().len())
        })
        .collect();
    let width = compute_most_frequent(&widths).unwrap_or(0);
    let prefix_spaces = " ".repeat(width);

    match_pairs
        .into_iter()
        .map(|(prefix, number, rest)| {
            if let Some(caps) = POSTING_INDENT_RE.captures(&prefix) {
                let body = caps.get(2).unwrap().as_str().to_string();
                (format!("{}{}", prefix_spaces, body), number, rest)
            } else {
                (prefix, number, rest)
            }
        })
        .collect()
}

/// Reformat Beancount input to align all the numbers at the same column.
pub fn align_beancount(
    contents: &str,
    prefix_width: Option<usize>,
    num_width: Option<usize>,
    currency_column: Option<usize>,
) -> String {
    let mut match_pairs: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    for line in contents.split('\n') {
        if let Some(caps) = LINE_RE.captures(line) {
            let prefix = caps.get(1).unwrap().as_str().to_string();
            let number = caps.get(2).unwrap().as_str().to_string();
            let rest = caps.get(3).unwrap().as_str().to_string();
            match_pairs.push((prefix, Some(number), Some(rest)));
        } else {
            match_pairs.push((line.to_string(), None, None));
        }
    }
    // Upstream uses `splitlines()` which drops a trailing newline. Mirror that:
    // if the contents end with '\n' our split produced one extra empty entry.
    if contents.ends_with('\n') {
        match_pairs.pop();
    }

    let norm_match_pairs = normalize_indent_whitespace(match_pairs.clone());

    if let Some(currency_column) = currency_column {
        let mut output = String::new();
        for (prefix, number, rest) in &norm_match_pairs {
            match number {
                None => output.push_str(prefix),
                Some(num) => {
                    let rest = rest.as_deref().unwrap_or("");
                    let used = prefix.len() + num.len() + 4;
                    let num_of_spaces = currency_column.saturating_sub(used);
                    let spaces = " ".repeat(num_of_spaces);
                    output.push_str(prefix);
                    output.push_str(&spaces);
                    output.push_str("  ");
                    output.push_str(num);
                    output.push(' ');
                    output.push_str(rest);
                }
            }
            output.push('\n');
        }
        return output;
    }

    let filtered: Vec<(&String, &String)> = match_pairs
        .iter()
        .filter_map(|(p, n, _)| n.as_ref().map(|n| (p, n)))
        .collect();

    let (mut max_prefix_width, mut max_num_width) = if filtered.is_empty() {
        (0usize, 0usize)
    } else {
        (
            filtered.iter().map(|(p, _)| p.len()).max().unwrap(),
            filtered.iter().map(|(_, n)| n.len()).max().unwrap(),
        )
    };

    if let Some(w) = prefix_width {
        if w != 0 {
            max_prefix_width = w;
        }
    }
    if let Some(w) = num_width {
        if w != 0 {
            max_num_width = w;
        }
    }

    let mut output = String::new();
    for (prefix, number, rest) in &norm_match_pairs {
        match number {
            None => output.push_str(prefix),
            Some(num) => {
                let rest = rest.as_deref().unwrap_or("");
                let p = prefix.trim_end_matches([' ', '\t']);
                // "{:<prefix_width}  {:>num_width} {}"
                output.push_str(p);
                if max_prefix_width > p.len() {
                    output.push_str(&" ".repeat(max_prefix_width - p.len()));
                }
                output.push_str("  ");
                if max_num_width > num.len() {
                    output.push_str(&" ".repeat(max_num_width - num.len()));
                }
                output.push_str(num);
                output.push(' ');
                output.push_str(rest);
            }
        }
        output.push('\n');
    }
    let formatted_contents = output;

    let old_stripped = WS_NORMALIZE_RE.replace_all(contents.trim_end(), " ");
    let new_stripped = WS_NORMALIZE_RE.replace_all(formatted_contents.trim_end(), " ");
    assert_eq!(
        old_stripped, new_stripped,
        "align_beancount altered non-whitespace content"
    );

    formatted_contents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_frequent_picks_mode() {
        let xs = vec![1, 2, 2, 3, 3, 3];
        assert_eq!(compute_most_frequent(&xs), Some(3));
    }

    #[test]
    fn most_frequent_breaks_tie_by_largest() {
        let xs = vec![1, 1, 2, 2];
        assert_eq!(compute_most_frequent(&xs), Some(2));
    }

    #[test]
    fn most_frequent_empty_returns_none() {
        let xs: Vec<i32> = vec![];
        assert_eq!(compute_most_frequent(&xs), None);
    }

    #[test]
    fn test_success_fixture() {
        let input = "\n* Section header\n\n;; Accounts (comments)\n2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant   50.02 USD\n  Assets:Cash\n\n2014-03-05 balance   Assets:Cash  -50.02 USD\n\n2014-03-10 * \"Something\"\n  Assets:Other   10 HOOL {500.23} USD ; Bla\n  Assets:Cash\n";
        let expected = "\n* Section header\n\n;; Accounts (comments)\n2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant              50.02 USD\n  Assets:Cash\n\n2014-03-05 balance   Assets:Cash  -50.02 USD\n\n2014-03-10 * \"Something\"\n  Assets:Other                        10 HOOL {500.23} USD ; Bla\n  Assets:Cash\n";
        assert_eq!(align_beancount(input, None, None, None), expected);
    }

    #[test]
    fn test_align_posting_starts() {
        let input = "\n2014-03-01 * \"Something\"\n  Expenses:Restaurant   50.01 USD\n  Assets:Cash\n\n2014-03-02 * \"Something\"\n Expenses:Restaurant    50.02 USD\n    Assets:Cash\n\n2014-03-03 * \"Something\"\n  Expenses:Restaurant   50.03 USD\n  Assets:Cash\n";
        let expected = "\n2014-03-01 * \"Something\"\n  Expenses:Restaurant  50.01 USD\n  Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant  50.02 USD\n  Assets:Cash\n\n2014-03-03 * \"Something\"\n  Expenses:Restaurant  50.03 USD\n  Assets:Cash\n";
        assert_eq!(align_beancount(input, None, None, None), expected);
    }

    #[test]
    fn test_open_only_issue80() {
        // No numbered postings, so output equals input (stripped comparison).
        let input = "\n2015-07-16 open Assets:BoA:checking USD\n";
        let actual = align_beancount(input, None, None, None);
        assert_eq!(actual.trim(), input.trim());
    }

    #[test]
    fn test_commas() {
        let input = "\n* Section header\n\n;; Accounts (comments)\n2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant   1,050.02 USD\n  Assets:Cash\n\n2014-03-05 balance   Assets:Cash  -1,050.02 USD\n\n2014-03-10 * \"Something\"\n  Assets:Other   10 HOOL {5,000.23 USD} ; Bla\n  Assets:Cash\n";
        let expected = "\n* Section header\n\n;; Accounts (comments)\n2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant              1,050.02 USD\n  Assets:Cash\n\n2014-03-05 balance   Assets:Cash  -1,050.02 USD\n\n2014-03-10 * \"Something\"\n  Assets:Other                           10 HOOL {5,000.23 USD} ; Bla\n  Assets:Cash\n";
        assert_eq!(align_beancount(input, None, None, None), expected);
    }

    #[test]
    fn test_currency_issue146() {
        let input = "\n1970-01-01 open Equity:Opening-balances\n1970-01-01 open Assets:Investments\n\n2014-03-31 * \"opening\"\n  Assets:Investments                 1.23 FOO_BAR\n  Equity:Opening-balances\n";
        let expected = "\n1970-01-01 open Equity:Opening-balances\n1970-01-01 open Assets:Investments\n\n2014-03-31 * \"opening\"\n  Assets:Investments  1.23 FOO_BAR\n  Equity:Opening-balances\n";
        assert_eq!(align_beancount(input, None, None, None), expected);
    }

    #[test]
    fn test_fixed_width() {
        let input = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test     10.00 USD\n  Assets:Test\n";
        let expected = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test                           10.00 USD\n  Assets:Test\n";
        assert_eq!(align_beancount(input, Some(40), None, None), expected);
    }

    #[test]
    fn test_fixed_column() {
        let input = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n2016-08-01 balance Assets:Test  0.00 USD\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test     10.00 USD\n  Assets:Test\n";
        let expected = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n2016-08-01 balance Assets:Test              0.00 USD\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test                            10.00 USD\n  Assets:Test\n";
        assert_eq!(align_beancount(input, None, None, Some(50)), expected);
    }

    #[test]
    fn test_metadata_issue400() {
        let input = "\n2020-01-01 open Assets:Test\n\n2020-11-10 * Test\n  payment_amount: 20.00 EUR\n  Assets:Test   10.00 EUR\n  Assets:Test  -10.00 EUR\n";
        let expected = "\n2020-01-01 open Assets:Test\n\n2020-11-10 * Test\n  payment_amount: 20.00 EUR\n  Assets:Test                              10.00 EUR\n  Assets:Test                             -10.00 EUR\n";
        assert_eq!(align_beancount(input, None, None, Some(50)), expected);
    }

    #[test]
    fn test_parenthesized_binary_expressions() {
        let input = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test     10.0 USD\n  Expenses:Test (10.0/2) USD\n  Expenses:Test (10.0+2) USD\n  Expenses:Test (10.0-2) USD\n  Expenses:Test (10.0*2) USD\n  Expenses:Test (-10.0*+2) USD\n  Expenses:Test (-1,000.0*+2.0) USD\n  Assets:Test\n\n2016-08-03 balance Assets:Test 12.27 USD\n2016-08-03 balance Assets:Test (12.27 + 1.00) USD\n";
        let expected = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test                            10.0 USD\n  Expenses:Test                        (10.0/2) USD\n  Expenses:Test                        (10.0+2) USD\n  Expenses:Test                        (10.0-2) USD\n  Expenses:Test                        (10.0*2) USD\n  Expenses:Test                      (-10.0*+2) USD\n  Expenses:Test                 (-1,000.0*+2.0) USD\n  Assets:Test\n\n2016-08-03 balance Assets:Test            12.27 USD\n2016-08-03 balance Assets:Test   (12.27 + 1.00) USD\n";
        assert_eq!(align_beancount(input, None, None, None), expected);
    }
}
