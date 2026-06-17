//! Port of `beancount/ops/balance.py` — balance-assertion checking.

use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::data::{Balance, Directive, Meta};
use crate::core::getters::get_account_open_close;
use crate::core::number::ZERO;
use crate::core::realization::{compute_balance, get, realize};
use crate::parser::options::OptionsMap;

/// Subtree-balance helper: realize a prefix of entries, descend into `account`,
/// and sum the units for `currency` over that subtree. Replaces the old
/// private `ops::realize_slice::subtree_balance`.
fn subtree_balance(entries: &[Directive], account: &str, currency: &str) -> Amount {
    let root = realize(entries, &[], true);
    match get(&root, account) {
        Some(node) => compute_balance(node, false).get_currency_units(currency),
        None => Amount::new(ZERO, currency),
    }
}

/// Port of `interpolate.BalanceError` (NamedTuple) — `(source, message, entry)`.
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceError {
    pub source: Meta,
    pub message: String,
    pub entry: Directive,
}

/// Get the tolerance amount for a single entry. Port of
/// `balance.get_balance_tolerance`.
pub fn get_balance_tolerance(balance_entry: &Balance, options_map: &OptionsMap) -> Decimal {
    if let Some(tolerance) = balance_entry.tolerance {
        // Use the balance-specific tolerance override if it is provided.
        return tolerance;
    }

    // `Decimal::scale()` is the count of fractional digits; upstream's
    // `as_tuple().exponent` is its negation.
    let expo = -(balance_entry.amount.number.scale() as i32);
    if expo < 0 {
        // Be generous and always allow twice the multiplier on Balance and Pad.
        let tolerance = options_map.tolerance_multiplier * Decimal::TWO;
        Decimal::new(1, (-expo) as u32) * tolerance
    } else {
        ZERO
    }
}

/// Process the balance assertion directives. Port of `balance.check`.
pub fn check(
    entries: Vec<Directive>,
    options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<BalanceError>) {
    let mut new_entries: Vec<Directive> = Vec::with_capacity(entries.len());
    let mut check_errors: Vec<BalanceError> = Vec::new();

    let open_close_map = get_account_open_close(&entries);

    // We need the running balance for each Balance directive computed over the
    // *prefix* of entries up to (and including) that directive — process the
    // stream in order, tracking the cut point.
    for (idx, entry) in entries.iter().enumerate() {
        if let Directive::Balance(bal) = entry {
            let expected_amount = &bal.amount;

            let open = match open_close_map.get(&bal.account) {
                Some((open, _)) => open.clone(),
                None => {
                    check_errors.push(BalanceError {
                        source: bal.meta.clone(),
                        message: format!(
                            "Invalid reference to unknown account '{}'",
                            bal.account
                        ),
                        entry: entry.clone(),
                    });
                    None
                }
            };

            if let Some(open_entry) = &open {
                if let Some(currencies) = &open_entry.currencies {
                    if !currencies.is_empty()
                        && !currencies.contains(&expected_amount.currency)
                    {
                        check_errors.push(BalanceError {
                            source: bal.meta.clone(),
                            message: format!(
                                "Invalid currency '{}' for Balance directive: ",
                                expected_amount.currency
                            ),
                            entry: entry.clone(),
                        });
                    }
                }
            }

            // Sum the running balance for this account and its sub-accounts,
            // over the prefix of entries up to this directive.
            let balance_amount =
                subtree_balance(&entries[..idx], &bal.account, &expected_amount.currency);

            let diff_number = balance_amount.number - expected_amount.number;
            let tolerance = get_balance_tolerance(bal, options_map);

            if diff_number.abs() > tolerance {
                let too_much = diff_number > ZERO;
                check_errors.push(BalanceError {
                    source: bal.meta.clone(),
                    message: format!(
                        "Balance failed for '{}': expected {} != accumulated {} ({} {})",
                        bal.account,
                        expected_amount,
                        balance_amount,
                        diff_number.abs(),
                        if too_much { "too much" } else { "too little" },
                    ),
                    entry: entry.clone(),
                });

                let mut failing = bal.clone();
                failing.diff_amount = Some(crate::core::amount::Amount::new(
                    diff_number,
                    &expected_amount.currency,
                ));
                new_entries.push(Directive::Balance(failing));
                continue;
            }
        }
        new_entries.push(entry.clone());
    }

    (new_entries, check_errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{new_metadata, Open, Posting, Transaction};
    use chrono::NaiveDate;
    use std::collections::BTreeSet;
    use std::str::FromStr;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn open(line: i32, account: &str, currencies: Option<Vec<&str>>) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, 1),
            account: account.into(),
            currencies: currencies.map(|c| c.into_iter().map(String::from).collect()),
            booking: None,
        })
    }

    fn txn(line: i32, account: &str, number: &str, currency: &str) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, 2),
            flag: Some('*'),
            payee: None,
            narration: String::new(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings: vec![Posting {
                account: account.into(),
                units: Some(Amount::new(d(number), currency)),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
                flag: None,
                meta: None,
            }],
        })
    }

    fn balance(line: i32, account: &str, number: &str, currency: &str) -> Directive {
        Directive::Balance(Balance {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, 3),
            account: account.into(),
            amount: Amount::new(d(number), currency),
            tolerance: None,
            diff_amount: None,
        })
    }

    #[test]
    fn test_check_passing_balance_no_error() {
        let entries = vec![
            open(1, "Assets:Cash", None),
            txn(2, "Assets:Cash", "100", "USD"),
            balance(3, "Assets:Cash", "100", "USD"),
        ];
        let (out, errors) = check(entries, &OptionsMap::default());
        assert!(errors.is_empty());
        if let Directive::Balance(b) = &out[2] {
            assert!(b.diff_amount.is_none());
        } else {
            panic!("expected Balance");
        }
    }

    #[test]
    fn test_check_failing_balance_sets_diff_amount_and_error() {
        let entries = vec![
            open(1, "Assets:Cash", None),
            txn(2, "Assets:Cash", "100", "USD"),
            balance(3, "Assets:Cash", "90", "USD"),
        ];
        let (out, errors) = check(entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Balance failed"));
        if let Directive::Balance(b) = &out[2] {
            let diff = b.diff_amount.as_ref().unwrap();
            assert_eq!(diff.number, d("10"));
            assert_eq!(diff.currency, "USD");
        } else {
            panic!("expected Balance");
        }
    }

    #[test]
    fn test_check_unknown_account_error() {
        let entries = vec![balance(1, "Assets:Cash", "0", "USD")];
        let (_out, errors) = check(entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("unknown account"));
    }

    #[test]
    fn test_check_invalid_currency_error() {
        let entries = vec![
            open(1, "Assets:Cash", Some(vec!["USD"])),
            balance(2, "Assets:Cash", "0", "EUR"),
        ];
        let (_out, errors) = check(entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Invalid currency"));
    }

    #[test]
    fn test_check_parent_account_sums_children() {
        let entries = vec![
            open(1, "Assets:US:Bank", None),
            txn(2, "Assets:US:Bank", "60", "USD"),
            balance(3, "Assets:US", "60", "USD"),
        ];
        let (_out, errors) = check(entries, &OptionsMap::default());
        // Parent account aggregates the child posting; no error even though no
        // Open exists for "Assets:US" — wait, there is no Open, so an unknown
        // account error is produced. Match upstream: the parent has no Open.
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("unknown account"));
    }

    #[test]
    fn test_get_balance_tolerance_explicit() {
        let mut bal = Balance {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2020, 1, 1),
            account: "Assets:Cash".into(),
            amount: Amount::new(d("100.00"), "USD"),
            tolerance: Some(d("0.5")),
            diff_amount: None,
        };
        assert_eq!(get_balance_tolerance(&bal, &OptionsMap::default()), d("0.5"));
        bal.tolerance = None;
    }

    #[test]
    fn test_get_balance_tolerance_inferred_from_exponent() {
        let bal = Balance {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2020, 1, 1),
            account: "Assets:Cash".into(),
            amount: Amount::new(d("100.00"), "USD"),
            tolerance: None,
            diff_amount: None,
        };
        // expo = -2, multiplier 0.5 -> 10^-2 * (0.5 * 2) = 0.01
        assert_eq!(get_balance_tolerance(&bal, &OptionsMap::default()), d("0.01"));
    }

    #[test]
    fn test_get_balance_tolerance_integer_is_zero() {
        let bal = Balance {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2020, 1, 1),
            account: "Assets:Cash".into(),
            amount: Amount::new(d("100"), "USD"),
            tolerance: None,
            diff_amount: None,
        };
        assert_eq!(get_balance_tolerance(&bal, &OptionsMap::default()), ZERO);
    }

    #[test]
    fn test_check_within_tolerance_passes() {
        let entries = vec![
            open(1, "Assets:Cash", None),
            txn(2, "Assets:Cash", "100.00", "USD"),
            // Off by exactly 0.01 — not strictly greater than the inferred
            // 0.01 tolerance, so it passes.
            balance(3, "Assets:Cash", "100.01", "USD"),
        ];
        let (_out, errors) = check(entries, &OptionsMap::default());
        assert!(errors.is_empty());
    }
}
