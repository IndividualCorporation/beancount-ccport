//! Port of `beancount/plugins/check_commodity.py`.

use crate::core::amount::CURRENCY_RE;
use crate::core::data::{Commodity, Directive, MetaValue};
use crate::parser::options::OptionsMap;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};

const PRICE_CONTEXT: &str = "Price Directive Context";
const METADATA_CONTEXT: &str = "Metadata Value Context";

fn is_anonymous(s: &str) -> bool {
    s == PRICE_CONTEXT || s == METADATA_CONTEXT
}

fn meta_currencies(meta: &crate::core::data::Meta) -> Vec<String> {
    let mut out = Vec::new();
    for (key, value) in meta {
        if key == "filename" || key == "lineno" || key == "__automatic__" {
            continue;
        }
        if let MetaValue::Str(s) = value {
            if CURRENCY_RE.is_match(s) {
                out.push(s.clone());
            }
        }
    }
    out
}

pub fn get_commodity_map_ex(
    entries: &[Directive],
    metadata: bool,
) -> (BTreeSet<(String, String)>, HashMap<String, Commodity>) {
    let mut commodities_map: HashMap<String, Commodity> = HashMap::new();
    let mut occurrences: BTreeSet<(String, String)> = BTreeSet::new();

    for entry in entries {
        match entry {
            Directive::Commodity(c) => {
                commodities_map.insert(c.currency.clone(), c.clone());
            }
            Directive::Open(o) => {
                if let Some(currs) = &o.currencies {
                    for currency in currs {
                        occurrences.insert((o.account.clone(), currency.clone()));
                    }
                }
            }
            Directive::Transaction(t) => {
                for posting in &t.postings {
                    if let Some(units) = &posting.units {
                        occurrences
                            .insert((posting.account.clone(), units.currency.clone()));
                    }
                    if let Some(crate::core::data::PostingCost::Cost(c)) = &posting.cost {
                        occurrences.insert((posting.account.clone(), c.currency.clone()));
                    }
                    if let Some(price) = &posting.price {
                        occurrences
                            .insert((posting.account.clone(), price.currency.clone()));
                    }
                    if metadata {
                        if let Some(pm) = &posting.meta {
                            for cur in meta_currencies(pm) {
                                occurrences.insert((posting.account.clone(), cur));
                            }
                        }
                    }
                }
            }
            Directive::Balance(b) => {
                occurrences.insert((b.account.clone(), b.amount.currency.clone()));
            }
            Directive::Price(p) => {
                occurrences.insert((PRICE_CONTEXT.into(), p.currency.clone()));
                occurrences.insert((PRICE_CONTEXT.into(), p.amount.currency.clone()));
            }
            _ => {}
        }
        if metadata {
            for cur in meta_currencies(entry.meta()) {
                occurrences.insert((METADATA_CONTEXT.into(), cur));
            }
        }
    }

    (occurrences, commodities_map)
}

fn parse_config(config_str: &str) -> Result<HashMap<String, String>, ()> {
    Python::attach(|py| {
        let globals = PyDict::new(py);
        let code = std::ffi::CString::new(config_str).map_err(|_| ())?;
        let result = py
            .eval(code.as_c_str(), Some(&globals), None)
            .map_err(|_| ())?;
        let dict: &Bound<'_, PyDict> = result.cast().map_err(|_| ())?;
        let mut out = HashMap::new();
        for (k, v) in dict.iter() {
            let ks: String = k.extract().map_err(|_| ())?;
            let vs: String = v.extract().map_err(|_| ())?;
            out.insert(ks, vs);
        }
        Ok(out)
    })
}

pub fn validate_commodity_directives(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
    config_str: Option<&str>,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut errors = Vec::new();
    let config_obj = match config_str {
        Some(s) if !s.is_empty() => match parse_config(s) {
            Ok(m) => m,
            Err(()) => {
                errors.push(super::PluginError {
                    source: crate::core::data::new_metadata("<commodity_attr>", 0, None),
                    message: "Invalid configuration for check_commodity plugin; skipping."
                        .into(),
                    entry: None,
                    kind: "beancount.plugins.check_commodity.ConfigError",
                });
                return (entries, errors);
            }
        },
        _ => HashMap::new(),
    };

    let mut ignore_map: Vec<(Regex, Regex)> = Vec::new();
    for (key, value) in &config_obj {
        let kre = Regex::new(&format!("^(?:{})", key));
        let vre = Regex::new(&format!("^(?:{})", value));
        match (kre, vre) {
            (Ok(k), Ok(v)) => ignore_map.push((k, v)),
            _ => {
                let meta =
                    crate::core::data::new_metadata("<check_commodity>", 0, None);
                errors.push(super::PluginError {
                    source: meta,
                    message: format!("Invalid regexp: '{}' for {}", value, key),
                    entry: None,
                    kind: "beancount.plugins.check_commodity.CheckCommodityError",
                });
            }
        }
    }

    let (occurrences, commodity_map) = get_commodity_map_ex(&entries, false);

    let mut issued: HashSet<String> = HashSet::new();
    let mut ignored: HashSet<String> = HashSet::new();
    let mut anonymous: BTreeSet<(String, String)> = BTreeSet::new();

    for (context, currency) in &occurrences {
        if is_anonymous(context) {
            anonymous.insert((context.clone(), currency.clone()));
            continue;
        }
        if commodity_map.contains_key(currency) || issued.contains(currency) {
            continue;
        }
        let ignore = ignore_map
            .iter()
            .any(|(cre, vre)| cre.is_match(context) && vre.is_match(currency));
        if ignore {
            ignored.insert(currency.clone());
            continue;
        }
        let meta = crate::core::data::new_metadata("<check_commodity>", 0, None);
        errors.push(super::PluginError {
            source: meta,
            message: format!(
                "Missing Commodity directive for '{}' in '{}'",
                currency, context
            ),
            entry: None,
            kind: "beancount.plugins.check_commodity.CheckCommodityError",
        });
        issued.insert(currency.clone());
    }

    for (context, currency) in &anonymous {
        if commodity_map.contains_key(currency)
            || issued.contains(currency)
            || ignored.contains(currency)
        {
            continue;
        }
        let meta = crate::core::data::new_metadata("<check_commodity>", 0, None);
        errors.push(super::PluginError {
            source: meta,
            message: format!(
                "Missing Commodity directive for '{}' in '{}'",
                currency, context
            ),
            entry: None,
            kind: "beancount.plugins.check_commodity.CheckCommodityError",
        });
    }

    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Commodity, Open, Posting, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn open(account: &str, date: NaiveDate, currs: Option<Vec<&str>>) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date,
            account: account.into(),
            currencies: currs.map(|cs| cs.into_iter().map(String::from).collect()),
            booking: None,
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
                units: Some(Amount::new(d("1"), currency)),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
                flag: None,
            }],
        })
    }

    fn commodity(date: NaiveDate, currency: &str) -> Directive {
        Directive::Commodity(Commodity {
            meta: new_metadata("<t>", 1, None),
            date,
            currency: currency.into(),
        })
    }

    #[test]
    fn flags_undeclared_currency() {
        let entries = vec![
            open("Assets:Cash", ymd(2024, 1, 1), None),
            txn(ymd(2024, 1, 2), "Assets:Cash", "USD"),
        ];
        let (_, errs) = validate_commodity_directives(entries, &OptionsMap::default(), None);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("USD"));
    }

    #[test]
    fn declared_currency_passes() {
        let entries = vec![
            commodity(ymd(2024, 1, 1), "USD"),
            open("Assets:Cash", ymd(2024, 1, 1), None),
            txn(ymd(2024, 1, 2), "Assets:Cash", "USD"),
        ];
        let (_, errs) = validate_commodity_directives(entries, &OptionsMap::default(), None);
        assert!(errs.is_empty());
    }

    #[test]
    fn ignore_map_skips_matched_currency() {
        pyo3::Python::initialize();
        let entries = vec![
            open("Assets:Options", ymd(2024, 1, 1), None),
            txn(ymd(2024, 1, 2), "Assets:Options", "QQQ_X"),
        ];
        let (_, errs) = validate_commodity_directives(
            entries,
            &OptionsMap::default(),
            Some("{'Assets:Options': 'QQQ_.*'}"),
        );
        assert!(errs.is_empty(), "expected ignore: {:?}", errs);
    }

    #[test]
    fn invalid_config_yields_config_error() {
        pyo3::Python::initialize();
        let entries = vec![open("Assets:Cash", ymd(2024, 1, 1), None)];
        let (_, errs) = validate_commodity_directives(
            entries,
            &OptionsMap::default(),
            Some("12345"),
        );
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Invalid configuration"));
    }
}
