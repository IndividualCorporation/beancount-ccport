//! Port of `beancount/plugins/noduplicates.py`.

use crate::core::compare::hash_entries;
use crate::core::data::Directive;
use crate::parser::options::OptionsMap;

pub fn validate_no_duplicates(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let (_hashes, errors) = hash_entries(&entries, true);
    let plugin_errors = errors
        .into_iter()
        .map(|e| super::PluginError {
            source: e.source,
            message: e.message,
            entry: Some(e.entry),
            kind: "beancount.core.compare.CompareError",
        })
        .collect();
    (entries, plugin_errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Posting, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn sample_txn(lineno: i32) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", lineno, None),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "dup".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![
                Posting {
                    meta: None,
                    account: "Assets:Cash".into(),
                    units: Some(Amount::new(d("10"), "USD")),
                    units_incomplete: None,
                    cost: None,
                    price: None,
                    price_incomplete: None,
                    flag: None,
                },
                Posting {
                    meta: None,
                    account: "Income:Salary".into(),
                    units: Some(Amount::new(d("-10"), "USD")),
                    units_incomplete: None,
                    cost: None,
                    price: None,
                    price_incomplete: None,
                    flag: None,
                },
            ],
        })
    }

    #[test]
    fn duplicate_transactions_flag_error() {
        let entries = vec![sample_txn(1), sample_txn(2)];
        let (_, errs) = validate_no_duplicates(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
    }

    #[test]
    fn single_transaction_passes() {
        let entries = vec![sample_txn(1)];
        let (_, errs) = validate_no_duplicates(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }

    #[test]
    fn empty_input_returns_no_errors() {
        let (_, errs) = validate_no_duplicates(vec![], &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
