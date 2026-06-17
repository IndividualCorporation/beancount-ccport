//! Port of `beancount/ops/find_prices.py` — price-currency discovery.

use crate::core::data::{Currency, Directive, PostingCost};
use crate::core::inventory::Inventory;
use chrono::NaiveDate;
use std::collections::{HashMap, HashSet};

/// `(base, quote)` currency pair.
pub type CurrencyPair = (Currency, Currency);

/// Return all currencies that were held at cost at some point.
pub fn find_currencies_at_cost(
    entries: &[Directive],
    date: Option<NaiveDate>,
) -> HashSet<CurrencyPair> {
    let mut currencies = HashSet::new();
    for entry in entries {
        let txn = match entry {
            Directive::Transaction(t) => t,
            _ => continue,
        };
        if let Some(d) = date {
            if txn.date >= d {
                break;
            }
        }
        for posting in &txn.postings {
            if let (Some(units), Some(PostingCost::Cost(cost))) =
                (&posting.units, &posting.cost)
            {
                currencies.insert((units.currency.clone(), cost.currency.clone()));
            }
        }
    }
    currencies
}

/// Return currencies from price conversions (postings with `@` price, no cost).
pub fn find_currencies_converted(
    entries: &[Directive],
    date: Option<NaiveDate>,
) -> HashSet<CurrencyPair> {
    let mut currencies = HashSet::new();
    for entry in entries {
        let txn = match entry {
            Directive::Transaction(t) => t,
            _ => continue,
        };
        if let Some(d) = date {
            if txn.date >= d {
                break;
            }
        }
        for posting in &txn.postings {
            if posting.cost.is_some() {
                continue;
            }
            if let (Some(units), Some(price)) = (&posting.units, &posting.price) {
                currencies.insert((units.currency.clone(), price.currency.clone()));
            }
        }
    }
    currencies
}

/// Return currencies seen in `Price` directives.
pub fn find_currencies_priced(
    entries: &[Directive],
    date: Option<NaiveDate>,
) -> HashSet<CurrencyPair> {
    let mut currencies = HashSet::new();
    for entry in entries {
        let price = match entry {
            Directive::Price(p) => p,
            _ => continue,
        };
        if let Some(d) = date {
            if price.date >= d {
                break;
            }
        }
        currencies.insert((price.currency.clone(), price.amount.currency.clone()));
    }
    currencies
}

/// Compute per-account inventories from the directive stream up to `date`
/// (exclusive). Reimplements the slice of `summarize.balance_by_account` that
/// `find_balance_currencies` needs (`summarize.py` is not ported in M4).
fn balance_by_account(
    entries: &[Directive],
    date: Option<NaiveDate>,
) -> HashMap<String, Inventory> {
    let mut balances: HashMap<String, Inventory> = HashMap::new();
    for entry in entries {
        if let Some(d) = date {
            if entry.date() >= d {
                break;
            }
        }
        if let Directive::Transaction(txn) = entry {
            for posting in &txn.postings {
                if let Some(units) = &posting.units {
                    let cost = match &posting.cost {
                        Some(PostingCost::Cost(c)) => Some(c.clone()),
                        _ => None,
                    };
                    balances
                        .entry(posting.account.clone())
                        .or_default()
                        .add_amount(units.clone(), cost);
                }
            }
        }
    }
    balances
}

/// Return currencies relevant for the given date — the union of currencies held
/// at cost and currency pairs from previous conversions for currencies with
/// non-zero balances.
pub fn find_balance_currencies(
    entries: &[Directive],
    date: Option<NaiveDate>,
) -> HashSet<CurrencyPair> {
    let mut currencies: HashSet<CurrencyPair> = HashSet::new();
    let mut currencies_on_books: HashSet<Currency> = HashSet::new();

    let balances = balance_by_account(entries, date);
    for balance in balances.values() {
        for pos in balance.iter() {
            match &pos.cost {
                Some(cost) => {
                    currencies
                        .insert((pos.units.currency.clone(), cost.currency.clone()));
                }
                None => {
                    currencies_on_books.insert(pos.units.currency.clone());
                }
            }
        }
    }

    let mut converted = find_currencies_converted(entries, date);
    converted.extend(find_currencies_priced(entries, date));
    for cbase in &currencies_on_books {
        for base_quote in &converted {
            if &base_quote.0 == cbase {
                currencies.insert(base_quote.clone());
            }
        }
    }

    currencies
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{Meta, Posting, Price, Transaction};
    use crate::core::position::Cost;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn date(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn p_units(account: &str, n: &str, c: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(n), c)),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn p_cost(account: &str, n: &str, c: &str, cn: &str, cc: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(n), c)),
            units_incomplete: None,
            cost: Some(PostingCost::Cost(Cost {
                number: d(cn),
                currency: cc.into(),
                date: date(2015, 1, 1),
                label: None,
            })),
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn p_price(account: &str, n: &str, c: &str, pn: &str, pc: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(n), c)),
            units_incomplete: None,
            cost: None,
            price: Some(Amount::new(d(pn), pc)),
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(date: NaiveDate, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: Meta::new(),
            date,
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: crate::core::data::empty_set(),
            links: crate::core::data::empty_set(),
            postings,
        })
    }

    fn price(date: NaiveDate, currency: &str, n: &str, c: &str) -> Directive {
        Directive::Price(Price {
            meta: Meta::new(),
            date,
            currency: currency.into(),
            amount: Amount::new(d(n), c),
        })
    }

    /// Mirrors `find_prices_test.py`'s `setUp` ledger (booked subset).
    fn fixture() -> Vec<Directive> {
        vec![
            txn(
                date(2015, 2, 6),
                vec![
                    p_units("Assets:Cash", "1505.00", "USD"),
                    p_price("Assets:External", "-1000.00", "GBP", "1.5050", "USD"),
                ],
            ),
            price(date(2015, 2, 8), "GBP", "1.5050", "USD"),
            price(date(2015, 2, 8), "GBP", "1.8301", "CAD"),
            txn(
                date(2015, 4, 13),
                vec![
                    p_cost("Assets:Invest:QQQ", "3", "QQQ", "107.48", "USD"),
                    p_units("Assets:Cash", "-322.44", "USD"),
                ],
            ),
            txn(
                date(2015, 5, 22),
                vec![
                    p_price("Assets:Cash", "1000.00", "USD", "1.2283", "CAD"),
                    p_units("Assets:External", "-1228.30", "CAD"),
                ],
            ),
            txn(
                date(2015, 9, 4),
                vec![
                    p_cost("Assets:Invest:QQQ", "2", "QQQ", "101.16", "USD"),
                    p_units("Assets:Cash", "-202.32", "USD"),
                ],
            ),
            txn(
                date(2015, 11, 7),
                vec![
                    p_cost("Assets:Invest:XSP", "2", "XSP", "24.28", "CAD"),
                    p_units("Assets:Cash", "-48.56", "CAD"),
                ],
            ),
            txn(
                date(2015, 12, 2),
                vec![
                    {
                        let mut p =
                            p_cost("Assets:Invest:XSP", "-2", "XSP", "24.28", "CAD");
                        p.price = Some(Amount::new(d("27.00"), "CAD"));
                        p
                    },
                    p_units("Assets:Cash", "54.00", "CAD"),
                ],
            ),
            price(date(2015, 12, 3), "XSP", "27.32", "USD"),
            txn(
                date(2015, 6, 22),
                vec![
                    p_price("Assets:Cash", "1000.00", "EUR", "140.004", "JPY"),
                    p_units("Expenses:Foreign", "-140004", "JPY"),
                ],
            ),
            txn(
                date(2015, 10, 13),
                vec![
                    p_price("Assets:Cash", "-1000.00", "EUR", "140.004", "JPY"),
                    p_units("Expenses:Foreign", "140004", "JPY"),
                ],
            ),
            txn(
                date(2015, 11, 12),
                vec![
                    p_units("Assets:Invest:USDT", "1000.00", "USDT"),
                    p_units("Assets:External", "-1000.00", "USDT"),
                ],
            ),
        ]
    }

    #[test]
    fn test_find_currencies_at_cost() {
        let currencies = find_currencies_at_cost(&fixture(), None);
        assert_eq!(
            currencies,
            HashSet::from([
                ("XSP".to_string(), "CAD".to_string()),
                ("QQQ".to_string(), "USD".to_string()),
            ])
        );
    }

    #[test]
    fn test_find_currencies_converted() {
        let entries = fixture();
        assert_eq!(
            find_currencies_converted(&entries, None),
            HashSet::from([
                ("GBP".to_string(), "USD".to_string()),
                ("USD".to_string(), "CAD".to_string()),
                ("EUR".to_string(), "JPY".to_string()),
            ])
        );
        assert_eq!(
            find_currencies_converted(&entries, Some(date(2015, 5, 1))),
            HashSet::from([("GBP".to_string(), "USD".to_string())])
        );
        assert_eq!(
            find_currencies_converted(&entries, Some(date(2015, 1, 15))),
            HashSet::new()
        );
    }

    #[test]
    fn test_find_currencies_priced() {
        let entries = fixture();
        assert_eq!(
            find_currencies_priced(&entries, None),
            HashSet::from([
                ("XSP".to_string(), "USD".to_string()),
                ("GBP".to_string(), "USD".to_string()),
                ("GBP".to_string(), "CAD".to_string()),
            ])
        );
        assert_eq!(
            find_currencies_priced(&entries, Some(date(2015, 12, 1))),
            HashSet::from([
                ("GBP".to_string(), "USD".to_string()),
                ("GBP".to_string(), "CAD".to_string()),
            ])
        );
    }

    #[test]
    fn test_find_balance_currencies() {
        let entries = fixture();
        assert_eq!(
            find_balance_currencies(&entries, None),
            HashSet::from([
                ("QQQ".to_string(), "USD".to_string()),
                ("GBP".to_string(), "USD".to_string()),
                ("GBP".to_string(), "CAD".to_string()),
                ("USD".to_string(), "CAD".to_string()),
            ])
        );
        assert_eq!(
            find_balance_currencies(&entries, Some(date(2015, 12, 1))),
            HashSet::from([
                ("XSP".to_string(), "CAD".to_string()),
                ("QQQ".to_string(), "USD".to_string()),
                ("GBP".to_string(), "USD".to_string()),
                ("GBP".to_string(), "CAD".to_string()),
                ("USD".to_string(), "CAD".to_string()),
            ])
        );
        assert_eq!(
            find_balance_currencies(&entries, Some(date(2015, 11, 1))),
            HashSet::from([
                ("QQQ".to_string(), "USD".to_string()),
                ("GBP".to_string(), "USD".to_string()),
                ("GBP".to_string(), "CAD".to_string()),
                ("USD".to_string(), "CAD".to_string()),
            ])
        );
        assert_eq!(
            find_balance_currencies(&entries, Some(date(2015, 2, 1))),
            HashSet::new()
        );
    }
}
