//! Port of `beancount/plugins/commodity_attr.py`.

use crate::core::data::{Directive, MetaValue};
use crate::parser::options::OptionsMap;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::collections::{BTreeSet, HashMap};

/// Parse the config string as a Python dict `{attr: list-or-None}`. Returns the
/// validmap on success, or `None` for a malformed / non-dict config.
fn parse_config(
    config_str: &str,
) -> Option<HashMap<String, Option<BTreeSet<String>>>> {
    Python::attach(|py| -> Option<HashMap<String, Option<BTreeSet<String>>>> {
        let globals = PyDict::new(py);
        let code = std::ffi::CString::new(config_str).ok()?;
        let result = py.eval(code.as_c_str(), Some(&globals), None).ok()?;
        let dict: &Bound<'_, PyDict> = result.cast().ok()?;
        let mut validmap: HashMap<String, Option<BTreeSet<String>>> = HashMap::new();
        for (k, v) in dict.iter() {
            let ks: String = k.extract().ok()?;
            if v.is_none() {
                validmap.insert(ks, None);
            } else {
                let mut set = BTreeSet::new();
                for item in v.try_iter().ok()? {
                    let item = item.ok()?;
                    let s: String = item.extract().ok()?;
                    set.insert(s);
                }
                validmap.insert(ks, Some(set));
            }
        }
        Some(validmap)
    })
}

fn meta_value_string(v: &MetaValue) -> Option<String> {
    match v {
        MetaValue::Str(s) => Some(s.clone()),
        MetaValue::Account(s) => Some(s.clone()),
        MetaValue::Currency(s) => Some(s.clone()),
        MetaValue::Tag(s) => Some(s.clone()),
        _ => None,
    }
}

pub fn validate_commodity_attr(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
    config_str: &str,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut errors = Vec::new();
    let validmap = match parse_config(config_str) {
        Some(v) => v,
        None => {
            errors.push(super::PluginError {
                source: crate::core::data::new_metadata("<commodity_attr>", 0, None),
                message: "Invalid configuration for commodity_attr plugin; skipping.".into(),
                entry: None,
                kind: "beancount.plugins.commodity_attr.ConfigError",
            });
            return (entries, errors);
        }
    };

    for entry in &entries {
        let commodity = match entry {
            Directive::Commodity(c) => c,
            _ => continue,
        };
        for (attr, values) in &validmap {
            let value = commodity.meta.get(attr);
            let value_str = value.and_then(meta_value_string);
            match value_str {
                None => {
                    errors.push(super::PluginError {
                        source: commodity.meta.clone(),
                        message: format!(
                            "Missing attribute '{}' for Commodity directive {}",
                            attr, commodity.currency
                        ),
                        entry: Some(entry.clone()),
                        kind: "beancount.plugins.commodity_attr.CommodityError",
                    });
                }
                Some(v) => {
                    if let Some(set) = values {
                        if !set.is_empty() && !set.contains(&v) {
                            let opts: Vec<String> = set.iter().cloned().collect();
                            errors.push(super::PluginError {
                                source: commodity.meta.clone(),
                                message: format!(
                                    "Invalid value '{}' for attribute {}, Commodity directive {}; valid options: {}",
                                    v,
                                    attr,
                                    commodity.currency,
                                    opts.join(", ")
                                ),
                                entry: Some(entry.clone()),
                                kind: "beancount.plugins.commodity_attr.CommodityError",
                            });
                        }
                    }
                }
            }
        }
    }
    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{new_metadata, Commodity, Meta};
    use chrono::NaiveDate;

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn commodity_with(currency: &str, kvs: &[(&str, MetaValue)]) -> Directive {
        let mut kv = Meta::new();
        for (k, v) in kvs {
            kv.insert((*k).into(), v.clone());
        }
        Directive::Commodity(Commodity {
            meta: new_metadata("<t>", 1, Some(&kv)),
            date: ymd(2024, 1, 1),
            currency: currency.into(),
        })
    }

    #[test]
    fn missing_attribute_flagged() {
        pyo3::Python::initialize();
        let entries = vec![commodity_with("USD", &[])];
        let (_, errs) = validate_commodity_attr(
            entries,
            &OptionsMap::default(),
            "{'sector': ['Tech']}",
        );
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Missing attribute 'sector'"));
    }

    #[test]
    fn valid_value_passes() {
        pyo3::Python::initialize();
        let entries = vec![commodity_with(
            "AAPL",
            &[("sector", MetaValue::Str("Technology".into()))],
        )];
        let (_, errs) = validate_commodity_attr(
            entries,
            &OptionsMap::default(),
            "{'sector': ['Technology', 'Energy']}",
        );
        assert!(errs.is_empty());
    }

    #[test]
    fn invalid_value_flagged() {
        pyo3::Python::initialize();
        let entries = vec![commodity_with(
            "AAPL",
            &[("sector", MetaValue::Str("Bogus".into()))],
        )];
        let (_, errs) = validate_commodity_attr(
            entries,
            &OptionsMap::default(),
            "{'sector': ['Technology', 'Energy']}",
        );
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Invalid value 'Bogus'"));
    }

    #[test]
    fn none_values_only_check_presence() {
        pyo3::Python::initialize();
        let entries = vec![commodity_with(
            "AAPL",
            &[("name", MetaValue::Str("Apple Inc".into()))],
        )];
        let (_, errs) =
            validate_commodity_attr(entries, &OptionsMap::default(), "{'name': None}");
        assert!(errs.is_empty());
    }
}
