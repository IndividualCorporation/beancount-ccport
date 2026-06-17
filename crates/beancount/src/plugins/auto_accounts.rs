//! Port of `beancount/plugins/auto_accounts.py`.

use crate::core::data::{entry_sortkey, new_metadata, Directive, Open};
use crate::core::getters::get_accounts_use_map;
use crate::parser::options::OptionsMap;
use std::collections::HashSet;

pub fn auto_insert_open(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let opened: HashSet<String> = entries
        .iter()
        .filter_map(|e| {
            if let Directive::Open(o) = e {
                Some(o.account.clone())
            } else {
                None
            }
        })
        .collect();
    let (accounts_first, _) = get_accounts_use_map(&entries);
    let mut pairs: Vec<(String, chrono::NaiveDate)> = accounts_first.into_iter().collect();
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    let mut new_entries: Vec<Directive> = Vec::new();
    for (index, (account, date_first_used)) in pairs.into_iter().enumerate() {
        if !opened.contains(&account) {
            let meta = new_metadata("<auto_accounts>", index as i32, None);
            new_entries.push(Directive::Open(Open {
                meta,
                date: date_first_used,
                account,
                currencies: None,
                booking: None,
            }));
        }
    }
    if !new_entries.is_empty() {
        new_entries.extend(entries);
        new_entries.sort_by_key(entry_sortkey);
        (new_entries, vec![])
    } else {
        (entries, vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, Posting, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn txn(date: NaiveDate, accounts: &[&str]) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", 1, None),
            date,
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: accounts
                .iter()
                .map(|a| Posting {
                    meta: None,
                    account: (*a).into(),
                    units: Some(Amount::new(d("1"), "USD")),
                    units_incomplete: None,
                    cost: None,
                    price: None,
                    price_incomplete: None,
                    flag: None,
                })
                .collect(),
        })
    }

    #[test]
    fn inserts_open_for_unopened_accounts() {
        let entries = vec![txn(ymd(2024, 1, 1), &["Assets:Cash", "Expenses:Food"])];
        let (out, errs) = auto_insert_open(entries, &OptionsMap::default());
        assert!(errs.is_empty());
        let opens: Vec<&Open> = out
            .iter()
            .filter_map(|e| if let Directive::Open(o) = e { Some(o) } else { None })
            .collect();
        assert_eq!(opens.len(), 2);
        let names: Vec<&str> = opens.iter().map(|o| o.account.as_str()).collect();
        assert!(names.contains(&"Assets:Cash"));
        assert!(names.contains(&"Expenses:Food"));
    }

    #[test]
    fn keeps_existing_open_skips_new() {
        let date = ymd(2024, 1, 1);
        let existing_open = Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date,
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        let entries = vec![existing_open, txn(date, &["Assets:Cash", "Expenses:Food"])];
        let (out, _) = auto_insert_open(entries, &OptionsMap::default());
        let cash_opens: Vec<&Open> = out
            .iter()
            .filter_map(|e| if let Directive::Open(o) = e { Some(o) } else { None })
            .filter(|o| o.account == "Assets:Cash")
            .collect();
        assert_eq!(cash_opens.len(), 1);
        let food_opens: Vec<&Open> = out
            .iter()
            .filter_map(|e| if let Directive::Open(o) = e { Some(o) } else { None })
            .filter(|o| o.account == "Expenses:Food")
            .collect();
        assert_eq!(food_opens.len(), 1);
    }

    #[test]
    fn open_dates_match_first_use_and_sorted() {
        let entries = vec![
            txn(ymd(2024, 3, 1), &["Assets:Late"]),
            txn(ymd(2024, 1, 1), &["Assets:Cash"]),
        ];
        let (out, _) = auto_insert_open(entries, &OptionsMap::default());
        for e in &out {
            if let Directive::Open(o) = e {
                if o.account == "Assets:Cash" {
                    assert_eq!(o.date, ymd(2024, 1, 1));
                } else if o.account == "Assets:Late" {
                    assert_eq!(o.date, ymd(2024, 3, 1));
                }
            }
        }
        let dates: Vec<NaiveDate> = out.iter().map(|e| e.date()).collect();
        let mut sorted = dates.clone();
        sorted.sort();
        assert_eq!(dates, sorted);
    }

    #[test]
    fn no_insertions_when_all_opened() {
        let date = ymd(2024, 1, 1);
        let open = Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date,
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        let entries = vec![open.clone(), txn(date, &["Assets:Cash"])];
        let (out, _) = auto_insert_open(entries.clone(), &OptionsMap::default());
        assert_eq!(out.len(), entries.len());
    }
}
