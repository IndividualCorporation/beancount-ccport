//! End-to-end booking integration tests. Builds `BookingTransaction`s
//! directly (no parser involvement) and runs them through `parser::booking::book`.

use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::str::FromStr;

use beancount::core::amount::Amount;
use beancount::core::booking_enum::Booking;
use beancount::core::inventory::Inventory;
use beancount::core::number::Number;
use beancount::core::position::Cost;
use beancount::parser::booking::book;
use beancount::parser::booking_errors::Meta;
use beancount::parser::booking_full::{
    BookingAmount, BookingCost, BookingCostSpec, BookingPosting, BookingTransaction,
    CurrencySlot,
};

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
fn end_to_end_simple_balanced_transaction() {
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
    assert_eq!(entries[0].postings.len(), 2);
}

#[test]
fn end_to_end_one_missing_units_interpolated() {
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
        postings: vec![p("Assets:Cash", "100", "USD"), missing],
        tolerances: HashMap::new(),
    };
    let methods: HashMap<String, Booking> = HashMap::new();
    let tolerances: HashMap<String, Decimal> = HashMap::new();
    let (entries, errors) = book(vec![tx], &methods, Booking::Strict, None, &tolerances);
    assert!(errors.is_empty(), "errors: {:?}", errors);
    assert_eq!(entries.len(), 1);
    let interpolated = &entries[0].postings[1];
    match &interpolated.units {
        BookingAmount::Some { number: Number::Real(n), currency: Some(c) } => {
            assert_eq!(*n, d("-100"));
            assert_eq!(c, "USD");
        }
        _ => panic!("expected interpolated -100 USD"),
    }
}

#[test]
fn end_to_end_reduction_with_strict_method() {
    // Pre-seed Assets:Investments with 5 HOOL at 100 USD (acquired 2024-01-01).
    let mut initial = HashMap::new();
    let mut inv = Inventory::new();
    inv.add_amount(
        Amount::new(d("5"), "HOOL"),
        Some(Cost {
            number: d("100"),
            currency: "USD".into(),
            date: date(2024, 1, 1),
            label: None,
        }),
    );
    initial.insert("Assets:Investments".into(), inv);

    // Transaction: sell 3 HOOL at cost {} for 320 USD; gain Income:Gains -20 USD.
    let sell = BookingPosting {
        meta: Meta::default(),
        account: "Assets:Investments".into(),
        units: BookingAmount::Some {
            number: Number::Real(d("-3")),
            currency: Some("HOOL".into()),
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
    };
    let cash = p("Assets:Cash", "320", "USD");
    let gains = p("Income:Gains", "-20", "USD");
    let tx = BookingTransaction {
        meta: Meta::default(),
        date: date(2024, 6, 1),
        postings: vec![sell, cash, gains],
        tolerances: HashMap::new(),
    };
    let methods: HashMap<String, Booking> = HashMap::new();
    let tolerances: HashMap<String, Decimal> = HashMap::new();
    let (entries, errors) = book(vec![tx], &methods, Booking::Strict, Some(initial), &tolerances);
    assert!(errors.is_empty(), "errors: {:?}", errors);
    assert_eq!(entries.len(), 1);
    let sell_after = entries[0]
        .postings
        .iter()
        .find(|p| p.account == "Assets:Investments")
        .unwrap();
    match &sell_after.cost {
        Some(BookingCost::Cost(c)) => {
            assert_eq!(c.number, d("100"));
            assert_eq!(c.currency, "USD");
            assert_eq!(c.date, date(2024, 1, 1));
        }
        _ => panic!("expected resolved Cost"),
    }
}
