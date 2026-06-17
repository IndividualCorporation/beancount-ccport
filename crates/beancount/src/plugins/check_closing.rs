//! Port of `beancount/plugins/check_closing.py`.

use crate::core::amount::Amount;
use crate::core::data::{new_metadata, Balance, Directive, MetaValue};
use crate::core::number::ZERO;
use crate::parser::options::OptionsMap;
use chrono::Duration;

pub fn check_closing(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut new_entries: Vec<Directive> = Vec::new();
    for entry in entries {
        if let Directive::Transaction(mut txn) = entry {
            for posting in txn.postings.iter_mut() {
                let is_closing = match &posting.meta {
                    Some(m) => matches!(m.get("closing"), Some(MetaValue::Bool(true))),
                    None => false,
                };
                if is_closing {
                    if let Some(meta) = posting.meta.as_mut() {
                        meta.shift_remove("closing");
                    }
                    let units_currency = match &posting.units {
                        Some(u) => u.currency.clone(),
                        None => continue,
                    };
                    let date = txn.date + Duration::days(1);
                    let balance = Balance {
                        meta: new_metadata("<check_closing>", 0, None),
                        date,
                        account: posting.account.clone(),
                        amount: Amount::new(ZERO, &units_currency),
                        tolerance: None,
                        diff_amount: None,
                    };
                    new_entries.push(Directive::Balance(balance));
                }
            }
            new_entries.push(Directive::Transaction(txn));
        } else {
            new_entries.push(entry);
        }
    }
    (new_entries, vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{empty_set, Meta, Posting, PostingCost, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn meta_with(k: &str, v: MetaValue) -> Meta {
        let mut m = Meta::new();
        m.insert(k.into(), v);
        m
    }

    fn closing_posting(account: &str, units_currency: &str, closing: Option<bool>) -> Posting {
        let cost = crate::core::position::Cost {
            number: d("2.70"),
            currency: "USD".into(),
            date: ymd(2018, 2, 16),
            label: None,
        };
        Posting {
            meta: closing.map(|b| meta_with("closing", MetaValue::Bool(b))),
            account: account.into(),
            units: Some(Amount::new(d("-1400"), units_currency)),
            units_incomplete: None,
            cost: Some(PostingCost::Cost(cost)),
            price: Some(Amount::new(d("5.31"), "USD")),
            price_incomplete: None,
            flag: None,
        }
    }

    fn txn_with(postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", 1, None),
            date: ymd(2018, 2, 16),
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings,
        })
    }

    #[test]
    fn closing_true_inserts_zero_balance() {
        let entry = txn_with(vec![closing_posting(
            "Assets:US:Brokerage:Main:Options",
            "QQQ180216C160",
            Some(true),
        )]);
        let (out, errs) = check_closing(vec![entry], &OptionsMap::default());
        assert!(errs.is_empty());
        let balances: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .collect();
        assert_eq!(balances.len(), 1);
        assert_eq!(balances[0].date, ymd(2018, 2, 17));
        assert_eq!(balances[0].account, "Assets:US:Brokerage:Main:Options");
        assert_eq!(balances[0].amount.number, ZERO);
        assert_eq!(balances[0].amount.currency, "QQQ180216C160");
        // closing meta stripped on the posting in the transaction.
        if let Directive::Transaction(t) = &out[1] {
            let p = &t.postings[0];
            assert!(p.meta.as_ref().map(|m| !m.contains_key("closing")).unwrap_or(true));
        } else {
            panic!("expected transaction second");
        }
    }

    #[test]
    fn closing_false_does_not_insert_balance() {
        let entry = txn_with(vec![closing_posting(
            "Assets:US:Brokerage:Main:Options",
            "QQQ180216C160",
            Some(false),
        )]);
        let (out, _) = check_closing(vec![entry], &OptionsMap::default());
        let balances: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .collect();
        assert!(balances.is_empty());
    }

    #[test]
    fn missing_meta_does_not_insert_balance() {
        let entry = txn_with(vec![closing_posting(
            "Assets:US:Brokerage:Main:Options",
            "QQQ180216C160",
            None,
        )]);
        let (out, _) = check_closing(vec![entry], &OptionsMap::default());
        let balances: Vec<&Balance> = out
            .iter()
            .filter_map(|e| if let Directive::Balance(b) = e { Some(b) } else { None })
            .collect();
        assert!(balances.is_empty());
    }
}
