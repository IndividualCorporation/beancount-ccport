//! Port of `beancount/ops/validation.py` — directive-stream validation passes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::core::convert::PostingLite;
use crate::core::data::{Directive, Meta, Posting};
use crate::core::getters::get_entry_accounts;
use crate::core::inventory::Tolerances;
use crate::parser::interpolate_helpers::{
    compute_residual, infer_tolerances, ToleranceMode, ToleranceOptions, TolerancePosting,
};
use crate::parser::options::OptionsMap;

/// An error from one of the checks. Port of `validation.ValidationError`.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidationError {
    pub source: Meta,
    pub message: String,
    pub entry: Directive,
}

/// Check constraints on open and close directives themselves. Port of
/// `validation.validate_open_close`.
pub fn validate_open_close(
    entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let mut open_map: HashMap<String, &crate::core::data::Open> = HashMap::new();
    let mut close_map: HashMap<String, &crate::core::data::Close> = HashMap::new();

    for entry in entries {
        match entry {
            Directive::Open(open) => {
                if open_map.contains_key(&open.account) {
                    errors.push(ValidationError {
                        source: open.meta.clone(),
                        message: format!("Duplicate open directive for {}", open.account),
                        entry: entry.clone(),
                    });
                } else {
                    open_map.insert(open.account.clone(), open);
                }
            }
            Directive::Close(close) => {
                if close_map.contains_key(&close.account) {
                    errors.push(ValidationError {
                        source: close.meta.clone(),
                        message: format!(
                            "Duplicate close directive for {}",
                            close.account
                        ),
                        entry: entry.clone(),
                    });
                } else {
                    match open_map.get(&close.account) {
                        Some(open_entry) => {
                            if close.date < open_entry.date {
                                errors.push(ValidationError {
                                    source: close.meta.clone(),
                                    message: format!(
                                        "Internal error: closing date for {} appears before opening date",
                                        close.account
                                    ),
                                    entry: entry.clone(),
                                });
                            }
                        }
                        None => {
                            errors.push(ValidationError {
                                source: close.meta.clone(),
                                message: format!(
                                    "Unopened account {} is being closed",
                                    close.account
                                ),
                                entry: entry.clone(),
                            });
                        }
                    }
                    close_map.insert(close.account.clone(), close);
                }
            }
            _ => {}
        }
    }

    errors
}

/// Check that balance entries occur only once per day. Port of
/// `validation.validate_duplicate_balances`.
pub fn validate_duplicate_balances(
    entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let mut balance_entries: HashMap<(String, String, chrono::NaiveDate), &crate::core::data::Balance> =
        HashMap::new();

    for entry in entries {
        if let Directive::Balance(bal) = entry {
            let key = (bal.account.clone(), bal.amount.currency.clone(), bal.date);
            match balance_entries.get(&key) {
                Some(previous) => {
                    if bal.amount != previous.amount {
                        errors.push(ValidationError {
                            source: bal.meta.clone(),
                            message: "Duplicate balance assertion with different amounts"
                                .to_string(),
                            entry: entry.clone(),
                        });
                    }
                }
                None => {
                    balance_entries.insert(key, bal);
                }
            }
        }
    }

    errors
}

/// Check that commodity entries are unique for each commodity. Port of
/// `validation.validate_duplicate_commodities`.
pub fn validate_duplicate_commodities(
    entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let mut commodity_entries: HashSet<String> = HashSet::new();

    for entry in entries {
        if let Directive::Commodity(commodity) = entry {
            if commodity_entries.contains(&commodity.currency) {
                errors.push(ValidationError {
                    source: commodity.meta.clone(),
                    message: format!(
                        "Duplicate commodity directives for '{}'",
                        commodity.currency
                    ),
                    entry: entry.clone(),
                });
            } else {
                commodity_entries.insert(commodity.currency.clone());
            }
        }
    }

    errors
}

/// Check that all references to accounts occur on active accounts. Port of
/// `validation.validate_active_accounts`.
pub fn validate_active_accounts(
    entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    let mut error_pairs: Vec<(String, &Directive)> = Vec::new();
    let mut active_set: HashSet<String> = HashSet::new();
    let mut opened_accounts: HashSet<String> = HashSet::new();

    for entry in entries {
        match entry {
            Directive::Open(open) => {
                active_set.insert(open.account.clone());
                opened_accounts.insert(open.account.clone());
            }
            Directive::Close(close) => {
                active_set.remove(&close.account);
            }
            _ => {
                let allow_after_close = matches!(
                    entry,
                    Directive::Balance(_) | Directive::Document(_) | Directive::Note(_)
                );
                for account in get_entry_accounts(entry) {
                    if !active_set.contains(&account) {
                        if allow_after_close && opened_accounts.contains(&account) {
                            continue;
                        }
                        error_pairs.push((account, entry));
                    }
                }
            }
        }
    }

    let mut errors = Vec::new();
    for (account, entry) in error_pairs {
        let message = if opened_accounts.contains(&account) {
            format!("Invalid reference to inactive account '{}'", account)
        } else {
            format!("Invalid reference to unknown account '{}'", account)
        };
        errors.push(ValidationError {
            source: entry.meta().clone(),
            message,
            entry: entry.clone(),
        });
    }

    errors
}

/// Check the currency constraints from account open declarations. Port of
/// `validation.validate_currency_constraints`.
pub fn validate_currency_constraints(
    entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    let mut open_map: HashMap<String, Vec<String>> = HashMap::new();
    for entry in entries {
        if let Directive::Open(open) = entry {
            if let Some(currencies) = &open.currencies {
                if !currencies.is_empty() {
                    open_map.insert(open.account.clone(), currencies.clone());
                }
            }
        }
    }

    let mut errors = Vec::new();
    for entry in entries {
        if let Directive::Transaction(txn) = entry {
            for posting in &txn.postings {
                let valid_currencies = match open_map.get(&posting.account) {
                    Some(c) => c,
                    None => continue,
                };
                if let Some(units) = &posting.units {
                    if !valid_currencies.contains(&units.currency) {
                        errors.push(ValidationError {
                            source: txn.meta.clone(),
                            message: format!(
                                "Invalid currency {} for account '{}'",
                                units.currency, posting.account
                            ),
                            entry: entry.clone(),
                        });
                    }
                }
            }
        }
    }

    errors
}

/// Check that all filenames in resolved Document entries are absolute. Port of
/// `validation.validate_documents_paths`.
pub fn validate_documents_paths(
    entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            Directive::Document(doc) if !Path::new(&doc.filename).is_absolute() => {
                Some(ValidationError {
                    source: doc.meta.clone(),
                    message: "Invalid relative path for entry".to_string(),
                    entry: entry.clone(),
                })
            }
            _ => None,
        })
        .collect()
}

/// Check again that all transaction postings balance. Port of
/// `validation.validate_check_transaction_balances`.
pub fn validate_check_transaction_balances(
    entries: &[Directive],
    options_map: &OptionsMap,
) -> Vec<ValidationError> {
    let tol_options = ToleranceOptions {
        use_cost: options_map.infer_tolerance_from_cost,
        tolerance_multiplier: options_map.tolerance_multiplier,
        default_tolerances: options_map.inferred_tolerance_default.clone(),
    };

    let mut errors = Vec::new();
    for entry in entries {
        if let Directive::Transaction(txn) = entry {
            let lites: Vec<PostingLite> =
                txn.postings.iter().filter_map(posting_lite).collect();
            let residual = compute_residual(&lites);

            let tol_postings: Vec<TolerancePosting<'_>> =
                txn.postings.iter().map(tolerance_posting).collect();
            let (tolerances, default) =
                infer_tolerances(&tol_postings, &tol_options, ToleranceMode::Max);

            let mut tol_map = tolerances;
            // `default` is the `"*"` slot; `Inventory::is_small` with a
            // per-currency map falls back to ZERO for unseen currencies.
            // Upstream's `is_small` uses the dict directly, but the residual's
            // currencies are always covered by `infer_tolerances` when they
            // carry fractional digits. Fold the default in for any residual
            // currency missing from the map.
            for pos in residual.iter() {
                tol_map
                    .entry(pos.units.currency.clone())
                    .or_insert(default);
            }

            if !residual.is_small(&Tolerances::PerCurrency(tol_map)) {
                errors.push(ValidationError {
                    source: txn.meta.clone(),
                    message: format!(
                        "Transaction does not balance: {}",
                        inventory_str(&residual)
                    ),
                    entry: entry.clone(),
                });
            }
        }
    }

    errors
}

/// Stub port of `validation.validate_data_types`. Not part of the default
/// `VALIDATIONS` list; the full structural type check is deferred (see plan
/// Deferred items). Always returns no errors.
pub fn validate_data_types(
    _entries: &[Directive],
    _options_map: &OptionsMap,
) -> Vec<ValidationError> {
    Vec::new()
}

pub type ValidationFn = fn(&[Directive], &OptionsMap) -> Vec<ValidationError>;

/// A list of reasonably fast validations to always run by default. Port of
/// `validation.BASIC_VALIDATIONS`.
pub const BASIC_VALIDATIONS: &[ValidationFn] = &[
    validate_open_close,
    validate_active_accounts,
    validate_currency_constraints,
    validate_duplicate_balances,
    validate_duplicate_commodities,
    validate_documents_paths,
    validate_check_transaction_balances,
];

/// Perform all the standard checks on parsed contents. Port of
/// `validation.validate`.
pub fn validate(
    entries: &[Directive],
    options_map: &OptionsMap,
    extra_validations: &[ValidationFn],
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    for validation_function in BASIC_VALIDATIONS.iter().chain(extra_validations.iter()) {
        errors.extend(validation_function(entries, options_map));
    }
    errors
}

// --- helpers ---------------------------------------------------------------

fn posting_lite(posting: &Posting) -> Option<PostingLite> {
    let units = posting.units.clone()?;
    let cost = match &posting.cost {
        Some(crate::core::data::PostingCost::Cost(c)) => Some(c.clone()),
        _ => None,
    };
    Some(PostingLite {
        units,
        cost,
        price: posting.price.clone(),
    })
}

fn tolerance_posting(posting: &Posting) -> TolerancePosting<'_> {
    let (cost, cost_spec) = match &posting.cost {
        Some(crate::core::data::PostingCost::Cost(c)) => (Some(c), None),
        _ => (None, None),
    };
    TolerancePosting {
        units: posting.units.as_ref(),
        cost,
        cost_spec,
        price: posting.price.as_ref(),
        auto_meta: false,
    }
}

fn inventory_str(inv: &crate::core::inventory::Inventory) -> String {
    let mut positions: Vec<_> = inv.iter().cloned().collect();
    positions.sort_by_key(|p| p.sortkey());
    positions
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{new_metadata, Balance, Close, Commodity, Document, Open, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::collections::BTreeSet;
    use std::str::FromStr;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn open(line: i32, day: u32, account: &str, currencies: Option<Vec<&str>>) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, day),
            account: account.into(),
            currencies: currencies.map(|c| c.into_iter().map(String::from).collect()),
            booking: None,
        })
    }

    fn close(line: i32, day: u32, account: &str) -> Directive {
        Directive::Close(Close {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, day),
            account: account.into(),
        })
    }

    fn balance(line: i32, day: u32, account: &str, number: &str, currency: &str) -> Directive {
        Directive::Balance(Balance {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, day),
            account: account.into(),
            amount: Amount::new(d(number), currency),
            tolerance: None,
            diff_amount: None,
        })
    }

    fn posting(account: &str, number: &str, currency: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(number), currency)),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(line: i32, day: u32, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, day),
            flag: Some('*'),
            payee: None,
            narration: String::new(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings,
        })
    }

    #[test]
    fn test_validate_open_close_duplicate_open() {
        let entries = vec![
            open(1, 1, "Assets:Cash", None),
            open(2, 2, "Assets:Cash", None),
        ];
        let errors = validate_open_close(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Duplicate open"));
    }

    #[test]
    fn test_validate_open_close_duplicate_close() {
        let entries = vec![
            open(1, 1, "Assets:Cash", None),
            close(2, 2, "Assets:Cash"),
            close(3, 3, "Assets:Cash"),
        ];
        let errors = validate_open_close(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Duplicate close"));
    }

    #[test]
    fn test_validate_open_close_close_unopened() {
        let entries = vec![close(1, 2, "Assets:Cash")];
        let errors = validate_open_close(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Unopened account"));
    }

    #[test]
    fn test_validate_open_close_ordering() {
        let entries = vec![
            open(1, 10, "Assets:Cash", None),
            close(2, 5, "Assets:Cash"),
        ];
        let errors = validate_open_close(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("appears before opening"));
    }

    #[test]
    fn test_validate_duplicate_balances() {
        let entries = vec![
            balance(1, 5, "Assets:Cash", "100", "USD"),
            balance(2, 5, "Assets:Cash", "200", "USD"),
        ];
        let errors = validate_duplicate_balances(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Duplicate balance"));
        // Identical duplicates are allowed.
        let ok = vec![
            balance(1, 5, "Assets:Cash", "100", "USD"),
            balance(2, 5, "Assets:Cash", "100", "USD"),
        ];
        assert!(validate_duplicate_balances(&ok, &OptionsMap::default()).is_empty());
    }

    #[test]
    fn test_validate_duplicate_commodities() {
        let entries = vec![
            Directive::Commodity(Commodity {
                meta: new_metadata("t.beancount", 1, None),
                date: ymd(2020, 1, 1),
                currency: "USD".into(),
            }),
            Directive::Commodity(Commodity {
                meta: new_metadata("t.beancount", 2, None),
                date: ymd(2020, 1, 2),
                currency: "USD".into(),
            }),
        ];
        let errors = validate_duplicate_commodities(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Duplicate commodity"));
    }

    #[test]
    fn test_validate_active_accounts_inactive_and_unknown() {
        // Reference to a never-opened account.
        let entries = vec![txn(1, 5, vec![posting("Assets:Unknown", "10", "USD")])];
        let errors = validate_active_accounts(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("unknown account"));

        // Reference after close -> inactive.
        let entries = vec![
            open(1, 1, "Assets:Cash", None),
            close(2, 2, "Assets:Cash"),
            txn(3, 5, vec![posting("Assets:Cash", "10", "USD")]),
        ];
        let errors = validate_active_accounts(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("inactive account"));
    }

    #[test]
    fn test_validate_balance_after_close_allowed() {
        let entries = vec![
            open(1, 1, "Assets:Cash", None),
            close(2, 2, "Assets:Cash"),
            balance(3, 5, "Assets:Cash", "0", "USD"),
        ];
        let errors = validate_active_accounts(&entries, &OptionsMap::default());
        assert!(errors.is_empty());
    }

    #[test]
    fn test_validate_currency_constraints() {
        let entries = vec![
            open(1, 1, "Assets:Cash", Some(vec!["USD"])),
            txn(2, 5, vec![posting("Assets:Cash", "10", "CAD")]),
        ];
        let errors = validate_currency_constraints(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Invalid currency CAD"));
    }

    #[test]
    fn test_validate_documents_paths() {
        let entries = vec![Directive::Document(Document {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2020, 1, 1),
            account: "Assets:Cash".into(),
            filename: "relative/path.pdf".into(),
            tags: None,
            links: None,
        })];
        let errors = validate_documents_paths(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Invalid relative path"));
    }

    #[test]
    fn test_validate_check_transaction_balances_unbalanced() {
        let entries = vec![txn(
            1,
            5,
            vec![
                posting("Assets:Cash", "100", "USD"),
                posting("Expenses:Food", "-90", "USD"),
            ],
        )];
        let errors = validate_check_transaction_balances(&entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("does not balance"));

        // Balanced transaction -> no error.
        let ok = vec![txn(
            1,
            5,
            vec![
                posting("Assets:Cash", "100", "USD"),
                posting("Expenses:Food", "-100", "USD"),
            ],
        )];
        assert!(validate_check_transaction_balances(&ok, &OptionsMap::default()).is_empty());
    }

    #[test]
    fn test_validate_data_types_stub() {
        let entries = vec![open(1, 1, "Assets:Cash", None)];
        assert!(validate_data_types(&entries, &OptionsMap::default()).is_empty());
    }

    #[test]
    fn test_validate_driver_runs_all_basic_validations() {
        let entries = vec![
            open(1, 1, "Assets:Cash", None),
            open(2, 2, "Assets:Cash", None), // duplicate open
            txn(
                3,
                5,
                vec![
                    posting("Assets:Cash", "100", "USD"),
                    posting("Expenses:Food", "-90", "USD"), // unbalanced
                ],
            ),
        ];
        let errors = validate(&entries, &OptionsMap::default(), &[]);
        // At least the duplicate-open and unbalanced-transaction errors.
        assert!(errors.iter().any(|e| e.message.contains("Duplicate open")));
        assert!(errors.iter().any(|e| e.message.contains("does not balance")));
    }
}
