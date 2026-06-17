//! Port of `beancount/plugins/close_tree.py`.

use crate::core::data::{new_metadata, Close, Directive};
use crate::parser::options::OptionsMap;
use std::collections::HashSet;

pub fn close_tree(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut new_entries: Vec<Directive> = Vec::new();
    let errors: Vec<super::PluginError> = Vec::new();

    let opens: HashSet<String> = entries
        .iter()
        .filter_map(|e| {
            if let Directive::Open(o) = e {
                Some(o.account.clone())
            } else {
                None
            }
        })
        .collect();
    let mut closes: HashSet<String> = entries
        .iter()
        .filter_map(|e| {
            if let Directive::Close(c) = e {
                Some(c.account.clone())
            } else {
                None
            }
        })
        .collect();

    for entry in entries {
        if let Directive::Close(close) = &entry {
            let prefix = format!("{}:", close.account);
            let subaccounts: Vec<String> = opens
                .iter()
                .filter(|a| a.starts_with(&prefix) && !closes.contains(*a))
                .cloned()
                .collect();
            let mut sorted_subs = subaccounts.clone();
            sorted_subs.sort();
            for subacc in sorted_subs {
                let meta = new_metadata("<beancount.plugins.close_tree>", 0, None);
                let close_entry = Close {
                    meta,
                    date: close.date,
                    account: subacc.clone(),
                };
                new_entries.push(Directive::Close(close_entry));
                closes.insert(subacc);
            }
            if opens.contains(&close.account) {
                new_entries.push(entry);
            }
        } else {
            new_entries.push(entry);
        }
    }

    (new_entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::Open;
    use chrono::NaiveDate;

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

    fn close_d(account: &str, date: NaiveDate) -> Directive {
        Directive::Close(Close {
            meta: new_metadata("<t>", 1, None),
            date,
            account: account.into(),
        })
    }

    #[test]
    fn closing_parent_closes_children() {
        let entries = vec![
            open("Assets:Brokerage:AAPL", ymd(2017, 11, 10)),
            open("Assets:Brokerage:ORNG", ymd(2017, 11, 10)),
            close_d("Assets:Brokerage", ymd(2018, 11, 10)),
        ];
        let (out, errs) = close_tree(entries, &OptionsMap::default());
        assert!(errs.is_empty());
        let closes: Vec<&Close> = out
            .iter()
            .filter_map(|e| if let Directive::Close(c) = e { Some(c) } else { None })
            .collect();
        let accts: std::collections::BTreeSet<&str> =
            closes.iter().map(|c| c.account.as_str()).collect();
        assert!(accts.contains("Assets:Brokerage:AAPL"));
        assert!(accts.contains("Assets:Brokerage:ORNG"));
        // Parent itself was never opened; no Close for it.
        assert!(!accts.contains("Assets:Brokerage"));
        for c in &closes {
            assert_eq!(c.date, ymd(2018, 11, 10));
        }
    }

    #[test]
    fn explicit_child_close_not_duplicated() {
        let entries = vec![
            open("Assets:Brokerage:AAPL", ymd(2017, 11, 10)),
            open("Assets:Brokerage:ORNG", ymd(2017, 11, 10)),
            close_d("Assets:Brokerage:AAPL", ymd(2018, 5, 1)),
            close_d("Assets:Brokerage", ymd(2018, 11, 10)),
        ];
        let (out, _) = close_tree(entries, &OptionsMap::default());
        let aapl_closes: Vec<&Close> = out
            .iter()
            .filter_map(|e| if let Directive::Close(c) = e { Some(c) } else { None })
            .filter(|c| c.account == "Assets:Brokerage:AAPL")
            .collect();
        assert_eq!(aapl_closes.len(), 1);
        assert_eq!(aapl_closes[0].date, ymd(2018, 5, 1));
        let orng_closes: Vec<&Close> = out
            .iter()
            .filter_map(|e| if let Directive::Close(c) = e { Some(c) } else { None })
            .filter(|c| c.account == "Assets:Brokerage:ORNG")
            .collect();
        assert_eq!(orng_closes.len(), 1);
        assert_eq!(orng_closes[0].date, ymd(2018, 11, 10));
    }

    #[test]
    fn unrelated_accounts_untouched() {
        let entries = vec![
            open("Assets:Brokerage:AAPL", ymd(2017, 11, 10)),
            open("Liabilities:CreditCard", ymd(2017, 11, 10)),
            close_d("Assets:Brokerage", ymd(2018, 11, 10)),
        ];
        let (out, _) = close_tree(entries, &OptionsMap::default());
        let closes: Vec<&Close> = out
            .iter()
            .filter_map(|e| if let Directive::Close(c) = e { Some(c) } else { None })
            .collect();
        let accts: std::collections::BTreeSet<&str> =
            closes.iter().map(|c| c.account.as_str()).collect();
        assert_eq!(accts.len(), 1);
        assert!(accts.contains("Assets:Brokerage:AAPL"));
    }

    #[test]
    fn closing_opened_parent_keeps_original() {
        let entries = vec![
            open("Assets:Brokerage", ymd(2017, 11, 10)),
            open("Assets:Brokerage:AAPL", ymd(2017, 11, 10)),
            close_d("Assets:Brokerage", ymd(2018, 11, 10)),
        ];
        let (out, _) = close_tree(entries, &OptionsMap::default());
        let closes: Vec<&Close> = out
            .iter()
            .filter_map(|e| if let Directive::Close(c) = e { Some(c) } else { None })
            .collect();
        let accts: std::collections::BTreeSet<&str> =
            closes.iter().map(|c| c.account.as_str()).collect();
        assert!(accts.contains("Assets:Brokerage:AAPL"));
        assert!(accts.contains("Assets:Brokerage"));
    }
}
