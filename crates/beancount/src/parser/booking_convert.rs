//! PyO3 boundary for booking. Owns conversions between Python NamedTuples
//! and Rust core types. Pure-Rust booking code calls only these helpers.

use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use rust_decimal::Decimal;
use std::str::FromStr;

use crate::core::amount::Amount;
use crate::core::booking_enum::Booking;
use crate::core::inventory::Inventory;
use crate::core::number::Number;
use crate::core::position::{Cost, CostSpec, Position};
use crate::parser::booking_errors::{AnyBookingError, Meta};
use crate::parser::booking_full::{
    BookingAmount, BookingCost, BookingCostSpec, BookingPosting, BookingTransaction, CurrencySlot,
};

/// Pass-through Python metadata (mapping or None) that the booking pipeline
/// never inspects. Held as an opaque `Py<PyAny>`.
pub type PyMeta = Py<PyAny>;

/// Rust-side view of a Python `Posting` NamedTuple. The booking pipeline
/// operates on these. `meta`, `account_obj`, and `flag` are opaque
/// pass-through Python objects so the round-trip can re-emit a NamedTuple
/// that compares equal to the original.
pub struct RsPosting {
    pub meta: PyMeta,
    pub account: String,
    pub account_obj: Py<PyAny>,
    pub units: Amount,
    pub cost: Option<CostOrSpec>,
    pub price: Option<Amount>,
    pub flag: Py<PyAny>,
}

/// A posting's cost slot may hold either a fully booked `Cost` or a
/// not-yet-booked `CostSpec` (mirrors `Optional[Union[Cost, CostSpec]]`).
/// The `Spec` variant carries the boundary `RsCostSpec` so MISSING fields
/// survive the round-trip.
pub enum CostOrSpec {
    Cost(Cost),
    Spec(RsCostSpec),
}

// ---------------------------------------------------------------------------
// Decimal
// ---------------------------------------------------------------------------

/// Convert a Python `decimal.Decimal` to `rust_decimal::Decimal` via string.
/// (Matches the M1 boundary strategy. PyO3 0.22 has no native conversion.)
pub fn py_decimal_to_decimal(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Decimal> {
    let s: String = obj.call_method0(py, "__str__")?.extract(py)?;
    Decimal::from_str(&s)
        .map_err(|e| pyo3::exceptions::PyValueError::new_err(format!("invalid Decimal: {}", e)))
}

/// Inverse of `py_decimal_to_decimal`. Returns a Python `decimal.Decimal`.
pub fn decimal_to_py_decimal(py: Python<'_>, d: Decimal) -> PyResult<Py<PyAny>> {
    let s = d.to_string();
    let module = py.import("decimal")?;
    Ok(module.getattr("Decimal")?.call1((s,))?.into())
}

// ---------------------------------------------------------------------------
// MISSING sentinel ↔ Number
// ---------------------------------------------------------------------------

/// Convert a Python value that may be MISSING or a Decimal into a Rust Number.
pub fn py_to_number(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Number> {
    let missing = py
        .import("beancount.core.number")?
        .getattr("MISSING")?;
    if obj.bind(py).is(&missing) {
        return Ok(Number::Missing);
    }
    Ok(Number::Real(py_decimal_to_decimal(py, obj)?))
}

pub fn number_to_py(py: Python<'_>, n: Number) -> PyResult<Py<PyAny>> {
    match n {
        Number::Missing => Ok(py
            .import("beancount.core.number")?
            .getattr("MISSING")?
            .into()),
        Number::Real(d) => decimal_to_py_decimal(py, d),
    }
}

// ---------------------------------------------------------------------------
// datetime.date ↔ chrono::NaiveDate
// ---------------------------------------------------------------------------

pub fn py_date_to_naive(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<NaiveDate> {
    let y: i32 = obj.getattr(py, "year")?.extract(py)?;
    let m: u32 = obj.getattr(py, "month")?.extract(py)?;
    let d: u32 = obj.getattr(py, "day")?.extract(py)?;
    NaiveDate::from_ymd_opt(y, m, d)
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err("invalid date"))
}

pub fn naive_to_py_date(py: Python<'_>, nd: NaiveDate) -> PyResult<Py<PyAny>> {
    let datetime = py.import("datetime")?;
    Ok(datetime
        .getattr("date")?
        .call1((nd.year(), nd.month() as i32, nd.day() as i32))?
        .into())
}

// ---------------------------------------------------------------------------
// Amount ↔ Python Amount
// ---------------------------------------------------------------------------

pub fn py_to_amount(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Amount> {
    let number = obj.getattr(py, "number")?;
    let currency: String = obj.getattr(py, "currency")?.extract(py)?;
    let d = py_decimal_to_decimal(py, &number)?;
    Ok(Amount::new(d, currency))
}

pub fn amount_to_py(py: Python<'_>, a: &Amount) -> PyResult<Py<PyAny>> {
    let number = decimal_to_py_decimal(py, a.number)?;
    let module = py.import("beancount.core.amount")?;
    Ok(module
        .getattr("Amount")?
        .call1((number, a.currency.clone()))?
        .into())
}

// ---------------------------------------------------------------------------
// Cost ↔ Python Cost(number, currency, date, label)
// ---------------------------------------------------------------------------

pub fn py_to_cost(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Cost> {
    let n = py_decimal_to_decimal(py, &obj.getattr(py, "number")?)?;
    let currency: String = obj.getattr(py, "currency")?.extract(py)?;
    let date = py_date_to_naive(py, &obj.getattr(py, "date")?)?;
    let label: Option<String> = obj.getattr(py, "label")?.extract(py)?;
    Ok(Cost {
        number: n,
        currency,
        date,
        label,
    })
}

pub fn cost_to_py(py: Python<'_>, c: &Cost) -> PyResult<Py<PyAny>> {
    let n = decimal_to_py_decimal(py, c.number)?;
    let date = naive_to_py_date(py, c.date)?;
    let label: Py<PyAny> = match &c.label {
        Some(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
        None => py.None(),
    };
    let module = py.import("beancount.core.position")?;
    Ok(module
        .getattr("Cost")?
        .call1((n, c.currency.clone(), date, label))?
        .into())
}

// ---------------------------------------------------------------------------
// CostSpec ↔ Python CostSpec(number_per, number_total, currency, date, label, merge)
// ---------------------------------------------------------------------------
//
// `number_per` and `number_total` may be `MISSING` (a Decimal-typed sentinel
// meaning "to be interpolated"). We preserve that on the way back via
// `Option<Number>` semantics: `None` in Rust maps to Python `None`; the
// sentinel is preserved by treating it as a distinct payload that
// `costspec_to_py` re-emits identity-preserved via `number_to_py`.

/// Convert an optional Python field whose value may be `None`, MISSING, or a
/// Decimal. Returns `Some(Number)` if not `None`; `None` only when Python
/// `is None`. MISSING round-trips as `Some(Number::Missing)`.
fn py_optional_number(py: Python<'_>, o: &Py<PyAny>) -> PyResult<Option<Number>> {
    if o.is_none(py) {
        return Ok(None);
    }
    Ok(Some(py_to_number(py, o)?))
}

fn optional_number_to_py(py: Python<'_>, n: Option<Number>) -> PyResult<Py<PyAny>> {
    match n {
        None => Ok(py.None()),
        Some(n) => number_to_py(py, n),
    }
}

pub use crate::core::position::{CurrencyOpt, RsCostSpec};

pub fn py_to_costspec(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<RsCostSpec> {
    let missing = py
        .import("beancount.core.number")?
        .getattr("MISSING")?;
    let number_per = py_optional_number(py, &obj.getattr(py, "number_per")?)?;
    let number_total = py_optional_number(py, &obj.getattr(py, "number_total")?)?;
    let currency_obj = obj.getattr(py, "currency")?;
    let currency: CurrencyOpt = if currency_obj.bind(py).is(&missing) {
        CurrencyOpt::Missing
    } else if currency_obj.is_none(py) {
        CurrencyOpt::None
    } else {
        CurrencyOpt::Set(currency_obj.extract(py)?)
    };
    let date_obj = obj.getattr(py, "date")?;
    let date = if date_obj.is_none(py) || date_obj.bind(py).is(&missing) {
        None
    } else {
        Some(py_date_to_naive(py, &date_obj)?)
    };
    let label_obj = obj.getattr(py, "label")?;
    let label: Option<String> = if label_obj.is_none(py) || label_obj.bind(py).is(&missing) {
        None
    } else {
        Some(label_obj.extract(py)?)
    };
    let merge_obj = obj.getattr(py, "merge")?;
    let merge: Option<bool> = if merge_obj.is_none(py) || merge_obj.bind(py).is(&missing) {
        None
    } else {
        Some(merge_obj.extract(py)?)
    };
    Ok(RsCostSpec {
        number_per,
        number_total,
        currency,
        date,
        label,
        merge,
    })
}

pub fn costspec_to_py(py: Python<'_>, cs: &RsCostSpec) -> PyResult<Py<PyAny>> {
    let number_per = optional_number_to_py(py, cs.number_per)?;
    let number_total = optional_number_to_py(py, cs.number_total)?;
    let currency: Py<PyAny> = match &cs.currency {
        CurrencyOpt::Set(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
        CurrencyOpt::None => py.None(),
        CurrencyOpt::Missing => py
            .import("beancount.core.number")?
            .getattr("MISSING")?
            .into(),
    };
    let date: Py<PyAny> = match cs.date {
        Some(nd) => naive_to_py_date(py, nd)?,
        None => py.None(),
    };
    let label: Py<PyAny> = match &cs.label {
        Some(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
        None => py.None(),
    };
    let merge: Py<PyAny> = match cs.merge {
        Some(b) => b.into_pyobject(py).unwrap().to_owned().into_any().unbind(),
        None => py.None(),
    };
    let module = py.import("beancount.core.position")?;
    Ok(module
        .getattr("CostSpec")?
        .call1((number_per, number_total, currency, date, label, merge))?
        .into())
}

/// Convert the boundary `RsCostSpec` to the pure-Rust `CostSpec`. MISSING
/// fields collapse to `None`; `Number::Real(d)` becomes `Some(d)`.
pub fn rs_costspec_to_costspec(cs: &RsCostSpec) -> CostSpec {
    fn flatten(n: Option<Number>) -> Option<Decimal> {
        match n {
            Some(Number::Real(d)) => Some(d),
            _ => None,
        }
    }
    CostSpec {
        number_per: flatten(cs.number_per),
        number_total: flatten(cs.number_total),
        currency: match &cs.currency {
            CurrencyOpt::Set(s) => Some(s.clone()),
            _ => None,
        },
        date: cs.date,
        label: cs.label.clone(),
        merge: cs.merge,
    }
}

// ---------------------------------------------------------------------------
// Position ↔ Python Position(units, cost)
// ---------------------------------------------------------------------------

pub fn py_to_position(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Position> {
    let units = py_to_amount(py, &obj.getattr(py, "units")?)?;
    let cost_obj = obj.getattr(py, "cost")?;
    let cost = if cost_obj.is_none(py) {
        None
    } else {
        Some(py_to_cost(py, &cost_obj)?)
    };
    Ok(Position { units, cost })
}

pub fn position_to_py(py: Python<'_>, p: &Position) -> PyResult<Py<PyAny>> {
    let units = amount_to_py(py, &p.units)?;
    let cost: Py<PyAny> = match &p.cost {
        Some(c) => cost_to_py(py, c)?,
        None => py.None(),
    };
    let module = py.import("beancount.core.position")?;
    Ok(module.getattr("Position")?.call1((units, cost))?.into())
}

// ---------------------------------------------------------------------------
// Booking enum ↔ Python beancount.core.data.Booking
// ---------------------------------------------------------------------------

pub fn py_to_booking(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Booking> {
    let name: String = obj.getattr(py, "name")?.extract(py)?;
    name.parse::<Booking>()
        .map_err(pyo3::exceptions::PyValueError::new_err)
}

pub fn booking_to_py(py: Python<'_>, b: Booking) -> PyResult<Py<PyAny>> {
    let module = py.import("beancount.core.data")?;
    Ok(module.getattr("Booking")?.call1((b.as_str(),))?.into())
}

// ---------------------------------------------------------------------------
// Posting ↔ Python Posting(account, units, cost, price, flag, meta)
// ---------------------------------------------------------------------------

pub fn py_to_posting(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<RsPosting> {
    let account_obj = obj.getattr(py, "account")?;
    let account: String = account_obj.extract(py)?;
    let units = py_to_amount(py, &obj.getattr(py, "units")?)?;
    let cost_obj = obj.getattr(py, "cost")?;
    let cost = if cost_obj.is_none(py) {
        None
    } else {
        // Distinguish Cost (has `date`, `label`, not `number_per`) from
        // CostSpec (has `number_per`). NamedTuple instances are concrete so
        // an attribute probe is safe and zero-copy.
        if cost_obj.bind(py).hasattr("number_per")? {
            Some(CostOrSpec::Spec(py_to_costspec(py, &cost_obj)?))
        } else {
            Some(CostOrSpec::Cost(py_to_cost(py, &cost_obj)?))
        }
    };
    let price_obj = obj.getattr(py, "price")?;
    let price = if price_obj.is_none(py) {
        None
    } else {
        Some(py_to_amount(py, &price_obj)?)
    };
    let flag = obj.getattr(py, "flag")?;
    let meta = obj.getattr(py, "meta")?;
    Ok(RsPosting {
        meta,
        account,
        account_obj,
        units,
        cost,
        price,
        flag,
    })
}

pub fn posting_to_py(py: Python<'_>, p: &RsPosting) -> PyResult<Py<PyAny>> {
    let units = amount_to_py(py, &p.units)?;
    let cost: Py<PyAny> = match &p.cost {
        None => py.None(),
        Some(CostOrSpec::Cost(c)) => cost_to_py(py, c)?,
        Some(CostOrSpec::Spec(cs)) => costspec_to_py(py, cs)?,
    };
    let price: Py<PyAny> = match &p.price {
        Some(a) => amount_to_py(py, a)?,
        None => py.None(),
    };
    let module = py.import("beancount.core.data")?;
    Ok(module
        .getattr("Posting")?
        .call1((
            p.account_obj.clone_ref(py),
            units,
            cost,
            price,
            p.flag.clone_ref(py),
            p.meta.clone_ref(py),
        ))?
        .into())
}

// ---------------------------------------------------------------------------
// Inventory ↔ Python Inventory
// ---------------------------------------------------------------------------

pub fn py_to_inventory(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Inventory> {
    let mut inv = Inventory::new();
    let positions = obj.call_method0(py, "get_positions")?;
    let bound = positions.bind(py);
    for item in bound.try_iter()? {
        let item = item?;
        let pos_obj: Py<PyAny> = item.into();
        let pos = py_to_position(py, &pos_obj)?;
        inv.add_position(&pos);
    }
    Ok(inv)
}

pub fn inventory_to_py(py: Python<'_>, inv: &Inventory) -> PyResult<Py<PyAny>> {
    let module = py.import("beancount.core.inventory")?;
    let out = module.getattr("Inventory")?.call0()?;
    for pos in inv.iter() {
        let py_pos = position_to_py(py, pos)?;
        out.call_method1("add_position", (py_pos,))?;
    }
    Ok(out.into())
}

// ---------------------------------------------------------------------------
// Group 8: Directive / options_map / errors translation for `_parser.book`.
// ---------------------------------------------------------------------------

/// Carrier for one upstream `Transaction` directive. The booking pipeline
/// reads only `(meta, date, postings)`; the rest of the upstream NamedTuple
/// (flag, payee, narration, tags, links) is passed through opaquely via the
/// original `py_obj` reference and re-emitted via `_replace(postings=...)`.
///
/// `posting_metas` and `posting_accounts` shadow each input posting so the
/// boundary can re-emit a Python `Posting` NamedTuple that preserves the
/// account string-or-subclass and per-posting metadata dict. They are
/// **input-side** by index (`Refer.index`); the booking pipeline may add
/// auto-postings whose index points back to the auto-posting input slot.
pub struct RsTransaction {
    pub py_obj: Py<PyAny>,
    pub txn: BookingTransaction,
    pub posting_metas: Vec<Py<PyAny>>,
    pub posting_accounts: Vec<Py<PyAny>>,
    pub posting_flags: Vec<Py<PyAny>>,
    /// Map from input posting `lineno` (taken from each posting's meta) to its
    /// index in `posting_metas`/`posting_accounts`/`posting_flags`. Booked
    /// output postings are matched back to their source by looking up the
    /// `BookingPosting.meta.lineno` here. Auto-postings emitted by the pipeline
    /// still carry their input lineno (the auto-posting's source line); we
    /// detect them via `auto_posting_linenos`.
    pub source_by_lineno: HashMap<u32, usize>,
    /// Set of input linenos whose source posting had `units is MISSING`
    /// (i.e. an auto-posting). Output postings whose lineno is in this set
    /// get `__automatic__: True` tagged on their meta dict during re-emit.
    pub auto_posting_linenos: std::collections::HashSet<u32>,
    /// Per-currency-group residual tolerances inferred from the input
    /// postings, mirroring upstream's `tolerances_max`. Held as the raw
    /// Python dict returned by `interpolate.infer_tolerances(mode="max")` so
    /// its insertion order (which feeds into the entry's stable hash via
    /// `str(meta)`) matches upstream byte-for-byte. Attached to the rebuilt
    /// entry's `meta["__tolerances__"]` in `entries_to_py_list`.
    pub tolerances_max_py: Py<PyAny>,
}

/// One entry slot in the directive stream. `Transaction` entries are
/// translated; everything else is passed through as the original Python
/// object to be re-emitted unchanged.
pub enum RsEntry {
    Transaction(RsTransaction),
    PassThrough(Py<PyAny>),
}

/// Convert a Python NamedTuple `meta` (a `dict` or `None`) to a pure-Rust
/// `Meta` (filename + lineno). Missing slots become `None`.
pub fn py_meta_to_meta(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Meta> {
    if obj.is_none(py) {
        return Ok(Meta::default());
    }
    let bound = obj.bind(py);
    let filename = match bound.get_item("filename") {
        Ok(f) if !f.is_none() => Some(f.extract::<String>()?),
        _ => None,
    };
    let lineno = match bound.get_item("lineno") {
        Ok(n) if !n.is_none() => Some(n.extract::<u32>()?),
        _ => None,
    };
    Ok(Meta { filename, lineno })
}

/// Convert a Python `Amount` (whose `number` may be MISSING and `currency`
/// may be MISSING) to a `BookingAmount`. The pure `MISSING` sentinel
/// upstream is `Amount(MISSING, MISSING)` — collapse that to `AllMissing`.
pub fn py_to_booking_amount(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<BookingAmount> {
    let number_obj = obj.getattr(py, "number")?;
    let currency_obj = obj.getattr(py, "currency")?;
    let missing = py
        .import("beancount.core.number")?
        .getattr("MISSING")?;
    let num_is_missing = number_obj.bind(py).is(&missing);
    let cur_is_missing = currency_obj.bind(py).is(&missing);
    if num_is_missing && cur_is_missing {
        return Ok(BookingAmount::AllMissing);
    }
    let number = if num_is_missing {
        Number::Missing
    } else {
        Number::Real(py_decimal_to_decimal(py, &number_obj)?)
    };
    let currency = if cur_is_missing {
        None
    } else {
        Some(currency_obj.extract::<String>(py)?)
    };
    Ok(BookingAmount::Some { number, currency })
}

/// Inverse of `py_to_booking_amount`. Emits an upstream `Amount(number,
/// currency)` where MISSING fields are re-materialized via the sentinel.
pub fn booking_amount_to_py(py: Python<'_>, a: &BookingAmount) -> PyResult<Py<PyAny>> {
    let missing = py
        .import("beancount.core.number")?
        .getattr("MISSING")?;
    let (number, currency): (Py<PyAny>, Py<PyAny>) = match a {
        BookingAmount::AllMissing => (missing.clone().into(), missing.into()),
        BookingAmount::Some { number, currency } => {
            let n = match number {
                Number::Missing => missing.clone().into(),
                Number::Real(d) => decimal_to_py_decimal(py, *d)?,
            };
            let c = match currency {
                Some(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
                None => missing.into(),
            };
            (n, c)
        }
    };
    let module = py.import("beancount.core.amount")?;
    Ok(module.getattr("Amount")?.call1((number, currency))?.into())
}

/// Convert a Python posting's `cost` slot — which may be `MISSING`, `None`,
/// a `CostSpec`, or a `Cost` — to a `BookingCost`. Returns `None` only when
/// the Python slot is literally `None`.
fn py_to_booking_cost(py: Python<'_>, obj: &Py<PyAny>) -> PyResult<Option<BookingCost>> {
    if obj.is_none(py) {
        return Ok(None);
    }
    let missing = py
        .import("beancount.core.number")?
        .getattr("MISSING")?;
    if obj.bind(py).is(&missing) {
        return Ok(Some(BookingCost::Missing));
    }
    if obj.bind(py).hasattr("number_per")? {
        let cs = py_to_costspec(py, obj)?;
        let currency: Option<CurrencySlot> = match &cs.currency {
            CurrencyOpt::Set(s) => Some(CurrencySlot::Currency(s.clone())),
            CurrencyOpt::Missing => Some(CurrencySlot::Missing),
            CurrencyOpt::None => None,
        };
        return Ok(Some(BookingCost::Spec(BookingCostSpec {
            number_per: cs.number_per,
            number_total: cs.number_total,
            currency,
            date: cs.date,
            label: cs.label,
            merge: cs.merge,
        })));
    }
    Ok(Some(BookingCost::Cost(py_to_cost(py, obj)?)))
}

/// Inverse of `py_to_booking_cost`. Re-emits an upstream `Cost` or
/// `CostSpec` (whichever variant the booking pipeline produced), or the
/// MISSING sentinel.
fn booking_cost_to_py(py: Python<'_>, c: &BookingCost) -> PyResult<Py<PyAny>> {
    match c {
        BookingCost::Missing => Ok(py
            .import("beancount.core.number")?
            .getattr("MISSING")?
            .into()),
        BookingCost::Cost(cost) => cost_to_py(py, cost),
        BookingCost::Spec(s) => {
            let currency: CurrencyOpt = match &s.currency {
                Some(CurrencySlot::Currency(c)) => CurrencyOpt::Set(c.clone()),
                Some(CurrencySlot::Missing) => CurrencyOpt::Missing,
                None => CurrencyOpt::None,
            };
            let cs = RsCostSpec {
                number_per: s.number_per,
                number_total: s.number_total,
                currency,
                date: s.date,
                label: s.label.clone(),
                merge: s.merge,
            };
            costspec_to_py(py, &cs)
        }
    }
}

/// Convert one Python `Posting` to a `BookingPosting`. Returns the
/// translation plus the opaque Python `account`, `flag`, and `meta`
/// objects so they can be re-emitted on the round-trip.
#[allow(clippy::type_complexity)]
pub fn py_to_booking_posting(
    py: Python<'_>,
    obj: &Py<PyAny>,
) -> PyResult<(BookingPosting, Py<PyAny>, Py<PyAny>, Py<PyAny>)> {
    let missing = py
        .import("beancount.core.number")?
        .getattr("MISSING")?;
    let account_obj = obj.getattr(py, "account")?;
    let account: String = account_obj.extract(py)?;
    let units_obj = obj.getattr(py, "units")?;
    let units = if units_obj.is_none(py) || units_obj.bind(py).is(&missing) {
        BookingAmount::AllMissing
    } else {
        py_to_booking_amount(py, &units_obj)?
    };
    let cost_obj = obj.getattr(py, "cost")?;
    let cost = py_to_booking_cost(py, &cost_obj)?;
    let price_obj = obj.getattr(py, "price")?;
    let price = if price_obj.is_none(py) || price_obj.bind(py).is(&missing) {
        None
    } else {
        Some(py_to_booking_amount(py, &price_obj)?)
    };
    let flag = obj.getattr(py, "flag")?;
    let meta_obj = obj.getattr(py, "meta")?;
    let meta = py_meta_to_meta(py, &meta_obj)?;
    Ok((
        BookingPosting {
            meta,
            account,
            units,
            cost,
            price,
        },
        account_obj,
        flag,
        meta_obj,
    ))
}

/// Emit a Python `Posting` NamedTuple from a `BookingPosting` plus the
/// opaque pass-through slots (account/flag/meta). When the booking pipeline
/// adds an auto-posting that has no source slot, the caller falls back to
/// fresh defaults (str account, None flag, None meta).
pub fn booking_posting_to_py(
    py: Python<'_>,
    p: &BookingPosting,
    account_fallback: Option<&Py<PyAny>>,
    flag_fallback: Option<&Py<PyAny>>,
    meta_fallback: Option<&Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let account: Py<PyAny> = match account_fallback {
        Some(a) => a.clone_ref(py),
        None => p.account.clone().into_pyobject(py).unwrap().into_any().unbind(),
    };
    let units: Py<PyAny> = match &p.units {
        BookingAmount::AllMissing => py.None(),
        other => booking_amount_to_py(py, other)?,
    };
    let cost: Py<PyAny> = match &p.cost {
        None => py.None(),
        Some(c) => booking_cost_to_py(py, c)?,
    };
    let price: Py<PyAny> = match &p.price {
        None => py.None(),
        Some(a) => booking_amount_to_py(py, a)?,
    };
    let flag: Py<PyAny> = match flag_fallback {
        Some(f) => f.clone_ref(py),
        None => py.None(),
    };
    let meta: Py<PyAny> = match meta_fallback {
        Some(m) => m.clone_ref(py),
        None => py.None(),
    };
    let module = py.import("beancount.core.data")?;
    Ok(module
        .getattr("Posting")?
        .call1((account, units, cost, price, flag, meta))?
        .into())
}

/// Walk a Python list of directives. `Transaction` entries are translated
/// into `RsTransaction`s; everything else is captured as a pass-through.
///
/// `options_map` is used to call upstream's `interpolate.infer_tolerances`
/// on each transaction's pre-booking postings; the resulting map is stashed
/// on `RsTransaction.tolerances_max` and re-attached to the rebuilt entry's
/// meta as `__tolerances__` in `entries_to_py_list`. This mirrors
/// `booking_full.book()`'s behavior.
pub fn py_list_to_entries(
    py: Python<'_>,
    entries: &Py<PyAny>,
    options_map: &Py<PyAny>,
) -> PyResult<Vec<RsEntry>> {
    let interpolate_mod = py.import("beancount.core.interpolate")?;
    let infer_tolerances = interpolate_mod.getattr("infer_tolerances")?;
    let bound = entries.bind(py);
    let mut out = Vec::with_capacity(bound.len().unwrap_or(0));
    for item in bound.try_iter()? {
        let item = item?;
        let py_obj: Py<PyAny> = item.clone().into();
        let type_name: String = item.get_type().name()?.to_string();
        if type_name == "Transaction" {
            let meta_obj = item.getattr("meta")?;
            let meta_pyobj: Py<PyAny> = meta_obj.into();
            let meta = py_meta_to_meta(py, &meta_pyobj)?;
            let date_obj = item.getattr("date")?;
            let date_pyobj: Py<PyAny> = date_obj.into();
            let date = py_date_to_naive(py, &date_pyobj)?;
            let postings_obj = item.getattr("postings")?;
            let mut postings = Vec::new();
            let mut posting_accounts = Vec::new();
            let mut posting_metas = Vec::new();
            let mut posting_flags = Vec::new();
            let mut source_by_lineno: HashMap<u32, usize> = HashMap::new();
            let mut auto_posting_linenos: std::collections::HashSet<u32> = std::collections::HashSet::new();
            for (i, p) in postings_obj.try_iter()?.enumerate() {
                let p = p?;
                let p_obj: Py<PyAny> = p.into();
                let (bp, a, f, m) = py_to_booking_posting(py, &p_obj)?;
                if let Some(ln) = bp.meta.lineno {
                    source_by_lineno.entry(ln).or_insert(i);
                    if bp.units.is_all_missing() {
                        auto_posting_linenos.insert(ln);
                    }
                }
                postings.push(bp);
                posting_accounts.push(a);
                posting_flags.push(f);
                posting_metas.push(m);
            }
            // Call upstream `interpolate.infer_tolerances(postings, options_map, mode=...)`
            // for both "max" (used to populate `__tolerances__` meta) and
            // "min" (used as the actual `tolerances_interp` when the option
            // `use_precise_interpolation` is set).
            //
            // We hold onto the raw PyDict for "max" so its insertion order
            // (and thus the entry's `str(meta)` hash) matches upstream. For
            // the booking pipeline we still need a `HashMap<String, Decimal>`,
            // so we extract a copy — order doesn't matter for the pipeline.
            // The returned dict can contain a `MISSING`-class key (when a
            // posting had `units.currency is MISSING`); we skip such keys
            // when copying to the HashMap.
            let call_infer = |mode: &str| -> PyResult<Py<PyAny>> {
                let kw = PyDict::new(py);
                kw.set_item("mode", mode)?;
                let tol_py = infer_tolerances
                    .call((postings_obj.clone(), options_map.bind(py).clone()), Some(&kw))?;
                Ok(tol_py.into())
            };
            let dict_to_hashmap = |tol_py: &Py<PyAny>| -> PyResult<HashMap<String, Decimal>> {
                let mut out: HashMap<String, Decimal> = HashMap::new();
                let bound = tol_py.bind(py);
                let items = bound.call_method0("items")?;
                for it in items.try_iter()? {
                    let it = it?;
                    let key_obj = it.get_item(0)?;
                    let Ok(k) = key_obj.extract::<String>() else {
                        continue;
                    };
                    let v_obj: Py<PyAny> = it.get_item(1)?.into();
                    let v = py_decimal_to_decimal(py, &v_obj)?;
                    out.insert(k, v);
                }
                Ok(out)
            };
            let tolerances_max_py = call_infer("max")?;
            let use_precise = options_map
                .bind(py)
                .get_item("use_precise_interpolation")
                .ok()
                .and_then(|v| v.extract::<bool>().ok())
                .unwrap_or(false);
            let tolerances_interp_hm = if use_precise {
                let tol_min_py = call_infer("min")?;
                dict_to_hashmap(&tol_min_py)?
            } else {
                dict_to_hashmap(&tolerances_max_py)?
            };
            out.push(RsEntry::Transaction(RsTransaction {
                py_obj,
                txn: BookingTransaction {
                    meta,
                    date,
                    postings,
                    tolerances: tolerances_interp_hm,
                },
                posting_metas,
                posting_accounts,
                posting_flags,
                source_by_lineno,
                auto_posting_linenos,
                tolerances_max_py,
            }));
        } else {
            out.push(RsEntry::PassThrough(py_obj));
        }
    }
    Ok(out)
}

/// Re-emit the directive stream after booking. Each `RsEntry::Transaction`
/// is rebuilt via the upstream `Transaction._replace(postings=...)` so flag,
/// payee, narration, tags, and links round-trip unchanged. `PassThrough`s
/// are emitted verbatim.
///
/// `booked_per_txn` is indexed by input-Transaction order and contains the
/// updated `BookingTransaction` (post-booking) for each Transaction entry.
pub fn entries_to_py_list(
    py: Python<'_>,
    entries: &[RsEntry],
    booked_per_txn: &[BookingTransaction],
) -> PyResult<Py<PyAny>> {
    // Booking can drop entries (categorize_by_currency errors → entry dropped
    // from output). Match booked entries back to source entries by
    // `(meta.lineno, date)`; entries with no match are dropped from the output
    // stream too (mirroring upstream behavior).
    use std::collections::HashMap as Hm;
    let mut booked_by_lineno: Hm<(Option<u32>, chrono::NaiveDate), &BookingTransaction> = Hm::new();
    for b in booked_per_txn {
        booked_by_lineno.insert((b.meta.lineno, b.date), b);
    }
    let out = PyList::empty(py);
    for e in entries {
        match e {
            RsEntry::PassThrough(o) => {
                out.append(o.clone_ref(py))?;
            }
            RsEntry::Transaction(rs_txn) => {
                let key = (rs_txn.txn.meta.lineno, rs_txn.txn.date);
                let booked = match booked_by_lineno.get(&key) {
                    Some(b) => *b,
                    // Booking dropped this entry (e.g. categorize_by_currency
                    // error). Skip it from the output stream.
                    None => continue,
                };
                let py_postings = PyList::empty(py);
                for bp in booked.postings.iter() {
                    let src_idx = bp
                        .meta
                        .lineno
                        .and_then(|ln| rs_txn.source_by_lineno.get(&ln).copied());
                    let is_auto = bp
                        .meta
                        .lineno
                        .map(|ln| rs_txn.auto_posting_linenos.contains(&ln))
                        .unwrap_or(false);
                    let (acc, flag, src_meta) = match src_idx {
                        Some(i) => (
                            Some(&rs_txn.posting_accounts[i]),
                            Some(&rs_txn.posting_flags[i]),
                            Some(&rs_txn.posting_metas[i]),
                        ),
                        None => (None, None, None),
                    };
                    // For auto-postings, tag meta with `__automatic__: True`
                    // (copying the source meta dict so we don't mutate the
                    // original). For non-auto postings, pass the source meta
                    // through unchanged.
                    let meta_for_emit: Option<Py<PyAny>> = if is_auto {
                        let new_meta = match src_meta {
                            Some(m) => {
                                let bm = m.bind(py);
                                if bm.is_none() {
                                    let d = PyDict::new(py);
                                    d.into_any().unbind()
                                } else {
                                    let copied = bm.call_method0("copy")?;
                                    copied.unbind()
                                }
                            }
                            None => PyDict::new(py).into_any().unbind(),
                        };
                        new_meta
                            .bind(py)
                            .set_item("__automatic__", true)?;
                        Some(new_meta)
                    } else {
                        src_meta.map(|m| m.clone_ref(py))
                    };
                    let py_p = booking_posting_to_py(
                        py,
                        bp,
                        acc,
                        flag,
                        meta_for_emit.as_ref(),
                    )?;
                    py_postings.append(py_p)?;
                }
                // Build a meta dict that copies entry.meta and adds
                // `__tolerances__: tolerances_max` so downstream consumers
                // (validation/printer/context/interpolate) see the same key
                // upstream's `booking_full.book` populates.
                let original_meta = rs_txn.py_obj.bind(py).getattr("meta")?;
                let new_meta: Bound<'_, PyAny> = if original_meta.is_none() {
                    PyDict::new(py).into_any()
                } else {
                    original_meta.call_method0("copy")?
                };
                // Attach the raw `infer_tolerances(mode="max")` dict so its
                // insertion order matches upstream and the entry's stable hash
                // (which interpolates `str(meta)`) is byte-identical.
                new_meta.set_item("__tolerances__", rs_txn.tolerances_max_py.bind(py))?;
                let replaced = rs_txn
                    .py_obj
                    .call_method(py, "_replace", (), Some(&{
                        let kw = PyDict::new(py);
                        kw.set_item("postings", py_postings)?;
                        kw.set_item("meta", new_meta)?;
                        kw
                    }))?;
                out.append(replaced)?;
            }
        }
    }
    Ok(out.into())
}

/// Per-directive booking method override extracted from `Open` directives.
pub fn collect_methods_from_open(
    py: Python<'_>,
    entries: &Py<PyAny>,
) -> PyResult<HashMap<String, Booking>> {
    let bound = entries.bind(py);
    let mut methods: HashMap<String, Booking> = HashMap::new();
    for item in bound.try_iter()? {
        let item = item?;
        let type_name: String = item.get_type().name()?.to_string();
        if type_name != "Open" {
            continue;
        }
        let booking_obj = item.getattr("booking")?;
        if booking_obj.is_none() {
            continue;
        }
        let account: String = item.getattr("account")?.extract()?;
        let booking_pyobj: Py<PyAny> = booking_obj.into();
        let b = py_to_booking(py, &booking_pyobj)?;
        methods.insert(account, b);
    }
    Ok(methods)
}

/// Extracted slices of `options_map` that the booking pipeline reads.
pub struct RsOptionsMap {
    pub default_method: Booking,
    pub tolerances: HashMap<String, Decimal>,
}

/// Translate the relevant slices of a Python `options_map` into Rust. The
/// `booking_method` slot is required; `inferred_tolerance_default` is
/// optional and may be absent on hand-rolled options maps from tests.
pub fn py_options_map(py: Python<'_>, options_map: &Py<PyAny>) -> PyResult<RsOptionsMap> {
    let bound = options_map.bind(py);
    let default_method = match bound.get_item("booking_method") {
        Ok(b) => {
            let pyobj: Py<PyAny> = b.into();
            py_to_booking(py, &pyobj)?
        }
        Err(_) => Booking::Strict,
    };
    let mut tolerances: HashMap<String, Decimal> = HashMap::new();
    if let Ok(tol) = bound.get_item("inferred_tolerance_default") {
        if !tol.is_none() {
            // dict[str, Decimal] — iterate items.
            if let Ok(items) = tol.call_method0("items") {
                for item in items.try_iter()? {
                    let item = item?;
                    let k: String = item.get_item(0)?.extract()?;
                    let v_obj: Py<PyAny> = item.get_item(1)?.into();
                    let v = py_decimal_to_decimal(py, &v_obj)?;
                    tolerances.insert(k, v);
                }
            }
        }
    }
    Ok(RsOptionsMap {
        default_method,
        tolerances,
    })
}

/// Translate a Python `initial_balances` mapping (`dict[Account, Inventory]`)
/// into a Rust `HashMap<String, Inventory>`. `None` returns `None`.
pub fn py_initial_balances(
    py: Python<'_>,
    obj: &Py<PyAny>,
) -> PyResult<HashMap<String, Inventory>> {
    let mut out: HashMap<String, Inventory> = HashMap::new();
    let bound = obj.bind(py);
    let items = bound.call_method0("items")?;
    for item in items.try_iter()? {
        let item = item?;
        let k: String = item.get_item(0)?.extract()?;
        let v_obj: Py<PyAny> = item.get_item(1)?.into();
        let inv = py_to_inventory(py, &v_obj)?;
        out.insert(k, inv);
    }
    Ok(out)
}

/// Emit a Python list of `BookingError` NamedTuples for each Rust booking
/// error. Each error's third (entry) slot is populated with the original
/// Python `Transaction` whose `meta.lineno` matches the error's `source`.
/// If no source entry matches, the entry slot is left as `None`.
pub fn errors_to_py(
    py: Python<'_>,
    errors: &[AnyBookingError],
    entries: &[RsEntry],
) -> PyResult<Py<PyAny>> {
    use std::collections::HashMap as Hm;
    // Build a lookup from any line within a transaction (txn line + each
    // posting's line) to that transaction's source Python object. Booking
    // errors carry the *posting's* source meta, not the transaction's, so a
    // direct txn-lineno lookup misses; this map covers both.
    let mut entry_by_lineno: Hm<u32, Py<PyAny>> = Hm::new();
    for e in entries {
        if let RsEntry::Transaction(rs_txn) = e {
            if let Some(ln) = rs_txn.txn.meta.lineno {
                entry_by_lineno
                    .entry(ln)
                    .or_insert_with(|| rs_txn.py_obj.clone_ref(py));
            }
            for posting in &rs_txn.txn.postings {
                if let Some(ln) = posting.meta.lineno {
                    entry_by_lineno
                        .entry(ln)
                        .or_insert_with(|| rs_txn.py_obj.clone_ref(py));
                }
            }
        }
    }
    let out = PyList::empty(py);
    let booking_mod = py.import("beancount.parser.booking")?;
    let booking_full_mod = py.import("beancount.parser.booking_full")?;
    let booking_method_mod = py.import("beancount.parser.booking_method")?;
    for e in errors {
        let (ctor, source, msg): (Bound<'_, PyAny>, &Meta, &str) = match e {
            AnyBookingError::Categorization(c) => (
                booking_full_mod.getattr("CategorizationError")?,
                &c.source,
                c.message.as_str(),
            ),
            AnyBookingError::Reduction(c) => (
                booking_full_mod.getattr("ReductionError")?,
                &c.source,
                c.message.as_str(),
            ),
            AnyBookingError::Ambiguous(c) => (
                booking_method_mod.getattr("AmbiguousMatchError")?,
                &c.source,
                c.message.as_str(),
            ),
            AnyBookingError::Interpolation(c) => (
                booking_full_mod.getattr("InterpolationError")?,
                &c.source,
                c.message.as_str(),
            ),
            AnyBookingError::Booking(c) => (
                booking_mod.getattr("BookingError")?,
                &c.source,
                c.message.as_str(),
            ),
        };
        let meta_dict = meta_to_py_dict(py, source)?;
        let entry_obj: Py<PyAny> = source
            .lineno
            .and_then(|ln| entry_by_lineno.get(&ln))
            .map(|o| o.clone_ref(py))
            .unwrap_or_else(|| py.None());
        let tup = ctor.call1((meta_dict, msg, entry_obj))?;
        out.append(tup)?;
    }
    Ok(out.into())
}

fn meta_to_py_dict(py: Python<'_>, m: &Meta) -> PyResult<Py<PyAny>> {
    let dict = PyDict::new(py);
    if let Some(f) = &m.filename {
        dict.set_item("filename", f.clone())?;
    } else {
        dict.set_item("filename", py.None())?;
    }
    if let Some(l) = m.lineno {
        dict.set_item("lineno", l)?;
    } else {
        dict.set_item("lineno", py.None())?;
    }
    Ok(dict.into())
}
