//! Port of `beancount/plugins/check_drained.py`.

use crate::core::account_types::{is_balance_sheet_account, AccountTypes};
use crate::core::amount::Amount;
use crate::core::data::{Balance, Directive};
use crate::core::number::ZERO;
use crate::parser::options::OptionsMap;
use chrono::{Duration, NaiveDate};
use std::collections::{BTreeSet, HashMap};

pub fn check_drained(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let acctypes = AccountTypes::default();
    let is_covered = |account: &str| is_balance_sheet_account(account, &acctypes);

    let mut new_entries: Vec<Directive> = Vec::new();
    let mut currencies: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut balances: HashMap<String, BTreeSet<(NaiveDate, String)>> = HashMap::new();

    for entry in entries {
        match &entry {
            Directive::Transaction(txn) => {
                for posting in &txn.postings {
                    if is_covered(&posting.account) {
                        if let Some(units) = &posting.units {
                            currencies
                                .entry(posting.account.clone())
                                .or_default()
                                .insert(units.currency.clone());
                        }
                    }
                }
            }
            Directive::Open(open) => {
                if is_covered(&open.account) {
                    if let Some(currencies_list) = &open.currencies {
                        for currency in currencies_list {
                            currencies
                                .entry(open.account.clone())
                                .or_default()
                                .insert(currency.clone());
                        }
                    }
                }
            }
            Directive::Balance(bal) => {
                if is_covered(&bal.account) {
                    balances
                        .entry(bal.account.clone())
                        .or_default()
                        .insert((bal.date, bal.amount.currency.clone()));
                }
            }
            _ => {}
        }

        if let Directive::Close(close) = &entry {
            if is_covered(&close.account) {
                if let Some(currs) = currencies.get(&close.account) {
                    let bal_set = balances.get(&close.account);
                    for currency in currs {
                        let key = (close.date, currency.clone());
                        if let Some(bs) = bal_set {
                            if bs.contains(&key) {
                                continue;
                            }
                        }
                        let balance_entry = Balance {
                            meta: close.meta.clone(),
                            date: close.date + Duration::days(1),
                            account: close.account.clone(),
                            amount: Amount::new(ZERO, currency),
                            tolerance: None,
                            diff_amount: None,
                        };
                        new_entries.push(Directive::Balance(balance_entry));
                    }
                }
            }
        }

        new_entries.push(entry);
    }

    (new_entries, vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{empty_set, new_metadata, Close, Open, Posting, Transaction};
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn open(account: &str, date: NaiveDate, currs: Vec<&str>) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date,
            account: account.into(),
            currencies: Some(currs.into_iter().map(String::from).collect()),
            booking: None,
        })
    }

    fn close(account: &str, date: NaiveDate) -> Directive {
        Directive::Close(Close {
            meta: new_metadata("<t>", 1, None),
            date,
            account: account.into(),
        })
    }

    fn txn(date: NaiveDate, account: &str, currency: &str) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", 1, None),
            date,
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![Posting {
                meta: None,
                account: account.into(),
                units: Some(Amount::new(d("100"), currency)),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        })
    }

    #[test]
    fn close_inserts_zero_balance_for_each_currency() {
        let entries = vec![
            open("Assets:Project:Cash", ymd(2018, 2, 1), vec!["USD", "CAD"]),
            close("Assets:Project:Cash", ymd(2020, 2, 1)),
        ];
        let (out, errs) = check_drained(entries, &OptionsMap::default());
        assert!(errs.is_empty());
        let balances: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .collect();
        assert_eq!(balances.len(), 2);
        for b in &balances {
            assert_eq!(b.date, ymd(2020, 2, 2));
            assert_eq!(b.amount.number, ZERO);
            assert_eq!(b.account, "Assets:Project:Cash");
        }
        let currs: BTreeSet<&str> =
            balances.iter().map(|b| b.amount.currency.as_str()).collect();
        assert!(currs.contains("USD"));
        assert!(currs.contains("CAD"));
    }

    #[test]
    fn explicit_balance_at_close_skips_synthesis() {
        let close_date = ymd(2020, 2, 1);
        let explicit_balance = Directive::Balance(Balance {
            meta: new_metadata("<t>", 1, None),
            date: close_date,
            account: "Assets:Project:Cash".into(),
            amount: Amount::new(ZERO, "USD"),
            tolerance: None,
            diff_amount: None,
        });
        let entries = vec![
            open("Assets:Project:Cash", ymd(2018, 2, 1), vec!["USD", "CAD"]),
            explicit_balance,
            close("Assets:Project:Cash", close_date),
        ];
        let (out, _) = check_drained(entries, &OptionsMap::default());
        let inserted: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .filter(|b| b.date == ymd(2020, 2, 2))
            .collect();
        assert_eq!(inserted.len(), 1);
        assert_eq!(inserted[0].amount.currency, "CAD");
    }

    #[test]
    fn income_account_close_is_skipped() {
        let entries = vec![
            open("Income:Salary", ymd(2018, 2, 1), vec!["USD"]),
            txn(ymd(2019, 1, 1), "Income:Salary", "USD"),
            close("Income:Salary", ymd(2020, 2, 1)),
        ];
        let (out, _) = check_drained(entries, &OptionsMap::default());
        let balances: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .collect();
        assert!(balances.is_empty());
    }

    #[test]
    fn currencies_from_postings_also_drained() {
        let entries = vec![
            txn(ymd(2019, 1, 1), "Assets:Cash", "USD"),
            txn(ymd(2019, 2, 1), "Assets:Cash", "EUR"),
            close("Assets:Cash", ymd(2020, 2, 1)),
        ];
        let (out, _) = check_drained(entries, &OptionsMap::default());
        let balances: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .collect();
        assert_eq!(balances.len(), 2);
        let currs: BTreeSet<&str> =
            balances.iter().map(|b| b.amount.currency.as_str()).collect();
        assert!(currs.contains("USD"));
        assert!(currs.contains("EUR"));
    }
}
