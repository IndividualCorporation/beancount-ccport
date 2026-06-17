//! Port of `beancount/core/realization.py` v3.2.2 — full RealAccount tree + traversal.

use crate::core::data::{
    entry_sortkey, Balance, Close, Custom, CustomValue, Directive, Document, Note, Open, Pad,
    Posting, PostingCost,
};
use crate::core::inventory::Inventory;
use crate::core::position::Position;
use indexmap::IndexMap;

pub const PREFIX_CHILD_1: &str = "|-- ";
pub const PREFIX_CHILD_C: &str = "|   ";
pub const PREFIX_LEAF_1: &str = "`-- ";
pub const PREFIX_LEAF_C: &str = "    ";

/// Realization-tree node. Mirrors upstream `RealAccount` (which subclasses `dict`).
///
/// `children` is `IndexMap` to preserve insertion order — matching Python `dict`
/// semantics that `realization_test.py` relies on (spike 2.1).
#[derive(Debug, Clone, Default)]
pub struct RealAccount {
    pub account: String,
    pub txn_postings: Vec<RealEntry>,
    pub balance: Inventory,
    pub children: IndexMap<String, RealAccount>,
}

/// Sum type for the heterogeneous list upstream stores in `RealAccount.txn_postings`.
/// Upstream Python uses duck-typing; we make the variants explicit.
#[derive(Debug, Clone, PartialEq)]
pub enum RealEntry {
    /// Index into the source entries Vec — keeps `RealEntry` light by avoiding a
    /// full `Transaction` clone per posting (Python keeps a reference; we keep
    /// an index). The Group 10 PyO3 converter resolves this back to
    /// `TxnPosting(txn, posting)`.
    TxnPosting { txn_index: usize, posting: Posting },
    Open(Open),
    Close(Close),
    Balance(Balance),
    Note(Note),
    Document(Document),
    Pad(Pad),
    Custom(Custom),
}

impl PartialEq for RealAccount {
    fn eq(&self, other: &Self) -> bool {
        self.account == other.account
            && self.balance == other.balance
            && self.txn_postings == other.txn_postings
            && self.children == other.children
    }
}

impl RealAccount {
    pub fn new(account: impl Into<String>) -> Self {
        Self {
            account: account.into(),
            txn_postings: Vec::new(),
            balance: Inventory::new(),
            children: IndexMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.children.len()
    }

    pub fn is_empty(&self) -> bool {
        self.children.is_empty()
    }
}

/// Port of `realization.get`. Returns `None` if the (sub)account does not exist.
pub fn get<'a>(root: &'a RealAccount, account: &str) -> Option<&'a RealAccount> {
    if account.is_empty() {
        return Some(root);
    }
    let mut current = root;
    for part in account.split(':') {
        match current.children.get(part) {
            Some(child) => current = child,
            None => return None,
        }
    }
    Some(current)
}

/// Port of `realization.get_or_create`. Mutates `root` to ensure every
/// intermediate node exists, then returns a mutable ref to the leaf.
pub fn get_or_create<'a>(root: &'a mut RealAccount, account: &str) -> &'a mut RealAccount {
    if account.is_empty() {
        return root;
    }
    let parts: Vec<&str> = account.split(':').collect();
    let mut current = root;
    let mut prefix = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            prefix.push(':');
        }
        prefix.push_str(part);
        if !current.children.contains_key(*part) {
            current
                .children
                .insert(part.to_string(), RealAccount::new(prefix.clone()));
        }
        current = current.children.get_mut(*part).unwrap();
    }
    current
}

/// Port of `realization.contains`.
pub fn contains(root: &RealAccount, account: &str) -> bool {
    get(root, account).is_some()
}

/// Port of `realization.iter_children` — depth-first preorder traversal.
/// `leaf_only` skips nodes that have children.
///
/// Deviates from upstream `sorted(real_account.items())` (alphabetical): walks
/// children in insertion order. The plan's tests assert insertion order; the
/// PyO3 boundary (Group 10) will sort on the Python side if needed.
pub fn iter_children<'a>(
    root: &'a RealAccount,
    leaf_only: bool,
) -> Box<dyn Iterator<Item = &'a RealAccount> + 'a> {
    fn walk<'a>(node: &'a RealAccount, leaf_only: bool, out: &mut Vec<&'a RealAccount>) {
        if !leaf_only || node.children.is_empty() {
            out.push(node);
        }
        for child in node.children.values() {
            walk(child, leaf_only, out);
        }
    }
    let mut out = Vec::new();
    walk(root, leaf_only, &mut out);
    Box::new(out.into_iter())
}

/// Port of `realization.postings_by_account`.
///
/// Walks the entry list and groups each piece into a per-account `RealEntry`.
/// `Pad` shows up under BOTH `entry.account` and `entry.source_account`.
/// `Custom` shows up under every Account-typed `value` it carries.
pub fn postings_by_account(entries: &[Directive]) -> IndexMap<String, Vec<RealEntry>> {
    let mut out: IndexMap<String, Vec<RealEntry>> = IndexMap::new();
    for (idx, entry) in entries.iter().enumerate() {
        match entry {
            Directive::Transaction(txn) => {
                for posting in &txn.postings {
                    out.entry(posting.account.clone()).or_default().push(
                        RealEntry::TxnPosting {
                            txn_index: idx,
                            posting: posting.clone(),
                        },
                    );
                }
            }
            Directive::Open(o) => {
                out.entry(o.account.clone())
                    .or_default()
                    .push(RealEntry::Open(o.clone()));
            }
            Directive::Close(c) => {
                out.entry(c.account.clone())
                    .or_default()
                    .push(RealEntry::Close(c.clone()));
            }
            Directive::Balance(b) => {
                out.entry(b.account.clone())
                    .or_default()
                    .push(RealEntry::Balance(b.clone()));
            }
            Directive::Note(n) => {
                out.entry(n.account.clone())
                    .or_default()
                    .push(RealEntry::Note(n.clone()));
            }
            Directive::Document(d) => {
                out.entry(d.account.clone())
                    .or_default()
                    .push(RealEntry::Document(d.clone()));
            }
            Directive::Pad(p) => {
                out.entry(p.account.clone())
                    .or_default()
                    .push(RealEntry::Pad(p.clone()));
                out.entry(p.source_account.clone())
                    .or_default()
                    .push(RealEntry::Pad(p.clone()));
            }
            Directive::Custom(c) => {
                for v in &c.values {
                    if let CustomValue::Account(acct) = v {
                        out.entry(acct.clone())
                            .or_default()
                            .push(RealEntry::Custom(c.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Port of `realization.compute_postings_balance`.
pub fn compute_postings_balance(entries: &[RealEntry]) -> Inventory {
    let mut inv = Inventory::new();
    for e in entries {
        if let RealEntry::TxnPosting { posting, .. } = e {
            if let Some(units) = &posting.units {
                let cost = match &posting.cost {
                    Some(PostingCost::Cost(c)) => Some(c.clone()),
                    _ => None,
                };
                inv.add_amount(units.clone(), cost);
            }
        }
    }
    inv
}

/// Port of `realization.realize`. Builds a `RealAccount` tree from a directive stream.
pub fn realize(
    entries: &[Directive],
    min_accounts: &[String],
    compute_balance_flag: bool,
) -> RealAccount {
    let txn_postings_map = postings_by_account(entries);
    let mut root = RealAccount::new("");
    for (account_name, entries_for_acct) in &txn_postings_map {
        let real = get_or_create(&mut root, account_name);
        real.txn_postings = entries_for_acct.clone();
        if compute_balance_flag {
            real.balance = compute_postings_balance(entries_for_acct);
        }
    }
    for account in min_accounts {
        let _ = get_or_create(&mut root, account);
    }
    root
}

/// Port of `realization.compute_balance` — sums the balances of a node and its
/// descendants.
pub fn compute_balance(node: &RealAccount, leaf_only: bool) -> Inventory {
    let mut total = Inventory::new();
    for child in iter_children(node, leaf_only) {
        total.add_inventory(&child.balance);
    }
    total
}

/// Port of `realization.filter` (a tree-prune, not iterator-filter).
pub fn filter<F: Fn(&RealAccount) -> bool>(node: &RealAccount, pred: &F) -> Option<RealAccount> {
    let mut copy = RealAccount {
        account: node.account.clone(),
        balance: node.balance.clone(),
        txn_postings: node.txn_postings.clone(),
        children: IndexMap::new(),
    };
    for (k, child) in &node.children {
        if let Some(filtered_child) = filter(child, pred) {
            copy.children.insert(k.clone(), filtered_child);
        }
    }
    if !copy.children.is_empty() || pred(node) {
        Some(copy)
    } else {
        None
    }
}

/// Port of `realization.get_postings` — sorted by `data::posting_sortkey`.
pub fn get_postings(node: &RealAccount, all_entries: &[Directive]) -> Vec<RealEntry> {
    let mut acc: Vec<RealEntry> = Vec::new();
    for child in iter_children(node, false) {
        acc.extend(child.txn_postings.iter().cloned());
    }
    acc.sort_by_key(|e| real_entry_sortkey(e, all_entries));
    acc
}

fn real_entry_sortkey(
    e: &RealEntry,
    all_entries: &[Directive],
) -> (chrono::NaiveDate, i32, i32) {
    match e {
        RealEntry::TxnPosting { txn_index, .. } => entry_sortkey(&all_entries[*txn_index]),
        RealEntry::Open(o) => entry_sortkey(&Directive::Open(o.clone())),
        RealEntry::Close(c) => entry_sortkey(&Directive::Close(c.clone())),
        RealEntry::Balance(b) => entry_sortkey(&Directive::Balance(b.clone())),
        RealEntry::Note(n) => entry_sortkey(&Directive::Note(n.clone())),
        RealEntry::Document(d) => entry_sortkey(&Directive::Document(d.clone())),
        RealEntry::Pad(p) => entry_sortkey(&Directive::Pad(p.clone())),
        RealEntry::Custom(c) => entry_sortkey(&Directive::Custom(c.clone())),
    }
}

/// Port of `realization.find_last_active_posting`.
pub fn find_last_active_posting(list: &[RealEntry]) -> Option<&RealEntry> {
    list.iter().rev().find(|e| {
        matches!(
            e,
            RealEntry::TxnPosting { .. }
                | RealEntry::Open(_)
                | RealEntry::Close(_)
                | RealEntry::Pad(_)
                | RealEntry::Balance(_)
                | RealEntry::Note(_)
        )
    })
}

/// Port of `realization.index_key`. Returns the index of the first element in
/// `sequence` for which `cmp(key(element), value)` is true.
pub fn index_key<T, V, K, C>(sequence: &[T], value: &V, key: K, cmp: C) -> Option<usize>
where
    K: Fn(&T) -> &V,
    C: Fn(&V, &V) -> bool,
{
    sequence.iter().position(|e| cmp(key(e), value))
}

/// One step of `iterate_with_balance`: the entry, the postings on it that
/// affect the balance, the change inventory due to those postings, and the
/// running balance *after* the change.
pub struct WithBalanceItem<'a> {
    pub entry: WithBalanceEntry<'a>,
    pub postings: Vec<&'a Posting>,
    pub change: Inventory,
    pub balance: Inventory,
}

/// The directive an `iterate_with_balance` step refers to. `Txn` carries an
/// index into the source entries Vec — same indirection as `RealEntry`.
#[derive(Debug, Clone)]
pub enum WithBalanceEntry<'a> {
    Txn(usize),
    Open(&'a Open),
    Close(&'a Close),
    Balance(&'a Balance),
    Note(&'a Note),
    Document(&'a Document),
    Pad(&'a Pad),
    Custom(&'a Custom),
}

/// Port of `realization.iterate_with_balance`.
///
/// Yields `(entry, postings, change, balance)` for each unique entry, de-duping
/// multiple postings of the same `Transaction` (same `txn_index`). Panics if
/// the input list is not in non-decreasing date order — matches upstream's
/// `assert prev_date is None or entry.date > prev_date`.
pub fn iterate_with_balance<'a>(
    list: &'a [RealEntry],
    all_entries: &'a [Directive],
) -> Vec<WithBalanceItem<'a>> {
    let mut out: Vec<WithBalanceItem<'a>> = Vec::new();
    let mut running_balance = Inventory::new();
    let mut prev_date: Option<chrono::NaiveDate> = None;
    // (txn_index_or_none, entry_ref, postings)
    let mut date_entries: Vec<(Option<usize>, WithBalanceEntry<'a>, Vec<&'a Posting>)> =
        Vec::new();

    let flush = |date_entries: &mut Vec<(Option<usize>, WithBalanceEntry<'a>, Vec<&'a Posting>)>,
                 running_balance: &mut Inventory,
                 out: &mut Vec<WithBalanceItem<'a>>| {
        for (_, entry, postings) in date_entries.drain(..) {
            let mut change = Inventory::new();
            if !postings.is_empty() {
                for p in &postings {
                    let pos = posting_to_position(p);
                    if let Some(pos) = pos {
                        change.add_position(&pos);
                        running_balance.add_position(&pos);
                    }
                }
            }
            out.push(WithBalanceItem {
                entry,
                postings,
                change,
                balance: running_balance.clone(),
            });
        }
    };

    for item in list {
        let entry_date = match item {
            RealEntry::TxnPosting { txn_index, .. } => all_entries[*txn_index].date(),
            RealEntry::Open(o) => o.date,
            RealEntry::Close(c) => c.date,
            RealEntry::Balance(b) => b.date,
            RealEntry::Note(n) => n.date,
            RealEntry::Document(d) => d.date,
            RealEntry::Pad(p) => p.date,
            RealEntry::Custom(c) => c.date,
        };
        if Some(entry_date) != prev_date {
            assert!(
                prev_date.is_none() || entry_date > prev_date.unwrap(),
                "Invalid date order for postings: {:?} > {:?}",
                prev_date,
                entry_date
            );
            prev_date = Some(entry_date);
            flush(&mut date_entries, &mut running_balance, &mut out);
        }

        match item {
            RealEntry::TxnPosting { txn_index, posting } => {
                let idx = *txn_index;
                let existing =
                    date_entries.iter().position(|(ti, _, _)| *ti == Some(idx));
                if let Some(pos) = existing {
                    date_entries[pos].2.push(posting);
                } else {
                    date_entries.push((Some(idx), WithBalanceEntry::Txn(idx), vec![posting]));
                }
            }
            RealEntry::Open(o) => {
                date_entries.push((None, WithBalanceEntry::Open(o), Vec::new()));
            }
            RealEntry::Close(c) => {
                date_entries.push((None, WithBalanceEntry::Close(c), Vec::new()));
            }
            RealEntry::Balance(b) => {
                date_entries.push((None, WithBalanceEntry::Balance(b), Vec::new()));
            }
            RealEntry::Note(n) => {
                date_entries.push((None, WithBalanceEntry::Note(n), Vec::new()));
            }
            RealEntry::Document(d) => {
                date_entries.push((None, WithBalanceEntry::Document(d), Vec::new()));
            }
            RealEntry::Pad(p) => {
                date_entries.push((None, WithBalanceEntry::Pad(p), Vec::new()));
            }
            RealEntry::Custom(c) => {
                date_entries.push((None, WithBalanceEntry::Custom(c), Vec::new()));
            }
        }
    }

    flush(&mut date_entries, &mut running_balance, &mut out);
    out
}

fn posting_to_position(p: &Posting) -> Option<Position> {
    let units = p.units.as_ref()?.clone();
    let cost = match &p.cost {
        Some(PostingCost::Cost(c)) => Some(c.clone()),
        _ => None,
    };
    Some(Position { units, cost })
}

/// Port of `realization.dump`. Returns `(first_line, continuation_line, real_account)`
/// triples for ASCII-art tree rendering. Sorts children alphabetically on dump,
/// matching upstream's `sorted(real_account.items(), reverse=True)`.
pub fn dump(root: &RealAccount) -> Vec<(String, String, &RealAccount)> {
    // Element: (prefix, name, real_account, is_last).
    let mut lines: Vec<(String, String, &RealAccount)> = Vec::new();
    let mut stack: Vec<(String, String, &RealAccount, bool)> =
        vec![(String::new(), root.account.clone(), root, true)];

    while let Some((prefix, name, real_account, is_last)) = stack.pop() {
        let is_root = std::ptr::eq(real_account, root);
        let (first, cont) = if is_root {
            (String::new(), String::new())
        } else if is_last {
            (
                format!("{}{}", prefix, PREFIX_LEAF_1),
                format!("{}{}", prefix, PREFIX_LEAF_C),
            )
        } else {
            (
                format!("{}{}", prefix, PREFIX_CHILD_1),
                format!("{}{}", prefix, PREFIX_CHILD_C),
            )
        };

        let cont_name = if !real_account.children.is_empty() {
            PREFIX_CHILD_C
        } else {
            PREFIX_LEAF_C
        };

        if !(is_root && name.is_empty()) {
            lines.push((
                format!("{}{}", first, name),
                format!("{}{}", cont, cont_name),
                real_account,
            ));
        }

        let mut child_items: Vec<(&String, &RealAccount)> = real_account.children.iter().collect();
        child_items.sort_by(|a, b| a.0.cmp(b.0));
        // Push in reverse so .pop() returns the first child first; mark the
        // LAST child (highest sorted key) as `is_last`.
        if let Some((child_name, child_account)) = child_items.last() {
            stack.push((cont.clone(), (*child_name).clone(), *child_account, true));
        }
        // Earlier children are not last.
        if child_items.len() > 1 {
            for i in (0..child_items.len() - 1).rev() {
                let (child_name, child_account) = child_items[i];
                stack.push((cont.clone(), child_name.clone(), child_account, false));
            }
        }
    }

    if lines.is_empty() {
        return lines;
    }

    // Re-flow to common width.
    let max_width = lines.iter().map(|(f, _, _)| f.len()).max().unwrap_or(0);
    lines
        .into_iter()
        .map(|(first, cont, ra)| {
            (
                format!("{:width$}", first, width = max_width),
                format!("{:width$}", cont, width = max_width),
                ra,
            )
        })
        .collect()
}

/// Port of `realization.dump_balances`. Renders the tree with each non-empty
/// balance reduced via `reducer` and formatted by `dformat`.
///
/// `at_cost=true` ⇒ pass `core::convert::get_cost`; otherwise `get_units`.
/// `fullnames=true` ⇒ emit `Account.fullname  amount\n` per leaf instead of
/// the ASCII-tree layout.
pub fn dump_balances<F>(
    root: &RealAccount,
    dformat: &crate::core::display_context::DisplayFormatter,
    reducer: F,
    fullnames: bool,
) -> String
where
    F: Fn(&Position) -> crate::core::amount::Amount,
{
    let mut output = String::new();

    if fullnames {
        let maxlen = iter_children(root, true)
            .map(|c| c.account.len())
            .max()
            .unwrap_or(0);
        for (_first_line, _cont_line, real_account) in dump(root) {
            let positions = render_positions(real_account, dformat, &reducer);
            for position in &positions {
                if position.is_empty() && !real_account.children.is_empty() {
                    continue;
                }
                output.push_str(&format!(
                    "{:width$} {}\n",
                    real_account.account,
                    position,
                    width = maxlen
                ));
            }
        }
    } else {
        for (first_line, cont_line, real_account) in dump(root) {
            let positions = render_positions(real_account, dformat, &reducer);
            let mut line = first_line;
            for position in &positions {
                output.push_str(&format!("{}       {}\n", line, position));
                line = cont_line.clone();
            }
        }
    }

    output
}

fn render_positions<F>(
    real_account: &RealAccount,
    dformat: &crate::core::display_context::DisplayFormatter,
    reducer: &F,
) -> Vec<String>
where
    F: Fn(&Position) -> crate::core::amount::Amount,
{
    if real_account.balance.is_empty() {
        return vec![String::new()];
    }
    let rinv = real_account.balance.reduce(|p| reducer(p));
    let mut amounts: Vec<crate::core::amount::Amount> =
        rinv.iter().map(|p| p.units.clone()).collect();
    // Port of `amount.sortkey`: (currency, number).
    amounts.sort_by(|a, b| (a.currency.as_str(), a.number).cmp(&(b.currency.as_str(), b.number)));
    amounts.iter().map(|a| a.to_string_with(dformat)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Transaction};
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn simple_txn(line: i32, accounts: &[(&str, &str, &str)]) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("t.beancount", line, None),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "T".into(),
            tags: empty_set(),
            links: empty_set(),
            postings: accounts
                .iter()
                .map(|(a, n, c)| Posting {
                    account: (*a).into(),
                    units: Some(Amount::new(d(n), *c)),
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

    // --- Task 3.1 ---

    #[test]
    fn ctor_empty_name_allowed() {
        let ra = RealAccount::new("");
        assert_eq!(ra.account, "");
        assert!(ra.children.is_empty());
        assert!(ra.txn_postings.is_empty());
        assert!(ra.balance.is_empty());
    }

    #[test]
    fn ctor_account_name() {
        let ra = RealAccount::new("Assets:US:Bank:Checking");
        assert_eq!(ra.account, "Assets:US:Bank:Checking");
    }

    #[test]
    fn eq_compares_all_fields() {
        let a = RealAccount::new("Assets");
        let b = RealAccount::new("Assets");
        assert_eq!(a, b);
        let c = RealAccount::new("Liabilities");
        assert_ne!(a, c);
    }

    // --- Task 3.2 ---

    #[test]
    fn get_or_create_returns_existing() {
        let mut root = RealAccount::new("");
        let _ = get_or_create(&mut root, "Assets:US");
        assert!(root.children.contains_key("Assets"));
        assert!(root.children["Assets"].children.contains_key("US"));
        let _ = get_or_create(&mut root, "Assets:US");
        assert_eq!(root.children["Assets"].children.len(), 1);
        assert_eq!(root.children["Assets"].account, "Assets");
        assert_eq!(root.children["Assets"].children["US"].account, "Assets:US");
    }

    #[test]
    fn get_returns_none_for_missing() {
        let mut root = RealAccount::new("");
        let _ = get_or_create(&mut root, "Assets:US");
        assert!(get(&root, "Liabilities").is_none());
        assert!(get(&root, "Assets:US").is_some());
        assert_eq!(get(&root, "Assets:US").unwrap().account, "Assets:US");
        // empty string returns the root itself.
        assert_eq!(get(&root, "").unwrap().account, "");
    }

    #[test]
    fn contains_predicate() {
        let mut root = RealAccount::new("");
        let _ = get_or_create(&mut root, "Assets:Cash");
        assert!(contains(&root, "Assets:Cash"));
        assert!(!contains(&root, "Assets:Bank"));
    }

    #[test]
    fn iter_children_visits_self_then_descendants() {
        let mut root = RealAccount::new("");
        get_or_create(&mut root, "Assets:Cash");
        get_or_create(&mut root, "Assets:Bank");
        let names: Vec<&str> = iter_children(&root, false).map(|ra| ra.account.as_str()).collect();
        assert_eq!(names, vec!["", "Assets", "Assets:Cash", "Assets:Bank"]);
    }

    #[test]
    fn iter_children_leaf_only() {
        let mut root = RealAccount::new("");
        get_or_create(&mut root, "Assets:Cash");
        get_or_create(&mut root, "Assets:Bank");
        let names: Vec<&str> =
            iter_children(&root, true).map(|ra| ra.account.as_str()).collect();
        assert_eq!(names, vec!["Assets:Cash", "Assets:Bank"]);
    }

    // --- Task 3.3 ---

    #[test]
    fn postings_by_account_groups_txn_postings() {
        let txn = simple_txn(1, &[("Assets:Cash", "10", "USD"), ("Expenses:Food", "-10", "USD")]);
        let entries = vec![txn];
        let m = postings_by_account(&entries);
        assert_eq!(m.len(), 2);
        assert!(m.contains_key("Assets:Cash"));
        assert!(m.contains_key("Expenses:Food"));
        assert_eq!(m["Assets:Cash"].len(), 1);
    }

    #[test]
    fn postings_by_account_pads_two_accounts() {
        let entry = Directive::Pad(Pad {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            source_account: "Equity:Opening".into(),
        });
        let m = postings_by_account(&[entry]);
        assert_eq!(m.len(), 2);
        assert!(m.contains_key("Assets:Cash"));
        assert!(m.contains_key("Equity:Opening"));
    }

    #[test]
    fn postings_by_account_open_close_balance_note_document() {
        let entries = vec![
            Directive::Open(Open {
                meta: new_metadata("t.beancount", 1, None),
                date: ymd(2024, 1, 1),
                account: "Assets:Cash".into(),
                currencies: None,
                booking: None,
            }),
            Directive::Close(Close {
                meta: new_metadata("t.beancount", 2, None),
                date: ymd(2024, 1, 2),
                account: "Assets:Cash".into(),
            }),
            Directive::Balance(Balance {
                meta: new_metadata("t.beancount", 3, None),
                date: ymd(2024, 1, 3),
                account: "Assets:Cash".into(),
                amount: Amount::new(d("0"), "USD"),
                tolerance: None,
                diff_amount: None,
            }),
            Directive::Note(Note {
                meta: new_metadata("t.beancount", 4, None),
                date: ymd(2024, 1, 4),
                account: "Assets:Cash".into(),
                comment: "x".into(),
                tags: None,
                links: None,
            }),
            Directive::Document(Document {
                meta: new_metadata("t.beancount", 5, None),
                date: ymd(2024, 1, 5),
                account: "Assets:Cash".into(),
                filename: "/x.pdf".into(),
                tags: None,
                links: None,
            }),
        ];
        let m = postings_by_account(&entries);
        let cash = m.get("Assets:Cash").unwrap();
        assert_eq!(cash.len(), 5);
        assert!(matches!(cash[0], RealEntry::Open(_)));
        assert!(matches!(cash[1], RealEntry::Close(_)));
        assert!(matches!(cash[2], RealEntry::Balance(_)));
        assert!(matches!(cash[3], RealEntry::Note(_)));
        assert!(matches!(cash[4], RealEntry::Document(_)));
    }

    #[test]
    fn postings_by_account_custom_with_account_values() {
        let entry = Directive::Custom(Custom {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2024, 1, 1),
            type_: "budget".into(),
            values: vec![
                CustomValue::Account("Assets:Cash".into()),
                CustomValue::Str("Food".into()),
            ],
        });
        let m = postings_by_account(&[entry]);
        assert_eq!(m.len(), 1);
        assert!(m.contains_key("Assets:Cash"));
    }

    #[test]
    fn compute_postings_balance_sums_txn_postings() {
        let txn = simple_txn(1, &[("Assets:Cash", "10", "USD")]);
        let entries = vec![txn];
        let m = postings_by_account(&entries);
        let cash = &m["Assets:Cash"];
        let bal = compute_postings_balance(cash);
        assert_eq!(bal.get_currency_units("USD").number, d("10"));
    }

    // --- Task 3.4 ---

    #[test]
    fn realize_builds_tree_for_simple_txn() {
        let txn = simple_txn(1, &[("Assets:Cash", "10", "USD"), ("Expenses:Food", "-10", "USD")]);
        let root = realize(&[txn], &[], true);
        assert!(get(&root, "Assets:Cash").is_some());
        assert!(get(&root, "Expenses:Food").is_some());
        let cash = get(&root, "Assets:Cash").unwrap();
        assert_eq!(cash.balance.get_currency_units("USD").number, d("10"));
    }

    #[test]
    fn realize_min_accounts_creates_empty_nodes() {
        let root = realize(&[], &["Assets:Cash".to_string()], true);
        assert!(get(&root, "Assets:Cash").is_some());
    }

    #[test]
    fn realize_compute_balance_false_skips_balance() {
        let txn = simple_txn(1, &[("Assets:Cash", "10", "USD"), ("Expenses:Food", "-10", "USD")]);
        let root = realize(&[txn], &[], false);
        let cash = get(&root, "Assets:Cash").unwrap();
        assert!(cash.balance.is_empty());
        assert_eq!(cash.txn_postings.len(), 1);
    }

    #[test]
    fn compute_balance_sums_subtree() {
        let txn1 = simple_txn(1, &[("Assets:Cash", "10", "USD"), ("Equity:Op", "-10", "USD")]);
        let txn2 = simple_txn(2, &[("Assets:Bank", "5", "USD"), ("Equity:Op", "-5", "USD")]);
        let root = realize(&[txn1, txn2], &[], true);
        let assets = get(&root, "Assets").unwrap();
        let bal = compute_balance(assets, false);
        assert_eq!(bal.get_currency_units("USD").number, d("15"));
    }

    // --- Task 3.5 ---

    #[test]
    fn filter_keeps_nodes_passing_predicate_and_ancestors() {
        let mut root = RealAccount::new("");
        let _ = get_or_create(&mut root, "Assets:Cash");
        let _ = get_or_create(&mut root, "Liabilities:Card");
        let only_assets = filter(&root, &|ra| ra.account.starts_with("Assets"));
        assert!(only_assets.is_some());
        let only_assets = only_assets.unwrap();
        assert!(only_assets.children.contains_key("Assets"));
        assert!(!only_assets.children.contains_key("Liabilities"));
    }

    #[test]
    fn filter_returns_none_when_nothing_matches() {
        let mut root = RealAccount::new("");
        let _ = get_or_create(&mut root, "Assets:Cash");
        let f = filter(&root, &|_ra| false);
        assert!(f.is_none());
    }

    #[test]
    fn get_postings_returns_sorted_descendants() {
        let txn1 = simple_txn(2, &[("Assets:Cash", "10", "USD")]);
        let txn2 = simple_txn(3, &[("Assets:Bank", "5", "USD")]);
        let entries = vec![txn1, txn2];
        let root = realize(&entries, &[], true);
        let assets = get(&root, "Assets").unwrap();
        let postings = get_postings(assets, &entries);
        // Both txns share a date, sortkey breaks on lineno → txn1 (line 2) first.
        assert_eq!(postings.len(), 2);
        match &postings[0] {
            RealEntry::TxnPosting { txn_index, .. } => assert_eq!(*txn_index, 0),
            _ => panic!("expected TxnPosting"),
        }
    }

    #[test]
    fn find_last_active_posting_skips_non_active() {
        let close = RealEntry::Close(Close {
            meta: new_metadata("t.beancount", 1, None),
            date: ymd(2024, 1, 1),
            account: "Assets".into(),
        });
        let list = vec![close];
        let last = find_last_active_posting(&list);
        assert!(last.is_some());
    }

    #[test]
    fn find_last_active_posting_empty_returns_none() {
        let list: Vec<RealEntry> = Vec::new();
        assert!(find_last_active_posting(&list).is_none());
    }

    #[test]
    fn iterate_with_balance_groups_postings_by_txn() {
        let txn = simple_txn(1, &[("Expenses:Movie", "10", "USD"), ("Expenses:Movie", "10", "USD")]);
        let entries = vec![txn];
        let m = postings_by_account(&entries);
        let movie = &m["Expenses:Movie"];
        let items = iterate_with_balance(movie, &entries);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].postings.len(), 2);
        assert_eq!(items[0].balance.get_currency_units("USD").number, d("20"));
    }

    #[test]
    fn iterate_with_balance_running_balance_across_dates() {
        let mut t1 = simple_txn(1, &[("Assets:Cash", "10", "USD")]);
        if let Directive::Transaction(t) = &mut t1 {
            t.date = ymd(2024, 1, 1);
        }
        let mut t2 = simple_txn(2, &[("Assets:Cash", "5", "USD")]);
        if let Directive::Transaction(t) = &mut t2 {
            t.date = ymd(2024, 1, 2);
        }
        let entries = vec![t1, t2];
        let m = postings_by_account(&entries);
        let cash = &m["Assets:Cash"];
        let items = iterate_with_balance(cash, &entries);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].balance.get_currency_units("USD").number, d("10"));
        assert_eq!(items[1].balance.get_currency_units("USD").number, d("15"));
    }

    // --- Task 3.6 ---

    #[test]
    fn dump_renders_tree_with_ascii_art() {
        let mut root = RealAccount::new("");
        let _ = get_or_create(&mut root, "Assets:Cash");
        let _ = get_or_create(&mut root, "Assets:Bank");
        let lines: Vec<(String, String)> = dump(&root)
            .into_iter()
            .map(|(first, cont, _ra)| (first.trim_end().to_string(), cont.trim_end().to_string()))
            .collect();
        // Children are sorted alphabetically: Bank before Cash.
        let texts: Vec<&str> = lines.iter().map(|(f, _)| f.as_str()).collect();
        assert!(texts.iter().any(|s| s.ends_with("Assets")));
        assert!(texts.iter().any(|s| s.contains("Bank")));
        assert!(texts.iter().any(|s| s.contains("Cash")));
        // Assets is the only top-level node → renders with `-- prefix.
        let assets_line = texts.iter().find(|s| s.ends_with("Assets")).unwrap();
        assert!(assets_line.starts_with("`-- "));
    }

    #[test]
    fn dump_matches_upstream_realization_test_dump() {
        // Port of TestRealOther::test_dump (realization_test.py:654).
        let accounts = [
            "Assets:Bank1:Checking",
            "Assets:Bank1:Savings",
            "Assets:Bank2:Checking",
            "Expenses:Restaurant",
            "Expenses:Movie",
            "Liabilities:CreditCard",
            "Equity:Opening-Balances",
        ];
        let mut root = RealAccount::new("");
        for a in accounts {
            let _ = get_or_create(&mut root, a);
        }
        let lines: Vec<(String, String)> = dump(&root)
            .into_iter()
            .map(|(f, c, _)| (f, c))
            .collect();
        let expected: &[(&str, &str)] = &[
            ("|-- Assets              ", "|   |                   "),
            ("|   |-- Bank1           ", "|   |   |               "),
            ("|   |   |-- Checking    ", "|   |   |               "),
            ("|   |   `-- Savings     ", "|   |                   "),
            ("|   `-- Bank2           ", "|       |               "),
            ("|       `-- Checking    ", "|                       "),
            ("|-- Equity              ", "|   |                   "),
            ("|   `-- Opening-Balances", "|                       "),
            ("|-- Expenses            ", "|   |                   "),
            ("|   |-- Movie           ", "|   |                   "),
            ("|   `-- Restaurant      ", "|                       "),
            ("`-- Liabilities         ", "    |                   "),
            ("    `-- CreditCard      ", "                        "),
        ];
        assert_eq!(lines.len(), expected.len());
        for ((af, ac), (ef, ec)) in lines.iter().zip(expected.iter()) {
            assert_eq!(af, ef, "first line mismatch: got {:?} expected {:?}", af, ef);
            assert_eq!(ac, ec, "cont line mismatch: got {:?} expected {:?}", ac, ec);
        }
    }

    // --- Task 3.7 ---

    #[test]
    fn index_key_finds_first_match() {
        let objects = vec!["a", "b", "c", "d", "e"];
        let idx = index_key(&objects, &"c", |x| x, |a, b| a == b);
        assert_eq!(idx, Some(2));
        let missing = index_key(&objects, &"z", |x| x, |a, b| a == b);
        assert_eq!(missing, None);
    }
}
