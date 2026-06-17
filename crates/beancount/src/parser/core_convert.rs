//! PyO3 round-trip adapters for `core/` value types. Mirrors the pattern
//! established by `parser/booking_convert.rs` in M2.
//!
//! Each upstream Python NamedTuple (Open/Close/Commodity/.../Transaction) has
//! a `py_to_<name>` and `<name>_to_py` pair that crosses the PyO3 boundary.
//! The 12-way `Directive` dispatch uses cached `PyType` handles (Spike 2.1).
//!
//! Note on `Posting`: `crate::core::data::Posting` (the M3 data-layer type
//! converted here) is distinct from `crate::parser::booking_convert::RsPosting`
//! (the M2 booking carrier). M4's loader rewiring will collapse them; until
//! then both exist and `py_to_posting_data` / `posting_data_to_py` serve the
//! data layer.
//!
//! `DisplayContext` is snapshot-only (Group 2 Task 2.3): the Python builder
//! owns the live parse-time accumulator; Rust takes a one-way snapshot and
//! `display_context_to_py` replays it into a fresh Python builder.

use chrono::NaiveDate;
use once_cell::sync::OnceCell;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyType};
use rust_decimal::Decimal;
use std::collections::BTreeSet;

use crate::core::account_types::AccountTypes;
use crate::core::data::{
    Balance, Close, Commodity, Custom, CustomValue, Directive, Document, Event, Meta, MetaValue,
    Open, Pad, Posting, PostingCost, Price, Query, Transaction,
};
use crate::core::data::Note;
use crate::core::display_context::{CurrencyContext, DisplayContext, DEFAULT_KEY};
use crate::core::prices::{CurrencyPair, PriceMap};
use crate::core::realization::{RealAccount, RealEntry};
use crate::parser::booking_convert::{
    amount_to_py, cost_to_py, costspec_to_py, decimal_to_py_decimal, inventory_to_py,
    naive_to_py_date, py_date_to_naive, py_decimal_to_decimal, py_to_amount, py_to_cost,
    py_to_costspec, py_to_inventory,
};

// ---------------------------------------------------------------------------
// Cached PyType handles for the 12 directive NamedTuples (Spike 2.1 pattern).
// ---------------------------------------------------------------------------

macro_rules! cached_type {
    ($name:ident, $module:literal, $attr:literal) => {
        pub(crate) fn $name(py: Python<'_>) -> &'static Py<PyType> {
            static CELL: OnceCell<Py<PyType>> = OnceCell::new();
            CELL.get_or_init(|| {
                let m = PyModule::import(py, $module).unwrap();
                let ty: Bound<'_, PyType> = m.getattr($attr).unwrap().cast_into().unwrap();
                ty.unbind()
            })
        }
    };
}

cached_type!(open_type, "beancount.core.data", "Open");
cached_type!(close_type, "beancount.core.data", "Close");
cached_type!(commodity_type, "beancount.core.data", "Commodity");
cached_type!(pad_type, "beancount.core.data", "Pad");
cached_type!(balance_type, "beancount.core.data", "Balance");
cached_type!(transaction_type, "beancount.core.data", "Transaction");
cached_type!(note_type, "beancount.core.data", "Note");
cached_type!(event_type, "beancount.core.data", "Event");
cached_type!(query_type, "beancount.core.data", "Query");
cached_type!(price_type, "beancount.core.data", "Price");
cached_type!(document_type, "beancount.core.data", "Document");
cached_type!(custom_type, "beancount.core.data", "Custom");

// ---------------------------------------------------------------------------
// Meta dict round-trip.
// ---------------------------------------------------------------------------

/// Convert a Python NamedTuple `meta` dict to a pure-Rust `Meta`. Values are
/// classified by Python type (str / bool / Decimal / date / Amount / None);
/// anything else is stringified into `MetaValue::Other`.
pub fn py_to_meta(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Meta> {
    let mut out = Meta::new();
    let dict: &Bound<'_, PyDict> = obj.cast()?;
    for (k, v) in dict.iter() {
        let key: String = k.extract()?;
        let value = if v.is_none() {
            MetaValue::None
        } else if v.is_instance_of::<pyo3::types::PyBool>() {
            MetaValue::Bool(v.extract::<bool>()?)
        } else if v.is_instance_of::<pyo3::types::PyInt>() {
            // Plain Python `int` (e.g. `lineno`). Kept as a distinct
            // `MetaValue::Int` so it round-trips back to a Python `int` and
            // `str()`-coerces to a bare integer for `compare::hash_entry`.
            MetaValue::Int(v.extract::<i64>()?)
        } else if let Ok(s) = v.extract::<String>() {
            MetaValue::Str(s)
        } else if v.hasattr("number")? && v.hasattr("currency")? {
            // Amount NamedTuple.
            let pv: Py<PyAny> = v.clone().into();
            MetaValue::Amount(py_to_amount(py, &pv)?)
        } else if v.hasattr("as_tuple")? {
            // decimal.Decimal.
            let pv: Py<PyAny> = v.clone().into();
            MetaValue::Decimal(py_decimal_to_decimal(py, &pv)?)
        } else if v.hasattr("isoformat")? {
            // datetime.date.
            let pv: Py<PyAny> = v.clone().into();
            MetaValue::Date(py_date_to_naive(py, &pv)?)
        } else {
            // Escape hatch for values the enum doesn't model precisely (e.g.
            // booking's `__tolerances__` dict). Store the Python `repr()` —
            // which is `eval`-able for the container/Decimal/date values
            // Beancount actually puts in meta — so `meta_to_py` can rebuild
            // the original object rather than emitting a bare string.
            MetaValue::Other(v.repr()?.extract()?)
        };
        out.insert(key, value);
    }
    Ok(out)
}

/// Inverse of `py_to_meta`. Re-emits a Python `dict`. Insertion order follows
/// Rust `HashMap` iteration order; downstream hashing sorts keys, so this is
/// safe for the round-trip differential.
pub fn meta_to_py(py: Python<'_>, m: &Meta) -> PyResult<Py<PyAny>> {
    let dict = PyDict::new(py);
    for (k, v) in m {
        let pv: Py<PyAny> = match v {
            MetaValue::Str(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
            MetaValue::Int(n) => n.into_pyobject(py).unwrap().into_any().unbind(),
            MetaValue::Decimal(d) => decimal_to_py_decimal(py, *d)?,
            MetaValue::Date(d) => naive_to_py_date(py, *d)?,
            MetaValue::Account(a) => a.clone().into_pyobject(py).unwrap().into_any().unbind(),
            MetaValue::Currency(c) => c.clone().into_pyobject(py).unwrap().into_any().unbind(),
            MetaValue::Tag(t) => t.clone().into_pyobject(py).unwrap().into_any().unbind(),
            MetaValue::Bool(b) => b.into_pyobject(py).unwrap().to_owned().into_any().unbind(),
            MetaValue::Amount(a) => amount_to_py(py, a)?,
            MetaValue::None => py.None(),
            MetaValue::Other(s) => {
                // `s` is the Python `repr()` captured by `py_to_meta`. Rebuild
                // the original object via `eval` with `Decimal`/`datetime` in
                // scope; fall back to the raw string if it isn't eval-able.
                let globals = PyDict::new(py);
                let decimal = PyModule::import(py, "decimal")?.getattr("Decimal")?;
                globals.set_item("Decimal", decimal)?;
                let datetime_mod = PyModule::import(py, "datetime")?;
                globals.set_item("datetime", datetime_mod)?;
                // pyo3 0.29's `eval` takes `&CStr`, so `s` is wrapped in a
                // `CString`. The `Err` arm fires only if `s` contains an
                // interior NUL byte — unreachable for a Python `repr()` of a
                // meta value — and falls back to the same raw-string path as a
                // non-eval-able expression, so behavior is identical to the
                // pre-0.29 `&str` form.
                match std::ffi::CString::new(s.as_str()) {
                    Ok(code) => match py.eval(code.as_c_str(), Some(&globals), None) {
                        Ok(obj) => obj.unbind(),
                        Err(_) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
                    },
                    Err(_) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
                }
            }
        };
        dict.set_item(k, pv)?;
    }
    Ok(dict.unbind().into())
}

// ---------------------------------------------------------------------------
// Shared helpers.
// ---------------------------------------------------------------------------

/// Read an optional `frozenset[str]` field: Python `None` → `None`, else a
/// `BTreeSet` of the members.
fn py_to_opt_strset(obj: &Bound<'_, PyAny>) -> PyResult<Option<BTreeSet<String>>> {
    if obj.is_none() {
        return Ok(None);
    }
    let mut set = BTreeSet::new();
    for item in obj.try_iter()? {
        set.insert(item?.extract::<String>()?);
    }
    Ok(Some(set))
}

/// Read a required `frozenset[str]` field into a `BTreeSet`.
fn py_to_strset(obj: &Bound<'_, PyAny>) -> PyResult<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    for item in obj.try_iter()? {
        set.insert(item?.extract::<String>()?);
    }
    Ok(set)
}

/// Build a Python `frozenset` from a `BTreeSet<String>`.
fn strset_to_py(py: Python<'_>, set: &BTreeSet<String>) -> PyResult<Py<PyAny>> {
    let list = PyList::new(py, set.iter())?;
    Ok(py
        .get_type::<pyo3::types::PyFrozenSet>()
        .call1((list,))?
        .into())
}

fn opt_strset_to_py(py: Python<'_>, set: &Option<BTreeSet<String>>) -> PyResult<Py<PyAny>> {
    match set {
        Some(s) => strset_to_py(py, s),
        None => Ok(py.None()),
    }
}

/// Read an optional single-character `flag` field.
fn py_to_opt_flag(obj: &Bound<'_, PyAny>) -> PyResult<Option<char>> {
    if obj.is_none() {
        return Ok(None);
    }
    let s: String = obj.extract()?;
    Ok(s.chars().next())
}

fn opt_flag_to_py(py: Python<'_>, flag: Option<char>) -> Py<PyAny> {
    match flag {
        Some(c) => c.to_string().into_pyobject(py).unwrap().into_any().unbind(),
        None => py.None(),
    }
}

// ---------------------------------------------------------------------------
// Open / Close / Commodity / Pad / Balance round-trips.
// ---------------------------------------------------------------------------

pub fn py_to_open(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Open> {
    Ok(Open {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        account: obj.getattr("account")?.extract()?,
        currencies: {
            let c = obj.getattr("currencies")?;
            if c.is_none() {
                None
            } else {
                Some(c.extract::<Vec<String>>()?)
            }
        },
        booking: {
            let b = obj.getattr("booking")?;
            if b.is_none() {
                None
            } else {
                Some(crate::parser::booking_convert::py_to_booking(py, &b.into())?)
            }
        },
    })
}

pub fn open_to_py(py: Python<'_>, o: &Open) -> PyResult<Py<PyAny>> {
    let ty = open_type(py).bind(py);
    let currencies: Py<PyAny> = match &o.currencies {
        Some(v) => v.clone().into_pyobject(py)?.into_any().unbind(),
        None => py.None(),
    };
    let booking: Py<PyAny> = match o.booking {
        Some(b) => crate::parser::booking_convert::booking_to_py(py, b)?,
        None => py.None(),
    };
    let args = (
        meta_to_py(py, &o.meta)?,
        naive_to_py_date(py, o.date)?,
        o.account.clone(),
        currencies,
        booking,
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_close(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Close> {
    Ok(Close {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        account: obj.getattr("account")?.extract()?,
    })
}

pub fn close_to_py(py: Python<'_>, c: &Close) -> PyResult<Py<PyAny>> {
    let ty = close_type(py).bind(py);
    let args = (
        meta_to_py(py, &c.meta)?,
        naive_to_py_date(py, c.date)?,
        c.account.clone(),
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_commodity(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Commodity> {
    Ok(Commodity {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        currency: obj.getattr("currency")?.extract()?,
    })
}

pub fn commodity_to_py(py: Python<'_>, c: &Commodity) -> PyResult<Py<PyAny>> {
    let ty = commodity_type(py).bind(py);
    let args = (
        meta_to_py(py, &c.meta)?,
        naive_to_py_date(py, c.date)?,
        c.currency.clone(),
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_pad(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Pad> {
    Ok(Pad {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        account: obj.getattr("account")?.extract()?,
        source_account: obj.getattr("source_account")?.extract()?,
    })
}

pub fn pad_to_py(py: Python<'_>, p: &Pad) -> PyResult<Py<PyAny>> {
    let ty = pad_type(py).bind(py);
    let args = (
        meta_to_py(py, &p.meta)?,
        naive_to_py_date(py, p.date)?,
        p.account.clone(),
        p.source_account.clone(),
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_balance(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Balance> {
    let tolerance = {
        let t = obj.getattr("tolerance")?;
        if t.is_none() {
            None
        } else {
            Some(py_decimal_to_decimal(py, &t.into())?)
        }
    };
    let diff_amount = {
        let d = obj.getattr("diff_amount")?;
        if d.is_none() {
            None
        } else {
            Some(py_to_amount(py, &d.into())?)
        }
    };
    Ok(Balance {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        account: obj.getattr("account")?.extract()?,
        amount: py_to_amount(py, &obj.getattr("amount")?.into())?,
        tolerance,
        diff_amount,
    })
}

pub fn balance_to_py(py: Python<'_>, b: &Balance) -> PyResult<Py<PyAny>> {
    let ty = balance_type(py).bind(py);
    let tolerance: Py<PyAny> = match b.tolerance {
        Some(d) => decimal_to_py_decimal(py, d)?,
        None => py.None(),
    };
    let diff_amount: Py<PyAny> = match &b.diff_amount {
        Some(a) => amount_to_py(py, a)?,
        None => py.None(),
    };
    let args = (
        meta_to_py(py, &b.meta)?,
        naive_to_py_date(py, b.date)?,
        b.account.clone(),
        amount_to_py(py, &b.amount)?,
        tolerance,
        diff_amount,
    );
    Ok(ty.call1(args)?.unbind())
}

// ---------------------------------------------------------------------------
// Note / Event / Query / Price / Document / Custom round-trips.
// ---------------------------------------------------------------------------

pub fn py_to_note(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Note> {
    Ok(Note {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        account: obj.getattr("account")?.extract()?,
        comment: obj.getattr("comment")?.extract()?,
        tags: py_to_opt_strset(&obj.getattr("tags")?)?,
        links: py_to_opt_strset(&obj.getattr("links")?)?,
    })
}

pub fn note_to_py(py: Python<'_>, n: &Note) -> PyResult<Py<PyAny>> {
    let ty = note_type(py).bind(py);
    let args = (
        meta_to_py(py, &n.meta)?,
        naive_to_py_date(py, n.date)?,
        n.account.clone(),
        n.comment.clone(),
        opt_strset_to_py(py, &n.tags)?,
        opt_strset_to_py(py, &n.links)?,
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_event(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Event> {
    Ok(Event {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        type_: obj.getattr("type")?.extract()?,
        description: obj.getattr("description")?.extract()?,
    })
}

pub fn event_to_py(py: Python<'_>, e: &Event) -> PyResult<Py<PyAny>> {
    let ty = event_type(py).bind(py);
    let args = (
        meta_to_py(py, &e.meta)?,
        naive_to_py_date(py, e.date)?,
        e.type_.clone(),
        e.description.clone(),
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_query(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Query> {
    Ok(Query {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        name: obj.getattr("name")?.extract()?,
        query_string: obj.getattr("query_string")?.extract()?,
    })
}

pub fn query_to_py(py: Python<'_>, q: &Query) -> PyResult<Py<PyAny>> {
    let ty = query_type(py).bind(py);
    let args = (
        meta_to_py(py, &q.meta)?,
        naive_to_py_date(py, q.date)?,
        q.name.clone(),
        q.query_string.clone(),
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_price(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Price> {
    Ok(Price {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        currency: obj.getattr("currency")?.extract()?,
        amount: py_to_amount(py, &obj.getattr("amount")?.into())?,
    })
}

pub fn price_to_py(py: Python<'_>, p: &Price) -> PyResult<Py<PyAny>> {
    let ty = price_type(py).bind(py);
    let args = (
        meta_to_py(py, &p.meta)?,
        naive_to_py_date(py, p.date)?,
        p.currency.clone(),
        amount_to_py(py, &p.amount)?,
    );
    Ok(ty.call1(args)?.unbind())
}

pub fn py_to_document(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Document> {
    Ok(Document {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        account: obj.getattr("account")?.extract()?,
        filename: obj.getattr("filename")?.extract()?,
        tags: py_to_opt_strset(&obj.getattr("tags")?)?,
        links: py_to_opt_strset(&obj.getattr("links")?)?,
    })
}

pub fn document_to_py(py: Python<'_>, d: &Document) -> PyResult<Py<PyAny>> {
    let ty = document_type(py).bind(py);
    let args = (
        meta_to_py(py, &d.meta)?,
        naive_to_py_date(py, d.date)?,
        d.account.clone(),
        d.filename.clone(),
        opt_strset_to_py(py, &d.tags)?,
        opt_strset_to_py(py, &d.links)?,
    );
    Ok(ty.call1(args)?.unbind())
}

/// Convert one element of `Custom.values` — an upstream `ValueType(value,
/// dtype)` NamedTuple — to a `CustomValue`. The variant is chosen by the
/// runtime Python type of `value`, with `dtype == account.TYPE` selecting the
/// `Account` variant for string values.
fn py_to_custom_value(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<CustomValue> {
    let value = obj.getattr("value")?;
    let dtype = obj.getattr("dtype")?;
    let account_type = PyModule::import(py, "beancount.core.account")?.getattr("TYPE")?;
    if dtype.eq(&account_type)? {
        return Ok(CustomValue::Account(value.extract()?));
    }
    // The Rust grammar tags account-typed custom values with the literal
    // sentinel string `"account_type_marker"` rather than `account.TYPE`
    // (which is `"<AccountDummy>"`) so the grammar.py `dtype is None` branch
    // is skipped. Recognise both here so the round-trip preserves the variant.
    if let Ok(s) = dtype.extract::<String>() {
        if s == "account_type_marker" {
            return Ok(CustomValue::Account(value.extract()?));
        }
    }
    if let Ok(b) = value.extract::<bool>() {
        return Ok(CustomValue::Bool(b));
    }
    if value.hasattr("number")? && value.hasattr("currency")? {
        let pv: Py<PyAny> = value.into();
        return Ok(CustomValue::Amount(py_to_amount(py, &pv)?));
    }
    if value.hasattr("as_tuple")? {
        let pv: Py<PyAny> = value.into();
        return Ok(CustomValue::Decimal(py_decimal_to_decimal(py, &pv)?));
    }
    if value.hasattr("isoformat")? {
        let pv: Py<PyAny> = value.into();
        return Ok(CustomValue::Date(py_date_to_naive(py, &pv)?));
    }
    Ok(CustomValue::Str(value.extract()?))
}

/// Inverse of `py_to_custom_value`. Re-emits an upstream `ValueType(value,
/// dtype)` from `parser.grammar`, mirroring the dtype the grammar assigns.
fn custom_value_to_py(py: Python<'_>, v: &CustomValue) -> PyResult<Py<PyAny>> {
    let value_type = PyModule::import(py, "beancount.parser.grammar")?.getattr("ValueType")?;
    let (value, dtype): (Py<PyAny>, Py<PyAny>) = match v {
        CustomValue::Str(s) => (
            s.clone().into_pyobject(py).unwrap().into_any().unbind(),
            py.get_type::<pyo3::types::PyString>().into(),
        ),
        CustomValue::Decimal(d) => (
            decimal_to_py_decimal(py, *d)?,
            PyModule::import(py, "decimal")?
                .getattr("Decimal")?
                .into(),
        ),
        CustomValue::Date(nd) => (
            naive_to_py_date(py, *nd)?,
            PyModule::import(py, "datetime")?
                .getattr("date")?
                .into(),
        ),
        CustomValue::Account(a) => (
            a.clone().into_pyobject(py).unwrap().into_any().unbind(),
            PyModule::import(py, "beancount.core.account")?
                .getattr("TYPE")?
                .into(),
        ),
        CustomValue::Currency(c) => (
            c.clone().into_pyobject(py).unwrap().into_any().unbind(),
            py.get_type::<pyo3::types::PyString>().into(),
        ),
        CustomValue::Amount(a) => (
            amount_to_py(py, a)?,
            PyModule::import(py, "beancount.core.amount")?
                .getattr("Amount")?
                .into(),
        ),
        CustomValue::Bool(b) => (
            b.into_pyobject(py).unwrap().to_owned().into_any().unbind(),
            py.get_type::<pyo3::types::PyBool>().into(),
        ),
    };
    Ok(value_type.call1((value, dtype))?.into())
}

pub fn py_to_custom(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Custom> {
    let values_py = obj.getattr("values")?;
    let mut values = Vec::new();
    for v in values_py.try_iter()? {
        values.push(py_to_custom_value(py, &v?)?);
    }
    Ok(Custom {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        type_: obj.getattr("type")?.extract()?,
        values,
    })
}

pub fn custom_to_py(py: Python<'_>, c: &Custom) -> PyResult<Py<PyAny>> {
    let ty = custom_type(py).bind(py);
    let values = PyList::empty(py);
    for v in &c.values {
        values.append(custom_value_to_py(py, v)?)?;
    }
    let args = (
        meta_to_py(py, &c.meta)?,
        naive_to_py_date(py, c.date)?,
        c.type_.clone(),
        values,
    );
    Ok(ty.call1(args)?.unbind())
}

// ---------------------------------------------------------------------------
// Posting (data-layer) round-trip.
// ---------------------------------------------------------------------------

/// Convert a Python `Posting` to the M3 data-layer `crate::core::data::Posting`
/// (distinct from `booking_convert::RsPosting`). `units` may be `None`; `cost`
/// may be a `Cost` or `CostSpec`.
pub fn py_to_posting_data(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Posting> {
    // The parser leaves auto-interpolated slots as the bare `MISSING` sentinel
    // (e.g. a posting with no amount has `units is MISSING`). The M3 data-layer
    // `Posting` has no MISSING representation, so collapse `MISSING` to `None`;
    // `posting_data_to_py` re-materializes `None` as `MISSING` for booking.
    let missing = PyModule::import(py, "beancount.core.number")?.getattr("MISSING")?;
    // `units`/`price` are each one of: `None`, the `MISSING` sentinel (no
    // amount given), a complete `Amount`, or an `Amount` whose
    // `number`/`currency` is itself `MISSING` (incomplete, awaiting booking).
    // Complete amounts go in the `Amount` slot, incomplete ones in the
    // `*_incomplete` slot so the MISSING sentinels survive the parse→book
    // round-trip.
    let (units, units_incomplete) =
        py_amount_slot_to_data(py, &obj.getattr("units")?, &missing)?;
    let cost = {
        let c = obj.getattr("cost")?;
        if c.is_none() || c.is(&missing) {
            None
        } else if c.hasattr("number_per")? {
            let cs: Py<PyAny> = c.into();
            Some(PostingCost::Spec(py_to_costspec(py, &cs)?))
        } else {
            let co: Py<PyAny> = c.into();
            Some(PostingCost::Cost(py_to_cost(py, &co)?))
        }
    };
    let (price, price_incomplete) =
        py_amount_slot_to_data(py, &obj.getattr("price")?, &missing)?;
    let meta = {
        let m = obj.getattr("meta")?;
        if m.is_none() {
            None
        } else {
            Some(py_to_meta(py, &m)?)
        }
    };
    Ok(Posting {
        account: obj.getattr("account")?.extract()?,
        units,
        units_incomplete,
        cost,
        price,
        price_incomplete,
        flag: py_to_opt_flag(&obj.getattr("flag")?)?,
        meta,
    })
}

/// Convert a Python posting amount slot (`units` or `price`) into the M3
/// data-layer pair `(Option<Amount>, Option<IncompleteAmount>)`: a complete
/// `Amount`, an incomplete one (with MISSING `number`/`currency`), or neither.
fn py_amount_slot_to_data(
    py: Python<'_>,
    obj: &Bound<'_, PyAny>,
    missing: &Bound<'_, PyAny>,
) -> PyResult<(
    Option<crate::core::amount::Amount>,
    Option<crate::core::amount::IncompleteAmount>,
)> {
    use crate::core::amount::IncompleteAmount;
    use crate::core::number::Number;
    use crate::core::position::CurrencyOpt;
    if obj.is_none() || obj.is(missing) {
        return Ok((None, None));
    }
    let number_obj = obj.getattr("number")?;
    let currency_obj = obj.getattr("currency")?;
    let number_missing = number_obj.is(missing);
    let currency_missing = currency_obj.is(missing);
    if number_missing || currency_missing {
        let number = if number_missing {
            Some(Number::Missing)
        } else if number_obj.is_none() {
            None
        } else {
            Some(Number::Real(py_decimal_to_decimal(py, &number_obj.into())?))
        };
        let currency = if currency_missing {
            CurrencyOpt::Missing
        } else if currency_obj.is_none() {
            CurrencyOpt::None
        } else {
            CurrencyOpt::Set(currency_obj.extract()?)
        };
        Ok((None, Some(IncompleteAmount { number, currency })))
    } else {
        Ok((Some(py_to_amount(py, &obj.clone().into())?), None))
    }
}

/// Inverse of `py_amount_slot_to_data` for one slot: emit a Python `Amount`
/// (re-materializing MISSING sentinels for the incomplete case) or `None`.
fn data_amount_slot_to_py(
    py: Python<'_>,
    complete: &Option<crate::core::amount::Amount>,
    incomplete: &Option<crate::core::amount::IncompleteAmount>,
) -> PyResult<Py<PyAny>> {
    use crate::core::number::Number;
    use crate::core::position::CurrencyOpt;
    match (complete, incomplete) {
        (Some(a), _) => amount_to_py(py, a),
        (None, Some(inc)) => {
            let missing = py
                .import("beancount.core.number")?
                .getattr("MISSING")?;
            let number: Py<PyAny> = match &inc.number {
                Some(Number::Real(d)) => decimal_to_py_decimal(py, *d)?,
                Some(Number::Missing) => missing.clone().into(),
                None => py.None(),
            };
            let currency: Py<PyAny> = match &inc.currency {
                CurrencyOpt::Set(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
                CurrencyOpt::Missing => missing.clone().into(),
                CurrencyOpt::None => py.None(),
            };
            let amount_mod = py.import("beancount.core.amount")?;
            Ok(amount_mod
                .getattr("Amount")?
                .call1((number, currency))?
                .into())
        }
        (None, None) => Ok(py.None()),
    }
}

pub fn posting_data_to_py(py: Python<'_>, p: &Posting) -> PyResult<Py<PyAny>> {
    let module = PyModule::import(py, "beancount.core.data")?;
    let units: Py<PyAny> = data_amount_slot_to_py(py, &p.units, &p.units_incomplete)?;
    let cost: Py<PyAny> = match &p.cost {
        Some(PostingCost::Cost(c)) => cost_to_py(py, c)?,
        Some(PostingCost::Spec(cs)) => costspec_to_py(py, cs)?,
        None => py.None(),
    };
    let price: Py<PyAny> = data_amount_slot_to_py(py, &p.price, &p.price_incomplete)?;
    let meta: Py<PyAny> = match &p.meta {
        Some(m) => meta_to_py(py, m)?,
        None => py.None(),
    };
    Ok(module
        .getattr("Posting")?
        .call1((
            p.account.clone(),
            units,
            cost,
            price,
            opt_flag_to_py(py, p.flag),
            meta,
        ))?
        .into())
}

// ---------------------------------------------------------------------------
// Transaction round-trip (with nested Posting list).
// ---------------------------------------------------------------------------

pub fn py_to_transaction(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Transaction> {
    let postings_py = obj.getattr("postings")?;
    let postings_list: &Bound<'_, PyList> = postings_py.cast()?;
    let mut postings = Vec::with_capacity(postings_list.len());
    for p in postings_list.iter() {
        postings.push(py_to_posting_data(py, &p)?);
    }
    let payee = {
        let p = obj.getattr("payee")?;
        if p.is_none() {
            None
        } else {
            Some(p.extract::<String>()?)
        }
    };
    let narration = {
        let n = obj.getattr("narration")?;
        if n.is_none() {
            String::new()
        } else {
            n.extract::<String>()?
        }
    };
    Ok(Transaction {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_date_to_naive(py, &obj.getattr("date")?.into())?,
        flag: py_to_opt_flag(&obj.getattr("flag")?)?,
        payee,
        narration,
        tags: py_to_strset(&obj.getattr("tags")?)?,
        links: py_to_strset(&obj.getattr("links")?)?,
        postings,
    })
}

pub fn transaction_to_py(py: Python<'_>, t: &Transaction) -> PyResult<Py<PyAny>> {
    let ty = transaction_type(py).bind(py);
    let postings = PyList::empty(py);
    for p in &t.postings {
        postings.append(posting_data_to_py(py, p)?)?;
    }
    let payee: Py<PyAny> = match &t.payee {
        Some(s) => s.clone().into_pyobject(py).unwrap().into_any().unbind(),
        None => py.None(),
    };
    let args = (
        meta_to_py(py, &t.meta)?,
        naive_to_py_date(py, t.date)?,
        opt_flag_to_py(py, t.flag),
        payee,
        t.narration.clone(),
        strset_to_py(py, &t.tags)?,
        strset_to_py(py, &t.links)?,
        postings,
    );
    Ok(ty.call1(args)?.unbind())
}

// ---------------------------------------------------------------------------
// Directive enum round-trip with cached-type dispatch (Spike 2.1).
// ---------------------------------------------------------------------------

pub fn py_to_directive(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<Directive> {
    let ty = obj.get_type();
    if ty.is(open_type(py).bind(py)) {
        return Ok(Directive::Open(py_to_open(py, obj)?));
    }
    if ty.is(close_type(py).bind(py)) {
        return Ok(Directive::Close(py_to_close(py, obj)?));
    }
    if ty.is(commodity_type(py).bind(py)) {
        return Ok(Directive::Commodity(py_to_commodity(py, obj)?));
    }
    if ty.is(pad_type(py).bind(py)) {
        return Ok(Directive::Pad(py_to_pad(py, obj)?));
    }
    if ty.is(balance_type(py).bind(py)) {
        return Ok(Directive::Balance(py_to_balance(py, obj)?));
    }
    if ty.is(transaction_type(py).bind(py)) {
        return Ok(Directive::Transaction(py_to_transaction(py, obj)?));
    }
    if ty.is(note_type(py).bind(py)) {
        return Ok(Directive::Note(py_to_note(py, obj)?));
    }
    if ty.is(event_type(py).bind(py)) {
        return Ok(Directive::Event(py_to_event(py, obj)?));
    }
    if ty.is(query_type(py).bind(py)) {
        return Ok(Directive::Query(py_to_query(py, obj)?));
    }
    if ty.is(price_type(py).bind(py)) {
        return Ok(Directive::Price(py_to_price(py, obj)?));
    }
    if ty.is(document_type(py).bind(py)) {
        return Ok(Directive::Document(py_to_document(py, obj)?));
    }
    if ty.is(custom_type(py).bind(py)) {
        return Ok(Directive::Custom(py_to_custom(py, obj)?));
    }
    Err(pyo3::exceptions::PyTypeError::new_err(format!(
        "unknown directive type: {}",
        ty.name()?
    )))
}

pub fn directive_to_py(py: Python<'_>, d: &Directive) -> PyResult<Py<PyAny>> {
    match d {
        Directive::Open(o) => open_to_py(py, o),
        Directive::Close(c) => close_to_py(py, c),
        Directive::Commodity(c) => commodity_to_py(py, c),
        Directive::Pad(p) => pad_to_py(py, p),
        Directive::Balance(b) => balance_to_py(py, b),
        Directive::Transaction(t) => transaction_to_py(py, t),
        Directive::Note(n) => note_to_py(py, n),
        Directive::Event(e) => event_to_py(py, e),
        Directive::Query(q) => query_to_py(py, q),
        Directive::Price(p) => price_to_py(py, p),
        Directive::Document(d) => document_to_py(py, d),
        Directive::Custom(c) => custom_to_py(py, c),
    }
}

pub fn py_to_directive_list(
    py: Python<'_>,
    obj: &Bound<'_, PyList>,
) -> PyResult<Vec<Directive>> {
    obj.iter().map(|item| py_to_directive(py, &item)).collect()
}

pub fn directive_list_to_py(py: Python<'_>, ds: &[Directive]) -> PyResult<Py<PyAny>> {
    let list = PyList::empty(py);
    for d in ds {
        list.append(directive_to_py(py, d)?)?;
    }
    Ok(list.unbind().into())
}

// ---------------------------------------------------------------------------
// AccountTypes round-trip.
// ---------------------------------------------------------------------------

pub fn py_to_account_types(_py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<AccountTypes> {
    Ok(AccountTypes {
        assets: obj.getattr("assets")?.extract()?,
        liabilities: obj.getattr("liabilities")?.extract()?,
        equity: obj.getattr("equity")?.extract()?,
        income: obj.getattr("income")?.extract()?,
        expenses: obj.getattr("expenses")?.extract()?,
    })
}

pub fn account_types_to_py(py: Python<'_>, a: &AccountTypes) -> PyResult<Py<PyAny>> {
    let module = PyModule::import(py, "beancount.core.account_types")?;
    let ty = module.getattr("AccountTypes")?;
    Ok(ty
        .call1((
            a.assets.clone(),
            a.liabilities.clone(),
            a.equity.clone(),
            a.income.clone(),
            a.expenses.clone(),
        ))?
        .into())
}

// ---------------------------------------------------------------------------
// PriceMap round-trip.
// ---------------------------------------------------------------------------

/// Convert an upstream `PriceMap` (a `dict` subclass with a `forward_pairs`
/// slot) to the Rust `PriceMap`. Keys are `(base, quote)` tuples mapping to a
/// sorted list of `(date, Decimal)` pairs.
pub fn py_to_price_map(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<PriceMap> {
    let mut map = std::collections::HashMap::new();
    let items = obj.call_method0("items")?;
    for item in items.try_iter()? {
        let item = item?;
        let key_tuple = item.get_item(0)?;
        let base: String = key_tuple.get_item(0)?.extract()?;
        let quote: String = key_tuple.get_item(1)?.extract()?;
        let entries_py = item.get_item(1)?;
        let mut entries: Vec<(NaiveDate, Decimal)> = Vec::new();
        for e in entries_py.try_iter()? {
            let e = e?;
            let date = py_date_to_naive(py, &e.get_item(0)?.into())?;
            let num = py_decimal_to_decimal(py, &e.get_item(1)?.into())?;
            entries.push((date, num));
        }
        map.insert((base, quote), entries);
    }
    let mut forward_pairs: Vec<CurrencyPair> = Vec::new();
    for p in obj.getattr("forward_pairs")?.try_iter()? {
        let p = p?;
        forward_pairs.push((p.get_item(0)?.extract()?, p.get_item(1)?.extract()?));
    }
    Ok(PriceMap {
        map,
        forward_pairs,
    })
}

/// Inverse of `py_to_price_map`. Builds an upstream `PriceMap` and re-attaches
/// the `forward_pairs` slot.
pub fn price_map_to_py(py: Python<'_>, pm: &PriceMap) -> PyResult<Py<PyAny>> {
    let module = PyModule::import(py, "beancount.core.prices")?;
    let out = module.getattr("PriceMap")?.call0()?;
    for (key, entries) in &pm.map {
        let entries_list = PyList::empty(py);
        for (date, num) in entries {
            let tup = (naive_to_py_date(py, *date)?, decimal_to_py_decimal(py, *num)?);
            entries_list.append(tup)?;
        }
        out.set_item((key.0.clone(), key.1.clone()), entries_list)?;
    }
    let fp = PyList::empty(py);
    for p in &pm.forward_pairs {
        fp.append((p.0.clone(), p.1.clone()))?;
    }
    out.setattr("forward_pairs", fp)?;
    Ok(out.into())
}

// ---------------------------------------------------------------------------
// DisplayContext snapshot round-trip (Group 2 Task 2.3 — snapshot-only).
// ---------------------------------------------------------------------------

/// Snapshot a Python `DisplayContext` builder into the Rust `DisplayContext`.
/// One-way: the Python side owns the live parse-time accumulator. The per-
/// currency `fractional_dist` histogram is replayed into a Rust learned
/// `CurrencyContext`; fixed-precision contexts are detected by the presence of
/// a `fractional_digits` attribute.
pub fn py_to_display_context(_py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<DisplayContext> {
    let mut dc = DisplayContext::new();
    dc.set_commas(obj.getattr("commas")?.extract()?);
    let ccontexts = obj.getattr("ccontexts")?;
    let ccontexts_dict: &Bound<'_, PyDict> = ccontexts.cast()?;
    for (currency, ctx) in ccontexts_dict.iter() {
        let cur: String = currency.extract()?;
        if ctx.hasattr("fractional_digits")? {
            let digits: i32 = ctx.getattr("fractional_digits")?.extract()?;
            dc.set_fixed_precision(&cur, digits);
            // Replay sign + integer width onto the fixed context.
            if let Some(cc) = dc.ccontexts.get_mut(&cur) {
                let has_sign: bool = ctx.getattr("has_sign")?.extract()?;
                let integer_max: i32 = ctx.getattr("integer_max")?.extract()?;
                *cc = CurrencyContext::Fixed {
                    has_sign,
                    integer_max,
                    fractional_digits: digits,
                };
            }
        } else {
            let mut learned = CurrencyContext::new_learned();
            let has_sign: bool = ctx.getattr("has_sign")?.extract()?;
            let integer_max: i32 = ctx.getattr("integer_max")?.extract()?;
            let frac_dist = ctx.getattr("fractional_dist")?;
            let hist = frac_dist.getattr("hist")?;
            let hist_dict: &Bound<'_, PyDict> = hist.cast()?;
            if let CurrencyContext::Learned {
                has_sign: hs,
                integer_max: im,
                fractional_dist,
            } = &mut learned
            {
                *hs = has_sign;
                *im = integer_max;
                for (digits_obj, count_obj) in hist_dict.iter() {
                    let digits: i32 = digits_obj.extract()?;
                    let count: usize = count_obj.extract()?;
                    for _ in 0..count {
                        fractional_dist.update(digits);
                    }
                }
            }
            dc.ccontexts.insert(cur, learned);
        }
    }
    Ok(dc)
}

/// Replay a Rust `DisplayContext` snapshot into a fresh Python `DisplayContext`
/// builder. The replay preserves `quantize()`-observable behavior (Group 2
/// Task 2.3 snapshot semantics); Python object identity is not preserved.
pub fn display_context_to_py(py: Python<'_>, dc: &DisplayContext) -> PyResult<Py<PyAny>> {
    let module = PyModule::import(py, "beancount.core.display_context")?;
    let out = module.getattr("DisplayContext")?.call0()?;
    if dc.commas {
        out.call_method1("set_commas", (true,))?;
    }
    let decimal_cls = PyModule::import(py, "decimal")?.getattr("Decimal")?;
    for (cur, ctx) in &dc.ccontexts {
        if cur == DEFAULT_KEY {
            continue;
        }
        match ctx {
            CurrencyContext::Fixed {
                fractional_digits, ..
            } => {
                out.call_method1("set_fixed_precision", (cur.clone(), *fractional_digits))?;
            }
            CurrencyContext::Learned {
                fractional_dist,
                integer_max,
                ..
            } => {
                // Replay one representative Decimal per histogram entry. The
                // accumulator inspects both the fractional-digit count *and*
                // the integer-digit count, so the representative number must
                // carry `integer_max` integer digits (e.g. `1000.01` for
                // integer_max=4) — otherwise the rebuilt context loses the
                // observed integer width.
                let int_part = if *integer_max <= 1 {
                    "1".to_string()
                } else {
                    format!("1{}", "0".repeat((*integer_max - 1) as usize))
                };
                let mut digit = fractional_dist.min().unwrap_or(0);
                let max_digit = fractional_dist.max().unwrap_or(0);
                while digit <= max_digit {
                    if let Some(count) = fractional_dist_count(fractional_dist, digit) {
                        let raw = if digit <= 0 {
                            int_part.clone()
                        } else {
                            format!("{}.{}1", int_part, "0".repeat((digit - 1) as usize))
                        };
                        let dec = decimal_cls.call1((raw,))?;
                        for _ in 0..count {
                            out.call_method1("update", (&dec, cur.clone()))?;
                        }
                    }
                    digit += 1;
                }
            }
        }
    }
    Ok(out.into())
}

/// Count of a single fractional-digit bucket in a `Distribution`.
fn fractional_dist_count(
    dist: &crate::core::distribution::Distribution,
    digit: i32,
) -> Option<usize> {
    dist.bucket_count(digit)
}

// ---------------------------------------------------------------------------
// OptionsMap round-trip (M4 Group 6 — loader-relevant subset).
// ---------------------------------------------------------------------------

use crate::parser::options::{OptionsMap, PluginProcessingMode};

/// Read the loader/ops-relevant keys from a Python `options_map` dict into the
/// typed Rust `OptionsMap`. Missing keys fall back to `OptionsMap::default()`.
pub fn py_to_options_map(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<OptionsMap> {
    let dict: &Bound<'_, PyDict> = obj.cast()?;
    let mut opts = OptionsMap::default();

    if let Some(v) = dict.get_item("filename")? {
        if !v.is_none() {
            opts.filename = Some(v.extract()?);
        }
    }
    if let Some(v) = dict.get_item("include")? {
        opts.include = v.extract()?;
    }
    if let Some(v) = dict.get_item("plugin")? {
        let mut plugins: Vec<(String, Option<String>)> = Vec::new();
        for item in v.cast::<PyList>()?.iter() {
            let name: String = item.get_item(0)?.extract()?;
            let config_obj = item.get_item(1)?;
            let config: Option<String> = if config_obj.is_none() {
                None
            } else {
                Some(config_obj.extract()?)
            };
            plugins.push((name, config));
        }
        opts.plugin = plugins;
    }
    // `loader.PLUGINS_AUTO` is a module-level list, not an options-map key;
    // `bean-check --auto` fills it at runtime. Read it here so the Rust
    // `run_transformations` can splice it into the plugin pipeline.
    {
        let loader_mod = py.import("beancount.loader")?;
        if let Ok(auto) = loader_mod.getattr("PLUGINS_AUTO") {
            let mut plugins_auto: Vec<(String, Option<String>)> = Vec::new();
            for item in auto.try_iter()? {
                let item = item?;
                let name: String = item.get_item(0)?.extract()?;
                let config_obj = item.get_item(1)?;
                let config: Option<String> = if config_obj.is_none() {
                    None
                } else {
                    Some(config_obj.extract()?)
                };
                plugins_auto.push((name, config));
            }
            opts.plugins_auto = plugins_auto;
        }
    }
    if let Some(v) = dict.get_item("plugin_processing_mode")? {
        let mode: String = v.extract()?;
        if let Some(m) = PluginProcessingMode::from_str_value(&mode) {
            opts.plugin_processing_mode = m;
        }
    }
    if let Some(v) = dict.get_item("operating_currency")? {
        opts.operating_currency = v.extract()?;
    }
    if let Some(v) = dict.get_item("documents")? {
        opts.documents = v.extract()?;
    }
    if let Some(v) = dict.get_item("tolerance_multiplier")? {
        let pyobj: Py<PyAny> = v.clone().into();
        opts.tolerance_multiplier = py_decimal_to_decimal(py, &pyobj)?;
    }
    if let Some(v) = dict.get_item("infer_tolerance_from_cost")? {
        opts.infer_tolerance_from_cost = v.extract()?;
    }
    if let Some(v) = dict.get_item("inferred_tolerance_default")? {
        let map: &Bound<'_, PyDict> = v.cast()?;
        let mut out = std::collections::HashMap::new();
        for (k, val) in map.iter() {
            let currency: String = k.extract()?;
            let dec: Py<PyAny> = val.into();
            out.insert(currency, py_decimal_to_decimal(py, &dec)?);
        }
        opts.inferred_tolerance_default = out;
    }
    if let Some(v) = dict.get_item("insert_pythonpath")? {
        opts.insert_pythonpath = v.extract()?;
    }
    if let Some(v) = dict.get_item("pythonpath")? {
        opts.pythonpath = v.extract()?;
    }
    if let Some(v) = dict.get_item("input_hash")? {
        if !v.is_none() {
            opts.input_hash = Some(v.extract()?);
        }
    }
    if let Some(v) = dict.get_item("allow_deprecated_none_for_tags_and_links")? {
        opts.allow_deprecated_none_for_tags_and_links = v.extract()?;
    }
    if let Some(v) = dict.get_item("dcontext")? {
        if !v.is_none() {
            opts.dcontext = py_to_display_context(py, &v)?;
        }
    }
    Ok(opts)
}

/// Write the keys the loader pipeline mutates back into the Python
/// `options_map` dict, leaving the other ~70 keys untouched. The dict is
/// mutated in place.
pub fn write_options_map_to_py(
    py: Python<'_>,
    dict: &Bound<'_, PyDict>,
    opts: &OptionsMap,
) -> PyResult<()> {
    dict.set_item("include", opts.include.clone())?;
    dict.set_item("operating_currency", opts.operating_currency.clone())?;
    dict.set_item("pythonpath", opts.pythonpath.clone())?;
    match &opts.input_hash {
        Some(h) => dict.set_item("input_hash", h.clone())?,
        None => dict.set_item("input_hash", py.None())?,
    }
    dict.set_item("dcontext", display_context_to_py(py, &opts.dcontext)?)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// RealAccount round-trip (Group 10).
//
// Python-side `RealAccount` is a `dict` subclass whose keys are leaf-name
// strings and whose values are child `RealAccount`s, plus three slots:
// `account`, `txn_postings`, `balance`. `txn_postings` is a heterogeneous
// list of either bare directives (Open/Close/Balance/Note/Document/Pad/
// Custom) or `TxnPosting(txn, posting)` namedtuples for transactions; we
// reconstruct the latter by resolving `RealEntry::TxnPosting.txn_index`
// against the originating entries slice.
// ---------------------------------------------------------------------------

/// Convert a `RealEntry` to its upstream Python shape. `TxnPosting` is the
/// `beancount.core.data.TxnPosting(txn, posting)` namedtuple; everything else
/// is the directive namedtuple itself.
fn real_entry_to_py(
    py: Python<'_>,
    e: &RealEntry,
    entries: &[Directive],
) -> PyResult<Py<PyAny>> {
    match e {
        RealEntry::TxnPosting { txn_index, posting } => {
            let txn = match &entries[*txn_index] {
                Directive::Transaction(t) => transaction_to_py(py, t)?,
                _ => {
                    return Err(pyo3::exceptions::PyValueError::new_err(
                        "RealEntry::TxnPosting.txn_index does not point to a Transaction",
                    ))
                }
            };
            let posting_py = posting_data_to_py(py, posting)?;
            let module = PyModule::import(py, "beancount.core.data")?;
            Ok(module
                .getattr("TxnPosting")?
                .call1((txn, posting_py))?
                .into())
        }
        RealEntry::Open(o) => open_to_py(py, o),
        RealEntry::Close(c) => close_to_py(py, c),
        RealEntry::Balance(b) => balance_to_py(py, b),
        RealEntry::Note(n) => note_to_py(py, n),
        RealEntry::Document(d) => document_to_py(py, d),
        RealEntry::Pad(p) => pad_to_py(py, p),
        RealEntry::Custom(c) => custom_to_py(py, c),
    }
}

/// Read a Python `TxnPosting(txn, posting)` or bare directive back into a
/// `RealEntry`. For `TxnPosting`, the parent `Transaction` is converted in
/// full and appended to `entries_out`; the resulting `txn_index` references
/// that slot.
fn py_to_real_entry(
    py: Python<'_>,
    obj: &Bound<'_, PyAny>,
    entries_out: &mut Vec<Directive>,
) -> PyResult<RealEntry> {
    let ty = obj.get_type();
    if obj.hasattr("txn")? && obj.hasattr("posting")? {
        let txn = py_to_transaction(py, &obj.getattr("txn")?)?;
        let idx = entries_out.len();
        entries_out.push(Directive::Transaction(txn));
        let posting = py_to_posting_data(py, &obj.getattr("posting")?)?;
        return Ok(RealEntry::TxnPosting {
            txn_index: idx,
            posting,
        });
    }
    if ty.is(open_type(py).bind(py)) {
        return Ok(RealEntry::Open(py_to_open(py, obj)?));
    }
    if ty.is(close_type(py).bind(py)) {
        return Ok(RealEntry::Close(py_to_close(py, obj)?));
    }
    if ty.is(balance_type(py).bind(py)) {
        return Ok(RealEntry::Balance(py_to_balance(py, obj)?));
    }
    if ty.is(note_type(py).bind(py)) {
        return Ok(RealEntry::Note(py_to_note(py, obj)?));
    }
    if ty.is(document_type(py).bind(py)) {
        return Ok(RealEntry::Document(py_to_document(py, obj)?));
    }
    if ty.is(pad_type(py).bind(py)) {
        return Ok(RealEntry::Pad(py_to_pad(py, obj)?));
    }
    if ty.is(custom_type(py).bind(py)) {
        return Ok(RealEntry::Custom(py_to_custom(py, obj)?));
    }
    Err(pyo3::exceptions::PyTypeError::new_err(format!(
        "unknown RealEntry type: {}",
        ty.name()?
    )))
}

/// Convert a Rust `RealAccount` tree into the upstream `RealAccount` dict
/// subclass, populating `account`, `txn_postings`, `balance`, and each leaf
/// child via `__setitem__`. `entries` is the originating directive slice used
/// to resolve `RealEntry::TxnPosting.txn_index`.
pub fn realaccount_to_py(
    py: Python<'_>,
    ra: &RealAccount,
    entries: &[Directive],
) -> PyResult<Py<PyAny>> {
    let module = PyModule::import(py, "beancount.core.realization")?;
    let ty = module.getattr("RealAccount")?;
    let out = ty.call1((ra.account.clone(),))?;
    let txn_postings = PyList::empty(py);
    for e in &ra.txn_postings {
        txn_postings.append(real_entry_to_py(py, e, entries)?)?;
    }
    out.setattr("txn_postings", txn_postings)?;
    out.setattr("balance", inventory_to_py(py, &ra.balance)?)?;
    for (k, child) in &ra.children {
        let child_py = realaccount_to_py(py, child, entries)?;
        out.set_item(k.clone(), child_py)?;
    }
    Ok(out.into())
}

/// Inverse of `realaccount_to_py`. Walks the Python `RealAccount` dict and
/// rebuilds the Rust tree plus a flat `Vec<Directive>` of parent transactions
/// referenced by `RealEntry::TxnPosting.txn_index`. The transaction slice is
/// returned alongside the tree so callers that want to invoke
/// `compute_balance`/`get_postings` on the round-tripped tree have a
/// compatible entries slice.
pub fn py_to_realaccount(
    py: Python<'_>,
    obj: &Bound<'_, PyAny>,
) -> PyResult<(RealAccount, Vec<Directive>)> {
    let mut entries: Vec<Directive> = Vec::new();
    let ra = py_to_realaccount_inner(py, obj, &mut entries)?;
    Ok((ra, entries))
}

fn py_to_realaccount_inner(
    py: Python<'_>,
    obj: &Bound<'_, PyAny>,
    entries_out: &mut Vec<Directive>,
) -> PyResult<RealAccount> {
    let account: String = obj.getattr("account")?.extract()?;
    let mut ra = RealAccount::new(account);
    let txn_postings = obj.getattr("txn_postings")?;
    for item in txn_postings.try_iter()? {
        let item = item?;
        ra.txn_postings.push(py_to_real_entry(py, &item, entries_out)?);
    }
    let balance_obj = obj.getattr("balance")?;
    let balance_pyobj: Py<PyAny> = balance_obj.clone().into();
    ra.balance = py_to_inventory(py, &balance_pyobj)?;
    let items = obj.call_method0("items")?;
    for item in items.try_iter()? {
        let item = item?;
        let key: String = item.get_item(0)?.extract()?;
        let child_obj = item.get_item(1)?;
        let child = py_to_realaccount_inner(py, &child_obj, entries_out)?;
        ra.children.insert(key, child);
    }
    Ok(ra)
}

/// Lower a `dump`-formatted tree to a Python list of `(first, cont, account)`
/// tuples. Mirrors `realization.dump`'s shape but returns the leaf-`.account`
/// **string** rather than the `RealAccount` reference (the test uses
/// `pra.account` either way, so a string is a faithful Python-side stand-in
/// without needing to round-trip subtrees).
pub fn dump_lines_to_py(
    py: Python<'_>,
    lines: &[(String, String, &RealAccount)],
) -> PyResult<Py<PyAny>> {
    let out = PyList::empty(py);
    for (first, cont, ra) in lines {
        out.append((first.clone(), cont.clone(), ra.account.clone()))?;
    }
    Ok(out.unbind().into())
}

#[cfg(test)]
mod tests {
    // Round-trip behavior is exercised end-to-end from Python via the
    // `_test_*_roundtrip` pyfunctions in `crates/beancount-py/src/lib.rs` and
    // `crates/beancount-py/tests/test_core_convert.py`. No cargo-side unit
    // tests here: every helper needs a live `Python` token.
}
