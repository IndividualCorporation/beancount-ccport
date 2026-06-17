//! Port of `beancount/core/compare.py`.

use crate::core::data::{Custom, CustomValue, Directive, Meta, MetaValue, Posting, PostingCost};
use crate::core::number::Number;
use crate::core::position::{Cost, CurrencyOpt, RsCostSpec};
use md5::{Digest, Md5};
use rust_decimal::Decimal;
use std::collections::{BTreeSet, HashMap};

pub const IGNORED_FIELD_NAMES: &[&str] = &["meta", "diff_amount"];

#[derive(Debug, Clone, PartialEq)]
pub struct CompareError {
    pub source: Meta,
    pub message: String,
    pub entry: Directive,
}

// --- Python `str()` / `repr()` coercions -------------------------------------

fn py_str_decimal(d: Decimal) -> String {
    d.to_string()
}

fn py_str_date(d: chrono::NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Python `repr(datetime.date(...))` — e.g. `datetime.date(2024, 1, 1)`.
fn py_repr_date(d: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    format!("datetime.date({}, {}, {})", d.year(), d.month(), d.day())
}

/// Python `repr(Decimal(...))` — e.g. `Decimal('1.5')`.
fn py_repr_decimal(d: Decimal) -> String {
    format!("Decimal('{}')", d)
}

/// Python `repr(str)` — single-quoted.
fn py_repr_str(s: &str) -> String {
    format!("'{}'", s)
}

fn py_repr_opt_str(s: &Option<String>) -> String {
    match s {
        Some(s) => py_repr_str(s),
        None => "None".to_string(),
    }
}

/// Python `repr()` of a metadata value, as it appears inside `str(dict)`.
fn py_repr_meta_value(v: &MetaValue) -> String {
    match v {
        MetaValue::Str(s) => py_repr_str(s),
        MetaValue::Int(n) => n.to_string(),
        MetaValue::Decimal(d) => py_repr_decimal(*d),
        MetaValue::Date(d) => py_repr_date(*d),
        MetaValue::Account(a) => py_repr_str(a),
        MetaValue::Currency(c) => py_repr_str(c),
        MetaValue::Tag(t) => py_repr_str(t),
        MetaValue::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        MetaValue::Amount(a) => format!("{} {}", a.number, a.currency),
        MetaValue::None => "None".into(),
        MetaValue::Other(s) => s.clone(),
    }
}

/// Python `str(Cost(...))` — the default NamedTuple `repr`. Posting's `cost`
/// field is hashed via `str()` (it is not a list/set), so byte parity requires
/// the exact NamedTuple repr.
fn py_str_cost(c: &Cost) -> String {
    format!(
        "Cost(number={}, currency={}, date={}, label={})",
        py_repr_decimal(c.number),
        py_repr_str(&c.currency),
        py_repr_date(c.date),
        py_repr_opt_str(&c.label),
    )
}

/// Python `repr()` of a MISSING-aware number slot.
fn py_repr_opt_number(n: &Option<Number>) -> String {
    match n {
        Some(Number::Real(d)) => py_repr_decimal(*d),
        Some(Number::Missing) => "<class 'beancount.core.number.MISSING'>".to_string(),
        None => "None".to_string(),
    }
}

fn py_str_costspec(c: &RsCostSpec) -> String {
    let date = match c.date {
        Some(d) => py_repr_date(d),
        None => "None".to_string(),
    };
    let merge = match c.merge {
        Some(true) => "True".to_string(),
        Some(false) => "False".to_string(),
        None => "None".to_string(),
    };
    let currency = match &c.currency {
        CurrencyOpt::Set(s) => py_repr_str(s),
        CurrencyOpt::None => "None".to_string(),
        CurrencyOpt::Missing => "<class 'beancount.core.number.MISSING'>".to_string(),
    };
    format!(
        "CostSpec(number_per={}, number_total={}, currency={}, date={}, label={}, merge={})",
        py_repr_opt_number(&c.number_per),
        py_repr_opt_number(&c.number_total),
        currency,
        date,
        py_repr_opt_str(&c.label),
        merge,
    )
}

fn py_str_posting_cost(c: &PostingCost) -> String {
    match c {
        PostingCost::Cost(c) => py_str_cost(c),
        PostingCost::Spec(s) => py_str_costspec(s),
    }
}

fn py_str_custom_value(v: &CustomValue) -> String {
    match v {
        CustomValue::Str(s) => s.clone(),
        CustomValue::Decimal(d) => py_str_decimal(*d),
        CustomValue::Date(d) => py_str_date(*d),
        CustomValue::Account(a) => a.clone(),
        CustomValue::Currency(c) => c.clone(),
        CustomValue::Amount(a) => format!("{} {}", a.number, a.currency),
        CustomValue::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
    }
}

/// Python `str(meta_dict)`. Upstream `stable_hash_namedtuple` treats the `meta`
/// field as an ordinary (non-collection) value and feeds `str(dict)` into the
/// running MD5. Python `str(dict)` renders `{'k': repr(v), ...}` in insertion
/// order. `Meta` is an `IndexMap`, so iteration preserves insertion order and
/// matches upstream byte-for-byte.
fn py_str_meta(meta: &Meta) -> String {
    let body: Vec<String> = meta
        .iter()
        .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr_meta_value(v)))
        .collect();
    format!("{{{}}}", body.join(", "))
}

// --- Hashing ------------------------------------------------------------------

fn md5_str(s: &str) -> String {
    let mut h = Md5::new();
    h.update(s.as_bytes());
    format!("{:x}", h.finalize())
}

/// Sort + concatenate the sub-hashes of a list/set/frozenset-valued field, as
/// upstream `stable_hash_namedtuple` does for collection fields.
fn collection_hash(items: &[String], hasher: &mut Md5) {
    let mut sorted = items.to_vec();
    sorted.sort();
    for s in sorted {
        hasher.update(s.as_bytes());
    }
}

/// Feed the `meta` field into the running MD5 (skipped when `exclude_meta`).
fn hash_meta(meta: &Meta, h: &mut Md5) {
    h.update(py_str_meta(meta).as_bytes());
}

/// Hash a single Posting, mirroring upstream's recursive `stable_hash_namedtuple`
/// case for the tuple elements of the `postings` list. Field order:
/// `account, units, cost, price, flag, meta`.
fn hash_posting(p: &Posting, exclude_meta: bool) -> String {
    let mut h = Md5::new();
    h.update(p.account.as_bytes());
    match &p.units {
        Some(a) => h.update(format!("{} {}", a.number, a.currency).as_bytes()),
        None => h.update("None".as_bytes()),
    }
    match &p.cost {
        Some(c) => h.update(py_str_posting_cost(c).as_bytes()),
        None => h.update("None".as_bytes()),
    }
    match &p.price {
        Some(a) => h.update(format!("{} {}", a.number, a.currency).as_bytes()),
        None => h.update("None".as_bytes()),
    }
    match &p.flag {
        Some(f) => h.update(f.to_string().as_bytes()),
        None => h.update("None".as_bytes()),
    }
    if !exclude_meta {
        match &p.meta {
            Some(meta) => hash_meta(meta, &mut h),
            None => h.update("None".as_bytes()),
        }
    }
    format!("{:x}", h.finalize())
}

/// Compute the stable hash of a single entry, byte-identical to upstream
/// `compare.hash_entry`. The algorithm is a SINGLE running MD5: each field's
/// `str()` value is fed in declared order; list/set/frozenset fields instead
/// feed in their element sub-hashes, sorted.
pub fn hash_entry(entry: &Directive, exclude_meta: bool) -> String {
    let mut h = Md5::new();
    match entry {
        Directive::Open(o) => {
            if !exclude_meta {
                hash_meta(&o.meta, &mut h);
            }
            h.update(py_str_date(o.date).as_bytes());
            h.update(o.account.as_bytes());
            match &o.currencies {
                Some(v) => {
                    let subs: Vec<String> = v.iter().map(|c| md5_str(c)).collect();
                    collection_hash(&subs, &mut h);
                }
                None => h.update("None".as_bytes()),
            }
            // Upstream `Open.booking` is a `Booking` enum member; `str()` of a
            // Python enum renders as `Booking.<NAME>`.
            match &o.booking {
                Some(b) => h.update(format!("Booking.{}", b.as_str()).as_bytes()),
                None => h.update("None".as_bytes()),
            }
        }
        Directive::Close(c) => {
            if !exclude_meta {
                hash_meta(&c.meta, &mut h);
            }
            h.update(py_str_date(c.date).as_bytes());
            h.update(c.account.as_bytes());
        }
        Directive::Commodity(c) => {
            if !exclude_meta {
                hash_meta(&c.meta, &mut h);
            }
            h.update(py_str_date(c.date).as_bytes());
            h.update(c.currency.as_bytes());
        }
        Directive::Pad(p) => {
            if !exclude_meta {
                hash_meta(&p.meta, &mut h);
            }
            h.update(py_str_date(p.date).as_bytes());
            h.update(p.account.as_bytes());
            h.update(p.source_account.as_bytes());
        }
        Directive::Balance(b) => {
            if !exclude_meta {
                hash_meta(&b.meta, &mut h);
            }
            h.update(py_str_date(b.date).as_bytes());
            h.update(b.account.as_bytes());
            h.update(format!("{} {}", b.amount.number, b.amount.currency).as_bytes());
            match &b.tolerance {
                Some(t) => h.update(py_str_decimal(*t).as_bytes()),
                None => h.update("None".as_bytes()),
            }
            // `diff_amount` is in IGNORED_FIELD_NAMES — skipped only when
            // `exclude_meta` is set (upstream passes the full ignore set then).
            if !exclude_meta {
                match &b.diff_amount {
                    Some(a) => {
                        h.update(format!("{} {}", a.number, a.currency).as_bytes())
                    }
                    None => h.update("None".as_bytes()),
                }
            }
        }
        Directive::Transaction(t) => {
            if !exclude_meta {
                hash_meta(&t.meta, &mut h);
            }
            h.update(py_str_date(t.date).as_bytes());
            match &t.flag {
                Some(f) => h.update(f.to_string().as_bytes()),
                None => h.update("None".as_bytes()),
            }
            match &t.payee {
                Some(p) => h.update(p.as_bytes()),
                None => h.update("None".as_bytes()),
            }
            h.update(t.narration.as_bytes());
            // tags / links are sets — sorted sub-hashes.
            let tag_subs: Vec<String> = t.tags.iter().map(|s| md5_str(s)).collect();
            collection_hash(&tag_subs, &mut h);
            let link_subs: Vec<String> = t.links.iter().map(|s| md5_str(s)).collect();
            collection_hash(&link_subs, &mut h);
            // postings is a list of tuples — recurse, then sort sub-hashes.
            let post_subs: Vec<String> = t
                .postings
                .iter()
                .map(|p| hash_posting(p, exclude_meta))
                .collect();
            collection_hash(&post_subs, &mut h);
        }
        Directive::Note(n) => {
            if !exclude_meta {
                hash_meta(&n.meta, &mut h);
            }
            h.update(py_str_date(n.date).as_bytes());
            h.update(n.account.as_bytes());
            h.update(n.comment.as_bytes());
            match &n.tags {
                Some(tags) => {
                    let subs: Vec<String> = tags.iter().map(|s| md5_str(s)).collect();
                    collection_hash(&subs, &mut h);
                }
                None => h.update("None".as_bytes()),
            }
            match &n.links {
                Some(links) => {
                    let subs: Vec<String> = links.iter().map(|s| md5_str(s)).collect();
                    collection_hash(&subs, &mut h);
                }
                None => h.update("None".as_bytes()),
            }
        }
        Directive::Event(e) => {
            if !exclude_meta {
                hash_meta(&e.meta, &mut h);
            }
            h.update(py_str_date(e.date).as_bytes());
            h.update(e.type_.as_bytes());
            h.update(e.description.as_bytes());
        }
        Directive::Query(q) => {
            if !exclude_meta {
                hash_meta(&q.meta, &mut h);
            }
            h.update(py_str_date(q.date).as_bytes());
            h.update(q.name.as_bytes());
            h.update(q.query_string.as_bytes());
        }
        Directive::Price(p) => {
            if !exclude_meta {
                hash_meta(&p.meta, &mut h);
            }
            h.update(py_str_date(p.date).as_bytes());
            h.update(p.currency.as_bytes());
            h.update(format!("{} {}", p.amount.number, p.amount.currency).as_bytes());
        }
        Directive::Document(d) => {
            if !exclude_meta {
                hash_meta(&d.meta, &mut h);
            }
            h.update(py_str_date(d.date).as_bytes());
            h.update(d.account.as_bytes());
            h.update(d.filename.as_bytes());
            match &d.tags {
                Some(tags) => {
                    let subs: Vec<String> = tags.iter().map(|s| md5_str(s)).collect();
                    collection_hash(&subs, &mut h);
                }
                None => h.update("None".as_bytes()),
            }
            match &d.links {
                Some(links) => {
                    let subs: Vec<String> = links.iter().map(|s| md5_str(s)).collect();
                    collection_hash(&subs, &mut h);
                }
                None => h.update("None".as_bytes()),
            }
        }
        Directive::Custom(c) => {
            hash_custom(c, exclude_meta, &mut h);
        }
    }
    format!("{:x}", h.finalize())
}

/// Hash a `Custom` directive. Note: upstream `hash_entry` actually raises on
/// `Custom` directives — each `values` element is a plain `(value, dtype)`
/// tuple with no `_fields`, so `stable_hash_namedtuple` fails. The Rust
/// `CustomValue` enum models only the value, so this hashes each value's
/// `str()` via the sorted-sub-hash list path. This arm therefore has no
/// upstream byte-parity reference.
fn hash_custom(c: &Custom, exclude_meta: bool, h: &mut Md5) {
    if !exclude_meta {
        hash_meta(&c.meta, h);
    }
    h.update(py_str_date(c.date).as_bytes());
    h.update(c.type_.as_bytes());
    let subs: Vec<String> = c
        .values
        .iter()
        .map(|v| md5_str(&py_str_custom_value(v)))
        .collect();
    collection_hash(&subs, h);
}

pub fn hash_entries(
    entries: &[Directive],
    exclude_meta: bool,
) -> (HashMap<String, Directive>, Vec<CompareError>) {
    let mut map: HashMap<String, Directive> = HashMap::new();
    let mut errors = Vec::new();
    let mut num_legal_duplicates = 0;
    for entry in entries {
        let hash_ = hash_entry(entry, exclude_meta);
        if let Some(other) = map.get(&hash_) {
            if matches!(entry, Directive::Price(_)) {
                num_legal_duplicates += 1;
            } else {
                errors.push(CompareError {
                    source: entry.meta().clone(),
                    message: format!("Duplicate entry: {:?} == {:?}", entry, other),
                    entry: entry.clone(),
                });
            }
        }
        map.insert(hash_, entry.clone());
    }
    if errors.is_empty() {
        debug_assert_eq!(map.len() + num_legal_duplicates, entries.len());
    }
    (map, errors)
}

pub fn compare_entries(
    entries1: &[Directive],
    entries2: &[Directive],
) -> Result<(bool, Vec<Directive>, Vec<Directive>), CompareError> {
    let (hashes1, errors1) = hash_entries(entries1, true);
    let (hashes2, errors2) = hash_entries(entries2, true);
    if let Some(err) = errors1.into_iter().chain(errors2).next() {
        return Err(err);
    }
    let keys1: BTreeSet<&String> = hashes1.keys().collect();
    let keys2: BTreeSet<&String> = hashes2.keys().collect();
    let same = keys1 == keys2;
    let missing1: Vec<Directive> =
        keys1.difference(&keys2).map(|k| hashes1[*k].clone()).collect();
    let missing2: Vec<Directive> =
        keys2.difference(&keys1).map(|k| hashes2[*k].clone()).collect();
    Ok((
        same,
        crate::core::data::sorted_entries(&missing1),
        crate::core::data::sorted_entries(&missing2),
    ))
}

pub fn includes_entries(
    subset_entries: &[Directive],
    entries: &[Directive],
) -> Result<(bool, Vec<Directive>), CompareError> {
    let (subset_hashes, subset_errors) = hash_entries(subset_entries, true);
    let (hashes, errors) = hash_entries(entries, true);
    if let Some(err) = subset_errors.into_iter().chain(errors).next() {
        return Err(err);
    }
    let subset_keys: BTreeSet<&String> = subset_hashes.keys().collect();
    let keys: BTreeSet<&String> = hashes.keys().collect();
    let includes = subset_keys.is_subset(&keys);
    let missing: Vec<Directive> = subset_keys
        .difference(&keys)
        .map(|k| subset_hashes[*k].clone())
        .collect();
    Ok((includes, crate::core::data::sorted_entries(&missing)))
}

pub fn excludes_entries(
    subset_entries: &[Directive],
    entries: &[Directive],
) -> Result<(bool, Vec<Directive>), CompareError> {
    let (subset_hashes, subset_errors) = hash_entries(subset_entries, true);
    let (hashes, errors) = hash_entries(entries, true);
    if let Some(err) = subset_errors.into_iter().chain(errors).next() {
        return Err(err);
    }
    let subset_keys: BTreeSet<&String> = subset_hashes.keys().collect();
    let keys: BTreeSet<&String> = hashes.keys().collect();
    let intersection: BTreeSet<&String> =
        keys.intersection(&subset_keys).copied().collect();
    let excludes = intersection.is_empty();
    let extra: Vec<Directive> = intersection
        .iter()
        .map(|k| subset_hashes[*k].clone())
        .collect();
    Ok((excludes, crate::core::data::sorted_entries(&extra)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::booking_enum::Booking;
    use crate::core::data::{
        empty_set, new_metadata, Balance, Close, Commodity, Document, Event, Note, Open, Pad,
        Posting, Price, Query, Transaction,
    };
    use crate::core::number::d_parse;

    fn ymd(y: i32, m: u32, d: u32) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn meta() -> Meta {
        new_metadata("x", 1, None)
    }

    fn dec(s: &str) -> Decimal {
        d_parse(s).unwrap()
    }

    fn amt(n: &str, c: &str) -> Amount {
        Amount::new(dec(n), c.to_string())
    }

    fn tags(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    // Byte-parity fixtures: hex digests captured from upstream
    // `beancount.core.compare.hash_entry` (v3.2.2) with the canonical
    // `new_metadata("x", 1, None)` shape ({'filename': 'x', 'lineno': 1} — a
    // plain Python `int`).

    #[test]
    fn parity_open_none() {
        let e = Directive::Open(Open {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        assert_eq!(hash_entry(&e, true), "a1da3d211b3ba395250ab7ca34b1379d");
        assert_eq!(hash_entry(&e, false), "2f483427dfdd787b0aef2f89db113b97");
    }

    #[test]
    fn parity_open_list() {
        let e = Directive::Open(Open {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Multi".into(),
            currencies: Some(vec!["USD".into(), "EUR".into()]),
            booking: None,
        });
        assert_eq!(hash_entry(&e, true), "1cfad49be40275a22c1d7ea819ab8a2a");
        assert_eq!(hash_entry(&e, false), "4f7c9e8a46581f6ffa6b03ac69237792");
    }

    #[test]
    fn parity_open_booking() {
        let e = Directive::Open(Open {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:B".into(),
            currencies: None,
            booking: Some(Booking::Fifo),
        });
        assert_eq!(hash_entry(&e, true), "fbec209dcd6948698684b0d40d4d1eda");
        assert_eq!(hash_entry(&e, false), "4f3340a903146552f4c9a73d366c9a54");
    }

    #[test]
    fn parity_close() {
        let e = Directive::Close(Close {
            meta: meta(),
            date: ymd(2024, 1, 2),
            account: "Assets:Cash".into(),
        });
        assert_eq!(hash_entry(&e, true), "5c1e833d105a32414ba2463d7ec8178e");
        assert_eq!(hash_entry(&e, false), "ee6a4b033e0133b6a5ac01465eacc439");
    }

    #[test]
    fn parity_commodity() {
        let e = Directive::Commodity(Commodity {
            meta: meta(),
            date: ymd(2024, 1, 1),
            currency: "USD".into(),
        });
        assert_eq!(hash_entry(&e, true), "4aadd4977912de3d9db8b2a789c7e577");
        assert_eq!(hash_entry(&e, false), "9a21003fd9a8cdf5c20d1f0ea282c3ec");
    }

    #[test]
    fn parity_pad() {
        let e = Directive::Pad(Pad {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            source_account: "Equity:Opening".into(),
        });
        assert_eq!(hash_entry(&e, true), "6e66b22db961b24b9c7ceaae3657e1b1");
        assert_eq!(hash_entry(&e, false), "486b9e312463c1169898b5e53f233cc9");
    }

    #[test]
    fn parity_balance() {
        let e = Directive::Balance(Balance {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            amount: amt("100.00", "USD"),
            tolerance: None,
            diff_amount: None,
        });
        assert_eq!(hash_entry(&e, true), "2dd6d6edb1326f6282efd756c29c26a6");
        assert_eq!(hash_entry(&e, false), "9c148d99f37e8f5aba1ddb445b2fecf4");
    }

    #[test]
    fn parity_balance_with_tolerance() {
        let e = Directive::Balance(Balance {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            amount: amt("100.00", "USD"),
            tolerance: Some(dec("0.01")),
            diff_amount: None,
        });
        assert_eq!(hash_entry(&e, true), "9bcba06dd9a8178dd1324b12eed24ca5");
        assert_eq!(hash_entry(&e, false), "a569c4bdd05fabf7f4963bda31757d6e");
    }

    #[test]
    fn parity_note() {
        let e = Directive::Note(Note {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            comment: "hello".into(),
            tags: None,
            links: None,
        });
        assert_eq!(hash_entry(&e, true), "4d0368f052160d049b40f547ca2b3bf6");
        assert_eq!(hash_entry(&e, false), "9c6b15a4c0cfcebfa91a572c9a03b245");
    }

    #[test]
    fn parity_note_with_tags() {
        let e = Directive::Note(Note {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            comment: "hello".into(),
            tags: Some(tags(&["a", "b"])),
            links: Some(tags(&["l1"])),
        });
        assert_eq!(hash_entry(&e, true), "ee73825b330c1f3880eb9db3831ee77b");
        assert_eq!(hash_entry(&e, false), "53cb52b08331375fb67daacb0510038e");
    }

    #[test]
    fn parity_event() {
        let e = Directive::Event(Event {
            meta: meta(),
            date: ymd(2024, 1, 1),
            type_: "location".into(),
            description: "Paris".into(),
        });
        assert_eq!(hash_entry(&e, true), "767a1e767b11dc7e65b4936143e1daf4");
        assert_eq!(hash_entry(&e, false), "6782a530c35cf1a0295af3dd9f8c1769");
    }

    #[test]
    fn parity_query() {
        let e = Directive::Query(Query {
            meta: meta(),
            date: ymd(2024, 1, 1),
            name: "q1".into(),
            query_string: "SELECT date".into(),
        });
        assert_eq!(hash_entry(&e, true), "c8c9b30de3c30255f657d513c1675d84");
        assert_eq!(hash_entry(&e, false), "170488b4e1d811466c8199da16afc4a7");
    }

    #[test]
    fn parity_price() {
        let e = Directive::Price(Price {
            meta: meta(),
            date: ymd(2024, 1, 3),
            currency: "HOOL".into(),
            amount: amt("1234.56", "USD"),
        });
        assert_eq!(hash_entry(&e, true), "c73e154550a76d8aafc978677d759001");
        assert_eq!(hash_entry(&e, false), "9eb1568c03f7fe9374d0787109acf2a9");
    }

    #[test]
    fn parity_document() {
        let e = Directive::Document(Document {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            filename: "/tmp/x.pdf".into(),
            tags: None,
            links: None,
        });
        assert_eq!(hash_entry(&e, true), "07c660e8bc36fa85af83cd6fadfcee2f");
        assert_eq!(hash_entry(&e, false), "551faada90a1959e0543d3f5e3a98e4d");
    }

    #[test]
    fn parity_document_with_tags() {
        let e = Directive::Document(Document {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            filename: "/tmp/x.pdf".into(),
            tags: Some(tags(&["t1", "t2"])),
            links: Some(tags(&["k1"])),
        });
        assert_eq!(hash_entry(&e, true), "3dec694e474156dfe292c80b07f57d27");
        assert_eq!(hash_entry(&e, false), "53af0d087a90559e70340bcb76a80852");
    }

    fn posting(account: &str, n: &str, c: &str, flag: Option<char>) -> Posting {
        Posting {
            account: account.into(),
            units: Some(amt(n, c)),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag,
            meta: None,
        }
    }

    #[test]
    fn parity_transaction() {
        let e = Directive::Transaction(Transaction {
            meta: meta(),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: Some("Store".into()),
            narration: "lunch".into(),
            tags: tags(&["tag1"]),
            links: tags(&["link1"]),
            postings: vec![
                posting("Assets:Cash", "10", "USD", None),
                posting("Expenses:Food", "-10", "USD", Some('!')),
            ],
        });
        assert_eq!(hash_entry(&e, true), "a09e8d46e67b1058fdaffc8f71b05e4f");
        assert_eq!(hash_entry(&e, false), "1f1aecbde92384388ea6c0930e31a3ba");
    }

    #[test]
    fn parity_transaction_with_cost() {
        let p = Posting {
            account: "Assets:Stock".into(),
            units: Some(amt("5", "HOOL")),
            units_incomplete: None,
            cost: Some(PostingCost::Cost(Cost {
                number: dec("100"),
                currency: "USD".into(),
                date: ymd(2024, 1, 1),
                label: None,
            })),
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        };
        let e = Directive::Transaction(Transaction {
            meta: meta(),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "buy".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![p],
        });
        assert_eq!(hash_entry(&e, true), "9e0340c52e9ea0811433663f1903e268");
        assert_eq!(hash_entry(&e, false), "0bdd45e961ed75eeb3759629766eb6ee");
    }

    #[test]
    fn hash_entries_dedups_and_flags_duplicates() {
        let open = Directive::Open(Open {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        // Two identical non-Price entries → one duplicate error.
        let (map, errors) = hash_entries(&[open.clone(), open.clone()], true);
        assert_eq!(map.len(), 1);
        assert_eq!(errors.len(), 1);
        // Two identical Price entries → legal duplicate, no error.
        let price = Directive::Price(Price {
            meta: meta(),
            date: ymd(2024, 1, 3),
            currency: "HOOL".into(),
            amount: amt("1234.56", "USD"),
        });
        let (map2, errors2) = hash_entries(&[price.clone(), price], true);
        assert_eq!(map2.len(), 1);
        assert!(errors2.is_empty());
    }

    #[test]
    fn compare_entries_detects_differences() {
        let a = Directive::Open(Open {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:A".into(),
            currencies: None,
            booking: None,
        });
        let b = Directive::Open(Open {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:B".into(),
            currencies: None,
            booking: None,
        });
        let (same, m1, m2) = compare_entries(std::slice::from_ref(&a), std::slice::from_ref(&a)).unwrap();
        assert!(same);
        assert!(m1.is_empty() && m2.is_empty());
        let (same2, m1b, m2b) = compare_entries(std::slice::from_ref(&a), std::slice::from_ref(&b)).unwrap();
        assert!(!same2);
        assert_eq!(m1b.len(), 1);
        assert_eq!(m2b.len(), 1);
        // includes / excludes.
        let (inc, _) = includes_entries(std::slice::from_ref(&a), &[a.clone(), b.clone()]).unwrap();
        assert!(inc);
        let (exc, _) = excludes_entries(std::slice::from_ref(&a), std::slice::from_ref(&b)).unwrap();
        assert!(exc);
    }
}
