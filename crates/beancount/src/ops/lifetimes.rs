//! Port of `beancount/ops/lifetimes.py` — commodity lifetime intervals.

use crate::core::data::{Currency, Directive, PostingCost};
use crate::core::inventory::Inventory;
use chrono::{Datelike, Duration, NaiveDate};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// `(currency, cost-currency)` commodity key.
pub type CurrencyPair = (Currency, Option<Currency>);
/// Interval: `(start, end)` — `end` is `None` while the commodity is still held.
pub type Interval = (NaiveDate, Option<NaiveDate>);

/// Given a list of directives, figure out the life of each commodity.
///
/// Returns a map of `(currency, cost-currency)` to a list of `(start, end)`
/// date pairs. The dates are inclusive of the day the commodity was seen; the
/// end date is one day _after_ the last date seen.
pub fn get_commodity_lifetimes(entries: &[Directive]) -> HashMap<CurrencyPair, Vec<Interval>> {
    let mut lifetimes: HashMap<CurrencyPair, Vec<Interval>> = HashMap::new();

    // The current set of active commodities.
    let mut commodities: BTreeSet<CurrencyPair> = BTreeSet::new();

    // The current balances across all accounts.
    let mut balances: HashMap<String, Inventory> = HashMap::new();

    for entry in entries {
        let txn = match entry {
            Directive::Transaction(t) => t,
            _ => continue,
        };

        // Update the balance of affected accounts and check locally whether
        // that triggered a change in the set of commodities.
        let mut commodities_changed = false;
        for posting in &txn.postings {
            let balance = balances.entry(posting.account.clone()).or_default();
            let commodities_before = balance.currency_pairs();
            if let Some(units) = &posting.units {
                let cost = match &posting.cost {
                    Some(PostingCost::Cost(c)) => Some(c.clone()),
                    _ => None,
                };
                balance.add_amount(units.clone(), cost);
            }
            let commodities_after = balance.currency_pairs();
            if commodities_after != commodities_before {
                commodities_changed = true;
            }
        }

        // If there was a change in one of the affected account's list of
        // commodities, recompute the total set globally.
        if commodities_changed {
            let new_commodities: BTreeSet<CurrencyPair> = balances
                .values()
                .flat_map(|inv| inv.currency_pairs())
                .collect();
            if new_commodities != commodities {
                for currency in new_commodities.difference(&commodities) {
                    lifetimes
                        .entry(currency.clone())
                        .or_default()
                        .push((txn.date, None));
                }
                for currency in commodities.difference(&new_commodities) {
                    let lifetime = lifetimes.get_mut(currency).unwrap();
                    let (begin_date, end_date) = lifetime.pop().unwrap();
                    assert!(end_date.is_none());
                    lifetime.push((begin_date, Some(txn.date + Duration::days(1))));
                }
                commodities = new_commodities;
            }
        }
    }

    lifetimes
}

/// Compress a list of date pairs to ignore short stretches of unused days.
pub fn compress_intervals_days(intervals: &[Interval], num_days: i64) -> Vec<Interval> {
    let ignore_interval = Duration::days(num_days);
    let mut new_intervals: Vec<Interval> = Vec::new();
    let mut iter = intervals.iter();
    let (mut last_begin, mut last_end) = *iter.next().expect("intervals must be non-empty");
    for &(date_begin, date_end) in iter {
        // `date_begin - last_end` only meaningful when last_end is concrete.
        if let Some(end) = last_end {
            if date_begin - end < ignore_interval {
                // Compress.
                last_end = date_end;
                continue;
            }
        }
        new_intervals.push((last_begin, last_end));
        last_begin = date_begin;
        last_end = date_end;
    }
    new_intervals.push((last_begin, last_end));
    new_intervals
}

/// Trim a list of date pairs to be within a start and end date.
pub fn trim_intervals(
    intervals: &[Interval],
    trim_start: Option<NaiveDate>,
    trim_end: Option<NaiveDate>,
) -> Vec<Interval> {
    if let (Some(start), Some(end)) = (trim_start, trim_end) {
        if end < start {
            panic!("Trim end date is before start date");
        }
    }
    let mut new_intervals: Vec<Interval> = Vec::new();
    for &(mut date_begin, mut date_end) in intervals {
        if let Some(start) = trim_start {
            if start > date_begin {
                date_begin = start;
            }
        }
        if let Some(end) = trim_end {
            if date_end.is_none() || end < date_end.unwrap() {
                date_end = Some(end);
            }
        }
        if date_end.is_none() || date_begin <= date_end.unwrap() {
            new_intervals.push((date_begin, date_end));
        }
    }
    new_intervals
}

/// Compress a lifetimes map to ignore short stretches of unused days.
pub fn compress_lifetimes_days(
    lifetimes_map: &HashMap<CurrencyPair, Vec<Interval>>,
    num_days: i64,
) -> HashMap<CurrencyPair, Vec<Interval>> {
    lifetimes_map
        .iter()
        .map(|(pair, intervals)| {
            (pair.clone(), compress_intervals_days(intervals, num_days))
        })
        .collect()
}

/// Enumerate all the commodities and Fridays where the price is required.
///
/// Returns tuples of `(date, currency, cost-currency)`, sorted.
pub fn required_weekly_prices(
    lifetimes_map: &HashMap<CurrencyPair, Vec<Interval>>,
    date_last: NaiveDate,
) -> Vec<(NaiveDate, Currency, Currency)> {
    let mut results: Vec<(NaiveDate, Currency, Currency)> = Vec::new();
    for (currency_pair, intervals) in lifetimes_map {
        let quote = match &currency_pair.1 {
            Some(q) => q.clone(),
            None => continue,
        };
        for &(date_begin, date_end) in intervals {
            // Find first Friday on or before the minimum date.
            // Python weekday(): Mon=0 .. Sun=6; Friday=4.
            let weekday = date_begin.weekday().num_days_from_monday() as i64;
            let mut diff_days = 4 - weekday;
            if diff_days >= 1 {
                diff_days -= 7;
            }
            let mut date = date_begin + Duration::days(diff_days);

            let end = date_end.unwrap_or(date_last);
            while date < end {
                results.push((date, currency_pair.0.clone(), quote.clone()));
                date += Duration::days(7);
            }
        }
    }
    results.sort();
    results
}

/// Enumerate all the commodities and days where the price is required.
///
/// Returns tuples of `(date, currency, cost-currency)`, sorted.
pub fn required_daily_prices(
    lifetimes_map: &HashMap<CurrencyPair, Vec<Interval>>,
    date_last: NaiveDate,
    weekdays_only: bool,
) -> Vec<(NaiveDate, Currency, Currency)> {
    let mut results: Vec<(NaiveDate, Currency, Currency)> = Vec::new();
    for (currency_pair, intervals) in lifetimes_map {
        let quote = match &currency_pair.1 {
            Some(q) => q.clone(),
            None => continue,
        };
        for &(date_begin, date_end) in intervals {
            let mut date = date_begin;
            if weekdays_only {
                let weekday = date_begin.weekday().num_days_from_monday() as i64;
                let diff_days = 4 - weekday;
                if diff_days < 0 {
                    date += Duration::days(diff_days);
                }
            }
            let end = date_end.unwrap_or(date_last);
            while date < end {
                results.push((date, currency_pair.0.clone(), quote.clone()));
                if weekdays_only && date.weekday().num_days_from_monday() == 4 {
                    date += Duration::days(3);
                } else {
                    date += Duration::days(1);
                }
            }
        }
    }
    results.sort();
    results
}

/// Helper used in tests to build a `lifetimes_map` literal with deterministic
/// ordering.
#[allow(dead_code)]
fn lifetimes_from(
    pairs: Vec<(CurrencyPair, Vec<Interval>)>,
) -> BTreeMap<CurrencyPair, Vec<Interval>> {
    pairs.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{Meta, Posting, Transaction};
    use crate::core::position::Cost;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn date(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn posting(account: &str, number: &str, currency: &str, cost: Option<Cost>) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(number), currency)),
            units_incomplete: None,
            cost: cost.map(PostingCost::Cost),
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(date: NaiveDate, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: Meta::new(),
            date,
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: crate::core::data::empty_set(),
            links: crate::core::data::empty_set(),
            postings,
        })
    }

    #[test]
    fn test_get_commodity_lifetimes_different_currencies() {
        let cost = |n: &str| Cost {
            number: d(n),
            currency: "USD".into(),
            date: date(2001, 2, 10),
            label: None,
        };
        let entries = vec![
            txn(
                date(2000, 1, 2),
                vec![
                    posting("Assets:Bank:Checking", "-10000", "USD", None),
                    posting("Assets:Invest:Cash", "10000", "USD", None),
                ],
            ),
            txn(
                date(2001, 2, 10),
                vec![
                    posting("Assets:Invest:AAPL", "10", "AAPL", Some(cost("43.00"))),
                    posting("Assets:Invest:CSCO", "10", "CSCO", Some(cost("21.00"))),
                    posting("Assets:Invest:Cash", "-640", "USD", None),
                ],
            ),
            txn(
                date(2001, 7, 21),
                vec![
                    posting(
                        "Assets:Invest:AAPL",
                        "-10",
                        "AAPL",
                        Some(cost("43.00")),
                    ),
                    posting("Assets:Invest:Cash", "430", "USD", None),
                ],
            ),
        ];
        let lifetimes = get_commodity_lifetimes(&entries);
        assert_eq!(
            lifetimes[&("USD".to_string(), None)],
            vec![(date(2000, 1, 2), None)]
        );
        assert_eq!(
            lifetimes[&("AAPL".to_string(), Some("USD".to_string()))],
            vec![(date(2001, 2, 10), Some(date(2001, 7, 22)))]
        );
        assert_eq!(
            lifetimes[&("CSCO".to_string(), Some("USD".to_string()))],
            vec![(date(2001, 2, 10), None)]
        );
    }

    #[test]
    fn test_get_commodity_lifetimes_closed_open() {
        let cost = |n: &str, y: i32, m: u32, dd: u32| Cost {
            number: d(n),
            currency: "USD".into(),
            date: date(y, m, dd),
            label: None,
        };
        let entries = vec![
            txn(
                date(2001, 3, 10),
                vec![posting(
                    "Assets:Invest:AAPL",
                    "10",
                    "AAPL",
                    Some(cost("43.40", 2001, 3, 10)),
                )],
            ),
            txn(
                date(2001, 12, 10),
                vec![posting(
                    "Assets:Invest:AAPL",
                    "-10",
                    "AAPL",
                    Some(cost("43.40", 2001, 3, 10)),
                )],
            ),
            txn(
                date(2002, 2, 10),
                vec![posting(
                    "Assets:Invest:AAPL",
                    "5",
                    "AAPL",
                    Some(cost("48.00", 2002, 2, 10)),
                )],
            ),
            txn(
                date(2002, 6, 10),
                vec![posting(
                    "Assets:Invest:AAPL",
                    "-5",
                    "AAPL",
                    Some(cost("48.00", 2002, 2, 10)),
                )],
            ),
            txn(
                date(2003, 4, 10),
                vec![posting(
                    "Assets:Invest:AAPL",
                    "7",
                    "AAPL",
                    Some(cost("50.00", 2003, 4, 10)),
                )],
            ),
        ];
        let lifetimes = get_commodity_lifetimes(&entries);
        assert_eq!(
            lifetimes[&("AAPL".to_string(), Some("USD".to_string()))],
            vec![
                (date(2001, 3, 10), Some(date(2001, 12, 11))),
                (date(2002, 2, 10), Some(date(2002, 6, 11))),
                (date(2003, 4, 10), None),
            ]
        );
    }

    #[test]
    fn test_compress_intervals_days() {
        let single = vec![(date(2014, 2, 3), Some(date(2014, 3, 10)))];
        assert_eq!(compress_intervals_days(&single, 10), single);
        assert_eq!(compress_intervals_days(&single, 100), single);

        let single_open = vec![(date(2014, 2, 3), None)];
        assert_eq!(compress_intervals_days(&single_open, 10), single_open);

        let multi = vec![
            (date(2014, 2, 3), Some(date(2014, 3, 10))),
            (date(2014, 3, 20), Some(date(2014, 7, 1))),
        ];
        for n in [0, 1, 9, 10] {
            assert_eq!(compress_intervals_days(&multi, n), multi);
        }
        let expected = vec![(date(2014, 2, 3), Some(date(2014, 7, 1)))];
        for n in [11, 12, 100, 2000] {
            assert_eq!(compress_intervals_days(&multi, n), expected);
        }
    }

    #[test]
    fn test_trim_intervals_single_closed() {
        let intervals = vec![(date(2014, 2, 3), Some(date(2014, 3, 10)))];
        assert_eq!(trim_intervals(&intervals, None, None), intervals);
        assert_eq!(
            trim_intervals(&intervals, Some(date(2014, 2, 7)), None),
            vec![(date(2014, 2, 7), Some(date(2014, 3, 10)))]
        );
        assert_eq!(
            trim_intervals(&intervals, None, Some(date(2014, 3, 3))),
            vec![(date(2014, 2, 3), Some(date(2014, 3, 3)))]
        );
        assert_eq!(
            trim_intervals(
                &intervals,
                Some(date(2014, 1, 2)),
                Some(date(2014, 2, 2))
            ),
            Vec::<Interval>::new()
        );
        assert_eq!(
            trim_intervals(
                &intervals,
                Some(date(2014, 3, 11)),
                Some(date(2014, 3, 20))
            ),
            Vec::<Interval>::new()
        );
    }

    #[test]
    fn test_trim_intervals_single_open() {
        let intervals = vec![(date(2014, 2, 3), None)];
        assert_eq!(trim_intervals(&intervals, None, None), intervals);
        assert_eq!(
            trim_intervals(
                &intervals,
                Some(date(2014, 2, 7)),
                Some(date(2014, 3, 10))
            ),
            vec![(date(2014, 2, 7), Some(date(2014, 3, 10)))]
        );
        assert_eq!(
            trim_intervals(&intervals, None, Some(date(2014, 3, 10))),
            vec![(date(2014, 2, 3), Some(date(2014, 3, 10)))]
        );
        assert_eq!(
            trim_intervals(&intervals, Some(date(2014, 2, 7)), None),
            vec![(date(2014, 2, 7), None)]
        );
    }

    #[test]
    fn test_required_weekly_prices() {
        let mut lifetimes_map: HashMap<CurrencyPair, Vec<Interval>> = HashMap::new();
        lifetimes_map.insert(
            ("AAPL".into(), Some("USD".into())),
            vec![
                (date(2014, 2, 6), Some(date(2014, 3, 10))),
                (date(2014, 5, 20), Some(date(2014, 7, 1))),
            ],
        );
        lifetimes_map.insert(("USD".into(), None), vec![(date(2014, 1, 1), None)]);
        let required = required_weekly_prices(&lifetimes_map, date(2014, 9, 1));
        let expected: Vec<(NaiveDate, String, String)> = vec![
            (date(2014, 1, 31), "AAPL".into(), "USD".into()),
            (date(2014, 2, 7), "AAPL".into(), "USD".into()),
            (date(2014, 2, 14), "AAPL".into(), "USD".into()),
            (date(2014, 2, 21), "AAPL".into(), "USD".into()),
            (date(2014, 2, 28), "AAPL".into(), "USD".into()),
            (date(2014, 3, 7), "AAPL".into(), "USD".into()),
            (date(2014, 5, 16), "AAPL".into(), "USD".into()),
            (date(2014, 5, 23), "AAPL".into(), "USD".into()),
            (date(2014, 5, 30), "AAPL".into(), "USD".into()),
            (date(2014, 6, 6), "AAPL".into(), "USD".into()),
            (date(2014, 6, 13), "AAPL".into(), "USD".into()),
            (date(2014, 6, 20), "AAPL".into(), "USD".into()),
            (date(2014, 6, 27), "AAPL".into(), "USD".into()),
        ];
        assert_eq!(required, expected);
    }

    #[test]
    fn test_required_daily_prices_weekdays() {
        let mut lifetimes_map: HashMap<CurrencyPair, Vec<Interval>> = HashMap::new();
        lifetimes_map.insert(
            ("AAPL".into(), Some("USD".into())),
            vec![
                (date(2014, 2, 2), Some(date(2014, 2, 10))),
                (date(2014, 5, 20), Some(date(2014, 5, 24))),
            ],
        );
        lifetimes_map.insert(("USD".into(), None), vec![(date(2014, 1, 1), None)]);
        let required = required_daily_prices(&lifetimes_map, date(2014, 9, 1), true);
        let expected: Vec<(NaiveDate, String, String)> = vec![
            (date(2014, 1, 31), "AAPL".into(), "USD".into()),
            (date(2014, 2, 3), "AAPL".into(), "USD".into()),
            (date(2014, 2, 4), "AAPL".into(), "USD".into()),
            (date(2014, 2, 5), "AAPL".into(), "USD".into()),
            (date(2014, 2, 6), "AAPL".into(), "USD".into()),
            (date(2014, 2, 7), "AAPL".into(), "USD".into()),
            (date(2014, 5, 20), "AAPL".into(), "USD".into()),
            (date(2014, 5, 21), "AAPL".into(), "USD".into()),
            (date(2014, 5, 22), "AAPL".into(), "USD".into()),
            (date(2014, 5, 23), "AAPL".into(), "USD".into()),
        ];
        assert_eq!(required, expected);
    }

    #[test]
    fn test_required_daily_prices_alldays() {
        let mut lifetimes_map: HashMap<CurrencyPair, Vec<Interval>> = HashMap::new();
        lifetimes_map.insert(
            ("AAPL".into(), Some("USD".into())),
            vec![
                (date(2014, 2, 2), Some(date(2014, 2, 10))),
                (date(2014, 5, 20), Some(date(2014, 5, 24))),
            ],
        );
        lifetimes_map.insert(("USD".into(), None), vec![(date(2014, 1, 1), None)]);
        let required = required_daily_prices(&lifetimes_map, date(2014, 9, 1), false);
        assert_eq!(required.len(), 12);
        assert_eq!(required[0].0, date(2014, 2, 2));
        assert_eq!(required[7].0, date(2014, 2, 9));
        assert_eq!(required[8].0, date(2014, 5, 20));
        assert_eq!(required[11].0, date(2014, 5, 23));
    }

    #[test]
    fn test_compress_lifetimes_days() {
        let mut lifetimes_map: HashMap<CurrencyPair, Vec<Interval>> = HashMap::new();
        lifetimes_map.insert(
            ("AAPL".into(), Some("USD".into())),
            vec![
                (date(2014, 2, 3), Some(date(2014, 3, 10))),
                (date(2014, 3, 20), Some(date(2014, 7, 1))),
            ],
        );
        let compressed = compress_lifetimes_days(&lifetimes_map, 100);
        assert_eq!(
            compressed[&("AAPL".to_string(), Some("USD".to_string()))],
            vec![(date(2014, 2, 3), Some(date(2014, 7, 1)))]
        );
    }
}
