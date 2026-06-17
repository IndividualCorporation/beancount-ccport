//! Port of `beancount/parser/booking.py`. Top-level booking entry point.

use std::collections::HashMap;

use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::booking_enum::Booking;
use crate::core::inventory::Inventory;
use crate::core::number::{Number, ZERO};
use crate::core::position::{Cost, CostSpec};
use crate::parser::booking_errors::{AnyBookingError, BookingError, Meta};
use crate::parser::booking_full::{
    book as booking_full_book, BookingAmount, BookingCost, BookingTransaction,
};

/// Port of `booking.book`. Top-level entry point: applies `booking_full.book`
/// and then runs `validate_missing_eliminated` over the result. Returns
/// `(entries, errors)` where `errors` includes both booking-pipeline errors
/// and the post-pass "Transaction has incomplete elements" errors.
///
/// Per-account booking methods are taken from `methods` if present; otherwise
/// `default_method` is used. Upstream's `Open` directive carries the booking
/// override; here the caller is expected to have walked the entry stream and
/// pre-populated `methods` before calling this function.
pub fn book(
    entries: Vec<BookingTransaction>,
    methods: &HashMap<String, Booking>,
    default_method: Booking,
    initial_balances: Option<HashMap<String, Inventory>>,
    tolerances: &HashMap<String, Decimal>,
) -> (Vec<BookingTransaction>, Vec<AnyBookingError>) {
    let (entries, mut errors) = booking_full_book(
        entries,
        methods,
        default_method,
        initial_balances,
        tolerances,
    );
    let missing_errors = validate_missing_eliminated(&entries);
    for e in missing_errors {
        errors.push(AnyBookingError::Booking(e));
    }
    (entries, errors)
}

/// Port of `booking.validate_missing_eliminated`. Returns a `BookingError`
/// for any transaction whose postings still carry MISSING-shaped values
/// after booking + interpolation. In the pure-Rust pipeline, a `BookingCost`
/// whose `Spec` variant survives is also flagged (we treat any
/// post-interpolation `Spec` as "incomplete").
pub fn validate_missing_eliminated(entries: &[BookingTransaction]) -> Vec<BookingError> {
    use crate::parser::booking_full::{BookingCostSpec, CurrencySlot};
    let mut errors = Vec::new();
    for entry in entries {
        for posting in &entry.postings {
            // Mirror upstream's `MISSING in (units.number, units.currency)`:
            // only fires when an actual MISSING sentinel survives. `None`
            // currency is *not* upstream MISSING; that's the absent-slot case
            // which upstream tolerates here. (We treat `BookingAmount::Some`
            // with `currency: None` as upstream's plain None — not MISSING —
            // because the carrier collapses both at categorize_by_currency
            // time. `AllMissing` is the upstream `units is MISSING` case.)
            let units_missing = match &posting.units {
                BookingAmount::AllMissing => true,
                BookingAmount::Some { number, .. } => {
                    matches!(number, Number::Missing)
                }
            };
            // Mirror upstream's
            // `cost is not None and MISSING in (cost.number, cost.currency,
            // cost.date, cost.label)`. A `BookingCost::Spec` survives when a
            // currency-group's booking failed and the original spec was
            // preserved. Most such specs have plain `None` slots (not
            // `Missing`); those should NOT trigger this check (upstream
            // doesn't either — `MISSING in (None, ...)` is False in Python).
            let cost_missing = match &posting.cost {
                None => false,
                Some(BookingCost::Cost(_)) => false,
                Some(BookingCost::Missing) => true,
                Some(BookingCost::Spec(BookingCostSpec {
                    number_per,
                    number_total,
                    currency,
                    ..
                })) => {
                    matches!(number_per, Some(Number::Missing))
                        || matches!(number_total, Some(Number::Missing))
                        || matches!(currency, Some(CurrencySlot::Missing))
                }
            };
            if units_missing || cost_missing {
                errors.push(BookingError::new(
                    entry.meta.clone(),
                    "Transaction has incomplete elements",
                ));
                break;
            }
        }
    }
    errors
}

/// Port of `booking.convert_spec_to_cost`. Resolves a `CostSpec` to a `Cost`
/// using the units. Returns `Ok(None)` if the spec carries no cost
/// information at all; returns `Ok(Some(Cost))` once the per-unit number can
/// be unambiguously computed; returns `Err(message)` when the resolution
/// would produce a negative cost or zero units (the upstream `ValueError`
/// paths).
pub fn convert_spec_to_cost(
    units: &Amount,
    cost_spec: Option<&CostSpec>,
) -> Result<Option<Cost>, String> {
    let cs = match cost_spec {
        Some(c) => c,
        None => return Ok(None),
    };

    // Both number slots `None` ≈ upstream's `(number_per is MISSING AND
    // number_total is None)` — nothing to resolve.
    if cs.number_per.is_none() && cs.number_total.is_none() {
        return Ok(None);
    }

    let unit_cost = if let Some(total) = cs.number_total {
        let units_num = units.number;
        if units_num == ZERO {
            return Err(format!("Amount is zero: \"{} {}\"", units.number, units.currency));
        }
        let cost_total = total + cs.number_per.unwrap_or(ZERO) * units_num;
        cost_total / units_num.abs()
    } else {
        cs.number_per.unwrap_or(ZERO)
    };

    if unit_cost < ZERO {
        return Err(format!("Cost is negative: \"{} {}\"", unit_cost, cs.currency.as_deref().unwrap_or("?")));
    }

    let currency = match &cs.currency {
        Some(c) => c.clone(),
        None => return Ok(None),
    };

    Ok(Some(Cost {
        number: unit_cost,
        currency,
        date: cs.date.unwrap_or_else(|| chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()),
        label: cs.label.clone(),
    }))
}

/// Port of `booking.convert_lot_specs_to_lots`. Walks a list of
/// `BookingTransaction`s, replacing each posting's `CostSpec` with a fully
/// resolved `Cost` where possible. Postings whose spec is unresolvable get
/// their cost set to `None` and a `BookingError` is emitted. This is the
/// "simple method" booking path used by some upstream tests.
pub fn convert_lot_specs_to_lots(
    entries: Vec<BookingTransaction>,
) -> (Vec<BookingTransaction>, Vec<BookingError>) {
    let mut new_entries = Vec::with_capacity(entries.len());
    let mut errors = Vec::new();
    for entry in entries {
        let mut new_postings = Vec::with_capacity(entry.postings.len());
        for posting in entry.postings {
            // Pull the spec — if it's `Cost(...)` already, pass through.
            let cost_spec: Option<CostSpec> = match &posting.cost {
                Some(BookingCost::Spec(s)) => {
                    let currency = match &s.currency {
                        Some(crate::parser::booking_full::CurrencySlot::Currency(c)) => {
                            Some(c.clone())
                        }
                        _ => None,
                    };
                    Some(CostSpec {
                        number_per: s.number_per.and_then(|n| n.as_decimal()),
                        number_total: s.number_total.and_then(|n| n.as_decimal()),
                        currency,
                        date: s.date,
                        label: s.label.clone(),
                        merge: s.merge,
                    })
                }
                _ => None,
            };
            let units = match &posting.units {
                BookingAmount::Some {
                    number: Number::Real(n),
                    currency: Some(c),
                } => Some(Amount::new(*n, c)),
                _ => None,
            };

            let mut new_posting = posting;
            if let (Some(units), Some(spec)) = (units, cost_spec.as_ref()) {
                match convert_spec_to_cost(&units, Some(spec)) {
                    Ok(Some(c)) => {
                        new_posting.cost = Some(BookingCost::Cost(c));
                    }
                    Ok(None) => {
                        new_posting.cost = None;
                        if spec.number_per.is_some() || spec.number_total.is_some() {
                            errors.push(BookingError::new(
                                entry.meta.clone(),
                                "Cost syntax not supported; cost spec ignored",
                            ));
                        }
                    }
                    Err(msg) => {
                        errors.push(BookingError::new(entry.meta.clone(), msg));
                        new_posting.cost = None;
                    }
                }
            }
            new_postings.push(new_posting);
        }
        new_entries.push(BookingTransaction {
            meta: entry.meta,
            date: entry.date,
            postings: new_postings,
            tolerances: entry.tolerances,
        });
    }
    (new_entries, errors)
}

/// Sink-style accessor for the `Meta` type so unused-imports lints stay quiet
/// even when the consumer doesn't construct one directly.
#[allow(dead_code)]
fn _meta_sink(m: Meta) -> Meta {
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::parser::booking_errors::Meta;
    use crate::parser::booking_full::{BookingAmount, BookingPosting, BookingTransaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn date(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn p(account: &str, n: &str, cur: &str) -> BookingPosting {
        BookingPosting {
            meta: Meta::default(),
            account: account.into(),
            units: BookingAmount::Some {
                number: Number::Real(d(n)),
                currency: Some(cur.into()),
            },
            cost: None,
            price: None,
        }
    }

    #[test]
    fn book_balanced_transaction_has_no_errors() {
        let tx = BookingTransaction {
            meta: Meta::default(),
            date: date(2024, 1, 1),
            postings: vec![p("Assets:Cash", "100", "USD"), p("Income:Salary", "-100", "USD")],
            tolerances: HashMap::new(),
        };
        let methods: HashMap<String, Booking> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (entries, errors) = book(vec![tx], &methods, Booking::Strict, None, &tolerances);
        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn validate_missing_eliminated_flags_remaining_missing_units() {
        let bad = BookingTransaction {
            meta: Meta::default(),
            date: date(2024, 1, 1),
            postings: vec![BookingPosting {
                meta: Meta::default(),
                account: "Assets:Cash".into(),
                units: BookingAmount::AllMissing,
                cost: None,
                price: None,
            }],
            tolerances: HashMap::new(),
        };
        let errors = validate_missing_eliminated(&[bad]);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("incomplete"));
    }

    #[test]
    fn validate_missing_eliminated_clean_transaction_no_errors() {
        let good = BookingTransaction {
            meta: Meta::default(),
            date: date(2024, 1, 1),
            postings: vec![p("Assets:Cash", "100", "USD")],
            tolerances: HashMap::new(),
        };
        let errors = validate_missing_eliminated(&[good]);
        assert!(errors.is_empty());
    }

    // touch `Amount` so unused-import doesn't bite tests
    #[allow(dead_code)]
    fn _unused() -> Amount {
        Amount::new(d("1"), "USD")
    }

    // --- convert_spec_to_cost / convert_lot_specs_to_lots ------------------

    #[test]
    fn convert_spec_to_cost_with_negative_cost_returns_err() {
        let spec = CostSpec {
            number_per: Some(d("-200")),
            number_total: None,
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(d("10"), "HOOL");
        let result = convert_spec_to_cost(&units, Some(&spec));
        assert!(matches!(result, Err(ref s) if s.contains("negative")));
    }

    #[test]
    fn convert_spec_to_cost_resolves_per_unit() {
        let spec = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: Some("USD".into()),
            date: Some(date(2024, 1, 1)),
            label: None,
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        let cost = convert_spec_to_cost(&units, Some(&spec)).unwrap().unwrap();
        assert_eq!(cost.number, d("100"));
        assert_eq!(cost.currency, "USD");
        assert_eq!(cost.date, date(2024, 1, 1));
    }

    #[test]
    fn convert_lot_specs_to_lots_resolves_in_a_transaction() {
        let posting = BookingPosting {
            meta: Meta::default(),
            account: "Assets:Investments".into(),
            units: BookingAmount::Some {
                number: Number::Real(d("5")),
                currency: Some("HOOL".into()),
            },
            cost: Some(BookingCost::Spec(crate::parser::booking_full::BookingCostSpec {
                number_per: Some(Number::Real(d("100"))),
                number_total: None,
                currency: Some(crate::parser::booking_full::CurrencySlot::Currency("USD".into())),
                date: Some(date(2024, 1, 1)),
                label: None,
                merge: None,
            })),
            price: None,
        };
        let tx = BookingTransaction {
            meta: Meta::default(),
            date: date(2024, 1, 1),
            postings: vec![posting],
            tolerances: HashMap::new(),
        };
        let (entries, errors) = convert_lot_specs_to_lots(vec![tx]);
        assert!(errors.is_empty());
        match &entries[0].postings[0].cost {
            Some(BookingCost::Cost(c)) => assert_eq!(c.number, d("100")),
            _ => panic!("expected resolved Cost"),
        }
    }
}
