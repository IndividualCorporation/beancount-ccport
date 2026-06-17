//! Port of `beancount/ops/basicops.py` — basic stream-filter helpers.

use crate::core::data::{Account, Directive, Transaction};
use std::collections::{HashMap, HashSet};

pub fn filter_tag<'a>(
    tag: &'a str,
    entries: &'a [Directive],
) -> impl Iterator<Item = &'a Directive> {
    entries.iter().filter(move |entry| {
        matches!(entry, Directive::Transaction(txn) if txn.tags.contains(tag))
    })
}

pub fn filter_link<'a>(
    link: &'a str,
    entries: &'a [Directive],
) -> impl Iterator<Item = &'a Directive> {
    entries.iter().filter(move |entry| {
        matches!(entry, Directive::Transaction(txn) if txn.links.contains(link))
    })
}

pub fn group_entries_by_link(entries: &[Directive]) -> HashMap<String, Vec<&Transaction>> {
    let mut link_groups: HashMap<String, Vec<&Transaction>> = HashMap::new();
    for entry in entries {
        if let Directive::Transaction(txn) = entry {
            for link in &txn.links {
                link_groups.entry(link.clone()).or_default().push(txn);
            }
        }
    }
    link_groups
}

pub fn get_common_accounts(entries: &[&Transaction]) -> HashSet<Account> {
    let mut iter = entries.iter();
    let mut intersection: HashSet<Account> = match iter.next() {
        Some(first) => first.postings.iter().map(|p| p.account.clone()).collect(),
        None => return HashSet::new(),
    };
    for entry in iter {
        let accounts: HashSet<Account> =
            entry.postings.iter().map(|p| p.account.clone()).collect();
        intersection = intersection.intersection(&accounts).cloned().collect();
        if intersection.is_empty() {
            break;
        }
    }
    intersection
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::Posting;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::collections::BTreeSet;

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2014, 5, 10).unwrap()
    }

    fn posting(account: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(Decimal::ONE, "USD")),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(narration: &str, tags: &[&str], links: &[&str], accounts: &[&str]) -> Directive {
        Directive::Transaction(Transaction {
            meta: crate::core::data::Meta::new(),
            date: date(),
            flag: Some('*'),
            payee: None,
            narration: narration.into(),
            tags: tags.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(),
            links: links.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(),
            postings: accounts.iter().map(|a| posting(a)).collect(),
        })
    }

    #[test]
    fn test_filter_tag() {
        let entries = vec![
            txn("A", &[], &[], &["Assets:Account1", "Assets:Account2"]),
            txn("B", &["apple"], &[], &["Assets:Account1", "Assets:Account2"]),
            txn("C", &["banana"], &[], &["Assets:Account1", "Assets:Account2"]),
            txn(
                "D",
                &["apple", "banana"],
                &[],
                &["Assets:Account1", "Assets:Account2"],
            ),
        ];
        let apple: Vec<_> = filter_tag("apple", &entries).collect();
        assert_eq!(apple.len(), 2);
        let banana: Vec<_> = filter_tag("banana", &entries).collect();
        assert_eq!(banana.len(), 2);
        let cherry: Vec<_> = filter_tag("cherry", &entries).collect();
        assert_eq!(cherry.len(), 0);
    }

    #[test]
    fn test_filter_link() {
        let entries = vec![
            txn("A", &[], &[], &["Assets:Account1", "Assets:Account2"]),
            txn("B", &[], &["apple"], &["Assets:Account1", "Assets:Account2"]),
            txn("C", &[], &["banana"], &["Assets:Account1", "Assets:Account2"]),
            txn(
                "D",
                &[],
                &["apple", "banana"],
                &["Assets:Account1", "Assets:Account2"],
            ),
        ];
        let apple: Vec<_> = filter_link("apple", &entries).collect();
        assert_eq!(apple.len(), 2);
        let banana: Vec<_> = filter_link("banana", &entries).collect();
        assert_eq!(banana.len(), 2);
        let cherry: Vec<_> = filter_link("cherry", &entries).collect();
        assert_eq!(cherry.len(), 0);
    }

    #[test]
    fn test_group_entries_by_link() {
        let entries = vec![
            txn("A", &[], &[], &["Assets:Account1", "Assets:Account2"]),
            txn("B", &[], &["apple"], &["Assets:Account1", "Assets:Account2"]),
            txn("C", &[], &["banana"], &["Assets:Account1", "Assets:Account2"]),
            txn(
                "D",
                &[],
                &["apple", "banana"],
                &["Assets:Account1", "Assets:Account2"],
            ),
        ];
        let groups = group_entries_by_link(&entries);
        assert_eq!(groups.len(), 2);
        let apple = &groups["apple"];
        assert_eq!(apple.len(), 2);
        assert_eq!(apple[0].narration, "B");
        assert_eq!(apple[1].narration, "D");
        let banana = &groups["banana"];
        assert_eq!(banana.len(), 2);
        assert_eq!(banana[0].narration, "C");
        assert_eq!(banana[1].narration, "D");
    }

    #[test]
    fn test_get_common_accounts() {
        let entries = [
            txn("A", &[], &[], &["Assets:Account1", "Assets:Account2"]),
            txn("B", &[], &[], &["Assets:Account1", "Assets:Account3"]),
            txn("C", &[], &[], &["Assets:Account2", "Assets:Account3"]),
            txn("D", &[], &[], &["Assets:Account3", "Assets:Account4"]),
        ];
        let txns: Vec<&Transaction> = entries
            .iter()
            .map(|e| match e {
                Directive::Transaction(t) => t,
                _ => unreachable!(),
            })
            .collect();

        assert_eq!(get_common_accounts(&[]), HashSet::new());
        assert_eq!(
            get_common_accounts(&[txns[0]]),
            HashSet::from(["Assets:Account1".to_string(), "Assets:Account2".to_string()])
        );
        assert_eq!(
            get_common_accounts(&[txns[0], txns[1]]),
            HashSet::from(["Assets:Account1".to_string()])
        );
        assert_eq!(
            get_common_accounts(&[txns[0], txns[2]]),
            HashSet::from(["Assets:Account2".to_string()])
        );
        assert_eq!(get_common_accounts(&[txns[0], txns[3]]), HashSet::new());
    }
}
