//! Port of `beancount/core/data.py`.

use crate::core::amount::Amount;
use crate::core::booking_enum::Booking;
use crate::core::position::{Cost, RsCostSpec};
use chrono::NaiveDate;
use indexmap::IndexMap;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use std::collections::BTreeSet;

pub type Account = String;
pub type Currency = String;
pub type Flag = char;
pub type Tag = String;
pub type Link = String;

/// Mirrors upstream `Meta = dict[str, Any]`. The Any is constrained to the
/// concrete value types upstream actually stores.
#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue {
    Str(String),
    /// A Python `int` — distinct from `Decimal` so `str()`/`repr()` coercion
    /// (used by `compare::hash_entry`) renders it as a bare integer, matching
    /// upstream. The parser sets `lineno` as a genuine `int`.
    Int(i64),
    Decimal(Decimal),
    Date(NaiveDate),
    Account(Account),
    Currency(Currency),
    Tag(Tag),
    Bool(bool),
    Amount(Amount),
    None,
    /// Escape hatch for values we don't model precisely yet (e.g. nested dicts).
    Other(String),
}

pub type Meta = IndexMap<String, MetaValue>;

/// `Lazy<frozenset>` from upstream.
pub fn empty_set() -> BTreeSet<String> {
    BTreeSet::new()
}

pub fn new_metadata(filename: &str, lineno: i32, kvlist: Option<&Meta>) -> Meta {
    let mut m = Meta::new();
    m.insert("filename".into(), MetaValue::Str(filename.into()));
    m.insert("lineno".into(), MetaValue::Int(lineno as i64));
    if let Some(kv) = kvlist {
        for (k, v) in kv {
            m.insert(k.clone(), v.clone());
        }
    }
    m
}

#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
    pub currencies: Option<Vec<Currency>>,
    pub booking: Option<Booking>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Close {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Commodity {
    pub meta: Meta,
    pub date: NaiveDate,
    pub currency: Currency,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
    pub source_account: Account,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Balance {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
    pub amount: Amount,
    pub tolerance: Option<Decimal>,
    pub diff_amount: Option<Amount>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Posting {
    pub account: Account,
    pub units: Option<Amount>,
    /// Incomplete (pre-booking) units carrying MISSING `number`/`currency`.
    /// `Some` only between parse and `booking`; `None` once booked. When set,
    /// `units` is `None`. Lets the loader's parse→book round-trip preserve the
    /// MISSING sentinels that `Amount` cannot represent.
    pub units_incomplete: Option<crate::core::amount::IncompleteAmount>,
    pub cost: Option<PostingCost>,
    pub price: Option<Amount>,
    /// Incomplete (pre-booking) price carrying a MISSING `number`/`currency`
    /// (e.g. `@ CAD` with no number). Same lifecycle as `units_incomplete`:
    /// `Some` only between parse and `booking`, and then `price` is `None`.
    pub price_incomplete: Option<crate::core::amount::IncompleteAmount>,
    pub flag: Option<Flag>,
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PostingCost {
    Cost(Cost),
    Spec(RsCostSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transaction {
    pub meta: Meta,
    pub date: NaiveDate,
    pub flag: Option<Flag>,
    pub payee: Option<String>,
    pub narration: String,
    pub tags: BTreeSet<Tag>,
    pub links: BTreeSet<Link>,
    pub postings: Vec<Posting>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TxnPosting<'a> {
    pub txn: &'a Transaction,
    pub posting: &'a Posting,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
    pub comment: String,
    pub tags: Option<BTreeSet<Tag>>,
    pub links: Option<BTreeSet<Link>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub meta: Meta,
    pub date: NaiveDate,
    pub type_: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub meta: Meta,
    pub date: NaiveDate,
    pub name: String,
    pub query_string: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub meta: Meta,
    pub date: NaiveDate,
    pub currency: Currency,
    pub amount: Amount,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
    pub filename: String,
    pub tags: Option<BTreeSet<Tag>>,
    pub links: Option<BTreeSet<Link>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Custom {
    pub meta: Meta,
    pub date: NaiveDate,
    pub type_: String,
    pub values: Vec<CustomValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CustomValue {
    Str(String),
    Decimal(Decimal),
    Date(NaiveDate),
    Account(Account),
    Currency(Currency),
    Amount(Amount),
    Bool(bool),
}

/// The discriminated union over all 12 directive types.
#[derive(Debug, Clone, PartialEq)]
pub enum Directive {
    Open(Open),
    Close(Close),
    Commodity(Commodity),
    Pad(Pad),
    Balance(Balance),
    Transaction(Transaction),
    Note(Note),
    Event(Event),
    Query(Query),
    Price(Price),
    Document(Document),
    Custom(Custom),
}

impl Directive {
    pub fn meta(&self) -> &Meta {
        match self {
            Directive::Open(d) => &d.meta,
            Directive::Close(d) => &d.meta,
            Directive::Commodity(d) => &d.meta,
            Directive::Pad(d) => &d.meta,
            Directive::Balance(d) => &d.meta,
            Directive::Transaction(d) => &d.meta,
            Directive::Note(d) => &d.meta,
            Directive::Event(d) => &d.meta,
            Directive::Query(d) => &d.meta,
            Directive::Price(d) => &d.meta,
            Directive::Document(d) => &d.meta,
            Directive::Custom(d) => &d.meta,
        }
    }
    pub fn date(&self) -> NaiveDate {
        match self {
            Directive::Open(d) => d.date,
            Directive::Close(d) => d.date,
            Directive::Commodity(d) => d.date,
            Directive::Pad(d) => d.date,
            Directive::Balance(d) => d.date,
            Directive::Transaction(d) => d.date,
            Directive::Note(d) => d.date,
            Directive::Event(d) => d.date,
            Directive::Query(d) => d.date,
            Directive::Price(d) => d.date,
            Directive::Document(d) => d.date,
            Directive::Custom(d) => d.date,
        }
    }
    /// Sort priority — Open=-2, Balance=-1, Document=1, Close=2, else 0.
    pub fn sort_order(&self) -> i32 {
        match self {
            Directive::Open(_) => -2,
            Directive::Balance(_) => -1,
            Directive::Document(_) => 1,
            Directive::Close(_) => 2,
            _ => 0,
        }
    }
}

pub fn entry_sortkey(entry: &Directive) -> (NaiveDate, i32, i32) {
    let date = entry.date();
    let order = entry.sort_order();
    let lineno = match entry.meta().get("lineno") {
        Some(MetaValue::Int(n)) => *n as i32,
        Some(MetaValue::Decimal(d)) => d.to_i32().unwrap_or(0),
        _ => 0,
    };
    (date, order, lineno)
}

pub fn sorted_entries(entries: &[Directive]) -> Vec<Directive> {
    let mut v: Vec<Directive> = entries.to_vec();
    v.sort_by_key(entry_sortkey);
    v
}

pub fn posting_sortkey(entry: &Directive) -> (NaiveDate, i32, i32) {
    entry_sortkey(entry)
}

pub fn get_entry<'a>(txn_posting: &'a TxnPosting<'a>) -> &'a Transaction {
    txn_posting.txn
}

pub fn filter_txns(entries: &[Directive]) -> impl Iterator<Item = &Transaction> {
    entries.iter().filter_map(|e| {
        if let Directive::Transaction(t) = e {
            Some(t)
        } else {
            None
        }
    })
}

pub fn has_entry_account_component(entry: &Directive, component: &str) -> bool {
    if let Directive::Transaction(t) = entry {
        t.postings
            .iter()
            .any(|p| crate::core::account::has_component(&p.account, component))
    } else {
        false
    }
}

pub fn find_closest<'a>(
    entries: &'a [Directive],
    filename: &str,
    lineno: i32,
) -> Option<&'a Directive> {
    let mut min_diff = i32::MAX;
    let mut found = None;
    for entry in entries {
        let m = entry.meta();
        let fname = match m.get("filename") {
            Some(MetaValue::Str(s)) => s.as_str(),
            _ => continue,
        };
        let lno = match m.get("lineno") {
            Some(MetaValue::Int(n)) => *n as i32,
            Some(MetaValue::Decimal(d)) => d.to_i32().unwrap_or(0),
            _ => continue,
        };
        if fname == filename && lno > 0 {
            let diff = lineno - lno;
            if (0..min_diff).contains(&diff) {
                min_diff = diff;
                found = Some(entry);
            }
        }
    }
    found
}

pub fn remove_account_postings(account: &str, entries: &[Directive]) -> Vec<Directive> {
    entries
        .iter()
        .map(|e| {
            if let Directive::Transaction(t) = e {
                if t.postings.iter().any(|p| p.account == account) {
                    let mut t2 = t.clone();
                    t2.postings.retain(|p| p.account != account);
                    Directive::Transaction(t2)
                } else {
                    e.clone()
                }
            } else {
                e.clone()
            }
        })
        .collect()
}

pub fn iter_entry_dates(
    entries: &[Directive],
    begin: NaiveDate,
    end: NaiveDate,
) -> impl Iterator<Item = &Directive> {
    entries
        .iter()
        .filter(move |e| e.date() >= begin && e.date() < end)
}

pub fn posting_has_conversion(posting: &Posting) -> bool {
    posting.cost.is_none() && posting.price.is_some()
}

pub fn transaction_has_conversion(t: &Transaction) -> bool {
    t.postings.iter().any(posting_has_conversion)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::number::d_parse;

    fn meta_empty() -> Meta {
        new_metadata("test.beancount", 1, None)
    }

    fn meta_at(lineno: i32) -> Meta {
        new_metadata("test.beancount", lineno, None)
    }

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn amt(n: &str, c: &str) -> Amount {
        Amount::new(d_parse(n).unwrap(), c.to_string())
    }

    #[test]
    fn new_metadata_basic() {
        let m = new_metadata("foo.beancount", 42, None);
        assert_eq!(m.get("filename"), Some(&MetaValue::Str("foo.beancount".into())));
        assert_eq!(m.get("lineno"), Some(&MetaValue::Int(42)));
    }

    #[test]
    fn new_metadata_with_kvlist() {
        let mut kv = Meta::new();
        kv.insert("key".into(), MetaValue::Bool(true));
        let m = new_metadata("foo.beancount", 1, Some(&kv));
        assert_eq!(m.get("key"), Some(&MetaValue::Bool(true)));
    }

    #[test]
    fn construct_open() {
        let o = Open {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: Some(vec!["USD".into()]),
            booking: None,
        };
        assert_eq!(o.account, "Assets:Cash");
    }

    #[test]
    fn construct_close() {
        let c = Close {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
        };
        assert_eq!(c.account, "Assets:Cash");
    }

    #[test]
    fn construct_commodity() {
        let c = Commodity {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            currency: "USD".into(),
        };
        assert_eq!(c.currency, "USD");
    }

    #[test]
    fn construct_pad() {
        let p = Pad {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            source_account: "Equity:Opening".into(),
        };
        assert_eq!(p.source_account, "Equity:Opening");
    }

    #[test]
    fn construct_balance() {
        let b = Balance {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            amount: amt("100.00", "USD"),
            tolerance: None,
            diff_amount: None,
        };
        assert_eq!(b.amount.currency, "USD");
    }

    #[test]
    fn construct_posting() {
        let p = Posting {
            account: "Assets:Cash".into(),
            units: Some(amt("10", "USD")),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        };
        assert_eq!(p.account, "Assets:Cash");
    }

    #[test]
    fn construct_transaction() {
        let t = Transaction {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: Some("Store".into()),
            narration: "Bought stuff".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![],
        };
        assert_eq!(t.narration, "Bought stuff");
    }

    #[test]
    fn construct_note() {
        let n = Note {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            comment: "Called the bank".into(),
            tags: None,
            links: None,
        };
        assert_eq!(n.comment, "Called the bank");
    }

    #[test]
    fn construct_event() {
        let e = Event {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            type_: "location".into(),
            description: "Paris".into(),
        };
        assert_eq!(e.type_, "location");
    }

    #[test]
    fn construct_query() {
        let q = Query {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            name: "by-month".into(),
            query_string: "SELECT date".into(),
        };
        assert_eq!(q.name, "by-month");
    }

    #[test]
    fn construct_price() {
        let p = Price {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            currency: "HOOL".into(),
            amount: amt("1200.12", "USD"),
        };
        assert_eq!(p.currency, "HOOL");
    }

    #[test]
    fn construct_document() {
        let d = Document {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            filename: "/tmp/statement.pdf".into(),
            tags: None,
            links: None,
        };
        assert_eq!(d.filename, "/tmp/statement.pdf");
    }

    #[test]
    fn construct_custom() {
        let c = Custom {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            type_: "budget".into(),
            values: vec![CustomValue::Str("Food".into()), CustomValue::Bool(true)],
        };
        assert_eq!(c.type_, "budget");
        assert_eq!(c.values.len(), 2);
    }

    #[test]
    fn directive_meta_accessor() {
        let d = Directive::Open(Open {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        assert!(d.meta().contains_key("filename"));
    }

    #[test]
    fn directive_date_accessor() {
        let d = Directive::Close(Close {
            meta: meta_empty(),
            date: ymd(2024, 3, 15),
            account: "Assets:Cash".into(),
        });
        assert_eq!(d.date(), ymd(2024, 3, 15));
    }

    #[test]
    fn directive_sort_order() {
        let o = Directive::Open(Open {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        assert_eq!(o.sort_order(), -2);
        let c = Directive::Close(Close {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
        });
        assert_eq!(c.sort_order(), 2);
        let cm = Directive::Commodity(Commodity {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            currency: "USD".into(),
        });
        assert_eq!(cm.sort_order(), 0);
    }

    fn open_at(lineno: i32, account: &str) -> Directive {
        Directive::Open(Open {
            meta: meta_at(lineno),
            date: ymd(2024, 1, 1),
            account: account.into(),
            currencies: None,
            booking: None,
        })
    }

    fn txn_at(lineno: i32, accounts: &[&str]) -> Directive {
        Directive::Transaction(Transaction {
            meta: meta_at(lineno),
            date: ymd(2024, 1, 2),
            flag: Some('*'),
            payee: None,
            narration: "n".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: accounts
                .iter()
                .map(|a| Posting {
                    account: (*a).into(),
                    units: None,
                    units_incomplete: None,
                    cost: None,
                    price: None,
                    price_incomplete: None,
                    flag: None,
                    meta: None,
                })
                .collect(),
        })
    }

    #[test]
    fn entry_sortkey_components() {
        let o = open_at(5, "Assets:Cash");
        assert_eq!(entry_sortkey(&o), (ymd(2024, 1, 1), -2, 5));
    }

    #[test]
    fn sorted_entries_orders_by_date_then_type_then_lineno() {
        // Same day: Open before Balance before Transaction before Close.
        let close = Directive::Close(Close {
            meta: meta_at(1),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
        });
        let open = open_at(2, "Assets:Cash");
        let txn = Directive::Transaction(Transaction {
            meta: meta_at(3),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "n".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![],
        });
        let sorted = sorted_entries(&[close, txn, open]);
        assert_eq!(sorted[0].sort_order(), -2);
        assert_eq!(sorted[1].sort_order(), 0);
        assert_eq!(sorted[2].sort_order(), 2);
    }

    #[test]
    fn filter_txns_yields_only_transactions() {
        let entries = vec![open_at(1, "Assets:Cash"), txn_at(2, &["Assets:Cash"])];
        let txns: Vec<&Transaction> = filter_txns(&entries).collect();
        assert_eq!(txns.len(), 1);
    }

    #[test]
    fn has_entry_account_component_works() {
        let txn = txn_at(1, &["Expenses:Food:Restaurant"]);
        assert!(has_entry_account_component(&txn, "Food"));
        assert!(!has_entry_account_component(&txn, "NY"));
        let open = open_at(1, "Expenses:Food:Restaurant");
        assert!(!has_entry_account_component(&open, "Food"));
    }

    #[test]
    fn find_closest_finds_nearest_before() {
        let entries = vec![open_at(10, "Assets:A"), open_at(20, "Assets:B")];
        let found = find_closest(&entries, "test.beancount", 25).unwrap();
        match found {
            Directive::Open(o) => assert_eq!(o.account, "Assets:B"),
            _ => panic!("wrong directive"),
        }
        assert!(find_closest(&entries, "test.beancount", 5).is_none());
        assert!(find_closest(&entries, "other.beancount", 25).is_none());
    }

    #[test]
    fn remove_account_postings_drops_matching() {
        let entries = vec![txn_at(1, &["Assets:Cash", "Expenses:Food"])];
        let result = remove_account_postings("Assets:Cash", &entries);
        match &result[0] {
            Directive::Transaction(t) => {
                assert_eq!(t.postings.len(), 1);
                assert_eq!(t.postings[0].account, "Expenses:Food");
            }
            _ => panic!("wrong directive"),
        }
    }

    #[test]
    fn iter_entry_dates_window() {
        let entries = vec![
            open_at(1, "Assets:A"), // 2024-01-01
            txn_at(2, &["Assets:A"]), // 2024-01-02
        ];
        let in_window: Vec<&Directive> =
            iter_entry_dates(&entries, ymd(2024, 1, 1), ymd(2024, 1, 2)).collect();
        assert_eq!(in_window.len(), 1);
        assert_eq!(in_window[0].date(), ymd(2024, 1, 1));
    }

    #[test]
    fn conversion_helpers() {
        let p_conv = Posting {
            account: "Assets:Cash".into(),
            units: Some(amt("10", "USD")),
            units_incomplete: None,
            cost: None,
            price: Some(amt("1", "EUR")),
            price_incomplete: None,
            flag: None,
            meta: None,
        };
        assert!(posting_has_conversion(&p_conv));
        let p_plain = Posting {
            account: "Assets:Cash".into(),
            units: Some(amt("10", "USD")),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        };
        assert!(!posting_has_conversion(&p_plain));
        let t = Transaction {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "n".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![p_conv, p_plain],
        };
        assert!(transaction_has_conversion(&t));
    }

    #[test]
    fn get_entry_returns_txn() {
        let t = Transaction {
            meta: meta_empty(),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "n".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: vec![],
        };
        let p = Posting {
            account: "Assets:Cash".into(),
            units: None,
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        };
        let tp = TxnPosting { txn: &t, posting: &p };
        assert_eq!(get_entry(&tp).narration, "n");
        assert_eq!(posting_sortkey(&Directive::Transaction(t)).1, 0);
    }
}
