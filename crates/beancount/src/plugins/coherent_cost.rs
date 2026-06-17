//! Port of `beancount/plugins/coherent_cost.py`.

use crate::core::data::{filter_txns, Directive, Meta};
use crate::parser::options::OptionsMap;
use std::collections::HashMap;

pub fn validate_coherent_cost(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut with_cost: HashMap<String, Meta> = HashMap::new();
    let mut without_cost: HashMap<String, Meta> = HashMap::new();
    let mut with_cost_entry: HashMap<String, Directive> = HashMap::new();
    for t in filter_txns(&entries) {
        for p in &t.postings {
            if let Some(units) = &p.units {
                let target = if p.cost.is_none() {
                    &mut without_cost
                } else {
                    &mut with_cost
                };
                target
                    .entry(units.currency.clone())
                    .or_insert_with(|| t.meta.clone());
                if p.cost.is_some() {
                    with_cost_entry
                        .entry(units.currency.clone())
                        .or_insert_with(|| Directive::Transaction(t.clone()));
                }
            }
        }
    }
    let mut errors = Vec::new();
    let mut both: Vec<String> = with_cost
        .keys()
        .filter(|k| without_cost.contains_key(*k))
        .cloned()
        .collect();
    both.sort();
    for currency in both {
        errors.push(super::PluginError {
            source: without_cost.get(&currency).cloned().unwrap(),
            message: format!("Currency '{}' is used both with and without cost", currency),
            entry: with_cost_entry.get(&currency).cloned(),
            kind: "beancount.plugins.coherent_cost.CoherentCostError",
        });
    }
    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Posting, PostingCost, Transaction};
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn posting(account: &str, num: &str, ccy: &str, cost: Option<PostingCost>, price: Option<Amount>) -> Posting {
        Posting {
            meta: None,
            account: account.into(),
            units: Some(Amount::new(d(num), ccy)),
            units_incomplete: None,
            cost,
            price,
            price_incomplete: None,
            flag: None,
        }
    }

    fn txn(lineno: i32, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", lineno, None),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings,
        })
    }

    fn hool_cost() -> PostingCost {
        PostingCost::Cost(Cost {
            number: d("100"),
            currency: "USD".into(),
            date: ymd(2024, 1, 1),
            label: None,
        })
    }

    #[test]
    fn currency_used_with_and_without_cost_flagged() {
        let entries = vec![
            txn(1, vec![posting("Assets:Stock", "5", "HOOL", Some(hool_cost()), None)]),
            txn(2, vec![posting("Assets:Stock", "5", "HOOL", None, None)]),
        ];
        let (_, errs) = validate_coherent_cost(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("HOOL"));
    }

    #[test]
    fn cost_only_passes() {
        let entries = vec![
            txn(1, vec![posting("Assets:Stock", "5", "HOOL", Some(hool_cost()), None)]),
            txn(2, vec![posting("Assets:Cash", "100", "USD", None, None)]),
        ];
        let (_, errs) = validate_coherent_cost(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }

    #[test]
    fn price_only_without_cost_passes() {
        let entries = vec![txn(
            1,
            vec![posting(
                "Assets:Bank",
                "100",
                "USD",
                None,
                Some(Amount::new(d("1.2"), "CAD")),
            )],
        )];
        let (_, errs) = validate_coherent_cost(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
