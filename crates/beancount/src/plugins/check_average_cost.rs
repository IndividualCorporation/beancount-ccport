//! Port of `beancount/plugins/check_average_cost.py`.

use crate::core::booking_enum::Booking;
use crate::core::data::{Directive, PostingCost};
use crate::core::getters::get_account_open_close;
use crate::core::inventory::Inventory;
use crate::core::number::ZERO;
use crate::core::position::Position;
use crate::parser::options::OptionsMap;
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::str::FromStr;

/// Mirror of upstream's DEFAULT_TOLERANCE (0.01).
const DEFAULT_TOLERANCE: f64 = 0.01;

fn parse_tolerance(config_str: Option<&str>) -> Result<Decimal, ()> {
    let raw = match config_str {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => return Ok(Decimal::from_str(&DEFAULT_TOLERANCE.to_string()).unwrap()),
    };
    Decimal::from_str(&raw).map_err(|_| ())
}

pub fn validate_average_cost(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
    config_str: Option<&str>,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut errors = Vec::new();
    let tolerance = match parse_tolerance(config_str) {
        Ok(t) => t,
        Err(()) => {
            errors.push(super::PluginError {
                source: crate::core::data::new_metadata("<check_average_cost>", 0, None),
                message: "Invalid configuration for check_average_cost: must be a float"
                    .into(),
                entry: None,
                kind: "beancount.plugins.check_average_cost.ConfigError",
            });
            return (entries, errors);
        }
    };
    let one = Decimal::from(1);
    let min_tolerance = one - tolerance;
    let max_tolerance = one + tolerance;

    let ocmap = get_account_open_close(&entries);
    let mut balances: HashMap<(String, String, Option<String>), Inventory> = HashMap::new();

    for entry in &entries {
        let txn = match entry {
            Directive::Transaction(t) => t,
            _ => continue,
        };
        for posting in &txn.postings {
            let dopen = match ocmap.get(&posting.account) {
                Some((Some(o), _)) => o,
                _ => continue,
            };
            if dopen.booking != Some(Booking::None_) {
                continue;
            }
            let units = match &posting.units {
                Some(u) => u,
                None => continue,
            };
            let cost = match &posting.cost {
                Some(PostingCost::Cost(c)) => Some(c.clone()),
                _ => None,
            };
            let cost_currency = cost.as_ref().map(|c| c.currency.clone());
            let key = (
                posting.account.clone(),
                units.currency.clone(),
                cost_currency,
            );
            let balance = balances.entry(key).or_default();
            if units.number < ZERO {
                let averaged = balance.average();
                let average: Option<Position> = if averaged.is_empty() {
                    None
                } else {
                    Some(averaged.get_only_position().unwrap())
                };
                if let Some(avg) = average {
                    if let (Some(avg_cost), Some(post_cost)) = (avg.cost.as_ref(), &cost) {
                        let number = avg_cost.number;
                        let min_valid = number * min_tolerance;
                        let max_valid = number * max_tolerance;
                        if !(min_valid <= post_cost.number && post_cost.number <= max_valid) {
                            errors.push(super::PluginError {
                                source: txn.meta.clone(),
                                message: format!(
                                    "Cost basis on reducing posting is too far from the average cost ({} vs. {})",
                                    post_cost.number, avg_cost.number
                                ),
                                entry: Some(entry.clone()),
                                kind: "beancount.plugins.check_average_cost.MatchBasisError",
                            });
                        }
                    }
                }
            }
            balance.add_amount(units.clone(), cost);
        }
    }
    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{
        empty_set, new_metadata, Open, Posting, PostingCost, Transaction,
    };
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn open(account: &str, date: NaiveDate, booking: Option<Booking>) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("<t>", 1, None),
            date,
            account: account.into(),
            currencies: None,
            booking,
        })
    }

    fn posting(account: &str, n: &str, c: &str, cost: Option<(&str, &str)>) -> Posting {
        Posting {
            meta: None,
            account: account.into(),
            units: Some(Amount::new(d(n), c)),
            units_incomplete: None,
            cost: cost.map(|(cn, cc)| {
                PostingCost::Cost(Cost {
                    number: d(cn),
                    currency: cc.into(),
                    date: ymd(2024, 1, 1),
                    label: None,
                })
            }),
            price: None,
            price_incomplete: None,
            flag: None,
        }
    }

    fn txn(date: NaiveDate, postings: Vec<Posting>) -> Directive {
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
    fn within_tolerance_reducing_passes() {
        let entries = vec![
            open("Assets:HOOL", ymd(2024, 1, 1), Some(Booking::None_)),
            txn(
                ymd(2024, 2, 1),
                vec![posting("Assets:HOOL", "10", "HOOL", Some(("100", "USD")))],
            ),
            txn(
                ymd(2024, 3, 1),
                vec![posting("Assets:HOOL", "-5", "HOOL", Some(("100.5", "USD")))],
            ),
        ];
        let (_, errs) = validate_average_cost(entries, &OptionsMap::default(), None);
        assert!(errs.is_empty(), "errors: {:?}", errs);
    }

    #[test]
    fn out_of_tolerance_flagged() {
        let entries = vec![
            open("Assets:HOOL", ymd(2024, 1, 1), Some(Booking::None_)),
            txn(
                ymd(2024, 2, 1),
                vec![posting("Assets:HOOL", "10", "HOOL", Some(("100", "USD")))],
            ),
            txn(
                ymd(2024, 3, 1),
                vec![posting("Assets:HOOL", "-5", "HOOL", Some(("80", "USD")))],
            ),
        ];
        let (_, errs) = validate_average_cost(entries, &OptionsMap::default(), None);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Cost basis"));
    }

    #[test]
    fn non_none_booking_skipped() {
        let entries = vec![
            open("Assets:HOOL", ymd(2024, 1, 1), Some(Booking::Strict)),
            txn(
                ymd(2024, 2, 1),
                vec![posting("Assets:HOOL", "10", "HOOL", Some(("100", "USD")))],
            ),
            txn(
                ymd(2024, 3, 1),
                vec![posting("Assets:HOOL", "-5", "HOOL", Some(("50", "USD")))],
            ),
        ];
        let (_, errs) = validate_average_cost(entries, &OptionsMap::default(), None);
        assert!(errs.is_empty());
    }

    #[test]
    fn custom_tolerance_widens_check() {
        let entries = vec![
            open("Assets:HOOL", ymd(2024, 1, 1), Some(Booking::None_)),
            txn(
                ymd(2024, 2, 1),
                vec![posting("Assets:HOOL", "10", "HOOL", Some(("100", "USD")))],
            ),
            txn(
                ymd(2024, 3, 1),
                vec![posting("Assets:HOOL", "-5", "HOOL", Some(("80", "USD")))],
            ),
        ];
        let (_, errs) =
            validate_average_cost(entries, &OptionsMap::default(), Some("0.5"));
        assert!(errs.is_empty(), "errors: {:?}", errs);
    }
}
