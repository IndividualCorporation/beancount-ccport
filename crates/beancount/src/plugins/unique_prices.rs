//! Port of `beancount/plugins/unique_prices.py`.

use crate::core::data::{Directive, Price};
use crate::parser::options::OptionsMap;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::HashMap;

pub fn validate_unique_prices(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut prices: HashMap<(NaiveDate, String, String), Vec<Price>> = HashMap::new();
    let mut order: Vec<(NaiveDate, String, String)> = Vec::new();
    for entry in &entries {
        if let Directive::Price(p) = entry {
            let key = (p.date, p.currency.clone(), p.amount.currency.clone());
            if !prices.contains_key(&key) {
                order.push(key.clone());
            }
            prices.entry(key).or_default().push(p.clone());
        }
    }
    let mut errors = Vec::new();
    for key in order {
        let price_entries = &prices[&key];
        if price_entries.len() > 1 {
            let mut numbers: HashMap<Decimal, Price> = HashMap::new();
            let mut number_order: Vec<Decimal> = Vec::new();
            for pe in price_entries {
                if !numbers.contains_key(&pe.amount.number) {
                    number_order.push(pe.amount.number);
                }
                numbers.entry(pe.amount.number).or_insert_with(|| pe.clone());
            }
            if numbers.len() > 1 {
                let first_num = number_order[0];
                let error_entry = numbers.get(&first_num).cloned().unwrap();
                errors.push(super::PluginError {
                    source: error_entry.meta.clone(),
                    message: "Disagreeing price entries".to_string(),
                    entry: Some(Directive::Price(error_entry)),
                    kind: "beancount.plugins.unique_prices.UniquePricesError",
                });
            }
        }
    }
    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{new_metadata, Price};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn price(lineno: i32, base: &str, num: &str, quote: &str) -> Directive {
        Directive::Price(Price {
            meta: new_metadata("<t>", lineno, None),
            date: ymd(2024, 1, 1),
            currency: base.into(),
            amount: Amount::new(d(num), quote),
        })
    }

    #[test]
    fn disagreeing_prices_flag_error() {
        let entries = vec![
            price(1, "HOOL", "100.00", "USD"),
            price(2, "HOOL", "101.00", "USD"),
        ];
        let (_, errs) = validate_unique_prices(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Disagreeing"));
    }

    #[test]
    fn agreeing_duplicates_pass() {
        let entries = vec![
            price(1, "HOOL", "100.00", "USD"),
            price(2, "HOOL", "100.00", "USD"),
        ];
        let (_, errs) = validate_unique_prices(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }

    #[test]
    fn single_price_passes() {
        let entries = vec![price(1, "HOOL", "100.00", "USD")];
        let (_, errs) = validate_unique_prices(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
