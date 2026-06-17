//! Mirrors `beancount/parser/booking_full.py`. Pure-Rust booking pipeline
//! pieces; the PyO3 boundary lives in `booking_convert`.

use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::booking_enum::Booking;
use crate::core::convert::PostingLite;
use crate::core::inventory::Inventory;
use crate::core::number::{Number, ZERO};
use crate::core::position::{Cost, CostSpec, Position};
use crate::parser::booking_errors::{
    AmbiguousMatchError, AnyBookingError, InterpolationError, Meta, ReductionError,
};
use crate::parser::booking_method::{handle_ambiguous_matches, RequestedReduction};
use crate::parser::interpolate_helpers::{compute_residual, quantize_with_tolerance};

/// Port of `booking_full.compute_cost_number`. Returns the per-unit cost,
/// or None if the cost cannot be fully determined. The pure-Rust `CostSpec`
/// already collapses upstream's `MISSING` sentinel to `None`; both `None`
/// shapes are treated as "unknown" here.
pub fn compute_cost_number(cs: &CostSpec, units: &Amount) -> Option<Decimal> {
    let number_per = cs.number_per?;
    let total = cs.number_total;
    let units_abs = units.number.abs();
    match total {
        Some(total) => {
            if units_abs == Decimal::ZERO {
                return None;
            }
            let cost_total = total + number_per * units_abs;
            Some(cost_total / units_abs)
        }
        None => Some(number_per),
    }
}

/// Port of `convert_costspec_to_cost`. Resolves a CostSpec to a Cost using
/// the units amount; returns None if the cost cannot be fully resolved.
pub fn convert_costspec_to_cost(
    units: &Amount,
    cs: &CostSpec,
    txn_date: NaiveDate,
) -> Option<Cost> {
    let n = compute_cost_number(cs, units)?;
    let currency = cs.currency.clone()?;
    let date = cs.date.unwrap_or(txn_date);
    Some(Cost {
        number: n,
        currency,
        date,
        label: cs.label.clone(),
    })
}

// ---------------------------------------------------------------------------
// categorize_by_currency / replace_currencies
// ---------------------------------------------------------------------------

/// Pure-Rust analogue of upstream's `Posting` NamedTuple, with MISSING-aware
/// slots. The PyO3 boundary keeps its richer `RsPosting` (with opaque Python
/// pass-through fields); this shape is what the pure booking pipeline operates
/// on. Each of `units`, `cost`, and `price` is `None` when the slot is `None`
/// in Python *and* when the slot held MISSING; the MISSING-vs-None distinction
/// is reified inside `BookingAmount`, `BookingCost`, etc. so categorization
/// and replacement can preserve it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookingPosting {
    pub meta: Meta,
    pub account: String,
    pub units: BookingAmount,
    pub cost: Option<BookingCost>,
    pub price: Option<BookingAmount>,
}

/// Pure-Rust amount with MISSING-aware number and currency slots. Used only
/// inside the booking pipeline; the PyO3 boundary materializes one of these
/// from upstream's `Amount(number, currency)` shape where number may be
/// MISSING and currency may be MISSING.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookingAmount {
    /// Upstream `units is MISSING` — the whole amount is the MISSING sentinel.
    AllMissing,
    /// Concrete amount with possibly-MISSING number and currency.
    Some {
        number: Number,
        currency: Option<String>,
    },
}

impl BookingAmount {
    pub fn currency(&self) -> Option<&str> {
        match self {
            BookingAmount::AllMissing => None,
            BookingAmount::Some { currency, .. } => currency.as_deref(),
        }
    }
    /// True iff this amount is upstream's MISSING sentinel.
    pub fn is_all_missing(&self) -> bool {
        matches!(self, BookingAmount::AllMissing)
    }
}

/// Pure-Rust cost-or-spec for the booking pipeline. Mirrors the
/// `posting.cost is MISSING / None / CostSpec / Cost` upstream shapes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookingCost {
    /// Upstream `posting.cost is MISSING`.
    Missing,
    /// Concrete CostSpec (may carry MISSING in any field via Option-shaped slots).
    Spec(BookingCostSpec),
    /// Already-booked Cost.
    Cost(Cost),
}

impl BookingCost {
    pub fn currency(&self) -> Option<&str> {
        match self {
            BookingCost::Missing => None,
            BookingCost::Spec(s) => match &s.currency {
                Some(CurrencySlot::Currency(c)) => Some(c.as_str()),
                _ => None,
            },
            BookingCost::Cost(c) => Some(c.currency.as_str()),
        }
    }
    /// True iff the currency slot is upstream's MISSING sentinel.
    fn currency_is_missing(&self) -> bool {
        matches!(
            self,
            BookingCost::Spec(BookingCostSpec {
                currency: Some(CurrencySlot::Missing),
                ..
            })
        )
    }
}

/// CostSpec with MISSING-aware fields, used inside the booking pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BookingCostSpec {
    pub number_per: Option<Number>,
    pub number_total: Option<Number>,
    pub currency: Option<CurrencySlot>,
    pub date: Option<NaiveDate>,
    pub label: Option<String>,
    pub merge: Option<bool>,
}

/// A currency slot may be absent (`None`), MISSING (the upstream sentinel),
/// or a concrete currency string. The MISSING-vs-None distinction is what
/// drives the categorization algorithm's "infer from balance" branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurrencySlot {
    Missing,
    Currency(String),
}

/// Port of `booking_full.CategorizationError` NamedTuple. The `entry` slot
/// is omitted (carrier semantics mirror `AmbiguousMatchError` — see
/// `booking_errors`); the PyO3 boundary re-attaches the upstream Transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategorizationError {
    pub source: Meta,
    pub message: String,
}

impl CategorizationError {
    pub fn new(source: Meta, message: impl Into<String>) -> Self {
        Self {
            source,
            message: message.into(),
        }
    }
}

/// Port of `booking_full.Refer` NamedTuple. Records a posting's resolved
/// currency triple plus its original index in the transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refer {
    pub index: usize,
    pub units_currency: Option<CurrencySlot>,
    pub cost_currency: Option<CurrencySlot>,
    pub price_currency: Option<CurrencySlot>,
}

/// Port of `booking_full.get_bucket_currency`. Returns the concrete currency
/// string for this refer's bucket, or `None` if no concrete currency has been
/// resolved yet.
pub fn get_bucket_currency(refer: &Refer) -> Option<String> {
    if let Some(CurrencySlot::Currency(c)) = &refer.cost_currency {
        return Some(c.clone());
    }
    if let Some(CurrencySlot::Currency(c)) = &refer.price_currency {
        return Some(c.clone());
    }
    if refer.cost_currency.is_none() && refer.price_currency.is_none() {
        if let Some(CurrencySlot::Currency(c)) = &refer.units_currency {
            return Some(c.clone());
        }
    }
    None
}

/// Port of `booking_full.categorize_by_currency`. Groups postings by the
/// currency they declare (or that we can infer from the others / from the
/// account balance), preparing them for per-currency interpolation. The
/// returned groups are ordered by the index of the first posting that
/// bucketed into each currency — matches upstream's `sortdict` behavior.
pub fn categorize_by_currency(
    postings: &[BookingPosting],
    balances: &HashMap<String, Inventory>,
) -> (Vec<(String, Vec<Refer>)>, Vec<CategorizationError>) {
    let mut errors: Vec<CategorizationError> = Vec::new();
    let mut groups: HashMap<String, Vec<Refer>> = HashMap::new();
    let mut sortdict: HashMap<String, usize> = HashMap::new();
    let mut auto_postings: Vec<Refer> = Vec::new();
    let mut unknown: Vec<Refer> = Vec::new();

    for (index, posting) in postings.iter().enumerate() {
        let units = &posting.units;
        let cost = posting.cost.as_ref();
        let price = posting.price.as_ref();

        let units_currency: Option<CurrencySlot> = match units {
            BookingAmount::AllMissing => None,
            BookingAmount::Some { currency, .. } => match currency {
                Some(c) => Some(CurrencySlot::Currency(c.clone())),
                None => Some(CurrencySlot::Missing),
            },
        };
        let mut cost_currency: Option<CurrencySlot> = match cost {
            None => None,
            Some(BookingCost::Missing) => None,
            Some(BookingCost::Spec(s)) => s.currency.clone(),
            Some(BookingCost::Cost(c)) => Some(CurrencySlot::Currency(c.currency.clone())),
        };
        let mut price_currency: Option<CurrencySlot> = match price {
            None => None,
            Some(BookingAmount::AllMissing) => None,
            Some(BookingAmount::Some { currency, .. }) => match currency {
                Some(c) => Some(CurrencySlot::Currency(c.clone())),
                None => Some(CurrencySlot::Missing),
            },
        };

        // cost-currency / price-currency must agree when both are present.
        let cost_is_missing = matches!(cost_currency, Some(CurrencySlot::Missing));
        let price_is_missing = matches!(price_currency, Some(CurrencySlot::Missing));
        let price_concrete = match &price_currency {
            Some(CurrencySlot::Currency(c)) => Some(c.clone()),
            _ => None,
        };
        let cost_concrete = match &cost_currency {
            Some(CurrencySlot::Currency(c)) => Some(c.clone()),
            _ => None,
        };
        if cost_is_missing {
            if let Some(c) = price_concrete.clone() {
                cost_currency = Some(CurrencySlot::Currency(c));
            }
        }
        if price_is_missing {
            if let Some(c) = cost_concrete.clone() {
                price_currency = Some(CurrencySlot::Currency(c));
            }
        }

        let refer = Refer {
            index,
            units_currency,
            cost_currency,
            price_currency,
        };

        // Auto-postings: units is MISSING and there's no price currency at all.
        let is_auto = units.is_all_missing() && refer.price_currency.is_none();
        if is_auto {
            auto_postings.push(refer);
        } else if let Some(currency) = get_bucket_currency(&refer) {
            sortdict.entry(currency.clone()).or_insert(index);
            groups.entry(currency).or_default().push(refer);
        } else {
            unknown.push(refer);
        }
    }

    // Single-unknown + single-bucket → infer.
    if unknown.len() == 1 && groups.len() == 1 {
        let mut refer = unknown.pop().unwrap();
        let other_currency = groups.keys().next().cloned().unwrap();
        let cost_concrete = matches!(refer.cost_currency, Some(CurrencySlot::Currency(_)));
        let price_concrete = matches!(refer.price_currency, Some(CurrencySlot::Currency(_)));
        if !cost_concrete && refer.cost_currency.is_none()
            && !price_concrete && refer.price_currency.is_none()
        {
            // Both cost and price are absent — infer the units currency.
            refer.units_currency = Some(CurrencySlot::Currency(other_currency.clone()));
        } else {
            if matches!(refer.price_currency, Some(CurrencySlot::Missing)) {
                refer.price_currency = Some(CurrencySlot::Currency(other_currency.clone()));
            }
            if matches!(refer.cost_currency, Some(CurrencySlot::Missing)) {
                refer.cost_currency = Some(CurrencySlot::Currency(other_currency.clone()));
            }
        }
        let currency = get_bucket_currency(&refer).expect("single-bucket inference must resolve");
        sortdict.entry(currency.clone()).or_insert(refer.index);
        groups.entry(currency).or_default().push(refer);
    }

    // Try to resolve the rest of the unknowns from the account inventory.
    let remaining_unknown = std::mem::take(&mut unknown);
    for mut refer in remaining_unknown {
        let posting = &postings[refer.index];
        let balance = balances.get(&posting.account);
        let empty = Inventory::new();
        let balance = balance.unwrap_or(&empty);

        if matches!(refer.units_currency, Some(CurrencySlot::Missing)) {
            let cs = balance.currencies();
            if cs.len() == 1 {
                let c = cs.into_iter().next().unwrap();
                refer.units_currency = Some(CurrencySlot::Currency(c));
            }
        }
        let cost_missing = matches!(refer.cost_currency, Some(CurrencySlot::Missing));
        let price_missing = matches!(refer.price_currency, Some(CurrencySlot::Missing));
        if cost_missing || price_missing {
            let ccs = balance.cost_currencies();
            if ccs.len() == 1 {
                let c = ccs.into_iter().next().unwrap();
                if price_missing {
                    refer.price_currency = Some(CurrencySlot::Currency(c.clone()));
                }
                if cost_missing {
                    refer.cost_currency = Some(CurrencySlot::Currency(c));
                }
            }
        }

        if let Some(currency) = get_bucket_currency(&refer) {
            sortdict.entry(currency.clone()).or_insert(refer.index);
            groups.entry(currency).or_default().push(refer);
        } else {
            errors.push(CategorizationError::new(
                posting.meta.clone(),
                format!("Failed to categorize posting {}", refer.index + 1),
            ));
        }
    }

    // Fill in still-missing units currencies from the account balance, where
    // we bucketed via the cost or price currency.
    for refers in groups.values_mut() {
        for refer in refers.iter_mut() {
            if matches!(refer.units_currency, Some(CurrencySlot::Missing)) {
                let posting = &postings[refer.index];
                if let Some(balance) = balances.get(&posting.account) {
                    let cs = balance.currencies();
                    if cs.len() == 1 {
                        let c = cs.into_iter().next().unwrap();
                        refer.units_currency = Some(CurrencySlot::Currency(c));
                    }
                }
            }
        }
    }

    // Auto-postings: at most one allowed; replicate it into every bucket.
    if auto_postings.len() > 1 {
        let last = auto_postings.last().unwrap();
        let posting = &postings[last.index];
        errors.push(CategorizationError::new(
            posting.meta.clone(),
            "You may not have more than one auto-posting per currency",
        ));
        auto_postings.truncate(1);
    }
    for refer in &auto_postings {
        for (currency, glist) in groups.iter_mut() {
            sortdict.entry(currency.clone()).or_insert(refer.index);
            glist.push(Refer {
                index: refer.index,
                units_currency: Some(CurrencySlot::Currency(currency.clone())),
                cost_currency: None,
                price_currency: None,
            });
        }
    }

    // Emit errors for any unresolved MISSING slots that remain.
    for refers in groups.values() {
        for refer in refers {
            let posting = &postings[refer.index];
            for (slot, name) in [
                (&refer.units_currency, "units"),
                (&refer.cost_currency, "cost"),
                (&refer.price_currency, "price"),
            ] {
                if matches!(slot, Some(CurrencySlot::Missing)) {
                    errors.push(CategorizationError::new(
                        posting.meta.clone(),
                        format!("Could not resolve {} currency", name),
                    ));
                }
            }
        }
    }

    let mut sorted_groups: Vec<(String, Vec<Refer>)> = groups.into_iter().collect();
    sorted_groups.sort_by_key(|(c, _)| sortdict[c]);
    (sorted_groups, errors)
}

/// Port of `booking_full.replace_currencies`. Applies the results of
/// `categorize_by_currency` to materialize per-bucket lists of postings with
/// every MISSING-currency slot overwritten by the resolved value.
pub fn replace_currencies(
    postings: &[BookingPosting],
    refer_groups: &[(String, Vec<Refer>)],
) -> Vec<(String, Vec<BookingPosting>)> {
    let mut new_groups: Vec<(String, Vec<BookingPosting>)> = Vec::with_capacity(refer_groups.len());
    for (currency, refers) in refer_groups {
        let mut sorted = refers.clone();
        sorted.sort_by_key(|r| r.index);
        let mut new_postings: Vec<BookingPosting> = Vec::with_capacity(sorted.len());
        for refer in &sorted {
            let mut posting = postings[refer.index].clone();
            if posting.units.is_all_missing() {
                let resolved = match &refer.units_currency {
                    Some(CurrencySlot::Currency(c)) => Some(c.clone()),
                    _ => None,
                };
                posting.units = BookingAmount::Some {
                    number: Number::Missing,
                    currency: resolved,
                };
            } else {
                if let BookingAmount::Some { number, currency } = &posting.units {
                    if currency.is_none() {
                        if let Some(CurrencySlot::Currency(c)) = &refer.units_currency {
                            posting.units = BookingAmount::Some {
                                number: *number,
                                currency: Some(c.clone()),
                            };
                        }
                    }
                }
                if let Some(cost) = posting.cost.as_mut() {
                    if cost.currency_is_missing() {
                        if let Some(CurrencySlot::Currency(c)) = &refer.cost_currency {
                            if let BookingCost::Spec(spec) = cost {
                                spec.currency = Some(CurrencySlot::Currency(c.clone()));
                            }
                        }
                    }
                }
                if let Some(BookingAmount::Some { number, currency }) = posting.price.clone() {
                    if currency.is_none() {
                        if let Some(CurrencySlot::Currency(c)) = &refer.price_currency {
                            posting.price = Some(BookingAmount::Some {
                                number,
                                currency: Some(c.clone()),
                            });
                        }
                    }
                }
            }
            new_postings.push(posting);
        }
        new_groups.push((currency.clone(), new_postings));
    }
    new_groups
}

// ---------------------------------------------------------------------------
// book_reductions
// ---------------------------------------------------------------------------

/// Convert a pure-Rust `BookingCostSpec` into a `core::position::CostSpec`,
/// collapsing MISSING-slotted currency to `None`. The MISSING distinction is
/// not preserved past this point — booking has already matched, so any
/// remaining `None` currency is functionally identical to `MISSING`.
fn booking_costspec_to_costspec(spec: &BookingCostSpec) -> CostSpec {
    let currency = match &spec.currency {
        Some(CurrencySlot::Currency(c)) => Some(c.clone()),
        _ => None,
    };
    CostSpec {
        number_per: spec.number_per.and_then(|n| n.as_decimal()),
        number_total: spec.number_total.and_then(|n| n.as_decimal()),
        currency,
        date: spec.date,
        label: spec.label.clone(),
        merge: spec.merge,
    }
}

/// Port of `booking_full.book_reductions`. Drives `handle_ambiguous_matches`
/// over each reducing posting in a per-currency group, replacing each
/// posting's `CostSpec` with the matched `Cost`. Augmenting postings flow
/// through unchanged, except that their `CostSpec.date` is filled in from the
/// transaction date when absent.
///
/// Returns `(booked_postings, reduction_errors, ambiguous_errors)`. On any
/// `ReductionError` or `AmbiguousMatchError`, returns empty postings — upstream
/// treats those as irreconcilable and drops the whole group.
pub fn book_reductions(
    txn_date: NaiveDate,
    txn_meta: Meta,
    group_postings: &[BookingPosting],
    balances: &HashMap<String, Inventory>,
    methods: &HashMap<String, Booking>,
    default_method: Booking,
) -> (Vec<BookingPosting>, Vec<ReductionError>, Vec<AmbiguousMatchError>) {
    let mut reduction_errors: Vec<ReductionError> = Vec::new();
    let mut ambi_errors: Vec<AmbiguousMatchError> = Vec::new();
    let mut booked_postings: Vec<BookingPosting> = Vec::new();
    let mut local_balances: HashMap<String, Inventory> = HashMap::new();
    let empty = Inventory::new();

    for posting in group_postings {
        let account = &posting.account;
        let units = &posting.units;
        let costspec = posting.cost.as_ref();

        if !local_balances.contains_key(account) {
            let previous = balances.get(account).cloned().unwrap_or_else(|| empty.clone());
            local_balances.insert(account.clone(), previous);
        }

        // Not held at cost OR units number is MISSING → pass through.
        let units_number_missing = match units {
            BookingAmount::AllMissing => true,
            BookingAmount::Some { number, .. } => number.is_missing(),
        };

        let is_held_at_cost = matches!(
            costspec,
            Some(BookingCost::Spec(_)) | Some(BookingCost::Cost(_)) | Some(BookingCost::Missing)
        );

        if !is_held_at_cost || units_number_missing {
            booked_postings.push(posting.clone());
            continue;
        }

        let method = methods.get(account).copied().unwrap_or(default_method);

        // Compose the units `Amount` to ask the inventory whether this is a
        // reduction. Reductions require both a concrete number and currency;
        // augmentations may have either MISSING.
        let units_concrete: Option<Amount> = match units {
            BookingAmount::Some {
                number: Number::Real(n),
                currency: Some(c),
            } => Some(Amount::new(*n, c)),
            _ => None,
        };
        let balance = local_balances.get(account).unwrap();
        let is_reduction = method != Booking::None_
            && units_concrete
                .as_ref()
                .map(|u| balance.is_reduced_by(u))
                .unwrap_or(false);

        if is_reduction {
            let req_units = units_concrete
                .clone()
                .expect("reduction posting must have concrete units");
            // Compute the explicit cost number if the CostSpec gives us one.
            let cost_number = match costspec {
                Some(BookingCost::Spec(s)) => {
                    let core_spec = booking_costspec_to_costspec(s);
                    compute_cost_number(&core_spec, &req_units)
                }
                Some(BookingCost::Cost(c)) => Some(c.number),
                _ => None,
            };
            let cost_currency_concrete: Option<String> = match costspec {
                Some(BookingCost::Spec(s)) => match &s.currency {
                    Some(CurrencySlot::Currency(c)) => Some(c.clone()),
                    _ => None,
                },
                Some(BookingCost::Cost(c)) => Some(c.currency.clone()),
                _ => None,
            };
            let cost_date_concrete: Option<NaiveDate> = match costspec {
                Some(BookingCost::Spec(s)) => s.date,
                Some(BookingCost::Cost(c)) => Some(c.date),
                _ => None,
            };
            let cost_label_concrete: Option<&str> = match costspec {
                Some(BookingCost::Spec(s)) => s.label.as_deref(),
                Some(BookingCost::Cost(c)) => c.label.as_deref(),
                _ => None,
            };

            // Collect matching lots from the running balance.
            let mut matches: Vec<Position> = Vec::new();
            for pos in balance.iter() {
                if !req_units.currency.is_empty()
                    && pos.units.currency != req_units.currency
                {
                    continue;
                }
                let pos_cost = match &pos.cost {
                    Some(c) => c,
                    None => continue, // skip non-at-cost positions
                };
                if let Some(cn) = cost_number {
                    if pos_cost.number != cn {
                        continue;
                    }
                }
                if let Some(cc) = &cost_currency_concrete {
                    if &pos_cost.currency != cc {
                        continue;
                    }
                }
                if let Some(cd) = cost_date_concrete {
                    if pos_cost.date != cd {
                        continue;
                    }
                }
                if let Some(cl) = cost_label_concrete {
                    if pos_cost.label.as_deref() != Some(cl) {
                        continue;
                    }
                }
                matches.push(pos.clone());
            }

            if matches.is_empty() {
                reduction_errors.push(ReductionError::new(
                    txn_meta.clone(),
                    format!(
                        "No position matches \"{} {}\" against balance",
                        req_units.number, req_units.currency
                    ),
                ));
                return (Vec::new(), reduction_errors, ambi_errors);
            }

            let request = RequestedReduction {
                account: account.clone(),
                units: req_units.clone(),
            };
            let (booked, _matched, errors) =
                handle_ambiguous_matches(&request, &matches, method, txn_meta.clone());
            if !errors.is_empty() {
                ambi_errors.extend(errors);
                return (Vec::new(), reduction_errors, ambi_errors);
            }

            // Emit one BookingPosting per booked reduction, replacing
            // CostSpec with the resolved Cost. Update the local balance.
            for br in &booked {
                let new_posting = BookingPosting {
                    meta: posting.meta.clone(),
                    account: account.clone(),
                    units: BookingAmount::Some {
                        number: Number::Real(br.units.number),
                        currency: Some(br.units.currency.clone()),
                    },
                    cost: Some(BookingCost::Cost(br.cost.clone())),
                    price: posting.price.clone(),
                };
                booked_postings.push(new_posting);
                let local = local_balances.get_mut(account).unwrap();
                local.add_amount(br.units.clone(), Some(br.cost.clone()));
            }
        } else {
            // Augmentation: leave CostSpec in place, but inject the txn date
            // when none is set.
            let mut new_posting = posting.clone();
            if let Some(BookingCost::Spec(spec)) = new_posting.cost.as_mut() {
                if spec.date.is_none() {
                    spec.date = Some(txn_date);
                }
            }
            booked_postings.push(new_posting);
        }
    }

    (booked_postings, reduction_errors, ambi_errors)
}

// ---------------------------------------------------------------------------
// interpolate_group
// ---------------------------------------------------------------------------

/// Port of `booking_full.MissingType` enum. Identifies which slot of an
/// incomplete posting needs to be interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingType {
    Units,
    CostPer,
    CostTotal,
    Price,
}

/// Convert a `BookingPosting` whose cost is a `BookingCost::Spec` (with no
/// MISSING-number slots) into one whose cost is a fully resolved
/// `BookingCost::Cost`. Mirrors `convert_costspec_to_cost` at the posting
/// level. Postings whose cost is `None`, `Missing`, or already `Cost(...)`
/// are returned unchanged.
fn convert_costspec_to_cost_posting(p: &BookingPosting) -> BookingPosting {
    let spec = match &p.cost {
        Some(BookingCost::Spec(s)) => s.clone(),
        _ => return p.clone(),
    };
    let units_amount = match &p.units {
        BookingAmount::Some {
            number: Number::Real(n),
            currency: Some(c),
        } => Amount::new(*n, c),
        _ => return p.clone(),
    };
    let number_per = spec.number_per.and_then(|n| n.as_decimal());
    let number_total = spec.number_total.and_then(|n| n.as_decimal());
    let unit_cost: Option<Decimal> = if let Some(total) = number_total {
        let abs_units = units_amount.number.abs();
        if abs_units == ZERO {
            None
        } else {
            let cost_total = total + number_per.unwrap_or(ZERO) * abs_units;
            Some(cost_total / abs_units)
        }
    } else {
        number_per
    };
    let currency = match &spec.currency {
        Some(CurrencySlot::Currency(c)) => c.clone(),
        _ => return p.clone(),
    };
    let unit_cost = match unit_cost {
        Some(c) => c,
        None => return p.clone(),
    };
    let mut new_posting = p.clone();
    new_posting.cost = Some(BookingCost::Cost(Cost {
        number: unit_cost,
        currency,
        date: spec.date.unwrap_or_else(|| {
            // unreachable for booked postings — caller ensures CostSpec.date
            // has been filled by book_reductions. Use epoch as a last resort.
            NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()
        }),
        label: spec.label.clone(),
    }));
    new_posting
}

/// Build a `PostingLite` view of a `BookingPosting`. Returns None if the
/// posting is incomplete enough that `get_weight` would be meaningless.
fn posting_lite(p: &BookingPosting) -> Option<PostingLite> {
    let units = match &p.units {
        BookingAmount::Some {
            number: Number::Real(n),
            currency: Some(c),
        } => Amount::new(*n, c),
        _ => return None,
    };
    let cost = match &p.cost {
        Some(BookingCost::Cost(c)) => Some(c.clone()),
        Some(BookingCost::Spec(_)) | Some(BookingCost::Missing) => None,
        None => None,
    };
    let price = match &p.price {
        Some(BookingAmount::Some {
            number: Number::Real(n),
            currency: Some(c),
        }) => Some(Amount::new(*n, c)),
        _ => None,
    };
    Some(PostingLite { units, cost, price })
}

/// Port of `booking_full.interpolate_group`. Inspects a per-currency group
/// of postings, identifies the (at most one) interpolation point, and fills
/// in the missing slot from the residual.
///
/// Returns `(out_postings, interpolation_errors, interpolated_flag)`.
pub fn interpolate_group(
    postings: &[BookingPosting],
    _balances: &HashMap<String, Inventory>,
    currency: &str,
    tolerances: &HashMap<String, Decimal>,
) -> (Vec<BookingPosting>, Vec<InterpolationError>, bool) {
    let mut errors: Vec<InterpolationError> = Vec::new();

    // First pass: identify incomplete slots.
    let mut incomplete: Vec<(MissingType, usize)> = Vec::new();
    for (index, posting) in postings.iter().enumerate() {
        if let BookingAmount::Some { number: Number::Missing, .. } = posting.units {
            incomplete.push((MissingType::Units, index));
        }
        if let Some(BookingCost::Spec(s)) = &posting.cost {
            if matches!(s.number_per, Some(Number::Missing)) {
                incomplete.push((MissingType::CostPer, index));
            }
            if matches!(s.number_total, Some(Number::Missing)) {
                incomplete.push((MissingType::CostTotal, index));
            }
        }
        if let Some(BookingAmount::Some { number: Number::Missing, .. }) = &posting.price {
            incomplete.push((MissingType::Price, index));
        }
    }

    if incomplete.is_empty() {
        // Just resolve any remaining CostSpec → Cost.
        let out: Vec<BookingPosting> = postings
            .iter()
            .map(convert_costspec_to_cost_posting)
            .collect();
        return finalize_group(out, errors);
    }

    if incomplete.len() > 1 {
        let (_, idx) = incomplete[0];
        errors.push(InterpolationError::new(
            postings[idx].meta.clone(),
            format!("Too many missing numbers for currency group '{}'", currency),
        ));
        return (Vec::new(), errors, false);
    }

    let (missing, index) = incomplete[0];
    let incomplete_posting = postings[index].clone();

    // Convert all other postings' CostSpec → Cost; keep incomplete one as-is.
    let mut new_postings: Vec<BookingPosting> = postings
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == index {
                p.clone()
            } else {
                convert_costspec_to_cost_posting(p)
            }
        })
        .collect();

    // Compute residual on the others.
    let lite: Vec<PostingLite> = new_postings
        .iter()
        .enumerate()
        .filter_map(|(i, p)| if i == index { None } else { posting_lite(p) })
        .collect();
    let residual = compute_residual(&lite);

    let (weight, weight_currency): (Decimal, String) = if !residual.is_empty() {
        let respos = residual.iter().next().unwrap().clone();
        (-respos.units.number.round_dp(25), respos.units.currency.clone())
    } else {
        (ZERO, currency.to_string())
    };

    let new_posting: Option<BookingPosting> = match missing {
        MissingType::Units => interpolate_units(
            &incomplete_posting,
            weight,
            &weight_currency,
            tolerances,
            &mut errors,
        ),
        MissingType::CostPer => interpolate_cost_per(
            &incomplete_posting,
            weight,
            &weight_currency,
            &mut errors,
        ),
        MissingType::CostTotal => interpolate_cost_total(
            &incomplete_posting,
            weight,
            &weight_currency,
            &mut errors,
        ),
        MissingType::Price => interpolate_price(
            &incomplete_posting,
            weight,
            &weight_currency,
            &mut errors,
        ),
    };

    let interpolated_flag = new_posting.is_some();
    if !errors.is_empty() {
        return (postings.to_vec(), errors, true);
    }

    match new_posting {
        Some(np) => {
            new_postings[index] = convert_costspec_to_cost_posting(&np);
        }
        None => {
            new_postings.remove(index);
        }
    }

    let (out, errs, _) = finalize_group(new_postings, errors);
    (out, errs, interpolated_flag)
}

fn finalize_group(
    postings: Vec<BookingPosting>,
    mut errors: Vec<InterpolationError>,
) -> (Vec<BookingPosting>, Vec<InterpolationError>, bool) {
    for posting in &postings {
        if let Some(BookingCost::Cost(c)) = &posting.cost {
            if let BookingAmount::Some { number: Number::Real(n), .. } = &posting.units {
                if *n == ZERO {
                    errors.push(InterpolationError::new(
                        posting.meta.clone(),
                        format!(
                            "Amount is zero: \"{}\"",
                            match &posting.units {
                                BookingAmount::Some { number, currency } => format!(
                                    "{} {}",
                                    match number {
                                        Number::Real(d) => d.to_string(),
                                        Number::Missing => "MISSING".to_string(),
                                    },
                                    currency.as_deref().unwrap_or("?")
                                ),
                                _ => "MISSING".to_string(),
                            }
                        ),
                    ));
                }
            }
            if c.number < ZERO {
                errors.push(InterpolationError::new(
                    posting.meta.clone(),
                    format!("Cost is negative: \"{} {}\"", c.number, c.currency),
                ));
            }
        }
    }
    (postings, errors, false)
}

fn interpolate_units(
    incomplete_posting: &BookingPosting,
    weight: Decimal,
    _weight_currency: &str,
    tolerances: &HashMap<String, Decimal>,
    errors: &mut Vec<InterpolationError>,
) -> Option<BookingPosting> {
    let units_currency = match &incomplete_posting.units {
        BookingAmount::Some { currency: Some(c), .. } => c.clone(),
        _ => return None,
    };
    let cost = incomplete_posting.cost.as_ref();
    let units_number: Decimal = match cost {
        Some(BookingCost::Spec(s)) => {
            let per = s.number_per.and_then(|n| n.as_decimal()).unwrap_or(ZERO);
            if per == ZERO {
                errors.push(InterpolationError::new(
                    incomplete_posting.meta.clone(),
                    "Cannot infer per-unit cost only from total",
                ));
                return None;
            }
            let total = s.number_total.and_then(|n| n.as_decimal()).unwrap_or(ZERO);
            (weight - total) / per
        }
        Some(BookingCost::Cost(c)) => {
            if c.number == ZERO {
                errors.push(InterpolationError::new(
                    incomplete_posting.meta.clone(),
                    "Cannot infer per-unit cost only from total",
                ));
                return None;
            }
            weight / c.number
        }
        _ => {
            if let Some(BookingAmount::Some {
                number: Number::Real(price_n),
                currency: Some(_pc),
            }) = &incomplete_posting.price
            {
                weight / *price_n
            } else {
                weight
            }
        }
    };

    let units_number = quantize_with_tolerance(tolerances, ZERO, &units_currency, units_number);

    if weight != ZERO {
        let mut new_posting = incomplete_posting.clone();
        new_posting.units = BookingAmount::Some {
            number: Number::Real(units_number),
            currency: Some(units_currency),
        };
        Some(new_posting)
    } else {
        None
    }
}

fn interpolate_cost_per(
    incomplete_posting: &BookingPosting,
    weight: Decimal,
    _weight_currency: &str,
    _errors: &mut Vec<InterpolationError>,
) -> Option<BookingPosting> {
    let units_number = match &incomplete_posting.units {
        BookingAmount::Some {
            number: Number::Real(n),
            ..
        } => *n,
        _ => return None,
    };
    if units_number == ZERO {
        return None;
    }
    let mut new_posting = incomplete_posting.clone();
    if let Some(BookingCost::Spec(spec)) = new_posting.cost.as_mut() {
        let total = spec.number_total.and_then(|n| n.as_decimal()).unwrap_or(ZERO);
        let per = (weight - total) / units_number;
        spec.number_per = Some(Number::Real(per));
    }
    Some(new_posting)
}

fn interpolate_cost_total(
    incomplete_posting: &BookingPosting,
    weight: Decimal,
    _weight_currency: &str,
    _errors: &mut Vec<InterpolationError>,
) -> Option<BookingPosting> {
    let units_number = match &incomplete_posting.units {
        BookingAmount::Some {
            number: Number::Real(n),
            ..
        } => *n,
        _ => return None,
    };
    let mut new_posting = incomplete_posting.clone();
    if let Some(BookingCost::Spec(spec)) = new_posting.cost.as_mut() {
        let per = spec.number_per.and_then(|n| n.as_decimal()).unwrap_or(ZERO);
        let total = weight - per * units_number;
        spec.number_total = Some(Number::Real(total));
    }
    Some(new_posting)
}

fn interpolate_price(
    incomplete_posting: &BookingPosting,
    weight: Decimal,
    _weight_currency: &str,
    errors: &mut Vec<InterpolationError>,
) -> Option<BookingPosting> {
    let units_number = match &incomplete_posting.units {
        BookingAmount::Some {
            number: Number::Real(n),
            ..
        } => *n,
        _ => return None,
    };
    if incomplete_posting.cost.is_some()
        && !matches!(incomplete_posting.cost.as_ref(), Some(BookingCost::Missing))
    {
        errors.push(InterpolationError::new(
            incomplete_posting.meta.clone(),
            "Cannot infer price for postings with units held at cost",
        ));
        return None;
    }
    if units_number == ZERO {
        return None;
    }
    let price_currency = match &incomplete_posting.price {
        Some(BookingAmount::Some { currency: Some(c), .. }) => c.clone(),
        _ => return None,
    };
    let new_price = (weight / units_number).abs();
    let mut new_posting = incomplete_posting.clone();
    new_posting.price = Some(BookingAmount::Some {
        number: Number::Real(new_price),
        currency: Some(price_currency),
    });
    Some(new_posting)
}

// ---------------------------------------------------------------------------
// Transaction orchestrator (book / _book)
// ---------------------------------------------------------------------------

/// Pure-Rust carrier for a Transaction directive in the booking pipeline.
/// Mirrors the subset of upstream `data.Transaction` that the booking code
/// reads: `meta`, `date`, and `postings`. The full Transaction port (flag,
/// payee, narration, tags, links) lives in M6.
#[derive(Debug, Clone)]
pub struct BookingTransaction {
    pub meta: Meta,
    pub date: NaiveDate,
    pub postings: Vec<BookingPosting>,
    /// Per-transaction tolerances inferred from the input postings' decimals,
    /// matching upstream's `tolerances_max` (mode="max"). The PyO3 boundary
    /// populates this from Python's `interpolate.infer_tolerances` before
    /// calling `book`; pure-Rust unit-tests construct empty `BookingTransaction`s
    /// and the global `tolerances` arg to `book()` is used as fallback.
    pub tolerances: HashMap<String, Decimal>,
}

/// Port of `booking_full._book`. Iterates a list of `BookingTransaction`s,
/// applying the booking + interpolation pipeline. Returns updated
/// transactions, the accumulated errors, and the final per-account balances.
///
/// `tolerances` is the global fallback (typically inferred_tolerance_default
/// from the options_map). Per-transaction tolerances inferred from a
/// transaction's own decimals (mirroring upstream's `tolerances_max`) live in
/// `BookingTransaction.tolerances` when populated by the boundary; when that
/// field is empty, the global `tolerances` is used as a fallback.
pub fn _book(
    entries: Vec<BookingTransaction>,
    methods: &HashMap<String, Booking>,
    default_method: Booking,
    initial_balances: Option<HashMap<String, Inventory>>,
    tolerances: &HashMap<String, Decimal>,
) -> (Vec<BookingTransaction>, Vec<AnyBookingError>, HashMap<String, Inventory>) {
    let mut new_entries: Vec<BookingTransaction> = Vec::new();
    let mut errors: Vec<AnyBookingError> = Vec::new();
    let mut balances: HashMap<String, Inventory> = initial_balances.unwrap_or_default();

    for entry in entries {
        // Use the per-txn tolerances if provided by the boundary; otherwise
        // fall back to the global default.
        let active_tolerances: HashMap<String, Decimal> = if !entry.tolerances.is_empty() {
            entry.tolerances.clone()
        } else {
            tolerances.clone()
        };
        let (refer_groups, cat_errors) = categorize_by_currency(&entry.postings, &balances);
        if !cat_errors.is_empty() {
            for e in cat_errors {
                errors.push(AnyBookingError::Categorization(e));
            }
            // Mirror upstream `booking_full.book`: categorization errors drop
            // the entry from the output stream entirely.
            continue;
        }
        let posting_groups = replace_currencies(&entry.postings, &refer_groups);

        let mut repl_postings: Vec<BookingPosting> = Vec::new();

        for (currency, group_postings) in posting_groups {
            let (booked_postings, reduction_errors, ambi_errors) = book_reductions(
                entry.date,
                entry.meta.clone(),
                &group_postings,
                &balances,
                methods,
                default_method,
            );
            if !reduction_errors.is_empty() || !ambi_errors.is_empty() {
                for e in reduction_errors {
                    errors.push(AnyBookingError::Reduction(e));
                }
                for e in ambi_errors {
                    errors.push(AnyBookingError::Ambiguous(e));
                }
                // Mirror upstream `booking_full.book`: on booking error, the
                // failed group's postings are **not** added to repl_postings.
                // The entry is rebuilt with whatever survived (possibly an
                // empty list). Downstream `validate_check_transaction_balances`
                // then sees no residual on the empty-postings entry, matching
                // upstream behavior.
                continue;
            }

            let (inter_postings, interpolation_errors, _interpolated) =
                interpolate_group(&booked_postings, &balances, &currency, &active_tolerances);
            if !interpolation_errors.is_empty() {
                for e in interpolation_errors {
                    errors.push(AnyBookingError::Interpolation(e));
                }
            }
            repl_postings.extend(inter_postings);
        }

        // Update running balances from the booked + interpolated postings.
        for posting in &repl_postings {
            let pos = match (
                &posting.units,
                posting.cost.as_ref(),
            ) {
                (
                    BookingAmount::Some {
                        number: Number::Real(n),
                        currency: Some(c),
                    },
                    cost,
                ) => {
                    let cost = match cost {
                        Some(BookingCost::Cost(c)) => Some(c.clone()),
                        _ => None,
                    };
                    Position {
                        units: Amount::new(*n, c),
                        cost,
                    }
                }
                _ => continue,
            };
            let balance = balances.entry(posting.account.clone()).or_default();
            balance.add_position(&pos);
        }
        let final_entry = BookingTransaction {
            meta: entry.meta,
            date: entry.date,
            postings: repl_postings,
            tolerances: entry.tolerances,
        };
        new_entries.push(final_entry);
    }

    (new_entries, errors, balances)
}

/// Port of `booking_full.book` — thin wrapper around `_book` that drops the
/// final balances map.
pub fn book(
    entries: Vec<BookingTransaction>,
    methods: &HashMap<String, Booking>,
    default_method: Booking,
    initial_balances: Option<HashMap<String, Inventory>>,
    tolerances: &HashMap<String, Decimal>,
) -> (Vec<BookingTransaction>, Vec<AnyBookingError>) {
    let (entries, errors, _) = _book(entries, methods, default_method, initial_balances, tolerances);
    (entries, errors)
}

#[allow(dead_code)]
fn _placeholder() {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::position::CostSpec;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    // --- compute_cost_number / convert_costspec_to_cost --------------------

    #[test]
    fn cost_number_per_unit_only() {
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        assert_eq!(compute_cost_number(&cs, &units), Some(d("100")));
    }

    #[test]
    fn cost_number_with_total_and_per() {
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: Some(d("20")),
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        // cost_total = 20 + 100*5 = 520; unit = 520 / 5 = 104
        assert_eq!(compute_cost_number(&cs, &units), Some(d("104")));
    }

    #[test]
    fn cost_number_missing_is_none() {
        let cs = CostSpec {
            number_per: None,
            number_total: None,
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        assert_eq!(compute_cost_number(&cs, &units), None);
    }

    #[test]
    fn cost_number_zero_units_with_total_is_none() {
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: Some(d("20")),
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(Decimal::ZERO, "HOOL");
        assert_eq!(compute_cost_number(&cs, &units), None);
    }

    #[test]
    fn convert_costspec_uses_spec_date_when_present() {
        let spec_date = NaiveDate::from_ymd_opt(2023, 6, 1).unwrap();
        let txn_date = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: Some("USD".into()),
            date: Some(spec_date),
            label: Some("lot-a".into()),
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        let cost = convert_costspec_to_cost(&units, &cs, txn_date).unwrap();
        assert_eq!(cost.number, d("100"));
        assert_eq!(cost.currency, "USD");
        assert_eq!(cost.date, spec_date);
        assert_eq!(cost.label.as_deref(), Some("lot-a"));
    }

    #[test]
    fn convert_costspec_falls_back_to_txn_date() {
        let txn_date = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: Some("USD".into()),
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        let cost = convert_costspec_to_cost(&units, &cs, txn_date).unwrap();
        assert_eq!(cost.date, txn_date);
        assert!(cost.label.is_none());
    }

    #[test]
    fn convert_costspec_missing_currency_returns_none() {
        let txn_date = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let cs = CostSpec {
            number_per: Some(d("100")),
            number_total: None,
            currency: None,
            date: None,
            label: None,
            merge: None,
        };
        let units = Amount::new(d("5"), "HOOL");
        assert!(convert_costspec_to_cost(&units, &cs, txn_date).is_none());
    }

    // --- categorize_by_currency / replace_currencies ------------------------

    fn p_units(account: &str, n: &str, cur: &str) -> BookingPosting {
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

    fn p_auto(account: &str) -> BookingPosting {
        BookingPosting {
            meta: Meta::default(),
            account: account.into(),
            units: BookingAmount::AllMissing,
            cost: None,
            price: None,
        }
    }

    #[test]
    fn categorize_single_currency_passthrough() {
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            p_units("Income:Salary", "-100", "USD"),
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (groups, errors) = categorize_by_currency(&postings, &balances);
        assert!(errors.is_empty(), "unexpected errors: {:?}", errors);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "USD");
        assert_eq!(groups[0].1.len(), 2);
        let indices: Vec<usize> = groups[0].1.iter().map(|r| r.index).collect();
        assert!(indices.contains(&0) && indices.contains(&1));
    }

    #[test]
    fn categorize_auto_posting_inherits_from_other_bucket() {
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            p_auto("Equity:Opening"),
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (groups, errors) = categorize_by_currency(&postings, &balances);
        assert!(errors.is_empty());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "USD");
        // The auto-posting is replicated into the USD bucket.
        let indices: Vec<usize> = groups[0].1.iter().map(|r| r.index).collect();
        assert!(indices.contains(&0));
        assert!(indices.contains(&1));
    }

    #[test]
    fn categorize_unknown_inferred_from_single_bucket() {
        // Posting 0 explicitly USD; posting 1 carries a MISSING units-currency
        // (Number::Real but currency None) → inferred as USD by the "single
        // unknown, single bucket" rule.
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            BookingPosting {
                meta: Meta::default(),
                account: "Expenses:Foo".into(),
                units: BookingAmount::Some {
                    number: Number::Real(d("-100")),
                    currency: None,
                },
                cost: None,
                price: None,
            },
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (groups, errors) = categorize_by_currency(&postings, &balances);
        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "USD");
        let refer1 = groups[0].1.iter().find(|r| r.index == 1).unwrap();
        assert_eq!(
            refer1.units_currency,
            Some(CurrencySlot::Currency("USD".into()))
        );
    }

    #[test]
    fn categorize_inconsistent_unknown_fails() {
        // Two different concrete buckets (USD, CAD) + one unknown that we
        // can't disambiguate from a single source → CategorizationError.
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            p_units("Assets:Other", "100", "CAD"),
            BookingPosting {
                meta: Meta::default(),
                account: "Expenses:Foo".into(),
                units: BookingAmount::Some {
                    number: Number::Real(d("-200")),
                    currency: None,
                },
                cost: None,
                price: None,
            },
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (_groups, errors) = categorize_by_currency(&postings, &balances);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Failed to categorize posting 3"));
    }

    #[test]
    fn categorize_more_than_one_auto_posting_errors() {
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            p_auto("Equity:A"),
            p_auto("Equity:B"),
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (_groups, errors) = categorize_by_currency(&postings, &balances);
        assert!(errors
            .iter()
            .any(|e| e.message.contains("more than one auto-posting")));
    }

    #[test]
    fn replace_currencies_fills_in_unknown_units_currency() {
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            BookingPosting {
                meta: Meta::default(),
                account: "Expenses:Foo".into(),
                units: BookingAmount::Some {
                    number: Number::Real(d("-100")),
                    currency: None,
                },
                cost: None,
                price: None,
            },
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (refer_groups, errors) = categorize_by_currency(&postings, &balances);
        assert!(errors.is_empty());
        let replaced = replace_currencies(&postings, &refer_groups);
        assert_eq!(replaced.len(), 1);
        let (currency, ps) = &replaced[0];
        assert_eq!(currency, "USD");
        assert_eq!(ps.len(), 2);
        // The previously-currency-less posting now has currency USD.
        let p1 = &ps[1];
        match &p1.units {
            BookingAmount::Some { currency, .. } => assert_eq!(currency.as_deref(), Some("USD")),
            _ => panic!("expected Some units"),
        }
    }

    #[test]
    fn replace_currencies_materializes_auto_posting() {
        let postings = vec![
            p_units("Assets:Cash", "100", "USD"),
            p_auto("Equity:Opening"),
        ];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let (refer_groups, errors) = categorize_by_currency(&postings, &balances);
        assert!(errors.is_empty());
        let replaced = replace_currencies(&postings, &refer_groups);
        let (currency, ps) = &replaced[0];
        assert_eq!(currency, "USD");
        assert_eq!(ps.len(), 2);
        // The auto-posting's units slot now carries currency=USD,
        // number=MISSING.
        let auto = &ps[1];
        match &auto.units {
            BookingAmount::Some { number, currency } => {
                assert_eq!(*number, Number::Missing);
                assert_eq!(currency.as_deref(), Some("USD"));
            }
            _ => panic!("expected materialized auto-posting"),
        }
    }

    // --- book_reductions ---------------------------------------------------

    fn date(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn cost(n: &str, cur: &str, dt: NaiveDate) -> Cost {
        Cost {
            number: d(n),
            currency: cur.into(),
            date: dt,
            label: None,
        }
    }

    fn p_held_at_cost_missing(account: &str, n: &str, cur: &str) -> BookingPosting {
        BookingPosting {
            meta: Meta::default(),
            account: account.into(),
            units: BookingAmount::Some {
                number: Number::Real(d(n)),
                currency: Some(cur.into()),
            },
            cost: Some(BookingCost::Spec(BookingCostSpec {
                number_per: None,
                number_total: None,
                currency: Some(CurrencySlot::Currency("USD".into())),
                date: None,
                label: None,
                merge: None,
            })),
            price: None,
        }
    }

    fn p_simple(account: &str, n: &str, cur: &str) -> BookingPosting {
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

    fn p_augment_at_cost(account: &str, n: &str, cur: &str, cost_n: &str) -> BookingPosting {
        BookingPosting {
            meta: Meta::default(),
            account: account.into(),
            units: BookingAmount::Some {
                number: Number::Real(d(n)),
                currency: Some(cur.into()),
            },
            cost: Some(BookingCost::Spec(BookingCostSpec {
                number_per: Some(Number::Real(d(cost_n))),
                number_total: None,
                currency: Some(CurrencySlot::Currency("USD".into())),
                date: None,
                label: None,
                merge: None,
            })),
            price: None,
        }
    }

    #[test]
    fn reduces_single_lot_via_strict() {
        // Inventory has 5 HOOL @ 100 USD.
        // Group postings: -3 HOOL @ {} (CostSpec MISSING).
        let mut balances: HashMap<String, Inventory> = HashMap::new();
        let mut inv = Inventory::new();
        inv.add_amount(
            Amount::new(d("5"), "HOOL"),
            Some(cost("100", "USD", date(2024, 1, 1))),
        );
        balances.insert("Assets:Investments".into(), inv);
        let methods: HashMap<String, Booking> = HashMap::new();
        let postings = vec![p_held_at_cost_missing("Assets:Investments", "-3", "HOOL")];

        let (booked, red_errors, ambi_errors) = book_reductions(
            date(2024, 1, 5),
            Meta::default(),
            &postings,
            &balances,
            &methods,
            Booking::Strict,
        );
        assert!(red_errors.is_empty(), "reduction errors: {:?}", red_errors);
        assert!(ambi_errors.is_empty(), "ambi errors: {:?}", ambi_errors);
        assert_eq!(booked.len(), 1);
        let b = &booked[0];
        match &b.units {
            BookingAmount::Some { number, currency } => {
                assert_eq!(*number, Number::Real(d("-3")));
                assert_eq!(currency.as_deref(), Some("HOOL"));
            }
            _ => panic!("expected real units"),
        }
        match &b.cost {
            Some(BookingCost::Cost(c)) => {
                assert_eq!(c.number, d("100"));
                assert_eq!(c.currency, "USD");
                assert_eq!(c.date, date(2024, 1, 1));
            }
            _ => panic!("expected fully-booked Cost"),
        }
    }

    #[test]
    fn augmentation_passes_through_with_txn_date() {
        // Group postings: +5 HOOL @ {100 USD} (no date in spec).
        // No matching lot → augmentation. txn date 2024-02-01 should be
        // inserted into the spec's date slot.
        let balances: HashMap<String, Inventory> = HashMap::new();
        let methods: HashMap<String, Booking> = HashMap::new();
        let postings = vec![p_augment_at_cost("Assets:Investments", "5", "HOOL", "100")];

        let (booked, red_errors, ambi_errors) = book_reductions(
            date(2024, 2, 1),
            Meta::default(),
            &postings,
            &balances,
            &methods,
            Booking::Strict,
        );
        assert!(red_errors.is_empty());
        assert!(ambi_errors.is_empty());
        assert_eq!(booked.len(), 1);
        match &booked[0].cost {
            Some(BookingCost::Spec(s)) => {
                assert_eq!(s.date, Some(date(2024, 2, 1)));
            }
            _ => panic!("expected augmentation to keep CostSpec"),
        }
    }

    #[test]
    fn reduction_emits_error_when_no_lot_matches() {
        // Reducing posting with explicit cost number that doesn't match
        // any lot in the balance.
        let mut balances: HashMap<String, Inventory> = HashMap::new();
        let mut inv = Inventory::new();
        inv.add_amount(
            Amount::new(d("5"), "HOOL"),
            Some(cost("100", "USD", date(2024, 1, 1))),
        );
        balances.insert("Assets:Investments".into(), inv);
        let methods: HashMap<String, Booking> = HashMap::new();
        let postings = vec![BookingPosting {
            meta: Meta::default(),
            account: "Assets:Investments".into(),
            units: BookingAmount::Some {
                number: Number::Real(d("-3")),
                currency: Some("HOOL".into()),
            },
            cost: Some(BookingCost::Spec(BookingCostSpec {
                number_per: Some(Number::Real(d("999"))), // nope
                number_total: None,
                currency: Some(CurrencySlot::Currency("USD".into())),
                date: None,
                label: None,
                merge: None,
            })),
            price: None,
        }];
        let (booked, red_errors, _ambi) = book_reductions(
            date(2024, 2, 1),
            Meta::default(),
            &postings,
            &balances,
            &methods,
            Booking::Strict,
        );
        assert!(booked.is_empty());
        assert_eq!(red_errors.len(), 1);
        assert!(red_errors[0].message.contains("No position matches"));
    }

    // --- interpolate_group --------------------------------------------------

    #[test]
    fn interpolate_no_missing_returns_inputs() {
        let postings = vec![p_simple("Assets:Cash", "100", "USD"), p_simple("Income:Salary", "-100", "USD")];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (out, errors, interpolated) =
            interpolate_group(&postings, &balances, "USD", &tolerances);
        assert!(errors.is_empty());
        assert!(!interpolated);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn interpolate_missing_units_from_residual() {
        // +100 USD posting + MISSING-units posting → second posting filled
        // with -100.
        let missing_posting = BookingPosting {
            meta: Meta::default(),
            account: "Equity:Opening".into(),
            units: BookingAmount::Some {
                number: Number::Missing,
                currency: Some("USD".into()),
            },
            cost: None,
            price: None,
        };
        let postings = vec![p_simple("Assets:Cash", "100", "USD"), missing_posting];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (out, errors, interpolated) =
            interpolate_group(&postings, &balances, "USD", &tolerances);
        assert!(errors.is_empty());
        assert!(interpolated);
        assert_eq!(out.len(), 2);
        match &out[1].units {
            BookingAmount::Some { number: Number::Real(n), .. } => {
                assert_eq!(*n, d("-100"));
            }
            _ => panic!("expected interpolated -100"),
        }
    }

    #[test]
    fn interpolate_missing_cost_per_from_total() {
        // Posting: units=5 HOOL, CostSpec(number_per=MISSING, number_total=500, USD)
        // Other: -500 USD. Expect: number_per = 100.
        let incomplete = BookingPosting {
            meta: Meta::default(),
            account: "Assets:Investments".into(),
            units: BookingAmount::Some {
                number: Number::Real(d("5")),
                currency: Some("HOOL".into()),
            },
            cost: Some(BookingCost::Spec(BookingCostSpec {
                number_per: Some(Number::Missing),
                number_total: None,
                currency: Some(CurrencySlot::Currency("USD".into())),
                date: Some(date(2024, 1, 1)),
                label: None,
                merge: None,
            })),
            price: None,
        };
        let other = p_simple("Assets:Cash", "-500", "USD");
        let postings = vec![incomplete, other];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (out, errors, interpolated) =
            interpolate_group(&postings, &balances, "USD", &tolerances);
        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert!(interpolated);
        match &out[0].cost {
            Some(BookingCost::Cost(c)) => {
                assert_eq!(c.number, d("100"));
            }
            other => panic!("expected resolved Cost, got {:?}", other),
        }
    }

    #[test]
    fn interpolate_too_many_missing_emits_error() {
        let m1 = BookingPosting {
            meta: Meta::default(),
            account: "Assets:Cash".into(),
            units: BookingAmount::Some {
                number: Number::Missing,
                currency: Some("USD".into()),
            },
            cost: None,
            price: None,
        };
        let m2 = BookingPosting {
            meta: Meta::default(),
            account: "Equity:Opening".into(),
            units: BookingAmount::Some {
                number: Number::Missing,
                currency: Some("USD".into()),
            },
            cost: None,
            price: None,
        };
        let postings = vec![m1, m2];
        let balances: HashMap<String, Inventory> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (out, errors, _interpolated) =
            interpolate_group(&postings, &balances, "USD", &tolerances);
        assert!(out.is_empty());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("Too many missing"));
    }

    // --- top-level _book ---------------------------------------------------

    #[test]
    fn book_one_balanced_transaction_passes_through() {
        let tx = BookingTransaction {
            meta: Meta::default(),
            date: date(2024, 1, 1),
            postings: vec![
                p_simple("Assets:Cash", "100", "USD"),
                p_simple("Income:Salary", "-100", "USD"),
            ],
            tolerances: HashMap::new(),
        };
        let methods: HashMap<String, Booking> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (entries, errors) = book(vec![tx], &methods, Booking::Strict, None, &tolerances);
        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].postings.len(), 2);
    }

    #[test]
    fn book_interpolates_missing_units_at_top_level() {
        let missing = BookingPosting {
            meta: Meta::default(),
            account: "Equity:Opening".into(),
            units: BookingAmount::AllMissing,
            cost: None,
            price: None,
        };
        let tx = BookingTransaction {
            meta: Meta::default(),
            date: date(2024, 1, 1),
            postings: vec![p_simple("Assets:Cash", "100", "USD"), missing],
            tolerances: HashMap::new(),
        };
        let methods: HashMap<String, Booking> = HashMap::new();
        let tolerances: HashMap<String, Decimal> = HashMap::new();
        let (entries, errors) = book(vec![tx], &methods, Booking::Strict, None, &tolerances);
        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].postings.len(), 2);
        // The second posting should now have units = -100 USD.
        match &entries[0].postings[1].units {
            BookingAmount::Some {
                number: Number::Real(n),
                currency: Some(c),
            } => {
                assert_eq!(*n, d("-100"));
                assert_eq!(c, "USD");
            }
            _ => panic!("auto-posting not interpolated"),
        }
    }
}
