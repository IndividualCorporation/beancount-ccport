//! Port of `beancount/plugins/implicit_prices.py`.

use crate::core::amount::Amount;
use crate::core::data::{new_metadata, Directive, MetaValue, Price};
use crate::core::inventory::{Inventory, MatchResult};
use crate::core::position::Position;
use crate::parser::options::OptionsMap;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::HashMap;

pub const METADATA_FIELD: &str = "__implicit_prices__";

pub fn add_implicit_prices(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut new_entries: Vec<Directive> = Vec::new();
    let errors: Vec<super::PluginError> = Vec::new();

    let mut new_price_entry_map: HashMap<(NaiveDate, String, Decimal, String), ()> =
        HashMap::new();

    let mut balances: HashMap<String, Inventory> = HashMap::new();

    for entry in entries {
        new_entries.push(entry.clone());
        if let Directive::Transaction(txn) = &entry {
            for posting in &txn.postings {
                let units = match &posting.units {
                    Some(u) => u.clone(),
                    None => continue,
                };
                let cost_opt: Option<crate::core::position::Cost> = match &posting.cost {
                    Some(crate::core::data::PostingCost::Cost(c)) => Some(c.clone()),
                    _ => None,
                };

                let inv = balances.entry(posting.account.clone()).or_default();
                let pos = Position {
                    units: units.clone(),
                    cost: cost_opt.clone(),
                };
                let (_, booking) = inv.add_position(&pos);

                let price_entry: Option<Price> = if let Some(price) = &posting.price {
                    let filename = match txn.meta.get("filename") {
                        Some(MetaValue::Str(s)) => s.clone(),
                        _ => String::new(),
                    };
                    let lineno = match txn.meta.get("lineno") {
                        Some(MetaValue::Int(n)) => *n as i32,
                        _ => 0,
                    };
                    let mut meta = new_metadata(&filename, lineno, None);
                    meta.insert(
                        METADATA_FIELD.into(),
                        MetaValue::Str("from_price".into()),
                    );
                    Some(Price {
                        meta,
                        date: txn.date,
                        currency: units.currency.clone(),
                        amount: price.clone(),
                    })
                } else if let Some(cost) = &cost_opt {
                    if booking != MatchResult::Reduced {
                        let filename = match txn.meta.get("filename") {
                            Some(MetaValue::Str(s)) => s.clone(),
                            _ => String::new(),
                        };
                        let lineno = match txn.meta.get("lineno") {
                            Some(MetaValue::Int(n)) => *n as i32,
                            _ => 0,
                        };
                        let mut meta = new_metadata(&filename, lineno, None);
                        meta.insert(
                            METADATA_FIELD.into(),
                            MetaValue::Str("from_cost".into()),
                        );
                        Some(Price {
                            meta,
                            date: txn.date,
                            currency: units.currency.clone(),
                            amount: Amount::new(cost.number, &cost.currency),
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some(price_entry) = price_entry {
                    let key = (
                        price_entry.date,
                        price_entry.currency.clone(),
                        price_entry.amount.number,
                        price_entry.amount.currency.clone(),
                    );
                    if let std::collections::hash_map::Entry::Vacant(e) =
                        new_price_entry_map.entry(key)
                    {
                        e.insert(());
                        new_entries.push(Directive::Price(price_entry));
                    }
                }
            }
        }
    }
    (new_entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{empty_set, Posting, PostingCost, Transaction};
    use chrono::NaiveDate;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn make_txn(date: NaiveDate, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", 1, None),
            date,
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings,
        })
    }

    #[test]
    fn explicit_price_synthesizes_price_directive() {
        let date = ymd(2024, 1, 1);
        let txn = make_txn(
            date,
            vec![Posting {
                meta: None,
                account: "Assets:USD".into(),
                units: Some(Amount::new(d("100"), "USD")),
                units_incomplete: None,
                cost: None,
                price: Some(Amount::new(d("1.10"), "CAD")),
                price_incomplete: None,
                flag: None,
            }],
        );
        let (out, errs) = add_implicit_prices(vec![txn], &OptionsMap::default());
        assert!(errs.is_empty());
        let prices: Vec<&Price> = out
            .iter()
            .filter_map(|e| if let Directive::Price(p) = e { Some(p) } else { None })
            .collect();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].currency, "USD");
        assert_eq!(prices[0].amount.number, d("1.10"));
        assert_eq!(prices[0].amount.currency, "CAD");
        assert!(matches!(
            prices[0].meta.get(METADATA_FIELD),
            Some(MetaValue::Str(s)) if s == "from_price"
        ));
    }

    #[test]
    fn augmenting_cost_synthesizes_price_directive() {
        let date = ymd(2024, 1, 1);
        let cost = crate::core::position::Cost {
            number: d("564.20"),
            currency: "USD".into(),
            date,
            label: None,
        };
        let txn = make_txn(
            date,
            vec![Posting {
                meta: None,
                account: "Assets:Brokerage".into(),
                units: Some(Amount::new(d("100"), "HOOL")),
                units_incomplete: None,
                cost: Some(PostingCost::Cost(cost)),
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        );
        let (out, _) = add_implicit_prices(vec![txn], &OptionsMap::default());
        let prices: Vec<&Price> = out
            .iter()
            .filter_map(|e| if let Directive::Price(p) = e { Some(p) } else { None })
            .collect();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].currency, "HOOL");
        assert_eq!(prices[0].amount.number, d("564.20"));
        assert_eq!(prices[0].amount.currency, "USD");
        assert!(matches!(
            prices[0].meta.get(METADATA_FIELD),
            Some(MetaValue::Str(s)) if s == "from_cost"
        ));
    }

    #[test]
    fn reducing_cost_does_not_synthesize_price() {
        let date1 = ymd(2024, 1, 1);
        let date2 = ymd(2024, 2, 1);
        let cost = crate::core::position::Cost {
            number: d("564.20"),
            currency: "USD".into(),
            date: date1,
            label: None,
        };
        let buy = make_txn(
            date1,
            vec![Posting {
                meta: None,
                account: "Assets:Brokerage".into(),
                units: Some(Amount::new(d("100"), "HOOL")),
                units_incomplete: None,
                cost: Some(PostingCost::Cost(cost.clone())),
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        );
        let sell = make_txn(
            date2,
            vec![Posting {
                meta: None,
                account: "Assets:Brokerage".into(),
                units: Some(Amount::new(d("-50"), "HOOL")),
                units_incomplete: None,
                cost: Some(PostingCost::Cost(cost)),
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        );
        let (out, _) = add_implicit_prices(vec![buy, sell], &OptionsMap::default());
        let prices: Vec<&Price> = out
            .iter()
            .filter_map(|e| if let Directive::Price(p) = e { Some(p) } else { None })
            .collect();
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].date, date1);
    }

    #[test]
    fn deduplicates_by_date_currency_amount() {
        let date = ymd(2024, 1, 1);
        let mk = || {
            make_txn(
                date,
                vec![Posting {
                    meta: None,
                    account: "Assets:USD".into(),
                    units: Some(Amount::new(d("100"), "USD")),
                    units_incomplete: None,
                    cost: None,
                    price: Some(Amount::new(d("1.10"), "CAD")),
                    price_incomplete: None,
                    flag: None,
                }],
            )
        };
        let (out, _) = add_implicit_prices(vec![mk(), mk()], &OptionsMap::default());
        let prices: Vec<&Price> = out
            .iter()
            .filter_map(|e| if let Directive::Price(p) = e { Some(p) } else { None })
            .collect();
        assert_eq!(prices.len(), 1);
    }
}
