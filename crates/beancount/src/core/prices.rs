//! Port of `beancount/core/prices.py`.

use crate::core::data::{Directive, Price};
use crate::core::number::{ONE, ZERO};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::HashMap;

pub type CurrencyPair = (String, String);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PriceMap {
    pub map: HashMap<CurrencyPair, Vec<(NaiveDate, Decimal)>>,
    pub forward_pairs: Vec<CurrencyPair>,
}

impl PriceMap {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn get(&self, key: &CurrencyPair) -> Option<&Vec<(NaiveDate, Decimal)>> {
        self.map.get(key)
    }
}

pub fn build_price_map(entries: &[Directive]) -> PriceMap {
    // 1. Collect raw price points.
    let mut raw: HashMap<CurrencyPair, Vec<(NaiveDate, Decimal)>> = HashMap::new();
    for entry in entries {
        if let Directive::Price(p) = entry {
            let key = (p.currency.clone(), p.amount.currency.clone());
            raw.entry(key).or_default().push((p.date, p.amount.number));
        }
    }
    // 2. Find inversed pairs; collapse the smaller into the larger.
    let inversed: Vec<CurrencyPair> = raw
        .keys()
        .filter(|(b, q)| raw.contains_key(&(q.clone(), b.clone())))
        .cloned()
        .collect();
    let mut processed = std::collections::HashSet::<CurrencyPair>::new();
    for (b, q) in &inversed {
        if processed.contains(&(b.clone(), q.clone()))
            || processed.contains(&(q.clone(), b.clone()))
        {
            continue;
        }
        let bq_len = raw.get(&(b.clone(), q.clone())).map(|v| v.len()).unwrap_or(0);
        let qb_len = raw.get(&(q.clone(), b.clone())).map(|v| v.len()).unwrap_or(0);
        let (remove, keep) = if bq_len < qb_len {
            ((b.clone(), q.clone()), (q.clone(), b.clone()))
        } else {
            ((q.clone(), b.clone()), (b.clone(), q.clone()))
        };
        if let Some(remove_list) = raw.remove(&remove) {
            for (date, rate) in remove_list {
                if rate != ZERO {
                    raw.entry(keep.clone()).or_default().push((date, ONE / rate));
                }
            }
        }
        processed.insert(keep);
    }
    // 3. Sort + dedupe by date (keep last).
    for v in raw.values_mut() {
        v.sort_by_key(|(d, _)| *d);
        let mut dedup: Vec<(NaiveDate, Decimal)> = Vec::with_capacity(v.len());
        for (d, r) in v.iter() {
            if let Some(last) = dedup.last_mut() {
                if last.0 == *d {
                    *last = (*d, *r);
                    continue;
                }
            }
            dedup.push((*d, *r));
        }
        *v = dedup;
    }
    // 4. Compute forward_pairs and insert inverse lookups.
    let forward_pairs: Vec<CurrencyPair> = raw.keys().cloned().collect();
    let mut sorted_map = raw;
    for (b, q) in &forward_pairs {
        if let Some(pl) = sorted_map.get(&(b.clone(), q.clone())).cloned() {
            let inv: Vec<(NaiveDate, Decimal)> = pl
                .iter()
                .filter(|(_, r)| *r != ZERO)
                .map(|(d, r)| (*d, ONE / r))
                .collect();
            sorted_map.insert((q.clone(), b.clone()), inv);
        }
    }
    PriceMap {
        map: sorted_map,
        forward_pairs,
    }
}

pub fn normalize_base_quote(input: &str) -> Option<CurrencyPair> {
    let parts: Vec<&str> = input.split('/').collect();
    if parts.len() != 2 {
        return None;
    }
    Some((parts[0].into(), parts[1].into()))
}

fn lookup_price_and_inverse<'a>(
    pm: &'a PriceMap,
    key: &CurrencyPair,
) -> Option<&'a Vec<(NaiveDate, Decimal)>> {
    if let Some(v) = pm.map.get(key) {
        return Some(v);
    }
    let rev = (key.1.clone(), key.0.clone());
    match pm.map.get(&rev) {
        Some(v) if !v.is_empty() => Some(v),
        _ => None,
    }
}

pub fn get_all_prices<'a>(
    pm: &'a PriceMap,
    key: &CurrencyPair,
) -> Option<&'a Vec<(NaiveDate, Decimal)>> {
    lookup_price_and_inverse(pm, key)
}

pub fn get_latest_price(
    pm: &PriceMap,
    key: &CurrencyPair,
) -> (Option<NaiveDate>, Option<Decimal>) {
    if key.0 == key.1 {
        return (None, Some(ONE));
    }
    match lookup_price_and_inverse(pm, key).and_then(|v| v.last()) {
        Some((d, r)) => (Some(*d), Some(*r)),
        None => (None, None),
    }
}

pub fn get_price(
    pm: &PriceMap,
    key: &CurrencyPair,
    date: Option<NaiveDate>,
) -> (Option<NaiveDate>, Option<Decimal>) {
    let Some(date) = date else {
        return get_latest_price(pm, key);
    };
    if key.0 == key.1 {
        return (None, Some(ONE));
    }
    let Some(list) = lookup_price_and_inverse(pm, key) else {
        return (None, None);
    };
    // bisect_right_with_key
    let idx = list.partition_point(|(d, _)| *d <= date);
    if idx == 0 {
        return (None, None);
    }
    let (d, r) = list[idx - 1];
    (Some(d), Some(r))
}

pub fn get_last_price_entries(entries: &[Directive], date: Option<NaiveDate>) -> Vec<Price> {
    let mut map: HashMap<CurrencyPair, Price> = HashMap::new();
    for entry in entries {
        if let Some(date) = date {
            if entry.date() >= date {
                break;
            }
        }
        if let Directive::Price(p) = entry {
            map.insert((p.currency.clone(), p.amount.currency.clone()), p.clone());
        }
    }
    let mut out: Vec<Price> = map.into_values().collect();
    out.sort_by(|a, b| {
        crate::core::data::entry_sortkey(&Directive::Price(a.clone()))
            .cmp(&crate::core::data::entry_sortkey(&Directive::Price(b.clone())))
    });
    out
}

pub fn project(
    orig: &PriceMap,
    from_currency: &str,
    to_currency: &str,
    base_currencies: Option<&std::collections::BTreeSet<String>>,
) -> PriceMap {
    if from_currency == to_currency {
        return orig.clone();
    }
    let mut pm = orig.clone();
    let cp = (from_currency.to_string(), to_currency.to_string());
    let keys: Vec<CurrencyPair> = pm.map.keys().cloned().collect();
    for (base, quote) in keys {
        if quote != from_currency {
            continue;
        }
        if let Some(allowed) = base_currencies {
            if !allowed.contains(&base) {
                continue;
            }
        }
        let target_key = (base.clone(), to_currency.to_string());
        let existing: std::collections::BTreeSet<NaiveDate> = pm
            .map
            .get(&target_key)
            .map(|v| v.iter().map(|(d, _)| *d).collect())
            .unwrap_or_default();
        let prices = pm
            .map
            .get(&(base.clone(), quote.clone()))
            .cloned()
            .unwrap_or_default();
        let mut new_projected = Vec::new();
        for (date, price) in prices {
            let (rate_date, rate) = get_price(&pm, &cp, Some(date));
            let Some(rate) = rate else { continue };
            let Some(rate_date) = rate_date else { continue };
            if existing.contains(&rate_date) {
                continue;
            }
            new_projected.push((date, price * rate));
        }
        if !new_projected.is_empty() {
            let target = pm.map.entry(target_key.clone()).or_default();
            target.extend(new_projected.iter().copied());
            target.sort_by_key(|(d, _)| *d);
            let inverted_key = (to_currency.to_string(), base.clone());
            let inverted: Vec<(NaiveDate, Decimal)> = new_projected
                .into_iter()
                .map(|(d, r)| (d, if r == ZERO { ZERO } else { ONE / r }))
                .collect();
            let inv = pm.map.entry(inverted_key).or_default();
            inv.extend(inverted);
            inv.sort_by_key(|(d, _)| *d);
        }
    }
    pm
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::new_metadata;
    use crate::core::number::d_parse;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn dec(s: &str) -> Decimal {
        d_parse(s).unwrap()
    }

    fn price(date: NaiveDate, currency: &str, number: &str, quote: &str) -> Directive {
        Directive::Price(Price {
            meta: new_metadata("test.beancount", 1, None),
            date,
            currency: currency.into(),
            amount: Amount::new(dec(number), quote.to_string()),
        })
    }

    #[test]
    fn empty_entries_yields_empty_map() {
        let pm = build_price_map(&[]);
        assert!(pm.map.is_empty());
        assert!(pm.forward_pairs.is_empty());
    }

    #[test]
    fn single_pair_with_inverse() {
        let entries = vec![
            price(ymd(2024, 1, 1), "HOOL", "100.00", "USD"),
            price(ymd(2024, 1, 2), "HOOL", "110.00", "USD"),
        ];
        let pm = build_price_map(&entries);
        let fwd = pm.map.get(&("HOOL".into(), "USD".into())).unwrap();
        assert_eq!(fwd.len(), 2);
        assert_eq!(fwd[0], (ymd(2024, 1, 1), dec("100.00")));
        // inverse is auto-generated
        let inv = pm.map.get(&("USD".into(), "HOOL".into())).unwrap();
        assert_eq!(inv.len(), 2);
        assert_eq!(pm.forward_pairs, vec![("HOOL".to_string(), "USD".to_string())]);
    }

    #[test]
    fn inverse_pair_collapsed_into_larger() {
        // (USD, AUD) has 1 point, (AUD, USD) has 2 points → collapse USD/AUD into AUD/USD.
        let entries = vec![
            price(ymd(2024, 1, 1), "AUD", "0.5", "USD"),
            price(ymd(2024, 1, 2), "AUD", "0.6", "USD"),
            price(ymd(2024, 1, 3), "USD", "2", "AUD"),
        ];
        let pm = build_price_map(&entries);
        // AUD/USD survives as the forward pair (more points).
        let aud_usd = pm.map.get(&("AUD".into(), "USD".into())).unwrap();
        assert_eq!(aud_usd.len(), 3);
        assert!(pm.forward_pairs.contains(&("AUD".to_string(), "USD".to_string())));
        assert!(!pm.forward_pairs.contains(&("USD".to_string(), "AUD".to_string())));
    }

    #[test]
    fn duplicate_date_keeps_last() {
        let entries = vec![
            price(ymd(2024, 1, 1), "HOOL", "100.00", "USD"),
            price(ymd(2024, 1, 1), "HOOL", "105.00", "USD"),
        ];
        let pm = build_price_map(&entries);
        let fwd = pm.map.get(&("HOOL".into(), "USD".into())).unwrap();
        assert_eq!(fwd.len(), 1);
        assert_eq!(fwd[0], (ymd(2024, 1, 1), dec("105.00")));
    }

    #[test]
    fn get_price_exact_match() {
        let entries = vec![
            price(ymd(2024, 1, 1), "HOOL", "100", "USD"),
            price(ymd(2024, 1, 10), "HOOL", "110", "USD"),
        ];
        let pm = build_price_map(&entries);
        let (d, r) = get_price(&pm, &("HOOL".into(), "USD".into()), Some(ymd(2024, 1, 10)));
        assert_eq!(d, Some(ymd(2024, 1, 10)));
        assert_eq!(r, Some(dec("110")));
    }

    #[test]
    fn get_price_between_dates() {
        let entries = vec![
            price(ymd(2024, 1, 1), "HOOL", "100", "USD"),
            price(ymd(2024, 1, 10), "HOOL", "110", "USD"),
        ];
        let pm = build_price_map(&entries);
        // Date in between → returns the earlier price.
        let (d, r) = get_price(&pm, &("HOOL".into(), "USD".into()), Some(ymd(2024, 1, 5)));
        assert_eq!(d, Some(ymd(2024, 1, 1)));
        assert_eq!(r, Some(dec("100")));
        // Date before all → (None, None).
        let (d2, r2) = get_price(&pm, &("HOOL".into(), "USD".into()), Some(ymd(2023, 12, 1)));
        assert_eq!(d2, None);
        assert_eq!(r2, None);
    }

    #[test]
    fn get_latest_price_and_self() {
        let entries = vec![
            price(ymd(2024, 1, 1), "HOOL", "100", "USD"),
            price(ymd(2024, 1, 10), "HOOL", "110", "USD"),
        ];
        let pm = build_price_map(&entries);
        let (d, r) = get_latest_price(&pm, &("HOOL".into(), "USD".into()));
        assert_eq!(d, Some(ymd(2024, 1, 10)));
        assert_eq!(r, Some(dec("110")));
        // Degenerate: currency priced in itself.
        let (d2, r2) = get_latest_price(&pm, &("USD".into(), "USD".into()));
        assert_eq!(d2, None);
        assert_eq!(r2, Some(ONE));
        // Unknown pair.
        let (d3, r3) = get_latest_price(&pm, &("FOO".into(), "BAR".into()));
        assert_eq!(d3, None);
        assert_eq!(r3, None);
    }

    #[test]
    fn normalize_base_quote_splits() {
        assert_eq!(
            normalize_base_quote("HOOL/USD"),
            Some(("HOOL".to_string(), "USD".to_string()))
        );
        assert_eq!(normalize_base_quote("HOOL"), None);
        assert_eq!(normalize_base_quote("A/B/C"), None);
    }

    #[test]
    fn project_basic() {
        // HOOL priced in USD; USD priced in CAD → project HOOL into CAD.
        let entries = vec![
            price(ymd(2024, 1, 1), "HOOL", "100", "USD"),
            price(ymd(2024, 1, 1), "USD", "1.3", "CAD"),
        ];
        let pm = build_price_map(&entries);
        let projected = project(&pm, "USD", "CAD", None);
        let hool_cad = projected.map.get(&("HOOL".into(), "CAD".into())).unwrap();
        assert_eq!(hool_cad.len(), 1);
        assert_eq!(hool_cad[0], (ymd(2024, 1, 1), dec("130.0")));
    }

    #[test]
    fn get_all_prices_returns_full_series_and_inverse() {
        let entries = vec![
            price(ymd(2013, 6, 1), "USD", "1.01", "CAD"),
            price(ymd(2013, 6, 3), "USD", "1.03", "CAD"),
            price(ymd(2013, 6, 5), "USD", "1.05", "CAD"),
            price(ymd(2013, 6, 7), "USD", "1.07", "CAD"),
            price(ymd(2013, 6, 9), "USD", "1.09", "CAD"),
            price(ymd(2013, 6, 11), "USD", "1.11", "CAD"),
        ];
        let pm = build_price_map(&entries);
        let usd_cad = get_all_prices(&pm, &("USD".into(), "CAD".into())).unwrap();
        assert_eq!(usd_cad.len(), 6);
        assert_eq!(usd_cad[0], (ymd(2013, 6, 1), dec("1.01")));
        assert_eq!(usd_cad[5], (ymd(2013, 6, 11), dec("1.11")));
        // Inverse key returns the auto-generated inverse series.
        let cad_usd = get_all_prices(&pm, &("CAD".into(), "USD".into())).unwrap();
        assert_eq!(cad_usd.len(), 6);
        // Not-found pair returns None.
        assert!(get_all_prices(&pm, &("EWJ".into(), "JPY".into())).is_none());
    }

    #[test]
    fn get_price_inverse_pair() {
        // Forward (USD,CAD) populated; lookup (CAD,USD) returns inverted.
        let entries = vec![
            price(ymd(2013, 6, 1), "USD", "1.00", "CAD"),
            price(ymd(2013, 6, 10), "USD", "1.50", "CAD"),
        ];
        let pm = build_price_map(&entries);
        let (d, r) = get_price(&pm, &("CAD".into(), "USD".into()), Some(ymd(2013, 6, 10)));
        assert_eq!(d, Some(ymd(2013, 6, 10)));
        // 1 / 1.50 ≈ 0.666...
        assert!(r.unwrap() > dec("0.66") && r.unwrap() < dec("0.67"));
    }

    #[test]
    fn get_last_price_entries_filters_by_date_and_dedupes_per_pair() {
        let entries = vec![
            price(ymd(2013, 1, 1), "USD", "1.01", "CAD"),
            price(ymd(2013, 2, 1), "USD", "1.02", "CAD"),
            price(ymd(2013, 3, 1), "USD", "1.03", "CAD"),
            price(ymd(2013, 4, 1), "USD", "1.04", "CAD"),
            price(ymd(2013, 5, 1), "USD", "1.05", "CAD"),
            price(ymd(2013, 6, 1), "USD", "1.06", "CAD"),
            price(ymd(2013, 7, 1), "USD", "1.07", "CAD"),
        ];
        // Before any price.
        let r0 = get_last_price_entries(&entries, Some(ymd(2012, 1, 1)));
        assert!(r0.is_empty());
        // On 2013-05-01 → strictly before, so latest is 2013-04-01.
        let r1 = get_last_price_entries(&entries, Some(ymd(2013, 5, 1)));
        assert_eq!(r1.len(), 1);
        assert_eq!(r1[0].date, ymd(2013, 4, 1));
        assert_eq!(r1[0].amount.number, dec("1.04"));
        // On 2013-05-02 → 2013-05-01 included.
        let r2 = get_last_price_entries(&entries, Some(ymd(2013, 5, 2)));
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].date, ymd(2013, 5, 1));
        // After all → last entry.
        let r3 = get_last_price_entries(&entries, Some(ymd(2014, 1, 1)));
        assert_eq!(r3.len(), 1);
        assert_eq!(r3[0].date, ymd(2013, 7, 1));
        // No date → returns the last for every pair.
        let r4 = get_last_price_entries(&entries, None);
        assert_eq!(r4.len(), 1);
        assert_eq!(r4[0].date, ymd(2013, 7, 1));
    }
}
