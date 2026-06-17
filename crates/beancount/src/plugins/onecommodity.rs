//! Port of `beancount/plugins/onecommodity.py`.

use crate::core::data::{Directive, Meta, MetaValue, PostingCost};
use crate::parser::options::OptionsMap;
use regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};



pub fn validate_one_commodity(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
    config: Option<&str>,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let accounts_re: Option<Regex> = config.map(|c| Regex::new(c).expect("invalid regex"));

    let mut units_map: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut cost_map: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut units_source_map: HashMap<String, Meta> = HashMap::new();
    let mut cost_source_map: HashMap<String, Meta> = HashMap::new();
    let mut skip_accounts: HashSet<String> = HashSet::new();
    let mut units_order: Vec<String> = Vec::new();
    let mut cost_order: Vec<String> = Vec::new();

    for entry in &entries {
        if let Directive::Open(o) = entry {
            let allows = match o.meta.get("onecommodity") {
                Some(MetaValue::Bool(b)) => *b,
                _ => true,
            };
            let in_subset = accounts_re
                .as_ref()
                .map(|re| re.is_match(&o.account))
                .unwrap_or(true);
            let multi_decl = o
                .currencies
                .as_ref()
                .map(|c| c.len() > 1)
                .unwrap_or(false);
            if !allows || !in_subset || multi_decl {
                skip_accounts.insert(o.account.clone());
            }
        }
    }

    for entry in &entries {
        match entry {
            Directive::Transaction(t) => {
                for p in &t.postings {
                    if skip_accounts.contains(&p.account) {
                        continue;
                    }
                    if let Some(units) = &p.units {
                        let is_new = !units_map.contains_key(&p.account);
                        let set = units_map.entry(p.account.clone()).or_default();
                        if is_new {
                            units_order.push(p.account.clone());
                        }
                        set.insert(units.currency.clone());
                        if set.len() > 1 {
                            units_source_map.insert(p.account.clone(), t.meta.clone());
                        }
                    }
                    if let Some(cost) = &p.cost {
                        let cost_ccy = match cost {
                            PostingCost::Cost(c) => Some(c.currency.clone()),
                            PostingCost::Spec(s) => match &s.currency {
                                crate::core::position::CurrencyOpt::Set(c) => Some(c.clone()),
                                _ => None,
                            },
                        };
                        if let Some(ccy) = cost_ccy {
                            let is_new = !cost_map.contains_key(&p.account);
                            let set = cost_map.entry(p.account.clone()).or_default();
                            if is_new {
                                cost_order.push(p.account.clone());
                            }
                            set.insert(ccy);
                            if set.len() > 1 {
                                cost_source_map.insert(p.account.clone(), t.meta.clone());
                            }
                        }
                    }
                }
            }
            Directive::Balance(b) => {
                if skip_accounts.contains(&b.account) {
                    continue;
                }
                let is_new = !units_map.contains_key(&b.account);
                let set = units_map.entry(b.account.clone()).or_default();
                if is_new {
                    units_order.push(b.account.clone());
                }
                set.insert(b.amount.currency.clone());
                if set.len() > 1 {
                    units_source_map.insert(b.account.clone(), b.meta.clone());
                }
            }
            Directive::Open(o) => {
                if let Some(ccys) = &o.currencies {
                    if ccys.len() > 1 {
                        skip_accounts.insert(o.account.clone());
                    }
                }
            }
            _ => {}
        }
    }

    let mut errors = Vec::new();
    for account in &units_order {
        if skip_accounts.contains(account) {
            continue;
        }
        let set = match units_map.get(account) {
            Some(s) => s,
            None => continue,
        };
        if set.len() > 1 {
            let joined: Vec<String> = set.iter().cloned().collect();
            errors.push(super::PluginError {
                source: units_source_map.get(account).cloned().unwrap_or_default(),
                message: format!(
                    "More than one currency in account '{}': {}",
                    account,
                    joined.join(",")
                ),
                entry: None,
                kind: "beancount.plugins.onecommodity.OneCommodityError",
            });
        }
    }
    for account in &cost_order {
        if skip_accounts.contains(account) {
            continue;
        }
        let set = match cost_map.get(account) {
            Some(s) => s,
            None => continue,
        };
        if set.len() > 1 {
            let joined: Vec<String> = set.iter().cloned().collect();
            errors.push(super::PluginError {
                source: cost_source_map.get(account).cloned().unwrap_or_default(),
                message: format!(
                    "More than one cost currency in account '{}': {}",
                    account,
                    joined.join(",")
                ),
                entry: None,
                kind: "beancount.plugins.onecommodity.OneCommodityError",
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

    fn posting(account: &str, num: &str, ccy: &str) -> Posting {
        Posting {
            meta: None,
            account: account.into(),
            units: Some(Amount::new(d(num), ccy)),
            units_incomplete: None,
            cost: None,
            price: None,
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

    fn open(account: &str) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date: ymd(2024, 1, 1),
            account: account.into(),
            currencies: None,
            booking: None,
        })
    }

    #[test]
    fn two_currency_account_flagged() {
        let entries = vec![
            open("Assets:Cash"),
            txn(1, vec![posting("Assets:Cash", "1", "USD")]),
            txn(2, vec![posting("Assets:Cash", "1", "EUR")]),
        ];
        let (_, errs) = validate_one_commodity(entries, &OptionsMap::default(), None);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Assets:Cash"));
    }

    #[test]
    fn single_currency_account_passes() {
        let entries = vec![
            open("Assets:Cash"),
            txn(1, vec![posting("Assets:Cash", "1", "USD")]),
            txn(2, vec![posting("Assets:Cash", "2", "USD")]),
        ];
        let (_, errs) = validate_one_commodity(entries, &OptionsMap::default(), None);
        assert!(errs.is_empty());
    }

    #[test]
    fn regex_excludes_account() {
        let entries = vec![
            open("Liabilities:Card"),
            txn(1, vec![posting("Liabilities:Card", "1", "USD")]),
            txn(2, vec![posting("Liabilities:Card", "1", "EUR")]),
        ];
        let (_, errs) =
            validate_one_commodity(entries, &OptionsMap::default(), Some("^Assets:"));
        assert!(errs.is_empty());
    }
}
