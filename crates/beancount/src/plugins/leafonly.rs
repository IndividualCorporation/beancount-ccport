//! Port of `beancount/plugins/leafonly.py`.

use crate::core::data::{new_metadata, Directive};
use crate::core::getters::get_account_open_close;
use crate::core::realization::{postings_by_account, RealEntry};
use crate::parser::options::OptionsMap;
use std::collections::HashSet;

pub fn validate_leaf_only(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let by_account = postings_by_account(&entries);
    // The candidate-account set must include every account referenced anywhere
    // — including accounts that only appear via an `Open` (and never as a
    // posting target). Upstream's `realization.realize` builds a tree of every
    // such account, and `iter_children` walks it. Without folding the `Open`
    // accounts in here, a parent like `Expenses:Food` that has a posting but
    // whose child `Expenses:Food:Restaurant` only has an `Open` would never be
    // flagged as non-leaf.
    let mut account_set: HashSet<String> = by_account.keys().cloned().collect();
    for entry in &entries {
        if let Directive::Open(o) = entry {
            account_set.insert(o.account.clone());
        }
    }
    let accounts: Vec<String> = account_set.into_iter().collect();
    let mut has_child: HashSet<String> = HashSet::new();
    for a in &accounts {
        let prefix = format!("{}:", a);
        for b in &accounts {
            if a != b && b.starts_with(&prefix) {
                has_child.insert(a.clone());
                break;
            }
        }
    }
    let default_meta = new_metadata("<leafonly>", 0, None);
    let open_close_map = get_account_open_close(&entries);
    let mut errors = Vec::new();
    let mut parents: Vec<&String> = has_child.iter().collect();
    parents.sort();
    for account in parents {
        let postings = match by_account.get(account) {
            Some(p) => p,
            None => continue,
        };
        if postings.is_empty() {
            continue;
        }
        // A non-leaf account is fine if its only postings are Open/Close/Balance
        // directives (which are attached to the account but don't post amounts).
        // Upstream behavior: only Balance entries on a non-leaf are OK.
        let only_balance = postings.iter().all(|d| {
            matches!(
                d,
                RealEntry::Balance(_) | RealEntry::Open(_) | RealEntry::Close(_)
            )
        });
        if only_balance {
            continue;
        }
        let (open_meta, open_entry) = open_close_map
            .get(account)
            .and_then(|(o, _)| {
                o.as_ref()
                    .map(|o| (o.meta.clone(), Some(Directive::Open(o.clone()))))
            })
            .unwrap_or_else(|| (default_meta.clone(), None));
        errors.push(super::PluginError {
            source: open_meta,
            message: format!("Non-leaf account '{}' has postings on it", account),
            entry: open_entry,
            kind: "beancount.plugins.leafonly.LeafOnlyError",
        });
    }
    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Balance, Open, Posting, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn open(account: &str) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date: ymd(2024, 1, 1),
            account: account.into(),
            currencies: None,
            booking: None,
        })
    }

    fn txn_on(account: &str) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", 2, None),
            date: ymd(2024, 1, 2),
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![Posting {
                meta: None,
                account: account.into(),
                units: Some(Amount::new(d("10"), "USD")),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        })
    }

    #[test]
    fn parent_with_postings_flagged() {
        let entries = vec![
            open("Assets"),
            open("Assets:Cash"),
            txn_on("Assets"),
            txn_on("Assets:Cash"),
        ];
        let (_, errs) = validate_leaf_only(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Non-leaf account 'Assets'"));
    }

    #[test]
    fn leaf_only_passes() {
        let entries = vec![
            open("Assets:Cash"),
            open("Income:Salary"),
            txn_on("Assets:Cash"),
            txn_on("Income:Salary"),
        ];
        let (_, errs) = validate_leaf_only(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }

    #[test]
    fn parent_with_only_balance_passes() {
        let entries = vec![
            open("Assets"),
            open("Assets:Cash"),
            Directive::Balance(Balance {
                meta: new_metadata("<t>", 3, None),
                date: ymd(2024, 1, 3),
                account: "Assets".into(),
                amount: Amount::new(d("0"), "USD"),
                tolerance: None,
                diff_amount: None,
            }),
            txn_on("Assets:Cash"),
        ];
        let (_, errs) = validate_leaf_only(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
