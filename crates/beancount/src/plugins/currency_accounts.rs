//! Port of `beancount/plugins/currency_accounts.py`.

use crate::core::account;
use crate::core::amount::Amount;
use crate::core::data::{
    new_metadata, Directive, MetaValue, Open, Posting, PostingCost, Transaction,
};
use crate::core::inventory::Inventory;
use crate::parser::options::OptionsMap;
use indexmap::IndexMap;
use std::collections::BTreeSet;

pub const META_PROCESSED: &str = "currency_accounts_processed";
pub const DEFAULT_BASE_ACCOUNT: &str = "Equity:CurrencyAccounts";

/// Port of `convert.get_cost`: returns the priced/cost amount for the posting.
fn get_cost(posting: &Posting) -> Option<Amount> {
    let units = posting.units.as_ref()?;
    match &posting.cost {
        Some(PostingCost::Cost(c)) => {
            Some(Amount::new(c.number * units.number, &c.currency))
        }
        _ => Some(units.clone()),
    }
}

/// Bucket the postings by the "weight currency" of each. Returns the per-bucket
/// posting indices into `entry.postings` and whether any posting had a price.
fn group_postings_by_weight_currency(
    entry: &Transaction,
) -> (IndexMap<String, Vec<usize>>, bool) {
    let mut curmap: IndexMap<String, Vec<usize>> = IndexMap::new();
    let mut has_price = false;
    for (idx, posting) in entry.postings.iter().enumerate() {
        let units = match &posting.units {
            Some(u) => u,
            None => continue,
        };
        let mut currency = units.currency.clone();
        if let Some(PostingCost::Cost(c)) = &posting.cost {
            currency = c.currency.clone();
            if let Some(price) = &posting.price {
                debug_assert_eq!(price.currency, c.currency);
            }
        }
        if posting.price.is_some() {
            has_price = true;
        }
        curmap.entry(currency).or_default().push(idx);
    }
    (curmap, has_price)
}

fn get_neutralizing_postings(
    entry: &Transaction,
    curmap: &IndexMap<String, Vec<usize>>,
    base_account: &str,
    new_accounts: &mut BTreeSet<String>,
) -> Vec<Posting> {
    let mut new_postings: Vec<Posting> = Vec::new();
    for (currency, indices) in curmap {
        let mut inv = Inventory::new();
        for idx in indices {
            let posting = &entry.postings[*idx];
            if let Some(amt) = get_cost(posting) {
                inv.add_amount(amt, None);
            }
        }
        if inv.is_empty() {
            for idx in indices {
                new_postings.push(entry.postings[*idx].clone());
            }
            continue;
        }
        for idx in indices {
            let mut p = entry.postings[*idx].clone();
            if p.price.is_some() {
                p.price = None;
            }
            new_postings.push(p);
        }
        let pos = inv.get_only_position().expect("non-empty inv");
        let amount = pos.units;
        let acc = account::join([base_account, currency.as_str()]);
        new_accounts.insert(acc.clone());
        new_postings.push(Posting {
            account: acc,
            units: Some(Amount::new(-amount.number, &amount.currency)),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        });
    }
    new_postings
}

pub fn insert_currency_trading_postings(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
    config: &str,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let trimmed = config.trim();
    let base_account = if account::is_valid(trimmed) {
        trimmed.to_string()
    } else {
        DEFAULT_BASE_ACCOUNT.to_string()
    };

    let mut new_entries: Vec<Directive> = Vec::new();
    let mut new_accounts: BTreeSet<String> = BTreeSet::new();

    for entry in entries.iter() {
        match entry {
            Directive::Transaction(t) => {
                let (curmap, has_price) = group_postings_by_weight_currency(t);
                if has_price && curmap.len() > 1 {
                    let new_postings = get_neutralizing_postings(
                        t,
                        &curmap,
                        &base_account,
                        &mut new_accounts,
                    );
                    let mut t2 = t.clone();
                    t2.postings = new_postings;
                    t2.meta
                        .insert(META_PROCESSED.into(), MetaValue::Bool(true));
                    new_entries.push(Directive::Transaction(t2));
                } else {
                    new_entries.push(entry.clone());
                }
            }
            _ => new_entries.push(entry.clone()),
        }
    }

    let earliest_date = if entries.is_empty() {
        return (new_entries, Vec::new());
    } else {
        entries[0].date()
    };

    let mut open_entries: Vec<Directive> = new_accounts
        .iter()
        .enumerate()
        .map(|(idx, acc)| {
            Directive::Open(Open {
                meta: new_metadata("<currency_accounts>", idx as i32, None),
                date: earliest_date,
                account: acc.clone(),
                currencies: None,
                booking: None,
            })
        })
        .collect();
    open_entries.extend(new_entries);
    (open_entries, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, Open, Posting, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn open(account: &str, date: NaiveDate) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date,
            account: account.into(),
            currencies: None,
            booking: None,
        })
    }

    fn posting(account: &str, n: &str, c: &str, price: Option<(&str, &str)>) -> Posting {
        Posting {
            meta: None,
            account: account.into(),
            units: Some(Amount::new(d(n), c)),
            units_incomplete: None,
            cost: None,
            price: price.map(|(pn, pc)| Amount::new(d(pn), pc)),
            price_incomplete: None,
            flag: None,
        }
    }

    #[test]
    fn multi_currency_with_price_gets_neutralizing_postings() {
        let entries = vec![
            open("Assets:Checking", ymd(2018, 1, 1)),
            open("Income:Salary", ymd(2018, 1, 1)),
            Directive::Transaction(Transaction {
                meta: new_metadata("<t>", 1, None),
                date: ymd(2018, 3, 2),
                flag: Some('*'),
                payee: None,
                narration: "".into(),
                tags: empty_set(),
                links: empty_set(),
                postings: vec![
                    posting("Assets:Checking", "1200.00", "CAD", None),
                    posting("Income:Salary", "-1000.00", "USD", Some(("1.2", "CAD"))),
                ],
            }),
        ];
        let (out, errs) =
            insert_currency_trading_postings(entries, &OptionsMap::default(), "");
        assert!(errs.is_empty());

        let txn = out
            .iter()
            .find_map(|e| if let Directive::Transaction(t) = e { Some(t) } else { None })
            .unwrap();
        assert_eq!(txn.meta.get(META_PROCESSED), Some(&MetaValue::Bool(true)));
        assert_eq!(txn.postings.len(), 4);
        assert!(txn.postings.iter().all(|p| p.price.is_none()));
        let trading_accounts: BTreeSet<&str> = txn
            .postings
            .iter()
            .map(|p| p.account.as_str())
            .filter(|a| a.starts_with(DEFAULT_BASE_ACCOUNT))
            .collect();
        assert_eq!(trading_accounts.len(), 2);
        assert!(trading_accounts.contains("Equity:CurrencyAccounts:CAD"));
        assert!(trading_accounts.contains("Equity:CurrencyAccounts:USD"));
    }

    #[test]
    fn single_currency_txn_untouched() {
        let entries = vec![
            open("Assets:Checking", ymd(2018, 1, 1)),
            open("Income:Salary", ymd(2018, 1, 1)),
            Directive::Transaction(Transaction {
                meta: new_metadata("<t>", 1, None),
                date: ymd(2018, 3, 1),
                flag: Some('*'),
                payee: None,
                narration: "".into(),
                tags: empty_set(),
                links: empty_set(),
                postings: vec![
                    posting("Assets:Checking", "100.00", "USD", None),
                    posting("Income:Salary", "-100.00", "USD", None),
                ],
            }),
        ];
        let (out, errs) =
            insert_currency_trading_postings(entries, &OptionsMap::default(), "");
        assert!(errs.is_empty());
        let txn = out
            .iter()
            .find_map(|e| if let Directive::Transaction(t) = e { Some(t) } else { None })
            .unwrap();
        assert!(!txn.meta.contains_key(META_PROCESSED));
        assert_eq!(txn.postings.len(), 2);
        let trading: Vec<_> = out
            .iter()
            .filter_map(|e| if let Directive::Open(o) = e { Some(o) } else { None })
            .filter(|o| o.account.starts_with(DEFAULT_BASE_ACCOUNT))
            .collect();
        assert!(trading.is_empty());
    }

    #[test]
    fn new_open_directives_sorted_at_head() {
        let entries = vec![
            open("Assets:Checking", ymd(2018, 1, 1)),
            open("Income:Salary", ymd(2018, 1, 1)),
            Directive::Transaction(Transaction {
                meta: new_metadata("<t>", 1, None),
                date: ymd(2018, 3, 2),
                flag: Some('*'),
                payee: None,
                narration: "".into(),
                tags: empty_set(),
                links: empty_set(),
                postings: vec![
                    posting("Assets:Checking", "1200.00", "CAD", None),
                    posting("Income:Salary", "-1000.00", "USD", Some(("1.2", "CAD"))),
                ],
            }),
        ];
        let (out, _) =
            insert_currency_trading_postings(entries, &OptionsMap::default(), "");
        // Find first two: should be the two new trading-account opens, sorted.
        let head_opens: Vec<&Open> = out
            .iter()
            .take(2)
            .filter_map(|e| if let Directive::Open(o) = e { Some(o) } else { None })
            .collect();
        assert_eq!(head_opens.len(), 2);
        assert_eq!(head_opens[0].account, "Equity:CurrencyAccounts:CAD");
        assert_eq!(head_opens[1].account, "Equity:CurrencyAccounts:USD");
        assert_eq!(head_opens[0].date, ymd(2018, 1, 1));
    }

    #[test]
    fn custom_base_account_used_when_valid() {
        let entries = vec![
            open("Assets:Checking", ymd(2018, 1, 1)),
            open("Income:Salary", ymd(2018, 1, 1)),
            Directive::Transaction(Transaction {
                meta: new_metadata("<t>", 1, None),
                date: ymd(2018, 3, 2),
                flag: Some('*'),
                payee: None,
                narration: "".into(),
                tags: empty_set(),
                links: empty_set(),
                postings: vec![
                    posting("Assets:Checking", "1200.00", "CAD", None),
                    posting("Income:Salary", "-1000.00", "USD", Some(("1.2", "CAD"))),
                ],
            }),
        ];
        let (out, _) = insert_currency_trading_postings(
            entries,
            &OptionsMap::default(),
            "Assets:TradingAccounts",
        );
        let opens: Vec<&Open> = out
            .iter()
            .filter_map(|e| if let Directive::Open(o) = e { Some(o) } else { None })
            .filter(|o| o.account.starts_with("Assets:TradingAccounts"))
            .collect();
        assert_eq!(opens.len(), 2);
    }
}
