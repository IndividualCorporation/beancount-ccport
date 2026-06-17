//! Port of `beancount/ops/pad.py` — pad-directive transaction synthesis.

use std::collections::{BTreeMap, HashMap};

use crate::core::amount::Amount;
use crate::core::data::{
    entry_sortkey, Directive, Meta, Pad, Posting, Transaction,
};
use crate::core::flags::FLAG_PADDING;
use crate::core::inventory::Inventory;
use crate::core::realization::{postings_by_account, RealEntry};
use crate::ops::balance::get_balance_tolerance;
use crate::parser::options::OptionsMap;

/// Represents an error encountered during padding. Port of `pad.PadError`.
#[derive(Debug, Clone, PartialEq)]
pub struct PadError {
    pub source: Meta,
    pub message: String,
    pub entry: Directive,
}

/// Insert transaction entries to fulfill a subsequent balance check. Port of
/// `pad.pad`.
pub fn pad(
    entries: Vec<Directive>,
    options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<PadError>) {
    let mut pad_errors: Vec<PadError> = Vec::new();

    // Find all the pad entries (recording their original index for identity)
    // and group them by account.
    let mut pad_dict: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, entry) in entries.iter().enumerate() {
        if let Directive::Pad(pad) = entry {
            pad_dict.entry(pad.account.clone()).or_default().push(idx);
        }
    }

    // Partially realize the postings so we can iterate them by account.
    let by_account = postings_by_account(&entries);

    // A map of pad-index -> list of entries to be inserted after it.
    let mut new_entries: HashMap<usize, Vec<Directive>> = HashMap::new();
    for indices in pad_dict.values() {
        for idx in indices {
            new_entries.insert(*idx, Vec::new());
        }
    }

    // Process each account that has a padding group, sorted by account name.
    for account_ in pad_dict.keys() {
        // Last encountered / currently active pad — stored as (entry_index).
        let mut active_pad: Option<usize> = None;

        // Gather all postings for the account and its children.
        let is_child = crate::core::account::parent_matcher(account_);
        let mut postings: Vec<&RealEntry> = Vec::new();
        for (item_account, item_postings) in &by_account {
            if item_account == account_ || is_child(item_account) {
                for p in item_postings {
                    postings.push(p);
                }
            }
        }
        postings.sort_by_key(|p| item_sortkey(p, &entries));

        // A set of currencies already padded so far in this account.
        let mut padded_lots: std::collections::HashSet<String> =
            std::collections::HashSet::new();

        let mut pad_balance = Inventory::new();
        for item in postings {
            match item {
                RealEntry::TxnPosting { posting, .. } => {
                    add_posting(&mut pad_balance, posting);
                }
                RealEntry::Pad(p) => {
                    if &p.account == account_ {
                        active_pad = pad_index(&entries, p);
                        padded_lots.clear();
                    }
                }
                RealEntry::Balance(bal) => {
                    let check_amount = &bal.amount;
                    let balance_amount =
                        pad_balance.get_currency_units(&check_amount.currency);
                    let diff_number = balance_amount.number - check_amount.number;
                    let tolerance = get_balance_tolerance(bal, options_map);

                    if diff_number.abs() > tolerance {
                        // The check fails; we need to pad.
                        if let Some(pad_idx) = active_pad {
                            if !padded_lots.contains(&check_amount.currency) {
                                let active_pad_entry = match &entries[pad_idx] {
                                    Directive::Pad(p) => p,
                                    _ => unreachable!(),
                                };

                                // It's an error to pad positions held at cost.
                                let has_cost = pad_balance.iter().any(|pos| {
                                    pos.units.currency == check_amount.currency
                                        && pos.cost.is_some()
                                });
                                if has_cost {
                                    pad_errors.push(PadError {
                                        source: bal.meta.clone(),
                                        message: format!(
                                            "Attempt to pad an entry with cost for balance: {}",
                                            inventory_str(&pad_balance)
                                        ),
                                        entry: Directive::Pad(active_pad_entry.clone()),
                                    });
                                }

                                // Our padding lot is without cost.
                                let diff_amount = Amount::new(
                                    check_amount.number - balance_amount.number,
                                    &check_amount.currency,
                                );
                                let neg_diff_amount = Amount::new(
                                    -diff_amount.number,
                                    &diff_amount.currency,
                                );

                                let narration = format!(
                                    "(Padding inserted for Balance of {} for difference {})",
                                    check_amount,
                                    position_str(&diff_amount),
                                );
                                let new_txn = Transaction {
                                    meta: active_pad_entry.meta.clone(),
                                    date: active_pad_entry.date,
                                    flag: Some(FLAG_PADDING),
                                    payee: None,
                                    narration,
                                    tags: std::collections::BTreeSet::new(),
                                    links: std::collections::BTreeSet::new(),
                                    postings: vec![
                                        Posting {
                                            account: active_pad_entry.account.clone(),
                                            units: Some(diff_amount.clone()),
                                            units_incomplete: None,
                                            cost: None,
                                            price: None,
                                            price_incomplete: None,
                                            flag: None,
                                            meta: Some(bal.meta.clone()),
                                        },
                                        Posting {
                                            account: active_pad_entry
                                                .source_account
                                                .clone(),
                                            units: Some(neg_diff_amount),
                                            units_incomplete: None,
                                            cost: None,
                                            price: None,
                                            price_incomplete: None,
                                            flag: None,
                                            meta: Some(bal.meta.clone()),
                                        },
                                    ],
                                };

                                new_entries
                                    .get_mut(&pad_idx)
                                    .unwrap()
                                    .push(Directive::Transaction(new_txn));

                                // Fixup the running balance.
                                pad_balance.add_amount(diff_amount, None);
                            }
                        }
                    }

                    // Mark this lot as padded.
                    padded_lots.insert(check_amount.currency.clone());
                }
                _ => {}
            }
        }
    }

    // Insert the newly created entries right after the pad entries that
    // created them.
    let mut padded_entries: Vec<Directive> = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.iter().enumerate() {
        padded_entries.push(entry.clone());
        if let Directive::Pad(pad) = entry {
            let inserted = new_entries.get(&idx).cloned().unwrap_or_default();
            if inserted.is_empty() {
                pad_errors.push(PadError {
                    source: pad.meta.clone(),
                    message: "Unused Pad entry".to_string(),
                    entry: entry.clone(),
                });
            } else {
                padded_entries.extend(inserted);
            }
        }
    }

    (padded_entries, pad_errors)
}

/// Sortkey for a realized item, mirroring `data.posting_sortkey` over the
/// underlying directive.
fn item_sortkey(item: &RealEntry, entries: &[Directive]) -> (chrono::NaiveDate, i32, i32) {
    match item {
        RealEntry::TxnPosting { txn_index, .. } => entry_sortkey(&entries[*txn_index]),
        RealEntry::Pad(p) => entry_sortkey(&Directive::Pad(p.clone())),
        RealEntry::Balance(b) => entry_sortkey(&Directive::Balance(b.clone())),
        RealEntry::Open(o) => entry_sortkey(&Directive::Open(o.clone())),
        RealEntry::Close(c) => entry_sortkey(&Directive::Close(c.clone())),
        RealEntry::Note(n) => entry_sortkey(&Directive::Note(n.clone())),
        RealEntry::Document(d) => entry_sortkey(&Directive::Document(d.clone())),
        RealEntry::Custom(c) => entry_sortkey(&Directive::Custom(c.clone())),
    }
}

/// Find the index of a `Pad` directive in the entries list by value-equality.
/// Used to identify which `Pad` a cloned `RealEntry::Pad` came from. We rely
/// on `Pad` carrying its `meta` (with `lineno`) — within a single ledger this
/// is unique per directive.
fn pad_index(entries: &[Directive], target: &Pad) -> Option<usize> {
    entries.iter().position(|e| match e {
        Directive::Pad(p) => p == target,
        _ => false,
    })
}

fn add_posting(inv: &mut Inventory, posting: &Posting) {
    if let Some(units) = &posting.units {
        let cost = match &posting.cost {
            Some(crate::core::data::PostingCost::Cost(c)) => Some(c.clone()),
            _ => None,
        };
        inv.add_amount(units.clone(), cost);
    }
}

/// Render an inventory the way upstream's `str(Inventory)` does, for error
/// messages: positions joined by ", ", sorted.
fn inventory_str(inv: &Inventory) -> String {
    let mut positions: Vec<_> = inv.iter().cloned().collect();
    positions.sort_by_key(|p| p.sortkey());
    positions
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Render an amount as a cost-free position string (no cost braces).
fn position_str(amount: &Amount) -> String {
    amount.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{new_metadata, Balance, Open, PostingCost};
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::collections::BTreeSet;
    use std::str::FromStr;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn open(line: i32, account: &str) -> Directive {
        Directive::Open(Open {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, 1),
            account: account.into(),
            currencies: None,
            booking: None,
        })
    }

    fn pad_dir(line: i32, account: &str, source: &str) -> Directive {
        Directive::Pad(Pad {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, 2),
            account: account.into(),
            source_account: source.into(),
        })
    }

    fn balance(line: i32, day: u32, account: &str, number: &str, currency: &str) -> Directive {
        Directive::Balance(Balance {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, day),
            account: account.into(),
            amount: Amount::new(d(number), currency),
            tolerance: None,
            diff_amount: None,
        })
    }

    fn txn_at_cost(line: i32, day: u32, account: &str, number: &str, currency: &str) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2020, 1, day),
            flag: Some('*'),
            payee: None,
            narration: String::new(),
            tags: BTreeSet::new(),
            links: BTreeSet::new(),
            postings: vec![Posting {
                account: account.into(),
                units: Some(Amount::new(d(number), currency)),
                units_incomplete: None,
                cost: Some(PostingCost::Cost(Cost {
                    number: d("1"),
                    currency: "USD".into(),
                    date: ymd(2020, 1, 1),
                    label: None,
                })),
                price: None,
                price_incomplete: None,
                flag: None,
                meta: None,
            }],
        })
    }

    #[test]
    fn test_pad_inserts_transaction_for_balance_difference() {
        let entries = vec![
            open(1, "Assets:Cash"),
            open(2, "Equity:Opening"),
            pad_dir(3, "Assets:Cash", "Equity:Opening"),
            balance(4, 3, "Assets:Cash", "100", "USD"),
        ];
        let (out, errors) = pad(entries, &OptionsMap::default());
        assert!(errors.is_empty());
        // A synthesized FLAG_PADDING transaction is inserted right after the pad.
        let padding_txns: Vec<_> = out
            .iter()
            .filter_map(|e| match e {
                Directive::Transaction(t) if t.flag == Some(FLAG_PADDING) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(padding_txns.len(), 1);
        let t = padding_txns[0];
        assert_eq!(t.postings.len(), 2);
        assert_eq!(t.postings[0].account, "Assets:Cash");
        assert_eq!(t.postings[0].units.as_ref().unwrap().number, d("100"));
        assert_eq!(t.postings[1].account, "Equity:Opening");
        assert_eq!(t.postings[1].units.as_ref().unwrap().number, d("-100"));
        // The padding txn comes immediately after the pad directive.
        let pad_pos = out.iter().position(|e| matches!(e, Directive::Pad(_))).unwrap();
        assert!(matches!(out[pad_pos + 1], Directive::Transaction(_)));
    }

    #[test]
    fn test_pad_unused_generates_error() {
        let entries = vec![
            open(1, "Assets:Cash"),
            open(2, "Equity:Opening"),
            pad_dir(3, "Assets:Cash", "Equity:Opening"),
            // Balance already correct (zero) -> pad never fires.
            balance(4, 3, "Assets:Cash", "0", "USD"),
        ];
        let (_out, errors) = pad(entries, &OptionsMap::default());
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "Unused Pad entry");
    }

    #[test]
    fn test_pad_at_cost_generates_error() {
        let entries = vec![
            open(1, "Assets:Cash"),
            open(2, "Equity:Opening"),
            pad_dir(3, "Assets:Cash", "Equity:Opening"),
            txn_at_cost(4, 2, "Assets:Cash", "5", "HOOL"),
            balance(5, 3, "Assets:Cash", "10", "HOOL"),
        ];
        let (_out, errors) = pad(entries, &OptionsMap::default());
        assert!(errors.iter().any(|e| e.message.contains("cost")));
    }

    #[test]
    fn test_pad_does_not_cross_already_padded_lots() {
        // Two balances for the same currency after a single pad: the second
        // should NOT trigger a new padding transaction because the lot was
        // already padded.
        let entries = vec![
            open(1, "Assets:Cash"),
            open(2, "Equity:Opening"),
            pad_dir(3, "Assets:Cash", "Equity:Opening"),
            balance(4, 3, "Assets:Cash", "100", "USD"),
            balance(5, 4, "Assets:Cash", "150", "USD"),
        ];
        let (out, errors) = pad(entries, &OptionsMap::default());
        // The second balance fails (still 100, expected 150) -> one BalanceError
        // would come from ops::balance, but pad itself just produces one
        // padding txn and no pad errors.
        assert!(errors.is_empty());
        let padding_txns = out
            .iter()
            .filter(|e| matches!(e, Directive::Transaction(t) if t.flag == Some(FLAG_PADDING)))
            .count();
        assert_eq!(padding_txns, 1);
    }
}
