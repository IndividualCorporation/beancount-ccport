//! Port of `beancount/core/interpolate.py` v3.2.2.

use std::collections::HashMap;

use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::convert::{get_weight, PostingLite};
use crate::core::data::{Directive, Meta, MetaValue, Posting, PostingCost, Transaction};
use crate::core::inventory::Inventory;
use crate::core::number::ZERO;
use chrono::NaiveDate;

/// Meta-data field appended to automatically inserted postings.
pub const AUTOMATIC_META: &str = "__automatic__";

/// Meta-data field appended to postings inserted to absorb rounding error.
pub const AUTOMATIC_RESIDUAL: &str = "__residual__";

/// Meta-data field added for the tolerances inferred for this entry.
pub const AUTOMATIC_TOLERANCES: &str = "__tolerances__";

/// `0.5` — the upper bound on a tolerance value.
fn maximum_tolerance() -> Decimal {
    Decimal::new(5, 1)
}

/// Upper bound on the user-specified coefficient digits of a tolerance.
pub const MAX_TOLERANCE_DIGITS: usize = 5;

/// Snapshot of upstream `options_map` fields that the tolerance code reads.
/// Pure-Rust booking can take this directly rather than threading a Python
/// dict through the pipeline.
#[derive(Debug, Clone)]
pub struct ToleranceOptions {
    pub use_cost: bool,
    pub tolerance_multiplier: Decimal,
    pub default_tolerances: HashMap<String, Decimal>,
}

impl Default for ToleranceOptions {
    fn default() -> Self {
        Self {
            use_cost: false,
            // Upstream default: `0.5`.
            tolerance_multiplier: Decimal::new(5, 1),
            default_tolerances: HashMap::new(),
        }
    }
}

/// Port of `interpolate.compute_residual`. Sums posting weights into an
/// `Inventory` and returns it. The `AUTOMATIC_RESIDUAL` meta filter is a
/// no-op in the pure-Rust pipeline (booking never inserts such postings
/// before `compute_residual`).
pub fn compute_residual(postings: &[PostingLite]) -> Inventory {
    let mut inv = Inventory::new();
    for p in postings {
        let w = get_weight(p);
        inv.add_amount(w, None);
    }
    inv
}

/// Port of `interpolate.is_tolerance_user_specified`. Returns true if the
/// tolerance's coefficient digit-count is below the heuristic threshold.
pub fn is_tolerance_user_specified(tolerance: Decimal) -> bool {
    // `rust_decimal` mantissa digits include trailing zeros only up to the
    // exponent; `to_string()` round-trips losslessly. We count the digits of
    // the absolute mantissa (i.e. ignore the decimal point and sign).
    let s = tolerance.normalize().mantissa().abs().to_string();
    s.len() < MAX_TOLERANCE_DIGITS
}

/// View of a posting that `infer_tolerances` inspects. Mirrors the subset of
/// upstream `Posting` that the function reads: optional units (None ≡ MISSING
/// at the Python level), and optional cost / price for the `use_cost`
/// extension. `auto_meta` mirrors `posting.meta[AUTOMATIC_META]` — set true
/// when the posting was synthesized by booking earlier in the pipeline.
#[derive(Debug, Clone)]
pub struct TolerancePosting<'a> {
    pub units: Option<&'a crate::core::amount::Amount>,
    pub cost: Option<&'a crate::core::position::Cost>,
    pub cost_spec: Option<(Option<Decimal>, Option<Decimal>, &'a str)>,
    pub price: Option<&'a crate::core::amount::Amount>,
    pub auto_meta: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum ToleranceMode {
    Max,
    Min,
}

/// Port of `interpolate.infer_tolerances`. Returns a per-currency tolerance
/// dict plus the "default" tolerance pulled from the `"*"` slot.
pub fn infer_tolerances(
    postings: &[TolerancePosting<'_>],
    options: &ToleranceOptions,
    mode: ToleranceMode,
) -> (HashMap<String, Decimal>, Decimal) {
    let agg = |a: Decimal, b: Decimal| match mode {
        ToleranceMode::Max => a.max(b),
        ToleranceMode::Min => a.min(b),
    };

    let mut seen_currencies = std::collections::HashSet::new();
    for p in postings {
        if let Some(units) = p.units {
            seen_currencies.insert(units.currency.clone());
        }
        if let Some(cost) = p.cost {
            seen_currencies.insert(cost.currency.clone());
        }
        if let Some((_, _, cur)) = &p.cost_spec {
            seen_currencies.insert((*cur).to_string());
        }
        if let Some(price) = p.price {
            seen_currencies.insert(price.currency.clone());
        }
    }

    let mut tolerances: HashMap<String, Decimal> = HashMap::new();
    let mut star_tolerance: Option<Decimal> = None;
    for (cur, tol) in &options.default_tolerances {
        if cur == "*" {
            star_tolerance = Some(*tol);
        } else if seen_currencies.contains(cur) {
            tolerances.insert(cur.clone(), *tol);
        }
    }

    let mut cost_tolerances: HashMap<String, Decimal> = HashMap::new();

    for p in postings {
        if p.auto_meta {
            continue;
        }
        let units = match p.units {
            Some(u) => u,
            None => continue,
        };
        let currency = units.currency.clone();
        let expo = units.number.scale();
        if expo == 0 {
            // Integer amount — does not contribute.
            continue;
        }
        // tolerance = (10^-expo) * multiplier
        let one_scaled = Decimal::new(1, expo);
        let tolerance = one_scaled * options.tolerance_multiplier;

        let entry = tolerances.entry(currency.clone()).or_insert(tolerance);
        *entry = agg(tolerance, *entry);

        if !options.use_cost {
            continue;
        }

        // Cost contribution.
        if let Some(cost) = p.cost {
            let cost_currency = cost.currency.clone();
            let cost_tolerance = (tolerance * cost.number).min(maximum_tolerance());
            *cost_tolerances.entry(cost_currency).or_insert(ZERO) += cost_tolerance;
        } else if let Some((number_total, number_per, cur)) = &p.cost_spec {
            let cost_currency = (*cur).to_string();
            let mut cost_tolerance = maximum_tolerance();
            for n in [number_total, number_per].iter() {
                if let Some(num) = **n {
                    cost_tolerance = cost_tolerance.min(tolerance * num);
                }
            }
            *cost_tolerances.entry(cost_currency).or_insert(ZERO) += cost_tolerance;
        }

        if let Some(price) = p.price {
            let price_currency = price.currency.clone();
            let price_tolerance = (tolerance * price.number).min(maximum_tolerance());
            *cost_tolerances.entry(price_currency).or_insert(ZERO) += price_tolerance;
        }
    }

    for (cur, tol) in cost_tolerances {
        let entry = tolerances.entry(cur).or_insert(tol);
        *entry = agg(tol, *entry);
    }

    let default = star_tolerance.unwrap_or(ZERO);
    (tolerances, default)
}

/// Port of `interpolate.quantize_with_tolerance`. If the resolved tolerance is
/// "user-specified" (low-digit), quantize `number` to the same scale as
/// `2 * tolerance`. Otherwise return `number` unchanged.
pub fn quantize_with_tolerance(
    tolerances: &HashMap<String, Decimal>,
    default: Decimal,
    currency: &str,
    number: Decimal,
) -> Decimal {
    let tolerance = tolerances.get(currency).copied().unwrap_or(default);
    if tolerance.is_zero() {
        return number;
    }
    let quantum = (tolerance * Decimal::TWO).normalize();
    if is_tolerance_user_specified(quantum) {
        // Quantize to the same scale as `quantum`, banker's rounding.
        let scale = quantum.scale();
        return number.round_dp_with_strategy(scale, rust_decimal::RoundingStrategy::MidpointNearestEven);
    }
    number
}

/// Port of `interpolate.get_residual_postings`. Creates negated postings into
/// `account_rounding` that, summed with the input residual, exactly cancel it.
/// Each new posting carries the `AUTOMATIC_META`/`AUTOMATIC_RESIDUAL` markers.
pub fn get_residual_postings(residual: &Inventory, account_rounding: &str) -> Vec<Posting> {
    let mut out: Vec<Posting> = Vec::new();
    for position in residual.iter() {
        let mut meta: Meta = Meta::new();
        meta.insert(AUTOMATIC_META.to_string(), MetaValue::Bool(true));
        meta.insert(AUTOMATIC_RESIDUAL.to_string(), MetaValue::Bool(true));
        out.push(Posting {
            account: account_rounding.to_string(),
            units: Some(Amount::new(
                -position.units.number,
                &position.units.currency,
            )),
            units_incomplete: None,
            cost: position.cost.as_ref().map(|c| PostingCost::Cost(c.clone())),
            price: None,
            price_incomplete: None,
            flag: None,
            meta: Some(meta),
        });
    }
    out
}

/// Port of `interpolate.fill_residual_posting`. Computes the residual of
/// `entry.postings`; if nonzero, returns a copy of `entry` with the residual
/// postings appended. Otherwise returns `entry` unchanged.
pub fn fill_residual_posting(entry: &Transaction, account_rounding: &str) -> Transaction {
    let lites: Vec<PostingLite> = entry
        .postings
        .iter()
        .filter_map(posting_lite_view)
        .collect();
    let residual = compute_residual(&lites);
    if residual.is_empty() {
        return entry.clone();
    }
    let mut new_postings = entry.postings.clone();
    new_postings.extend(get_residual_postings(&residual, account_rounding));
    Transaction {
        postings: new_postings,
        ..entry.clone()
    }
}

fn posting_lite_view(posting: &Posting) -> Option<PostingLite> {
    let units = posting.units.clone()?;
    let cost = match &posting.cost {
        Some(PostingCost::Cost(c)) => Some(c.clone()),
        _ => None,
    };
    Some(PostingLite {
        units,
        cost,
        price: posting.price.clone(),
    })
}

/// Port of `interpolate.compute_entries_balance`. Sums every posting whose
/// account starts with `prefix` (if given) across all `Transaction` entries
/// dated strictly before `date` (if given).
pub fn compute_entries_balance(
    entries: &[Directive],
    prefix: Option<&str>,
    date: Option<NaiveDate>,
) -> Inventory {
    let mut total = Inventory::new();
    for entry in entries {
        if let Some(d) = date {
            if entry.date() >= d {
                break;
            }
        }
        if let Directive::Transaction(t) = entry {
            for posting in &t.postings {
                if prefix.map_or(true, |p| posting.account.starts_with(p)) {
                    if let Some(pos_view) = posting_position(posting) {
                        total.add_position(&pos_view);
                    }
                }
            }
        }
    }
    total
}

fn posting_position(posting: &Posting) -> Option<crate::core::position::Position> {
    let units = posting.units.clone()?;
    let cost = match &posting.cost {
        Some(PostingCost::Cost(c)) => Some(c.clone()),
        _ => None,
    };
    Some(crate::core::position::Position { units, cost })
}

/// Port of `interpolate.compute_entry_context`. Returns `(before, after)`
/// maps from account name to its `Inventory` immediately before/after
/// `context_entry` is applied. Accounts considered are those referenced by
/// `context_entry` (plus any `additional_accounts`).
pub fn compute_entry_context(
    entries: &[Directive],
    context_entry: &Directive,
    additional_accounts: Option<&[String]>,
) -> (HashMap<String, Inventory>, HashMap<String, Inventory>) {
    let mut context_accounts: std::collections::BTreeSet<String> =
        crate::core::getters::get_entry_accounts(context_entry);
    if let Some(extra) = additional_accounts {
        for a in extra {
            context_accounts.insert(a.clone());
        }
    }

    let mut context_before: HashMap<String, Inventory> = HashMap::new();
    for entry in entries {
        if std::ptr::eq(entry, context_entry) {
            break;
        }
        if let Directive::Transaction(t) = entry {
            for posting in &t.postings {
                if !context_accounts.contains(&posting.account) {
                    continue;
                }
                if let Some(pos_view) = posting_position(posting) {
                    let bal = context_before.entry(posting.account.clone()).or_default();
                    bal.add_position(&pos_view);
                }
            }
        }
    }

    let mut context_after: HashMap<String, Inventory> = context_before
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Directive::Transaction(t) = context_entry {
        for posting in &t.postings {
            if let Some(pos_view) = posting_position(posting) {
                let bal = context_after.entry(posting.account.clone()).or_default();
                bal.add_position(&pos_view);
            }
        }
    }

    (context_before, context_after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{Directive, Posting, PostingCost, Transaction};
    use crate::core::position::{Cost, Position};
    use indexmap::IndexMap;
    use std::collections::BTreeSet;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn lite(n: &str, cur: &str) -> PostingLite {
        PostingLite {
            units: Amount::new(d(n), cur),
            cost: None,
            price: None,
        }
    }

    fn date(y: i32, m: u32, dd: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, dd).unwrap()
    }

    fn simple_posting(account: &str, n: &str, cur: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(n), cur)),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(date_: NaiveDate, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: IndexMap::new(),
            date: date_,
            flag: Some('*'),
            payee: None,
            narration: String::new(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings,
        })
    }

    // --- compute_residual --------------------------------------------------

    #[test]
    fn compute_residual_balanced_postings_is_empty() {
        let postings = vec![lite("100", "USD"), lite("-100", "USD")];
        let inv = compute_residual(&postings);
        assert!(inv.is_empty());
    }

    #[test]
    fn compute_residual_one_missing_returns_complement() {
        let postings = vec![lite("100", "USD"), lite("-30", "USD")];
        let inv = compute_residual(&postings);
        assert_eq!(inv.len(), 1);
        let pos = inv.iter().next().unwrap();
        assert_eq!(pos.units.number, d("70"));
        assert_eq!(pos.units.currency, "USD");
    }

    // --- quantize_with_tolerance ------------------------------------------

    #[test]
    fn quantize_with_tolerance_rounds_half_even() {
        let mut t = HashMap::new();
        t.insert("USD".to_string(), d("0.005"));
        assert_eq!(
            quantize_with_tolerance(&t, ZERO, "USD", d("1.255")),
            d("1.26")
        );
        assert_eq!(
            quantize_with_tolerance(&t, ZERO, "USD", d("1.265")),
            d("1.26")
        );
    }

    #[test]
    fn quantize_with_tolerance_zero_passes_through() {
        let mut t = HashMap::new();
        t.insert("USD".to_string(), d("0"));
        let n = d("1.234567");
        assert_eq!(quantize_with_tolerance(&t, ZERO, "USD", n), n);
    }

    // --- infer_tolerances --------------------------------------------------

    #[test]
    fn infer_tolerances_integer_amounts_skipped() {
        let a = Amount::new(d("100"), "USD");
        let b = Amount::new(d("-100"), "USD");
        let postings = vec![
            TolerancePosting {
                units: Some(&a),
                cost: None,
                cost_spec: None,
                price: None,
                auto_meta: false,
            },
            TolerancePosting {
                units: Some(&b),
                cost: None,
                cost_spec: None,
                price: None,
                auto_meta: false,
            },
        ];
        let (tolerances, default) = infer_tolerances(
            &postings,
            &ToleranceOptions::default(),
            ToleranceMode::Max,
        );
        assert!(tolerances.is_empty());
        assert_eq!(default, ZERO);
    }

    #[test]
    fn infer_tolerances_uses_smallest_digit_times_multiplier() {
        let a = Amount::new(d("100.50"), "USD");
        let postings = vec![TolerancePosting {
            units: Some(&a),
            cost: None,
            cost_spec: None,
            price: None,
            auto_meta: false,
        }];
        let (tolerances, _) =
            infer_tolerances(&postings, &ToleranceOptions::default(), ToleranceMode::Max);
        assert_eq!(tolerances.get("USD"), Some(&d("0.005")));
    }

    // --- get_residual_postings --------------------------------------------

    #[test]
    fn get_residual_postings_negates_each_position() {
        let mut inv = Inventory::new();
        inv.add_amount(Amount::new(d("0.05"), "USD"), None);
        let postings = get_residual_postings(&inv, "Equity:Rounding");
        assert_eq!(postings.len(), 1);
        assert_eq!(postings[0].account, "Equity:Rounding");
        assert_eq!(
            postings[0].units.as_ref().unwrap().number,
            d("-0.05")
        );
        assert_eq!(postings[0].units.as_ref().unwrap().currency, "USD");
        let meta = postings[0].meta.as_ref().unwrap();
        assert_eq!(meta.get(AUTOMATIC_META), Some(&MetaValue::Bool(true)));
        assert_eq!(meta.get(AUTOMATIC_RESIDUAL), Some(&MetaValue::Bool(true)));
    }

    #[test]
    fn get_residual_postings_preserves_cost() {
        let mut inv = Inventory::new();
        let cost = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: date(2024, 1, 1),
            label: None,
        };
        inv.add_amount(Amount::new(d("5"), "HOOL"), Some(cost.clone()));
        let postings = get_residual_postings(&inv, "Equity:Rounding");
        assert_eq!(postings.len(), 1);
        assert_eq!(
            postings[0].units.as_ref().unwrap(),
            &Amount::new(d("-5"), "HOOL")
        );
        match &postings[0].cost {
            Some(PostingCost::Cost(c)) => assert_eq!(c, &cost),
            _ => panic!("expected Cost"),
        }
    }

    // --- fill_residual_posting --------------------------------------------

    #[test]
    fn fill_residual_posting_balanced_is_unchanged() {
        let t = Transaction {
            meta: IndexMap::new(),
            date: date(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: String::new(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings: vec![
                simple_posting("Assets:Cash", "100", "USD"),
                simple_posting("Income:Other", "-100", "USD"),
            ],
        };
        let out = fill_residual_posting(&t, "Equity:Rounding");
        assert_eq!(out.postings.len(), 2);
    }

    #[test]
    fn fill_residual_posting_unbalanced_appends_residual() {
        let t = Transaction {
            meta: IndexMap::new(),
            date: date(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: String::new(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings: vec![
                simple_posting("Assets:Cash", "100", "USD"),
                simple_posting("Income:Other", "-99.95", "USD"),
            ],
        };
        let out = fill_residual_posting(&t, "Equity:Rounding");
        assert_eq!(out.postings.len(), 3);
        assert_eq!(out.postings[2].account, "Equity:Rounding");
        let amt = out.postings[2].units.as_ref().unwrap();
        assert_eq!(amt.number, d("-0.05"));
    }

    // --- compute_entries_balance ------------------------------------------

    #[test]
    fn compute_entries_balance_sums_all_postings() {
        let entries = vec![
            txn(
                date(2024, 1, 1),
                vec![
                    simple_posting("Assets:Cash", "100", "USD"),
                    simple_posting("Income:Other", "-100", "USD"),
                ],
            ),
            txn(
                date(2024, 1, 2),
                vec![
                    simple_posting("Assets:Cash", "50", "USD"),
                    simple_posting("Income:Other", "-50", "USD"),
                ],
            ),
        ];
        let bal = compute_entries_balance(&entries, None, None);
        // Net is zero across all currencies.
        assert!(bal.is_empty());
    }

    #[test]
    fn compute_entries_balance_filters_by_prefix() {
        let entries = vec![txn(
            date(2024, 1, 1),
            vec![
                simple_posting("Assets:Cash", "100", "USD"),
                simple_posting("Income:Other", "-100", "USD"),
            ],
        )];
        let bal = compute_entries_balance(&entries, Some("Assets"), None);
        assert_eq!(bal.len(), 1);
        let pos = bal.iter().next().unwrap();
        assert_eq!(pos.units.number, d("100"));
    }

    #[test]
    fn compute_entries_balance_filters_by_date() {
        let entries = vec![
            txn(
                date(2024, 1, 1),
                vec![simple_posting("Assets:Cash", "100", "USD")],
            ),
            txn(
                date(2024, 1, 10),
                vec![simple_posting("Assets:Cash", "50", "USD")],
            ),
        ];
        let bal = compute_entries_balance(&entries, Some("Assets"), Some(date(2024, 1, 5)));
        let pos = bal.iter().next().unwrap();
        assert_eq!(pos.units.number, d("100"));
    }

    // --- compute_entry_context --------------------------------------------

    #[test]
    fn compute_entry_context_before_and_after() {
        let e1 = txn(
            date(2024, 1, 1),
            vec![
                simple_posting("Assets:Cash", "100", "USD"),
                simple_posting("Income:Other", "-100", "USD"),
            ],
        );
        let e2 = txn(
            date(2024, 1, 2),
            vec![
                simple_posting("Assets:Cash", "30", "USD"),
                simple_posting("Income:Other", "-30", "USD"),
            ],
        );
        let entries = vec![e1, e2];
        let target = &entries[1];
        let (before, after) = compute_entry_context(&entries, target, None);
        assert_eq!(
            before.get("Assets:Cash").unwrap().iter().next().unwrap().units.number,
            d("100")
        );
        assert_eq!(
            after.get("Assets:Cash").unwrap().iter().next().unwrap().units.number,
            d("130")
        );
    }

    #[test]
    fn compute_entry_context_empty_before_for_first_entry() {
        let e1 = txn(
            date(2024, 1, 1),
            vec![
                simple_posting("Assets:Cash", "100", "USD"),
                simple_posting("Income:Other", "-100", "USD"),
            ],
        );
        let entries = vec![e1];
        let (before, after) = compute_entry_context(&entries, &entries[0], None);
        assert!(before.is_empty());
        assert_eq!(after.len(), 2);
    }

    // sanity: ensure Position parse round-trips (silence unused warnings)
    #[test]
    fn position_smoke() {
        let _ = Position {
            units: Amount::new(d("1"), "USD"),
            cost: None,
        };
    }
}
