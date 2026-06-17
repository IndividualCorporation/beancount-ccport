//! Port of `beancount/ops/summarize.py` v3.2.2. M6 Group 7.

use chrono::{Duration, NaiveDate};
use indexmap::IndexMap;

use crate::core::account;
use crate::core::account_types::{is_income_statement_account, AccountTypes};
use crate::core::amount::Amount;
use crate::core::convert::get_cost;
use crate::core::data::{
    self, empty_set, entry_sortkey, new_metadata, Account, Directive, Meta, Open, Posting,
    Transaction,
};
use crate::core::flags::{FLAG_CONVERSIONS, FLAG_SUMMARIZE, FLAG_TRANSFER};
use crate::core::interpolate::compute_entries_balance;
use crate::core::inventory::Inventory;
use crate::core::number::ZERO;
use crate::core::position::Position;
use crate::core::prices::get_last_price_entries;
use crate::parser::options::OptionsMap;

fn bisect_left_by_date(entries: &[Directive], date: NaiveDate) -> usize {
    let mut lo = 0usize;
    let mut hi = entries.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if entries[mid].date() < date {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

fn sorted_positions(inv: &Inventory) -> Vec<Position> {
    let mut v: Vec<Position> = inv.iter().cloned().collect();
    v.sort_by_key(|p| p.sortkey());
    v
}

pub fn open(
    entries: &[Directive],
    date: NaiveDate,
    account_types: &AccountTypes,
    conversion_currency: &str,
    account_earnings: &str,
    account_opening: &str,
    account_conversions: &str,
) -> (Vec<Directive>, usize) {
    let entries = conversions(entries, account_conversions, conversion_currency, Some(date));
    let (entries, _) = clear(&entries, date, account_types, account_earnings);
    let (entries, index) = summarize(&entries, date, account_opening);
    (entries, index)
}

pub fn close(
    entries: &[Directive],
    date: Option<NaiveDate>,
    conversion_currency: &str,
    account_conversions: &str,
) -> (Vec<Directive>, usize) {
    let entries_owned: Vec<Directive> = if let Some(d) = date {
        truncate(entries, d)
    } else {
        entries.to_vec()
    };
    let index = entries_owned.len();
    let entries = conversions(
        &entries_owned,
        account_conversions,
        conversion_currency,
        date,
    );
    (entries, index)
}

pub fn clear(
    entries: &[Directive],
    date: NaiveDate,
    account_types: &AccountTypes,
    account_earnings: &str,
) -> (Vec<Directive>, usize) {
    let index = entries.len();
    let types = account_types.clone();
    let pred = move |acc: &str| is_income_statement_account(acc, &types);
    let new_entries = transfer_balances(entries, Some(date), &pred, account_earnings);
    (new_entries, index)
}

pub fn open_opt(
    entries: &[Directive],
    date: NaiveDate,
    options_map: &OptionsMap,
) -> (Vec<Directive>, usize) {
    let account_types = AccountTypes::default();
    let equity = &account_types.equity;
    let prev_earnings = account::join([equity.as_str(), options_map.account_previous_earnings.as_str()]);
    let prev_balances = account::join([equity.as_str(), options_map.account_previous_balances.as_str()]);
    let prev_conversions =
        account::join([equity.as_str(), options_map.account_previous_conversions.as_str()]);
    open(
        entries,
        date,
        &account_types,
        &options_map.conversion_currency,
        &prev_earnings,
        &prev_balances,
        &prev_conversions,
    )
}

pub fn close_opt(
    entries: &[Directive],
    date: Option<NaiveDate>,
    options_map: &OptionsMap,
) -> (Vec<Directive>, usize) {
    let account_types = AccountTypes::default();
    let equity = &account_types.equity;
    let cur_conversions =
        account::join([equity.as_str(), options_map.account_current_conversions.as_str()]);
    close(entries, date, &options_map.conversion_currency, &cur_conversions)
}

pub fn clear_opt(
    entries: &[Directive],
    date: NaiveDate,
    options_map: &OptionsMap,
) -> (Vec<Directive>, usize) {
    let account_types = AccountTypes::default();
    let equity = &account_types.equity;
    let cur_earnings =
        account::join([equity.as_str(), options_map.account_current_earnings.as_str()]);
    clear(entries, date, &account_types, &cur_earnings)
}

pub fn clamp(
    entries: &[Directive],
    begin_date: NaiveDate,
    end_date: NaiveDate,
    account_types: &AccountTypes,
    conversion_currency: &str,
    account_earnings: &str,
    account_opening: &str,
    account_conversions: &str,
) -> (Vec<Directive>, usize) {
    let types = account_types.clone();
    let pred = move |acc: &str| is_income_statement_account(acc, &types);
    let entries = transfer_balances(entries, Some(begin_date), &pred, account_earnings);
    let (entries, index) = summarize(&entries, begin_date, account_opening);
    let entries = truncate(&entries, end_date);
    let entries = conversions(
        &entries,
        account_conversions,
        conversion_currency,
        Some(end_date),
    );
    (entries, index)
}

pub fn clamp_opt(
    entries: &[Directive],
    begin_date: NaiveDate,
    end_date: NaiveDate,
    options_map: &OptionsMap,
) -> (Vec<Directive>, usize) {
    let account_types = AccountTypes::default();
    let equity = &account_types.equity;
    let prev_earnings = account::join([equity.as_str(), options_map.account_previous_earnings.as_str()]);
    let prev_balances = account::join([equity.as_str(), options_map.account_previous_balances.as_str()]);
    let cur_conversions =
        account::join([equity.as_str(), options_map.account_current_conversions.as_str()]);
    clamp(
        entries,
        begin_date,
        end_date,
        &account_types,
        &options_map.conversion_currency,
        &prev_earnings,
        &prev_balances,
        &cur_conversions,
    )
}

pub fn cap(
    entries: &[Directive],
    account_types: &AccountTypes,
    conversion_currency: &str,
    account_earnings: &str,
    account_conversions: &str,
) -> Vec<Directive> {
    let types = account_types.clone();
    let pred = move |acc: &str| is_income_statement_account(acc, &types);
    let entries = transfer_balances(entries, None, &pred, account_earnings);
    conversions(&entries, account_conversions, conversion_currency, None)
}

pub fn cap_opt(entries: &[Directive], options_map: &OptionsMap) -> Vec<Directive> {
    let account_types = AccountTypes::default();
    let equity = &account_types.equity;
    let cur_earnings =
        account::join([equity.as_str(), options_map.account_current_earnings.as_str()]);
    let cur_conversions =
        account::join([equity.as_str(), options_map.account_current_conversions.as_str()]);
    cap(
        entries,
        &account_types,
        &options_map.conversion_currency,
        &cur_earnings,
        &cur_conversions,
    )
}

pub fn transfer_balances(
    entries: &[Directive],
    date: Option<NaiveDate>,
    account_pred: &dyn Fn(&str) -> bool,
    transfer_account: &str,
) -> Vec<Directive> {
    if entries.is_empty() {
        return Vec::new();
    }

    let (balances, index) = balance_by_account(entries, date);

    let mut transfer_balances: IndexMap<Account, Inventory> = IndexMap::new();
    for (acc, bal) in balances.iter() {
        if account_pred(acc) {
            transfer_balances.insert(acc.clone(), bal.clone());
        }
    }

    let transfer_date = match date {
        Some(d) => d - Duration::days(1),
        None => entries[entries.len() - 1].date(),
    };

    let transfer_entries = create_entries_from_balances(
        &transfer_balances,
        transfer_date,
        transfer_account,
        false,
        &new_metadata("<transfer_balances>", 0, None),
        FLAG_TRANSFER,
        "Transfer balance for '{account}' (Transfer balance)",
    );

    let after_entries: Vec<Directive> = entries[index..]
        .iter()
        .filter(|e| match e {
            Directive::Balance(b) => !transfer_balances.contains_key(&b.account),
            _ => true,
        })
        .cloned()
        .collect();

    let mut out: Vec<Directive> = Vec::with_capacity(index + transfer_entries.len() + after_entries.len());
    out.extend_from_slice(&entries[..index]);
    out.extend(transfer_entries);
    out.extend(after_entries);
    out
}

pub fn summarize(
    entries: &[Directive],
    date: NaiveDate,
    account_opening: &str,
) -> (Vec<Directive>, usize) {
    let (balances, index) = balance_by_account(entries, Some(date));

    let summarize_date = date - Duration::days(1);

    let summarizing_entries = create_entries_from_balances(
        &balances,
        summarize_date,
        account_opening,
        true,
        &new_metadata("<summarize>", 0, None),
        FLAG_SUMMARIZE,
        "Opening balance for '{account}' (Summarization)",
    );

    let price_entries = get_last_price_entries(entries, Some(date));
    let open_entries = get_open_entries(entries, Some(date));

    let mut before: Vec<Directive> = Vec::new();
    for o in open_entries {
        before.push(Directive::Open(o));
    }
    for p in price_entries {
        before.push(Directive::Price(p));
    }
    before.extend(summarizing_entries);
    before.sort_by_key(entry_sortkey);

    let after_entries = &entries[index..];
    let before_len = before.len();
    let mut out: Vec<Directive> = Vec::with_capacity(before_len + after_entries.len());
    out.extend(before);
    out.extend_from_slice(after_entries);
    (out, before_len)
}

pub fn conversions(
    entries: &[Directive],
    conversion_account: &str,
    conversion_currency: &str,
    date: Option<NaiveDate>,
) -> Vec<Directive> {
    let conversion_balance = compute_entries_balance(entries, None, date);

    let conversion_cost_balance = conversion_balance.reduce(get_cost);
    if conversion_cost_balance.is_empty() {
        return entries.to_vec();
    }

    let (index, last_date) = match date {
        Some(d) => (bisect_left_by_date(entries, d), d - Duration::days(1)),
        None => (entries.len(), entries[entries.len() - 1].date()),
    };

    let mut meta = new_metadata("<conversions>", -1, None);
    let _ = &mut meta;

    let narration = format!("Conversion for {}", inventory_repr(&conversion_balance));

    let mut postings: Vec<Posting> = Vec::new();
    for position in sorted_positions(&conversion_cost_balance) {
        let price = Amount::new(ZERO, conversion_currency);
        let neg_pos = position.negated();
        let cost = neg_pos.cost.as_ref().map(|c| data::PostingCost::Cost(c.clone()));
        postings.push(Posting {
            account: conversion_account.to_string(),
            units: Some(neg_pos.units.clone()),
            units_incomplete: None,
            cost,
            price: Some(price),
            price_incomplete: None,
            flag: None,
            meta: None,
        });
    }

    let conversion_entry = Transaction {
        meta,
        date: last_date,
        flag: Some(FLAG_CONVERSIONS),
        payee: None,
        narration,
        tags: empty_set(),
        links: empty_set(),
        postings,
    };

    let mut new_entries: Vec<Directive> = entries.to_vec();
    new_entries.insert(index, Directive::Transaction(conversion_entry));
    new_entries
}

/// Render an inventory like upstream's `Inventory.__str__` for use in the
/// conversion entry narration.
fn inventory_repr(inv: &Inventory) -> String {
    use crate::core::display_context::{Align, DisplayContext, Precision};
    let dformat = DisplayContext::default().build(Align::Natural, Precision::Maximum, None, 0);
    let parts: Vec<String> = sorted_positions(inv)
        .iter()
        .map(|p| p.to_string_with(&dformat, false))
        .collect();
    if parts.is_empty() {
        return "()".to_string();
    }
    format!("({})", parts.join(", "))
}

pub fn truncate(entries: &[Directive], date: NaiveDate) -> Vec<Directive> {
    let index = bisect_left_by_date(entries, date);
    entries[..index].to_vec()
}

pub fn create_entries_from_balances(
    balances: &IndexMap<Account, Inventory>,
    date: NaiveDate,
    source_account: &str,
    direction: bool,
    meta: &Meta,
    flag: char,
    narration_template: &str,
) -> Vec<Directive> {
    let mut sorted_accounts: Vec<&String> = balances.keys().collect();
    sorted_accounts.sort();

    let mut new_entries: Vec<Directive> = Vec::new();
    for account in sorted_accounts {
        let account_balance = balances.get(account).unwrap().clone();
        if account_balance.is_empty() {
            continue;
        }

        let narration = narration_template
            .replace("{account}", account)
            .replace("{date}", &date.to_string());

        let working_balance = if direction {
            account_balance
        } else {
            account_balance.neg()
        };

        let mut postings: Vec<Posting> = Vec::new();
        for position in sorted_positions(&working_balance) {
            let cost = position.cost.as_ref().map(|c| data::PostingCost::Cost(c.clone()));
            postings.push(Posting {
                account: account.clone(),
                units: Some(position.units.clone()),
                units_incomplete: None,
                cost,
                price: None,
                price_incomplete: None,
                flag: None,
                meta: None,
            });
            let cost_amount = get_cost(&position);
            postings.push(Posting {
                account: source_account.to_string(),
                units: Some(Amount::new(-cost_amount.number, &cost_amount.currency)),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
                flag: None,
                meta: None,
            });
        }

        new_entries.push(Directive::Transaction(Transaction {
            meta: meta.clone(),
            date,
            flag: Some(flag),
            payee: None,
            narration,
            tags: empty_set(),
            links: empty_set(),
            postings,
        }));
    }

    new_entries
}

pub fn balance_by_account(
    entries: &[Directive],
    date: Option<NaiveDate>,
) -> (IndexMap<Account, Inventory>, usize) {
    let mut balances: IndexMap<Account, Inventory> = IndexMap::new();
    let mut index = entries.len();
    for (i, entry) in entries.iter().enumerate() {
        if let Some(d) = date {
            if entry.date() >= d {
                index = i;
                break;
            }
        }
        if let Directive::Transaction(t) = entry {
            for posting in &t.postings {
                let bal = balances.entry(posting.account.clone()).or_default();
                if let Some(units) = &posting.units {
                    let cost = match &posting.cost {
                        Some(data::PostingCost::Cost(c)) => Some(c.clone()),
                        _ => None,
                    };
                    bal.add_amount(units.clone(), cost);
                }
            }
        }
    }
    (balances, index)
}

pub fn get_open_entries(entries: &[Directive], date: Option<NaiveDate>) -> Vec<Open> {
    let mut open_entries: IndexMap<Account, (usize, Open)> = IndexMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Some(d) = date {
            if entry.date() >= d {
                break;
            }
        }
        match entry {
            Directive::Open(o) => {
                if let Some((_, existing)) = open_entries.get(&o.account) {
                    if o.date < existing.date {
                        open_entries.insert(o.account.clone(), (index, o.clone()));
                    }
                } else {
                    open_entries.insert(o.account.clone(), (index, o.clone()));
                }
            }
            Directive::Close(c) => {
                open_entries.shift_remove(&c.account);
            }
            _ => {}
        }
    }
    let mut pairs: Vec<(usize, Open)> = open_entries.into_values().collect();
    pairs.sort_by_key(|(i, _)| *i);
    pairs.into_iter().map(|(_, o)| o).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{
        new_metadata, Balance, Close, Directive, Open, Posting, PostingCost, Price, Transaction,
    };
    use crate::core::number::d_parse;
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::collections::BTreeSet;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn d(s: &str) -> Decimal {
        d_parse(s).unwrap()
    }

    fn amt(n: &str, c: &str) -> Amount {
        Amount::new(d(n), c)
    }

    fn meta(line: i32) -> Meta {
        new_metadata("t.beancount", line, None)
    }

    fn open_d(line: i32, date: NaiveDate, account: &str) -> Directive {
        Directive::Open(Open {
            meta: meta(line),
            date,
            account: account.into(),
            currencies: None,
            booking: None,
        })
    }

    fn close_d(line: i32, date: NaiveDate, account: &str) -> Directive {
        Directive::Close(Close {
            meta: meta(line),
            date,
            account: account.into(),
        })
    }

    fn posting(account: &str, units: Option<Amount>, cost: Option<Cost>) -> Posting {
        Posting {
            account: account.into(),
            units,
            units_incomplete: None,
            cost: cost.map(PostingCost::Cost),
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(line: i32, date: NaiveDate, narration: &str, postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: meta(line),
            date,
            flag: Some('*'),
            payee: None,
            narration: narration.into(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings,
        })
    }

    fn balance_d(line: i32, date: NaiveDate, account: &str, n: &str, c: &str) -> Directive {
        Directive::Balance(Balance {
            meta: meta(line),
            date,
            account: account.into(),
            amount: amt(n, c),
            tolerance: None,
            diff_amount: None,
        })
    }

    fn price_d(line: i32, date: NaiveDate, base: &str, n: &str, quote: &str) -> Directive {
        Directive::Price(Price {
            meta: meta(line),
            date,
            currency: base.into(),
            amount: amt(n, quote),
        })
    }

    fn simple_assets_entries() -> Vec<Directive> {
        // open + a few txns moving USD into Assets:US:Chase:Checking.
        vec![
            open_d(1, ymd(2010, 1, 1), "Assets:US:Chase:Checking"),
            open_d(2, ymd(2010, 1, 1), "Income:Salary"),
            open_d(3, ymd(2010, 1, 1), "Equity:Opening"),
            txn(
                4,
                ymd(2010, 6, 1),
                "Earn",
                vec![
                    posting("Assets:US:Chase:Checking", Some(amt("2459.98", "USD")), None),
                    posting("Income:Salary", Some(amt("-2459.98", "USD")), None),
                ],
            ),
            txn(
                5,
                ymd(2011, 2, 1),
                "Earn more",
                vec![
                    posting("Assets:US:Chase:Checking", Some(amt("6000", "USD")), None),
                    posting("Income:Salary", Some(amt("-6000", "USD")), None),
                ],
            ),
        ]
    }

    // ---- transfer_balances ----

    #[test]
    fn transfer_balances_empty_input() {
        let out = transfer_balances(
            &[],
            Some(ymd(2011, 1, 1)),
            &|acc: &str| acc.starts_with("Assets:US:Chase"),
            "Equity:Transfer",
        );
        assert!(out.is_empty());
    }

    #[test]
    fn transfer_balances_middle_assets() {
        let entries = simple_assets_entries();
        let out = transfer_balances(
            &entries,
            Some(ymd(2011, 1, 1)),
            &|acc: &str| acc.starts_with("Assets:US:Chase"),
            "Equity:Transfer",
        );
        // Pre-2011-01-01 portion (3 opens + first txn) is preserved.
        assert_eq!(out.len(), entries.len() + 1);
        // Synthesized transfer entry exists at date 2010-12-31 with the right balance.
        let xfer: Vec<&Transaction> = out
            .iter()
            .filter_map(|e| match e {
                Directive::Transaction(t) if t.flag == Some(FLAG_TRANSFER) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(xfer.len(), 1);
        let t = xfer[0];
        assert_eq!(t.date, ymd(2010, 12, 31));
        assert_eq!(t.postings.len(), 2);
        // -2459.98 + 2459.98 = 0
        let total: Decimal = t.postings.iter().map(|p| p.units.as_ref().unwrap().number).sum();
        assert_eq!(total, d("0"));
        // The asset posting carries the negation of the period balance.
        let asset_post = t
            .postings
            .iter()
            .find(|p| p.account.starts_with("Assets:US:Chase"))
            .unwrap();
        assert_eq!(asset_post.units.as_ref().unwrap().number, d("-2459.98"));
    }

    #[test]
    fn transfer_balances_end_no_date() {
        // date=None => transfer date is the last entry's date.
        let entries = simple_assets_entries();
        let out = transfer_balances(
            &entries,
            None,
            &|acc: &str| acc.starts_with("Assets:US:Chase"),
            "Equity:Transfer",
        );
        let xfer: Vec<&Transaction> = out
            .iter()
            .filter_map(|e| match e {
                Directive::Transaction(t) if t.flag == Some(FLAG_TRANSFER) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(xfer.len(), 1);
        assert_eq!(xfer[0].date, ymd(2011, 2, 1));
        // Balance is the full sum 2459.98 + 6000 = 8459.98.
        let asset_post = xfer[0]
            .postings
            .iter()
            .find(|p| p.account.starts_with("Assets:US:Chase"))
            .unwrap();
        assert_eq!(asset_post.units.as_ref().unwrap().number, d("-8459.98"));
    }

    #[test]
    fn transfer_balances_drops_following_balance_assertions() {
        // A Balance check after the cutoff on a transferred account is removed.
        let entries = vec![
            open_d(1, ymd(2010, 1, 1), "Assets:Cash"),
            open_d(2, ymd(2010, 1, 1), "Income:X"),
            txn(
                3,
                ymd(2010, 6, 1),
                "",
                vec![
                    posting("Assets:Cash", Some(amt("100", "USD")), None),
                    posting("Income:X", Some(amt("-100", "USD")), None),
                ],
            ),
            // Post-cutoff balance check on the transferred account: must be removed.
            balance_d(4, ymd(2011, 6, 1), "Assets:Cash", "100", "USD"),
        ];
        let out = transfer_balances(
            &entries,
            Some(ymd(2011, 1, 1)),
            &|acc: &str| acc == "Assets:Cash",
            "Equity:Transfer",
        );
        // Original 4 - 1 (balance removed) + 1 (transfer) = 4.
        assert_eq!(out.len(), 4);
        let has_balance = out.iter().any(|e| matches!(e, Directive::Balance(_)));
        assert!(!has_balance);
    }

    // ---- balance_by_account ----

    #[test]
    fn balance_by_account_no_end_date() {
        let entries = simple_assets_entries();
        let (balances, index) = balance_by_account(&entries, None);
        assert_eq!(index, entries.len());
        let cash = balances.get("Assets:US:Chase:Checking").unwrap();
        let positions: Vec<&Position> = cash.iter().collect();
        assert_eq!(positions.len(), 1);
        assert_eq!(positions[0].units.number, d("8459.98"));
    }

    #[test]
    fn balance_by_account_middle() {
        let entries = simple_assets_entries();
        let (balances, index) = balance_by_account(&entries, Some(ymd(2011, 1, 1)));
        // Index points at the first entry on/after 2011-01-01 (entry index 4).
        assert_eq!(index, 4);
        let cash = balances.get("Assets:US:Chase:Checking").unwrap();
        let positions: Vec<&Position> = cash.iter().collect();
        assert_eq!(positions.len(), 1);
        assert_eq!(positions[0].units.number, d("2459.98"));
    }

    // ---- truncate ----

    #[test]
    fn truncate_before_keeps_only_opens() {
        let entries = simple_assets_entries();
        let out = truncate(&entries, ymd(2010, 1, 2));
        // 3 opens dated 2010-01-01 are kept.
        assert_eq!(out.len(), 3);
        assert!(out.iter().all(|e| matches!(e, Directive::Open(_))));
    }

    #[test]
    fn truncate_after_keeps_all() {
        let entries = simple_assets_entries();
        let out = truncate(&entries, ymd(2030, 1, 1));
        assert_eq!(out.len(), entries.len());
    }

    #[test]
    fn truncate_middle_normal() {
        let entries = simple_assets_entries();
        // Drop the 2011-02-01 txn.
        let out = truncate(&entries, ymd(2011, 1, 1));
        assert_eq!(out.len(), 4);
    }

    // ---- get_open_entries ----

    #[test]
    fn open_entries_before() {
        let entries = vec![
            open_d(1, ymd(2011, 1, 1), "Assets:A"),
            open_d(2, ymd(2011, 2, 1), "Assets:B"),
        ];
        let out = get_open_entries(&entries, Some(ymd(2010, 12, 1)));
        assert!(out.is_empty());
    }

    #[test]
    fn open_entries_on_open_date_excluded() {
        let entries = vec![
            open_d(1, ymd(2011, 1, 1), "Assets:A"),
            open_d(2, ymd(2011, 2, 1), "Assets:B"),
        ];
        // On the exact date of the open: excluded (`< date` semantics).
        let out = get_open_entries(&entries, Some(ymd(2011, 1, 1)));
        assert!(out.is_empty());
    }

    #[test]
    fn open_entries_after_first_open() {
        let entries = vec![
            open_d(1, ymd(2011, 1, 1), "Assets:A"),
            open_d(2, ymd(2011, 2, 1), "Assets:B"),
        ];
        let out = get_open_entries(&entries, Some(ymd(2011, 1, 2)));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].account, "Assets:A");
    }

    #[test]
    fn open_entries_after_first_close() {
        let entries = vec![
            open_d(1, ymd(2011, 1, 1), "Assets:A"),
            open_d(2, ymd(2011, 2, 1), "Assets:B"),
            close_d(3, ymd(2011, 3, 15), "Assets:A"),
        ];
        let out = get_open_entries(&entries, Some(ymd(2011, 3, 16)));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].account, "Assets:B");
    }

    #[test]
    fn open_entries_close_without_open_is_silent() {
        let entries = vec![close_d(1, ymd(2011, 2, 2), "Assets:Missing")];
        let out = get_open_entries(&entries, Some(ymd(2013, 1, 1)));
        assert!(out.is_empty());
    }

    #[test]
    fn open_entries_duplicate_open_keeps_first() {
        let entries = vec![
            open_d(1, ymd(2011, 1, 1), "Assets:A"),
            open_d(2, ymd(2011, 2, 1), "Assets:A"),
        ];
        let out = get_open_entries(&entries, Some(ymd(2013, 1, 1)));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].date, ymd(2011, 1, 1));
    }

    // ---- create_entries_from_balances ----

    #[test]
    fn create_entries_from_balances_empty_skips() {
        let mut balances: IndexMap<Account, Inventory> = IndexMap::new();
        balances.insert("Assets:Empty".into(), Inventory::new());
        let out = create_entries_from_balances(
            &balances,
            ymd(2014, 1, 1),
            "Equity:Opening",
            true,
            &meta(0),
            '!',
            "narration",
        );
        assert!(out.is_empty());
    }

    #[test]
    fn create_entries_from_balances_simple_forward() {
        let mut balances: IndexMap<Account, Inventory> = IndexMap::new();
        let mut inv = Inventory::new();
        inv.add_amount(amt("1823.23", "USD"), None);
        balances.insert("Assets:US:Bank:Checking".into(), inv);
        let mut inv2 = Inventory::new();
        inv2.add_amount(
            amt("10", "HOOL"),
            Some(Cost {
                number: d("500.00"),
                currency: "USD".into(),
                date: ymd(2014, 1, 1),
                label: None,
            }),
        );
        balances.insert("Assets:US:Investment".into(), inv2);

        let out = create_entries_from_balances(
            &balances,
            ymd(2014, 1, 1),
            "Equity:Opening",
            true,
            &meta(0),
            '!',
            "Narration for {account} at {date}",
        );
        assert_eq!(out.len(), 2);
        // Sorted alphabetically by account: Checking before Investment.
        let t0 = match &out[0] {
            Directive::Transaction(t) => t,
            _ => panic!(),
        };
        assert_eq!(t0.narration, "Narration for Assets:US:Bank:Checking at 2014-01-01");
        assert_eq!(t0.flag, Some('!'));
        assert_eq!(t0.postings.len(), 2);
        assert_eq!(t0.postings[0].account, "Assets:US:Bank:Checking");
        assert_eq!(t0.postings[0].units.as_ref().unwrap().number, d("1823.23"));
        assert_eq!(t0.postings[1].account, "Equity:Opening");
        assert_eq!(t0.postings[1].units.as_ref().unwrap().number, d("-1823.23"));

        let t1 = match &out[1] {
            Directive::Transaction(t) => t,
            _ => panic!(),
        };
        // The HOOL leg keeps its cost; the balancing leg is the cost in USD.
        let hool_leg = t1.postings.iter().find(|p| p.account == "Assets:US:Investment").unwrap();
        assert_eq!(hool_leg.units.as_ref().unwrap().number, d("10"));
        assert!(matches!(hool_leg.cost, Some(PostingCost::Cost(_))));
        let cash_leg = t1.postings.iter().find(|p| p.account == "Equity:Opening").unwrap();
        assert_eq!(cash_leg.units.as_ref().unwrap().number, d("-5000.00"));
        assert_eq!(cash_leg.units.as_ref().unwrap().currency, "USD");
    }

    #[test]
    fn create_entries_from_balances_reverse_negates() {
        let mut balances: IndexMap<Account, Inventory> = IndexMap::new();
        let mut inv = Inventory::new();
        inv.add_amount(amt("1823.23", "USD"), None);
        balances.insert("Assets:US:Bank:Checking".into(), inv);

        let out = create_entries_from_balances(
            &balances,
            ymd(2014, 1, 1),
            "Equity:Opening",
            false,
            &meta(0),
            '*',
            "N {account} {date}",
        );
        assert_eq!(out.len(), 1);
        let t = match &out[0] {
            Directive::Transaction(t) => t,
            _ => panic!(),
        };
        assert_eq!(t.flag, Some('*'));
        let asset = t.postings.iter().find(|p| p.account == "Assets:US:Bank:Checking").unwrap();
        assert_eq!(asset.units.as_ref().unwrap().number, d("-1823.23"));
        let cash = t.postings.iter().find(|p| p.account == "Equity:Opening").unwrap();
        assert_eq!(cash.units.as_ref().unwrap().number, d("1823.23"));
    }

    // ---- summarize ----

    #[test]
    fn summarize_keeps_open_and_preserves_after_entries() {
        let entries = simple_assets_entries();
        let (out, index) = summarize(&entries, ymd(2011, 1, 1), "Equity:Opening-Balances");
        // The post-cutoff entry (the 2011-02-01 txn) is preserved.
        assert!(
            out.iter().any(|e| matches!(e, Directive::Transaction(t) if t.date == ymd(2011, 2, 1)))
        );
        // Summarizing entries are all dated before the cutoff.
        for entry in &out[..index] {
            if let Directive::Transaction(t) = entry {
                assert!(t.flag == Some(FLAG_SUMMARIZE));
                assert!(t.date < ymd(2011, 1, 1));
            }
        }
        // After-index transactions are not summaries and dated on/after the cutoff.
        for entry in &out[index..] {
            if let Directive::Transaction(t) = entry {
                assert!(t.flag != Some(FLAG_SUMMARIZE));
                assert!(t.date >= ymd(2011, 1, 1));
            }
        }
    }

    #[test]
    fn summarize_preserves_last_price_entries_before_date() {
        let entries = vec![
            open_d(1, ymd(2016, 2, 1), "Assets:Invest:HOOL"),
            open_d(2, ymd(2016, 2, 1), "Assets:Invest:Cash"),
            price_d(3, ymd(2016, 1, 15), "HOOL", "123.45", "USD"),
            txn(
                4,
                ymd(2016, 2, 16),
                "",
                vec![
                    posting(
                        "Assets:Invest:HOOL",
                        Some(amt("10", "HOOL")),
                        Some(Cost {
                            number: d("143.45"),
                            currency: "USD".into(),
                            date: ymd(2016, 2, 16),
                            label: None,
                        }),
                    ),
                    posting("Assets:Invest:Cash", Some(amt("-1434.50", "USD")), None),
                ],
            ),
            txn(
                5,
                ymd(2016, 4, 1),
                "",
                vec![
                    posting(
                        "Assets:Invest:HOOL",
                        Some(amt("2", "HOOL")),
                        Some(Cost {
                            number: d("156.32"),
                            currency: "USD".into(),
                            date: ymd(2016, 4, 1),
                            label: None,
                        }),
                    ),
                    posting("Assets:Invest:Cash", Some(amt("-312.64", "USD")), None),
                ],
            ),
        ];
        let (out, _index) = summarize(&entries, ymd(2016, 3, 1), "Equity:Opening-Balances");
        // The Price entry from 2016-01-15 is preserved in the output.
        assert!(out.iter().any(|e| matches!(e, Directive::Price(p) if p.date == ymd(2016, 1, 15))));
        // Output is sorted by entry sort key.
        let dates: Vec<NaiveDate> = out.iter().map(|e| e.date()).collect();
        let mut sorted = dates.clone();
        sorted.sort();
        assert_eq!(dates, sorted);
    }

    // ---- conversions ----

    #[test]
    fn conversions_no_imbalance_returns_unchanged() {
        let entries = vec![
            open_d(1, ymd(2012, 1, 1), "Assets:Cash"),
            open_d(2, ymd(2012, 1, 1), "Income:Job"),
            txn(
                3,
                ymd(2012, 3, 1),
                "",
                vec![
                    posting("Assets:Cash", Some(amt("1000", "USD")), None),
                    posting("Income:Job", Some(amt("-1000", "USD")), None),
                ],
            ),
        ];
        let out = conversions(&entries, "Equity:Conversions", "NOTHING", Some(ymd(2012, 4, 1)));
        assert_eq!(out.len(), entries.len());
    }

    #[test]
    fn conversions_inserts_zero_priced_transaction_when_needed() {
        // Cross-currency conversion creates a real imbalance at cost.
        let entries = vec![
            open_d(1, ymd(2012, 1, 1), "Assets:US"),
            open_d(2, ymd(2012, 1, 1), "Assets:CA"),
            txn(
                3,
                ymd(2012, 3, 2),
                "Cross",
                vec![
                    posting("Assets:US", Some(amt("-800.00", "USD")), None),
                    Posting {
                        account: "Assets:CA".into(),
                        units: Some(amt("800.00", "CAD")),
                        units_incomplete: None,
                        cost: None,
                        price: Some(amt("1", "USD")),
                        price_incomplete: None,
                        flag: None,
                        meta: None,
                    },
                ],
            ),
        ];
        let out = conversions(&entries, "Equity:Conversions", "NOTHING", Some(ymd(2012, 3, 3)));
        // One new transaction inserted with FLAG_CONVERSIONS.
        let convs: Vec<&Transaction> = out
            .iter()
            .filter_map(|e| match e {
                Directive::Transaction(t) if t.flag == Some(FLAG_CONVERSIONS) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(convs.len(), 1);
        let c = convs[0];
        // The conversion entry is dated day-before the cutoff.
        assert_eq!(c.date, ymd(2012, 3, 2));
        // Each posting carries price 0 NOTHING.
        for p in &c.postings {
            let price = p.price.as_ref().unwrap();
            assert_eq!(price.number, d("0"));
            assert_eq!(price.currency, "NOTHING");
        }
    }

    // ---- clear / open / close / clamp / cap ----

    fn clamp_ledger() -> Vec<Directive> {
        // A simple year-spanning ledger.
        vec![
            open_d(1, ymd(2012, 1, 1), "Income:Salary"),
            open_d(2, ymd(2012, 1, 1), "Expenses:Taxes"),
            open_d(3, ymd(2012, 1, 1), "Assets:US:Checking"),
            txn(
                4,
                ymd(2012, 3, 1),
                "before",
                vec![
                    posting("Income:Salary", Some(amt("10000", "USD")), None),
                    posting("Expenses:Taxes", Some(amt("3600", "USD")), None),
                    posting("Assets:US:Checking", Some(amt("-13600", "USD")), None),
                ],
            ),
            txn(
                5,
                ymd(2012, 8, 1),
                "during",
                vec![
                    posting("Income:Salary", Some(amt("11000", "USD")), None),
                    posting("Expenses:Taxes", Some(amt("3200", "USD")), None),
                    posting("Assets:US:Checking", Some(amt("-14200", "USD")), None),
                ],
            ),
            txn(
                6,
                ymd(2012, 11, 1),
                "after",
                vec![
                    posting("Income:Salary", Some(amt("10000", "USD")), None),
                    posting("Expenses:Taxes", Some(amt("3600", "USD")), None),
                    posting("Assets:US:Checking", Some(amt("-13600", "USD")), None),
                ],
            ),
        ]
    }

    #[test]
    fn clear_transfers_income_expenses() {
        let entries = clamp_ledger();
        let types = AccountTypes::default();
        let (out, index) = clear(&entries, ymd(2012, 6, 1), &types, "Equity:Earnings:Previous");
        // Index marks where the original entries end.
        assert_eq!(index, entries.len());
        // The transfer entries (T flag) only touch Income/Expenses + the earnings account.
        let xfers: Vec<&Transaction> = out
            .iter()
            .filter_map(|e| match e {
                Directive::Transaction(t) if t.flag == Some(FLAG_TRANSFER) => Some(t),
                _ => None,
            })
            .collect();
        assert!(!xfers.is_empty());
        for t in &xfers {
            for p in &t.postings {
                assert!(
                    p.account.starts_with("Income:")
                        || p.account.starts_with("Expenses:")
                        || p.account == "Equity:Earnings:Previous"
                );
            }
        }
    }

    #[test]
    fn open_summarizes_and_indexes() {
        let entries = clamp_ledger();
        let types = AccountTypes::default();
        let (out, index) = open(
            &entries,
            ymd(2012, 6, 1),
            &types,
            "NOTHING",
            "Equity:Earnings:Previous",
            "Equity:Opening-Balances",
            "Equity:Conversions:Previous",
        );
        // The first `index` entries are dated strictly before the cutoff.
        for e in &out[..index] {
            assert!(e.date() < ymd(2012, 6, 1));
        }
        // After `index`: at least one transaction dated on/after the cutoff.
        assert!(out[index..]
            .iter()
            .any(|e| matches!(e, Directive::Transaction(t) if t.date >= ymd(2012, 6, 1))));
    }

    #[test]
    fn close_truncates_and_inserts_conversion_at_end() {
        let entries = clamp_ledger();
        let (out, index) = close(
            &entries,
            Some(ymd(2012, 9, 1)),
            "NOTHING",
            "Equity:Conversions:Current",
        );
        // After truncation no entry is on/after the cutoff except the conversion (which is dated cutoff-1).
        for e in &out[..index] {
            assert!(e.date() < ymd(2012, 9, 1));
        }
        // The 2012-11-01 entry is gone.
        assert!(
            !out.iter().any(|e| matches!(e, Directive::Transaction(t) if t.date == ymd(2012, 11, 1)))
        );
    }

    #[test]
    fn clamp_round_trip_indexes_correctly() {
        let entries = clamp_ledger();
        let types = AccountTypes::default();
        let (out, index) = clamp(
            &entries,
            ymd(2012, 6, 1),
            ymd(2012, 9, 1),
            &types,
            "NOTHING",
            "Equity:Earnings:Previous",
            "Equity:Opening-Balances",
            "Equity:Conversions:Current",
        );
        // The 2012-11-01 entry is gone.
        assert!(
            !out.iter().any(|e| matches!(e, Directive::Transaction(t) if t.date == ymd(2012, 11, 1)))
        );
        // The period [2012-06-01, 2012-09-01) has the 2012-08-01 txn.
        assert!(out[index..]
            .iter()
            .any(|e| matches!(e, Directive::Transaction(t) if t.date == ymd(2012, 8, 1))));
    }

    #[test]
    fn cap_transfers_at_end_and_adds_conversions() {
        let entries = clamp_ledger();
        let types = AccountTypes::default();
        let out = cap(
            &entries,
            &types,
            "NOTHING",
            "Equity:Earnings:Current",
            "Equity:Conversions:Current",
        );
        // The output has at least one FLAG_TRANSFER entry whose accounts are income statement accounts
        // or the earnings transfer account.
        let xfers: Vec<&Transaction> = out
            .iter()
            .filter_map(|e| match e {
                Directive::Transaction(t) if t.flag == Some(FLAG_TRANSFER) => Some(t),
                _ => None,
            })
            .collect();
        assert!(!xfers.is_empty());
    }

    #[test]
    fn opt_wrappers_smoke() {
        let entries = clamp_ledger();
        let options_map = OptionsMap::default();
        let (out_open, _) = open_opt(&entries, ymd(2012, 6, 1), &options_map);
        assert!(!out_open.is_empty());
        let (out_close, _) = close_opt(&entries, Some(ymd(2012, 9, 1)), &options_map);
        assert!(!out_close.is_empty());
        let (out_clear, _) = clear_opt(&entries, ymd(2012, 6, 1), &options_map);
        assert!(!out_clear.is_empty());
        let (out_clamp, _) = clamp_opt(&entries, ymd(2012, 6, 1), ymd(2012, 9, 1), &options_map);
        assert!(!out_clamp.is_empty());
        let out_cap = cap_opt(&entries, &options_map);
        assert!(!out_cap.is_empty());
    }
}
