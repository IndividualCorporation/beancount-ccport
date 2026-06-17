//! Port of `beancount/plugins/nounused.py`.

use crate::core::data::{Directive, Meta};
use crate::core::getters::get_entry_accounts;
use crate::parser::options::OptionsMap;
use std::collections::{HashMap, HashSet};

pub fn validate_unused_accounts(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut open_map: HashMap<String, (Meta, Directive)> = HashMap::new();
    let mut referenced: HashSet<String> = HashSet::new();
    for entry in &entries {
        if let Directive::Open(o) = entry {
            open_map.insert(o.account.clone(), (o.meta.clone(), entry.clone()));
        } else {
            for acct in get_entry_accounts(entry) {
                referenced.insert(acct);
            }
        }
    }
    let mut errors = Vec::new();
    let mut keys: Vec<&String> = open_map.keys().collect();
    keys.sort();
    for account in keys {
        if !referenced.contains(account) {
            let (meta, open_entry) = open_map.get(account).unwrap();
            errors.push(super::PluginError {
                source: meta.clone(),
                message: format!("Unused account '{}'", account),
                entry: Some(open_entry.clone()),
                kind: "beancount.plugins.nounused.UnusedAccountError",
            });
        }
    }
    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Open, Posting, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn flags_open_with_no_usage() {
        let meta = new_metadata("<t>", 1, None);
        let entries = vec![Directive::Open(Open {
            meta: meta.clone(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        })];
        let (_, errs) = validate_unused_accounts(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Assets:Cash"));
    }

    #[test]
    fn referenced_account_passes() {
        let meta = new_metadata("<t>", 1, None);
        let date = ymd(2024, 1, 1);
        let open = Directive::Open(Open {
            meta: meta.clone(),
            date,
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        let txn = Directive::Transaction(Transaction {
            meta,
            date,
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![Posting {
                meta: None,
                account: "Assets:Cash".into(),
                units: Some(Amount::new(d("1"), "USD")),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        });
        let (_, errs) = validate_unused_accounts(vec![open, txn], &OptionsMap::default());
        assert!(errs.is_empty());
    }

    #[test]
    fn empty_input_returns_no_errors() {
        let (_, errs) = validate_unused_accounts(vec![], &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
