//! Port of `beancount/core/convert.py` v3.2.2.

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::position::{Cost, Position};
use crate::core::prices::{get_price, PriceMap};

/// A lightweight "posting" view that the booking pipeline operates on. It
/// captures the subset of `Posting` that `get_weight` and friends inspect:
/// units, optional cost, optional price.
pub struct PostingLite {
    pub units: Amount,
    pub cost: Option<Cost>,
    pub price: Option<Amount>,
}

/// Port of `convert.get_units` for a `Position`.
pub fn get_units(pos: &Position) -> Amount {
    pos.units.clone()
}

/// Identity helper for `Amount` inputs, mirroring upstream's duck-typed
/// `get_units(Amount)` behaviour used by tests.
pub fn get_units_of_amount(amt: &Amount) -> Amount {
    amt.clone()
}

/// Port of `convert.get_cost`. Returns `units.number * cost.number` priced in
/// the cost currency, or the units themselves if there is no cost basis.
pub fn get_cost(pos: &Position) -> Amount {
    match &pos.cost {
        Some(cost) => Amount::new(pos.units.number * cost.number, &cost.currency),
        None => pos.units.clone(),
    }
}

/// Port of `convert.get_weight` for a `Position`. Positions never carry a
/// price; postings do (see `get_weight`).
pub fn get_weight_position(pos: &Position) -> Amount {
    match &pos.cost {
        Some(cost) => Amount::new(pos.units.number * cost.number, &cost.currency),
        None => pos.units.clone(),
    }
}

/// Port of `convert.get_weight` for a posting view (`PostingLite`).
pub fn get_weight(p: &PostingLite) -> Amount {
    if let Some(cost) = &p.cost {
        Amount::new(p.units.number * cost.number, &cost.currency)
    } else if let Some(price) = &p.price {
        Amount::new(p.units.number * price.number, &price.currency)
    } else {
        p.units.clone()
    }
}

/// Port of `convert.get_value` for a `Position`. A position has no `price`,
/// so the value currency is purely driven by the cost basis (if any).
pub fn get_value_position(
    pos: &Position,
    price_map: &PriceMap,
    date: Option<NaiveDate>,
    output_date_prices: Option<&mut Vec<(Option<NaiveDate>, Option<Decimal>)>>,
) -> Amount {
    let value_currency = pos.cost.as_ref().map(|c| c.currency.clone());
    get_value_inner(&pos.units, value_currency, price_map, date, output_date_prices)
}

/// Port of `convert.get_value` for a posting view (`PostingLite`). The value
/// currency is the cost currency if present, otherwise the price currency.
pub fn get_value(
    p: &PostingLite,
    price_map: &PriceMap,
    date: Option<NaiveDate>,
    output_date_prices: Option<&mut Vec<(Option<NaiveDate>, Option<Decimal>)>>,
) -> Amount {
    let value_currency = p
        .cost
        .as_ref()
        .map(|c| c.currency.clone())
        .or_else(|| p.price.as_ref().map(|pr| pr.currency.clone()));
    get_value_inner(&p.units, value_currency, price_map, date, output_date_prices)
}

fn get_value_inner(
    units: &Amount,
    value_currency: Option<String>,
    price_map: &PriceMap,
    date: Option<NaiveDate>,
    output_date_prices: Option<&mut Vec<(Option<NaiveDate>, Option<Decimal>)>>,
) -> Amount {
    if let Some(vc) = value_currency {
        let base_quote = (units.currency.clone(), vc.clone());
        let (price_date, price_number) = get_price(price_map, &base_quote, date);
        if let Some(out) = output_date_prices {
            out.push((price_date, price_number));
        }
        if let Some(rate) = price_number {
            return Amount::new(units.number * rate, &vc);
        }
    }
    units.clone()
}

/// Port of `convert.convert_position` for a `Position`. Attempts a direct
/// conversion of `pos.units → target_currency`, and falls back to a chain
/// through the cost currency if available.
pub fn convert_position(
    pos: &Position,
    target_currency: &str,
    price_map: &PriceMap,
    date: Option<NaiveDate>,
) -> Amount {
    let via: Vec<String> = pos
        .cost
        .as_ref()
        .map(|c| vec![c.currency.clone()])
        .unwrap_or_default();
    convert_amount(&pos.units, target_currency, price_map, date, &via)
}

/// Port of `convert.convert_position` for a posting view (`PostingLite`).
pub fn convert_posting(
    p: &PostingLite,
    target_currency: &str,
    price_map: &PriceMap,
    date: Option<NaiveDate>,
) -> Amount {
    let via_currency = p
        .cost
        .as_ref()
        .map(|c| c.currency.clone())
        .or_else(|| p.price.as_ref().map(|pr| pr.currency.clone()));
    let via: Vec<String> = via_currency.map(|c| vec![c]).unwrap_or_default();
    convert_amount(&p.units, target_currency, price_map, date, &via)
}

/// Port of `convert.convert_amount`. Tries a direct conversion first; if that
/// fails and `via` contains intermediate currencies, attempts a two-hop
/// synthesis through each.
pub fn convert_amount(
    amt: &Amount,
    target_currency: &str,
    price_map: &PriceMap,
    date: Option<NaiveDate>,
    via: &[String],
) -> Amount {
    let base_quote = (amt.currency.clone(), target_currency.to_string());
    let (_, rate) = get_price(price_map, &base_quote, date);
    if let Some(rate) = rate {
        return Amount::new(amt.number * rate, target_currency);
    }
    for implied_currency in via {
        if implied_currency == target_currency {
            continue;
        }
        let bq1 = (amt.currency.clone(), implied_currency.clone());
        let (_, rate1) = get_price(price_map, &bq1, date);
        if let Some(rate1) = rate1 {
            let bq2 = (implied_currency.clone(), target_currency.to_string());
            let (_, rate2) = get_price(price_map, &bq2, date);
            if let Some(rate2) = rate2 {
                return Amount::new(amt.number * rate1 * rate2, target_currency);
            }
        }
    }
    amt.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{Directive, Price};
    use crate::core::position::{Cost, Position};
    use crate::core::prices::build_price_map;
    use chrono::NaiveDate;
    use indexmap::IndexMap;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    // --- get_weight (PostingLite) -----------------------------------------

    #[test]
    fn no_cost_returns_units() {
        let p = PostingLite {
            units: Amount::new(d("100"), "USD"),
            cost: None,
            price: None,
        };
        let w = get_weight(&p);
        assert_eq!(w, Amount::new(d("100"), "USD"));
    }

    #[test]
    fn cost_multiplies_units_by_cost_number() {
        let p = PostingLite {
            units: Amount::new(d("5"), "HOOL"),
            cost: Some(Cost {
                number: d("100"),
                currency: "USD".into(),
                date: date(2024, 1, 1),
                label: None,
            }),
            price: None,
        };
        let w = get_weight(&p);
        assert_eq!(w, Amount::new(d("500"), "USD"));
    }

    #[test]
    fn price_without_cost_multiplies_by_price() {
        let p = PostingLite {
            units: Amount::new(d("5"), "HOOL"),
            cost: None,
            price: Some(Amount::new(d("100"), "USD")),
        };
        assert_eq!(get_weight(&p), Amount::new(d("500"), "USD"));
    }

    // --- get_units / get_cost ---------------------------------------------

    #[test]
    fn get_units_of_amount_passes_through() {
        let amt = Amount::new(d("10"), "USD");
        assert_eq!(get_units_of_amount(&amt), amt);
        let pos = Position {
            units: amt.clone(),
            cost: None,
        };
        assert_eq!(get_units(&pos), amt);
    }

    #[test]
    fn get_cost_with_cost_basis() {
        let pos = Position {
            units: Amount::new(d("5"), "HOOL"),
            cost: Some(Cost {
                number: d("100"),
                currency: "USD".into(),
                date: date(2024, 1, 1),
                label: None,
            }),
        };
        let c = get_cost(&pos);
        assert_eq!(c.number, d("500"));
        assert_eq!(c.currency, "USD");
    }

    #[test]
    fn get_cost_without_cost_returns_units() {
        let pos = Position {
            units: Amount::new(d("7"), "USD"),
            cost: None,
        };
        let c = get_cost(&pos);
        assert_eq!(c, Amount::new(d("7"), "USD"));
    }

    // --- get_value --------------------------------------------------------

    fn price_directive(d_: NaiveDate, base: &str, rate: Decimal, quote: &str) -> Directive {
        Directive::Price(Price {
            meta: IndexMap::new(),
            date: d_,
            currency: base.into(),
            amount: Amount::new(rate, quote),
        })
    }

    #[test]
    fn get_value_with_no_value_currency_returns_units() {
        let pm = build_price_map(&[]);
        let pos = Position {
            units: Amount::new(d("10"), "USD"),
            cost: None,
        };
        let v = get_value_position(&pos, &pm, None, None);
        assert_eq!(v, Amount::new(d("10"), "USD"));
    }

    #[test]
    fn get_value_uses_price_map_for_currency_conversion() {
        let entries = vec![price_directive(date(2024, 1, 1), "HOOL", d("200"), "USD")];
        let pm = build_price_map(&entries);
        let pos = Position {
            units: Amount::new(d("10"), "HOOL"),
            cost: Some(Cost {
                number: d("150"),
                currency: "USD".into(),
                date: date(2024, 1, 1),
                label: None,
            }),
        };
        let v = get_value_position(&pos, &pm, Some(date(2024, 6, 1)), None);
        assert_eq!(v, Amount::new(d("2000"), "USD"));
    }

    #[test]
    fn get_value_posting_uses_price_when_no_cost() {
        let entries = vec![price_directive(date(2024, 1, 1), "HOOL", d("200"), "USD")];
        let pm = build_price_map(&entries);
        let p = PostingLite {
            units: Amount::new(d("3"), "HOOL"),
            cost: None,
            price: Some(Amount::new(d("100"), "USD")),
        };
        let v = get_value(&p, &pm, Some(date(2024, 6, 1)), None);
        assert_eq!(v, Amount::new(d("600"), "USD"));
    }

    #[test]
    fn get_value_records_output_date_prices() {
        let entries = vec![price_directive(date(2024, 1, 1), "HOOL", d("200"), "USD")];
        let pm = build_price_map(&entries);
        let pos = Position {
            units: Amount::new(d("10"), "HOOL"),
            cost: Some(Cost {
                number: d("150"),
                currency: "USD".into(),
                date: date(2024, 1, 1),
                label: None,
            }),
        };
        let mut out = Vec::new();
        let _ = get_value_position(&pos, &pm, Some(date(2024, 6, 1)), Some(&mut out));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1, Some(d("200")));
    }

    // --- convert_amount / convert_position --------------------------------

    #[test]
    fn convert_amount_direct() {
        let entries = vec![price_directive(date(2024, 1, 1), "CAD", d("0.8"), "USD")];
        let pm = build_price_map(&entries);
        let amt = Amount::new(d("100"), "CAD");
        let v = convert_amount(&amt, "USD", &pm, Some(date(2024, 6, 1)), &[]);
        assert_eq!(v, Amount::new(d("80.0"), "USD"));
    }

    #[test]
    fn convert_amount_via_chain() {
        let entries = vec![
            price_directive(date(2024, 1, 1), "CAD", d("0.8"), "USD"),
            price_directive(date(2024, 1, 1), "USD", d("1.1"), "EUR"),
        ];
        let pm = build_price_map(&entries);
        let amt = Amount::new(d("100"), "CAD");
        let v = convert_amount(
            &amt,
            "EUR",
            &pm,
            Some(date(2024, 6, 1)),
            &["USD".to_string()],
        );
        assert_eq!(v, Amount::new(d("88.00"), "EUR"));
    }

    #[test]
    fn convert_amount_returns_self_when_no_rate() {
        let pm = build_price_map(&[]);
        let amt = Amount::new(d("100"), "CAD");
        let v = convert_amount(&amt, "USD", &pm, None, &[]);
        assert_eq!(v, amt);
    }

    #[test]
    fn convert_position_uses_cost_currency_as_via() {
        let entries = vec![
            price_directive(date(2024, 1, 1), "HOOL", d("200"), "USD"),
            price_directive(date(2024, 1, 1), "USD", d("0.9"), "EUR"),
        ];
        let pm = build_price_map(&entries);
        let pos = Position {
            units: Amount::new(d("10"), "HOOL"),
            cost: Some(Cost {
                number: d("150"),
                currency: "USD".into(),
                date: date(2024, 1, 1),
                label: None,
            }),
        };
        let v = convert_position(&pos, "EUR", &pm, Some(date(2024, 6, 1)));
        assert_eq!(v, Amount::new(d("1800.0"), "EUR"));
    }
}
