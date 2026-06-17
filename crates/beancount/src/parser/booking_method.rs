//! Port of `beancount/parser/booking_method.py`. Pure Rust; no PyO3.

use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::booking_enum::Booking;
use crate::core::number::ZERO;
use crate::core::position::{Cost, Position};
use crate::parser::booking_errors::{AmbiguousMatchError, Meta};

/// The reducing request driving a booking method. Mirrors the subset of the
/// upstream `posting` argument that the booking methods inspect:
/// `units` (the requested reduction; sign indicates direction) and `account`
/// (only used for diagnostics in error messages — kept here for symmetry but
/// not yet referenced by any method, matching upstream).
#[derive(Debug, Clone)]
pub struct RequestedReduction {
    pub account: String,
    pub units: Amount,
}

/// A single booked reduction emitted by a booking method. Carries the matched
/// (units, cost) pair. The PyO3 boundary re-assembles this into a full
/// `Posting` by combining with the original reducing posting's `meta`,
/// `account`, `flag`, and `price` slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookedReduction {
    pub units: Amount,
    pub cost: Cost,
}

/// Which `Cost` attribute the xifo strategy sorts by.
#[derive(Debug, Clone, Copy)]
pub enum SortAttr {
    Date,
    Number,
}

fn sign_of(d: Decimal) -> Decimal {
    if d < ZERO {
        Decimal::NEGATIVE_ONE
    } else {
        Decimal::ONE
    }
}

/// Port of `_booking_method_xifo`. Shared core for FIFO/LIFO/HIFO.
///
/// Iterates the matching lots in `sortattr` order (`reverse=true` flips the
/// direction), consuming as much as needed to satisfy `request.units`. Returns
/// `(booked, booked_matches, errors, insufficient)`.
pub fn booking_method_xifo(
    request: &RequestedReduction,
    matches: &[Position],
    sortattr: SortAttr,
    reverse_order: bool,
) -> (
    Vec<BookedReduction>,
    Vec<Position>,
    Vec<AmbiguousMatchError>,
    bool,
) {
    let mut booked: Vec<BookedReduction> = Vec::new();
    let mut booked_matches: Vec<Position> = Vec::new();
    let errors: Vec<AmbiguousMatchError> = Vec::new();

    let sign = sign_of(request.units.number);
    let mut remaining = request.units.number.abs();

    let mut sorted: Vec<&Position> = matches.iter().collect();
    sorted.sort_by(|a, b| match sortattr {
        SortAttr::Date => a
            .cost
            .as_ref()
            .map(|c| c.date)
            .cmp(&b.cost.as_ref().map(|c| c.date)),
        SortAttr::Number => a
            .cost
            .as_ref()
            .map(|c| c.number)
            .cmp(&b.cost.as_ref().map(|c| c.number)),
    });
    if reverse_order {
        sorted.reverse();
    }

    for m in sorted {
        if remaining <= ZERO {
            break;
        }
        if m.units.number * sign > ZERO {
            continue;
        }
        let size = m.units.number.abs().min(remaining);
        let cost = m
            .cost
            .clone()
            .expect("xifo: matched lot must carry a Cost");
        booked.push(BookedReduction {
            units: Amount::new(size * sign, &m.units.currency),
            cost,
        });
        booked_matches.push(m.clone());
        remaining -= size;
    }

    let insufficient = remaining > ZERO;
    (booked, booked_matches, errors, insufficient)
}

/// Port of `booking_method_STRICT`. Single-match exact strategy.
pub fn booking_method_strict(
    request: &RequestedReduction,
    matches: &[Position],
    entry_meta: Meta,
) -> (
    Vec<BookedReduction>,
    Vec<Position>,
    Vec<AmbiguousMatchError>,
    bool,
) {
    let mut booked: Vec<BookedReduction> = Vec::new();
    let mut booked_matches: Vec<Position> = Vec::new();
    let mut errors: Vec<AmbiguousMatchError> = Vec::new();
    let mut insufficient = false;

    if matches.len() > 1 {
        let sum_matches: Decimal = matches.iter().map(|p| p.units.number).sum();
        if sum_matches == -request.units.number {
            for m in matches {
                let cost = m
                    .cost
                    .clone()
                    .expect("strict: matched lot must carry a Cost");
                booked.push(BookedReduction {
                    units: Amount::new(-m.units.number, &m.units.currency),
                    cost,
                });
                booked_matches.push(m.clone());
            }
        } else {
            errors.push(AmbiguousMatchError::new(
                entry_meta,
                format!(
                    "Ambiguous matches for \"{} {}\"",
                    request.units.number, request.units.currency
                ),
            ));
        }
    } else if matches.len() == 1 {
        let m = &matches[0];
        let sign = sign_of(request.units.number);
        let number = m.units.number.abs().min(request.units.number.abs());
        let match_units = Amount::new(number * sign, &m.units.currency);
        let cost = m
            .cost
            .clone()
            .expect("strict: matched lot must carry a Cost");
        insufficient = match_units.number != request.units.number;
        booked.push(BookedReduction {
            units: match_units,
            cost,
        });
        booked_matches.push(m.clone());
    }

    (booked, booked_matches, errors, insufficient)
}

/// Port of `booking_method_STRICT_WITH_SIZE`.
pub fn booking_method_strict_with_size(
    request: &RequestedReduction,
    matches: &[Position],
    entry_meta: Meta,
) -> (
    Vec<BookedReduction>,
    Vec<Position>,
    Vec<AmbiguousMatchError>,
    bool,
) {
    let (mut booked, mut booked_matches, mut errors, mut insufficient) =
        booking_method_strict(request, matches, entry_meta.clone());

    if !errors.is_empty() && matches.len() > 1 {
        let target = -request.units.number;
        let mut matching: Vec<&Position> = matches
            .iter()
            .filter(|m| m.units.number == target)
            .collect();
        if !matching.is_empty() {
            matching.sort_by_key(|m| {
                m.cost
                    .as_ref()
                    .expect("strict_with_size: matched lot must carry a Cost")
                    .date
            });
            let m = matching[0];
            let cost = m
                .cost
                .clone()
                .expect("strict_with_size: matched lot must carry a Cost");
            booked.push(BookedReduction {
                units: Amount::new(-m.units.number, &m.units.currency),
                cost,
            });
            booked_matches.push(m.clone());
            insufficient = false;
            errors.clear();
        }
    }

    (booked, booked_matches, errors, insufficient)
}

/// Port of `booking_method_NONE`. Bypass: emits no booked reductions and no
/// matched lots, never errors, never insufficient. The caller is expected to
/// thread the original posting through unchanged.
pub fn booking_method_none(
    _request: &RequestedReduction,
    _matches: &[Position],
) -> (
    Vec<BookedReduction>,
    Vec<Position>,
    Vec<AmbiguousMatchError>,
    bool,
) {
    (Vec::new(), Vec::new(), Vec::new(), false)
}

/// Port of `booking_method_AVERAGE`. Upstream raises a single
/// `AmbiguousMatchError("AVERAGE method is not supported")`; we mirror that.
pub fn booking_method_average(
    _request: &RequestedReduction,
    _matches: &[Position],
    entry_meta: Meta,
) -> (
    Vec<BookedReduction>,
    Vec<Position>,
    Vec<AmbiguousMatchError>,
    bool,
) {
    let errors = vec![AmbiguousMatchError::new(
        entry_meta,
        "AVERAGE method is not supported",
    )];
    (Vec::new(), Vec::new(), errors, false)
}

/// Port of `handle_ambiguous_matches`. Dispatches to the booking strategy
/// keyed by `method`, then appends an `insufficient`-shaped error mirroring
/// upstream's `Not enough lots to reduce ...` message.
pub fn handle_ambiguous_matches(
    request: &RequestedReduction,
    matches: &[Position],
    method: Booking,
    entry_meta: Meta,
) -> (
    Vec<BookedReduction>,
    Vec<Position>,
    Vec<AmbiguousMatchError>,
) {
    assert!(
        !matches.is_empty(),
        "handle_ambiguous_matches: empty matches"
    );

    let (booked, booked_matches, mut errors, insufficient) = match method {
        Booking::Strict => booking_method_strict(request, matches, entry_meta.clone()),
        Booking::StrictWithSize => {
            booking_method_strict_with_size(request, matches, entry_meta.clone())
        }
        Booking::Fifo => booking_method_xifo(request, matches, SortAttr::Date, false),
        Booking::Lifo => booking_method_xifo(request, matches, SortAttr::Date, true),
        Booking::Hifo => booking_method_xifo(request, matches, SortAttr::Number, true),
        Booking::None_ => booking_method_none(request, matches),
        Booking::Average => booking_method_average(request, matches, entry_meta.clone()),
    };

    if insufficient {
        errors.push(AmbiguousMatchError::new(
            entry_meta,
            format!(
                "Not enough lots to reduce \"{} {}\"",
                request.units.number, request.units.currency
            ),
        ));
    }

    (booked, booked_matches, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn date(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn lot(units: Decimal, cur: &str, cost_num: Decimal, cost_cur: &str, d: NaiveDate) -> Position {
        Position {
            units: Amount::new(units, cur),
            cost: Some(Cost {
                number: cost_num,
                currency: cost_cur.into(),
                date: d,
                label: None,
            }),
        }
    }

    fn req(n: Decimal, cur: &str) -> RequestedReduction {
        RequestedReduction {
            account: "Assets:HOOL".into(),
            units: Amount::new(n, cur),
        }
    }

    // --- xifo ---------------------------------------------------------------

    #[test]
    fn fifo_picks_oldest_first() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, matched, errors, insufficient) =
            booking_method_xifo(&req(d("-3"), "HOOL"), &[a.clone(), b], SortAttr::Date, false);
        assert!(errors.is_empty());
        assert!(!insufficient);
        assert_eq!(booked.len(), 1);
        assert_eq!(booked[0].units.number, d("-3"));
        assert_eq!(booked[0].cost.number, d("100"));
        assert_eq!(matched[0], a);
    }

    #[test]
    fn lifo_picks_newest_first() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, matched, _, insufficient) =
            booking_method_xifo(&req(d("-3"), "HOOL"), &[a, b.clone()], SortAttr::Date, true);
        assert!(!insufficient);
        assert_eq!(booked[0].cost.number, d("110"));
        assert_eq!(matched[0], b);
    }

    #[test]
    fn hifo_picks_highest_cost_first() {
        let cheap = lot(d("5"), "HOOL", d("90"), "USD", date(2024, 1, 1));
        let dear = lot(d("5"), "HOOL", d("150"), "USD", date(2024, 1, 2));
        let mid = lot(d("5"), "HOOL", d("120"), "USD", date(2024, 1, 3));
        let (booked, _, _, insufficient) = booking_method_xifo(
            &req(d("-3"), "HOOL"),
            &[cheap, dear.clone(), mid],
            SortAttr::Number,
            true,
        );
        assert!(!insufficient);
        assert_eq!(booked[0].cost.number, d("150"));
    }

    #[test]
    fn xifo_consumes_multiple_lots() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, _, _, insufficient) =
            booking_method_xifo(&req(d("-8"), "HOOL"), &[a, b], SortAttr::Date, false);
        assert!(!insufficient);
        assert_eq!(booked.len(), 2);
        assert_eq!(booked[0].units.number, d("-5"));
        assert_eq!(booked[0].cost.number, d("100"));
        assert_eq!(booked[1].units.number, d("-3"));
        assert_eq!(booked[1].cost.number, d("110"));
    }

    #[test]
    fn xifo_insufficient_lots() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (booked, _, _, insufficient) =
            booking_method_xifo(&req(d("-100"), "HOOL"), &[a], SortAttr::Date, false);
        assert!(insufficient);
        assert_eq!(booked[0].units.number, d("-5"));
    }

    // --- strict -------------------------------------------------------------

    #[test]
    fn strict_single_match_full_reduction() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (booked, matched, errors, insufficient) =
            booking_method_strict(&req(d("-5"), "HOOL"), std::slice::from_ref(&a), Meta::default());
        assert!(errors.is_empty());
        assert!(!insufficient);
        assert_eq!(booked.len(), 1);
        assert_eq!(booked[0].units.number, d("-5"));
        assert_eq!(matched[0], a);
    }

    #[test]
    fn strict_single_match_insufficient_flag() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (booked, _, errors, insufficient) =
            booking_method_strict(&req(d("-10"), "HOOL"), &[a], Meta::default());
        assert!(errors.is_empty());
        assert!(insufficient);
        assert_eq!(booked[0].units.number, d("-5"));
    }

    #[test]
    fn strict_multi_match_fails_with_ambiguity() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, _, errors, _) =
            booking_method_strict(&req(d("-3"), "HOOL"), &[a, b], Meta::default());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Ambiguous matches"));
        assert!(booked.is_empty());
    }

    #[test]
    fn strict_multi_match_sum_equal_consumes_all() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, matched, errors, _) =
            booking_method_strict(&req(d("-10"), "HOOL"), &[a, b], Meta::default());
        assert!(errors.is_empty());
        assert_eq!(booked.len(), 2);
        assert_eq!(matched.len(), 2);
        assert_eq!(booked[0].units.number, d("-5"));
        assert_eq!(booked[1].units.number, d("-5"));
    }

    // --- strict_with_size ---------------------------------------------------

    #[test]
    fn strict_with_size_picks_oldest_on_tie() {
        // Mirrors fixtures/booking_methods/strict_with_size.beancount.
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 2));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 3));
        let (booked, matched, errors, insufficient) = booking_method_strict_with_size(
            &req(d("-5"), "HOOL"),
            &[a, b],
            Meta::default(),
        );
        // strict path succeeds first because abs(req) == |single match| holds
        // when the requested size equals one match, BUT len(matches) > 1 so
        // strict reports Ambiguous. strict_with_size disambiguates by size.
        assert!(errors.is_empty());
        assert!(!insufficient);
        assert_eq!(booked.len(), 1);
        assert_eq!(booked[0].cost.date, date(2024, 1, 2)); // oldest lot
        assert_eq!(matched[0].cost.as_ref().unwrap().date, date(2024, 1, 2));
    }

    #[test]
    fn strict_with_size_no_size_match_keeps_ambiguity_error() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 2));
        let b = lot(d("7"), "HOOL", d("110"), "USD", date(2024, 1, 3));
        let (_, _, errors, _) = booking_method_strict_with_size(
            &req(d("-3"), "HOOL"),
            &[a, b],
            Meta::default(),
        );
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Ambiguous matches"));
    }

    // --- none / average -----------------------------------------------------

    #[test]
    fn none_returns_empty_no_errors() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (booked, matched, errors, insufficient) =
            booking_method_none(&req(d("-3"), "HOOL"), &[a]);
        assert!(booked.is_empty());
        assert!(matched.is_empty());
        assert!(errors.is_empty());
        assert!(!insufficient);
    }

    #[test]
    fn average_returns_not_supported_error() {
        // Captured upstream behavior from fixtures/booking_methods/average_not_supported.beancount.
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (_, _, errors) = handle_ambiguous_matches(
            &req(d("-3"), "HOOL"),
            &[a],
            Booking::Average,
            Meta::default(),
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "AVERAGE method is not supported");
    }

    // --- dispatcher ---------------------------------------------------------

    #[test]
    fn dispatcher_fifo_matches_xifo_date_forward() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, _, errors) = handle_ambiguous_matches(
            &req(d("-3"), "HOOL"),
            &[a, b],
            Booking::Fifo,
            Meta::default(),
        );
        assert!(errors.is_empty());
        assert_eq!(booked[0].cost.number, d("100"));
    }

    #[test]
    fn dispatcher_lifo_matches_xifo_date_reverse() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 2));
        let (booked, _, errors) = handle_ambiguous_matches(
            &req(d("-3"), "HOOL"),
            &[a, b],
            Booking::Lifo,
            Meta::default(),
        );
        assert!(errors.is_empty());
        assert_eq!(booked[0].cost.number, d("110"));
    }

    #[test]
    fn dispatcher_hifo_matches_xifo_number_reverse() {
        let a = lot(d("5"), "HOOL", d("90"), "USD", date(2024, 1, 1));
        let b = lot(d("5"), "HOOL", d("150"), "USD", date(2024, 1, 2));
        let (booked, _, errors) = handle_ambiguous_matches(
            &req(d("-3"), "HOOL"),
            &[a, b],
            Booking::Hifo,
            Meta::default(),
        );
        assert!(errors.is_empty());
        assert_eq!(booked[0].cost.number, d("150"));
    }

    #[test]
    fn dispatcher_strict_with_size_uses_strict_first() {
        // Golden parity with fixtures/booking_methods/strict_with_size.beancount.
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 2));
        let b = lot(d("5"), "HOOL", d("110"), "USD", date(2024, 1, 3));
        let (booked, _, errors) = handle_ambiguous_matches(
            &req(d("-5"), "HOOL"),
            &[a, b],
            Booking::StrictWithSize,
            Meta::default(),
        );
        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(booked.len(), 1);
        assert_eq!(booked[0].cost.date, date(2024, 1, 2));
        assert_eq!(booked[0].cost.number, d("100"));
    }

    #[test]
    fn dispatcher_insufficient_appends_not_enough_lots_error() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (_, _, errors) = handle_ambiguous_matches(
            &req(d("-100"), "HOOL"),
            &[a],
            Booking::Fifo,
            Meta::default(),
        );
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Not enough lots to reduce"));
    }

    #[test]
    fn dispatcher_none_returns_empty() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (booked, matched, errors) = handle_ambiguous_matches(
            &req(d("-3"), "HOOL"),
            &[a],
            Booking::None_,
            Meta::default(),
        );
        assert!(booked.is_empty());
        assert!(matched.is_empty());
        assert!(errors.is_empty());
    }

    #[test]
    fn dispatcher_strict_single_match() {
        let a = lot(d("5"), "HOOL", d("100"), "USD", date(2024, 1, 1));
        let (booked, _, errors) = handle_ambiguous_matches(
            &req(d("-3"), "HOOL"),
            &[a],
            Booking::Strict,
            Meta::default(),
        );
        assert!(errors.is_empty());
        assert_eq!(booked[0].units.number, d("-3"));
    }
}
