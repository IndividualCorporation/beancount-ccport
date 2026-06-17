//! Port of `beancount/core/position.py`. Subset M2 needs.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::cmp::Ordering;

use crate::core::amount::Amount;
use crate::core::number::{Number, ZERO};

/// A CostSpec currency slot: either the MISSING sentinel, an absent value, or
/// a concrete currency string. Preserving MISSING separately from None matters
/// because the booking pipeline branches on `cost.currency is MISSING`, and
/// the directive-stream round-trip must re-emit the original sentinel.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CurrencyOpt {
    Missing,
    None,
    Set(String),
}

/// A CostSpec that preserves MISSING separately from None on each slot, used
/// for the PyO3 boundary round-trip. `CostSpec` (above) collapses MISSING to
/// `None` for the pure-Rust pipeline; this carrier does not.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsCostSpec {
    pub number_per: Option<Number>,
    pub number_total: Option<Number>,
    pub currency: CurrencyOpt,
    pub date: Option<NaiveDate>,
    pub label: Option<String>,
    pub merge: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cost {
    pub number: Decimal,
    pub currency: String,
    pub date: NaiveDate,
    pub label: Option<String>,
}

/// Partially-specified cost on a posting prior to booking. Mirrors upstream
/// CostSpec NamedTuple.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CostSpec {
    pub number_per: Option<Decimal>,
    pub number_total: Option<Decimal>,
    pub currency: Option<String>,
    pub date: Option<NaiveDate>,
    pub label: Option<String>,
    pub merge: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Position {
    pub units: Amount,
    pub cost: Option<Cost>,
}

const CURRENCY_ORDER: &[&str] = &["USD", "EUR", "JPY", "CAD", "GBP", "AUD", "NZD", "CHF"];

impl Position {
    pub fn negated(&self) -> Position {
        Position {
            units: Amount::new(-self.units.number, &self.units.currency),
            cost: self.cost.clone(),
        }
    }

    /// Port of upstream `Position.sortkey()`. Used for inventory stringification
    /// and for stable iteration order in inventory.split().
    pub fn sortkey(&self) -> (usize, Decimal, String, Decimal) {
        let ncurrencies = CURRENCY_ORDER.len();
        let order_units = CURRENCY_ORDER
            .iter()
            .position(|c| *c == self.units.currency)
            .unwrap_or(ncurrencies + self.units.currency.len());
        let (cost_number, cost_currency) = match &self.cost {
            Some(c) => (c.number, c.currency.clone()),
            None => (ZERO, String::new()),
        };
        (order_units, cost_number, cost_currency, self.units.number)
    }
}

impl Position {
    /// Render the position using the given formatter. When `detail` is true,
    /// the cost's date and label are appended inside the `{...}` braces.
    pub fn to_string_with(
        &self,
        dformat: &crate::core::display_context::DisplayFormatter,
        detail: bool,
    ) -> String {
        let units_s = self.units.to_string_with(dformat);
        match &self.cost {
            None => units_s,
            Some(c) => {
                let cost_amt = Amount::new(c.number, &c.currency);
                let cost_s = cost_amt.to_string_with(dformat);
                if detail {
                    let mut s = format!("{} {{{}}}", units_s, cost_s);
                    if c.date != NaiveDate::default() {
                        s.insert_str(
                            s.len() - 1,
                            &format!(", {}", c.date.format("%Y-%m-%d")),
                        );
                    }
                    if let Some(label) = &c.label {
                        s.insert_str(s.len() - 1, &format!(", \"{}\"", label));
                    }
                    s
                } else {
                    format!("{} {{{}}}", units_s, cost_s)
                }
            }
        }
    }
}

impl std::fmt::Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        use crate::core::display_context::default_formatter;
        write!(f, "{}", self.to_string_with(default_formatter(), true))
    }
}

impl CostSpec {
    /// True when every field of the cost spec has been filled in.
    pub fn is_complete(&self) -> bool {
        self.number_per.is_some()
            && self.number_total.is_some()
            && self.currency.is_some()
            && self.date.is_some()
            && self.label.is_some()
            && self.merge.is_some()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PositionParseError {
    #[error("invalid position: {0}")]
    Invalid(String),
}

impl std::str::FromStr for Position {
    type Err = PositionParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        use crate::core::amount::AmountParseError;
        let trimmed = s.trim();
        if let Some(idx) = trimmed.find(" {") {
            let units_s = &trimmed[..idx];
            let rest = &trimmed[idx + 2..];
            let end = rest
                .find('}')
                .ok_or_else(|| PositionParseError::Invalid(s.into()))?;
            let cost_body = &rest[..end];
            let units: Amount = units_s
                .parse()
                .map_err(|e: AmountParseError| PositionParseError::Invalid(e.to_string()))?;
            let mut parts = cost_body.split(',').map(|p| p.trim());
            let cost_amt: Amount = parts
                .next()
                .unwrap()
                .parse()
                .map_err(|e: AmountParseError| PositionParseError::Invalid(e.to_string()))?;
            let mut date = NaiveDate::default();
            let mut label: Option<String> = None;
            for part in parts {
                if let Ok(d) = NaiveDate::parse_from_str(part, "%Y-%m-%d") {
                    date = d;
                } else if part.starts_with('"') && part.ends_with('"') {
                    label = Some(part[1..part.len() - 1].to_string());
                }
            }
            Ok(Position {
                units,
                cost: Some(Cost {
                    number: cost_amt.number,
                    currency: cost_amt.currency,
                    date,
                    label,
                }),
            })
        } else {
            let units: Amount = trimmed
                .parse()
                .map_err(|e: AmountParseError| PositionParseError::Invalid(e.to_string()))?;
            Ok(Position { units, cost: None })
        }
    }
}

impl PartialOrd for Position {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Position {
    fn cmp(&self, other: &Self) -> Ordering {
        self.sortkey().cmp(&other.sortkey())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn cost_eq_full() {
        let c1 = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            label: None,
        };
        let c2 = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            label: None,
        };
        assert_eq!(c1, c2);
    }

    #[test]
    fn costspec_partial() {
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        assert_eq!(cs.number_per, Some(d("100")));
        assert!(cs.date.is_none());
    }

    #[test]
    fn position_neg_keeps_cost() {
        let a = crate::core::amount::Amount::new(d("5"), "HOOL");
        let cost = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            label: None,
        };
        let pos = Position {
            units: a,
            cost: Some(cost.clone()),
        };
        let neg = pos.negated();
        assert_eq!(neg.units.number, d("-5"));
        assert_eq!(neg.cost.as_ref().unwrap(), &cost);
    }

    #[test]
    fn position_sortkey_orders_major_currencies_first() {
        let usd = Position {
            units: crate::core::amount::Amount::new(d("1"), "USD"),
            cost: None,
        };
        let xyz = Position {
            units: crate::core::amount::Amount::new(d("1"), "XYZ"),
            cost: None,
        };
        let k_usd = usd.sortkey();
        let k_xyz = xyz.sortkey();
        assert!(k_usd < k_xyz, "USD should sort before XYZ");
    }

    #[test]
    fn position_from_str_no_cost() {
        let p: Position = "10.00 USD".parse().unwrap();
        assert_eq!(p.units.number, d("10.00"));
        assert_eq!(p.units.currency, "USD");
        assert!(p.cost.is_none());
    }

    #[test]
    fn position_from_str_with_cost() {
        let p: Position = "10 HOOL {523.45 USD, 2024-01-01}".parse().unwrap();
        assert_eq!(p.units.currency, "HOOL");
        let c = p.cost.unwrap();
        assert_eq!(c.currency, "USD");
        assert_eq!(c.number, d("523.45"));
        assert_eq!(c.date, NaiveDate::from_ymd_opt(2024, 1, 1).unwrap());
    }

    #[test]
    fn position_display_units_and_cost() {
        let p = Position {
            units: crate::core::amount::Amount::new(d("10"), "HOOL"),
            cost: None,
        };
        assert_eq!(p.to_string(), "10 HOOL");
        let p2 = Position {
            units: crate::core::amount::Amount::new(d("10"), "HOOL"),
            cost: Some(Cost {
                number: d("523.45"),
                currency: "USD".into(),
                date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
                label: None,
            }),
        };
        assert_eq!(p2.to_string(), "10 HOOL {523.45 USD, 2024-01-01}");
    }

    #[test]
    fn costspec_is_complete() {
        let incomplete = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        assert!(!incomplete.is_complete());
        let complete = CostSpec {
            number_per: Some(d("100")),
            number_total: Some(d("0")),
            currency: Some("USD".into()),
            date: Some(NaiveDate::from_ymd_opt(2024, 1, 1).unwrap()),
            label: Some("lot".into()),
            merge: Some(false),
        };
        assert!(complete.is_complete());
    }
}
