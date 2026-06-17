//! Port of `beancount/ops/compress.py` — consecutive-transaction compression.

use crate::core::amount::Amount;
use crate::core::data::{Currency, Directive, Posting, PostingCost, Transaction};
use rust_decimal::Decimal;
use std::collections::HashMap;

/// Key used to aggregate postings: everything about the posting except the
/// number. Mirrors upstream's numberless `data.Posting` key.
type PostingKey = (
    String,             // account
    Currency,           // units.currency
    Option<PostingCost>,// cost
    Option<Amount>,     // price
    Option<char>,       // flag
);

pub fn compress<F>(entries: &[Directive], predicate: F) -> Vec<Directive>
where
    F: Fn(&Directive) -> bool,
{
    let mut new_entries: Vec<Directive> = Vec::new();
    let mut pending: Vec<&Transaction> = Vec::new();
    for entry in entries {
        let is_compressible = matches!(entry, Directive::Transaction(_)) && predicate(entry);
        if is_compressible {
            if let Directive::Transaction(txn) = entry {
                pending.push(txn);
            }
        } else {
            if !pending.is_empty() {
                let proto = pending[pending.len() - 1];
                new_entries.push(Directive::Transaction(merge(&pending, proto)));
                pending.clear();
            }
            new_entries.push(entry.clone());
        }
    }
    if !pending.is_empty() {
        let proto = pending[pending.len() - 1];
        new_entries.push(Directive::Transaction(merge(&pending, proto)));
    }
    new_entries
}

pub fn merge(entries: &[&Transaction], prototype_txn: &Transaction) -> Transaction {
    let mut postings_map: HashMap<PostingKey, Decimal> = HashMap::new();
    for entry in entries {
        for posting in &entry.postings {
            let units = posting
                .units
                .as_ref()
                .expect("merge requires booked postings with units");
            let key: PostingKey = (
                posting.account.clone(),
                units.currency.clone(),
                posting.cost.clone(),
                posting.price.clone(),
                posting.flag,
            );
            *postings_map.entry(key).or_insert(Decimal::ZERO) += units.number;
        }
    }

    let mut sorted_items: Vec<(PostingKey, Decimal)> = postings_map.into_iter().collect();
    sorted_items.sort_by(|a, b| {
        (&a.0 .0, &a.0 .1, a.1).cmp(&(&b.0 .0, &b.0 .1, b.1))
    });

    let postings: Vec<Posting> = sorted_items
        .into_iter()
        .map(|((account, currency, cost, price, flag), number)| Posting {
            account,
            units: Some(Amount::new(number, &currency)),
            units_incomplete: None,
            cost,
            price,
            price_incomplete: None,
            flag,
            meta: None,
        })
        .collect();

    Transaction {
        meta: prototype_txn.meta.clone(),
        date: prototype_txn.date,
        flag: prototype_txn.flag,
        payee: prototype_txn.payee.clone(),
        narration: prototype_txn.narration.clone(),
        tags: crate::core::data::empty_set(),
        links: crate::core::data::empty_set(),
        postings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::Meta;
    use chrono::NaiveDate;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn date(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn posting(account: &str, number: &str, currency: &str) -> Posting {
        Posting {
            account: account.into(),
            units: Some(Amount::new(d(number), currency)),
            units_incomplete: None,
            cost: None,
            price: None,
            price_incomplete: None,
            flag: None,
            meta: None,
        }
    }

    fn txn(date: NaiveDate, narration: &str, postings: Vec<Posting>) -> Transaction {
        Transaction {
            meta: Meta::new(),
            date,
            flag: Some('*'),
            payee: None,
            narration: narration.into(),
            tags: crate::core::data::empty_set(),
            links: crate::core::data::empty_set(),
            postings,
        }
    }

    #[test]
    fn test_merge_collapses_postings() {
        let t1 = txn(
            date(2011, 5, 17),
            "Something",
            vec![
                posting("Expenses:Restaurant", "1.11", "USD"),
                posting("Assets:Other", "-1.11", "USD"),
            ],
        );
        let t2 = txn(
            date(2011, 5, 18),
            "Something Else",
            vec![
                posting("Expenses:Restaurant", "1.22", "USD"),
                posting("Assets:Other", "-1.22", "USD"),
            ],
        );
        let merged = merge(&[&t1, &t2], &t1);
        assert_eq!(merged.date, date(2011, 5, 17));
        assert_eq!(merged.narration, "Something");
        assert_eq!(merged.postings.len(), 2);
        // Sorted by (account, currency, number).
        assert_eq!(merged.postings[0].account, "Assets:Other");
        assert_eq!(merged.postings[0].units.as_ref().unwrap().number, d("-2.33"));
        assert_eq!(merged.postings[1].account, "Expenses:Restaurant");
        assert_eq!(merged.postings[1].units.as_ref().unwrap().number, d("2.33"));
    }

    #[test]
    fn test_compress_collapses_consecutive_matching_transactions() {
        let entries = vec![
            Directive::Transaction(txn(
                date(2015, 1, 1),
                "interest",
                vec![
                    posting("Income:Interest", "-0.01", "USD"),
                    posting("Assets:Cash", "0.01", "USD"),
                ],
            )),
            Directive::Transaction(txn(
                date(2015, 1, 2),
                "interest",
                vec![
                    posting("Income:Interest", "-0.02", "USD"),
                    posting("Assets:Cash", "0.02", "USD"),
                ],
            )),
            Directive::Transaction(txn(
                date(2015, 1, 3),
                "interest",
                vec![
                    posting("Income:Interest", "-0.03", "USD"),
                    posting("Assets:Cash", "0.03", "USD"),
                ],
            )),
            Directive::Transaction(txn(
                date(2015, 1, 4),
                "groceries",
                vec![
                    posting("Expenses:Food", "10.00", "USD"),
                    posting("Assets:Cash", "-10.00", "USD"),
                ],
            )),
        ];
        let result = compress(&entries, |e| match e {
            Directive::Transaction(t) => t.narration == "interest",
            _ => false,
        });
        assert_eq!(result.len(), 2);
        match &result[0] {
            Directive::Transaction(t) => {
                assert_eq!(t.date, date(2015, 1, 3));
                assert_eq!(t.postings.len(), 2);
                assert_eq!(t.postings[0].account, "Assets:Cash");
                assert_eq!(t.postings[0].units.as_ref().unwrap().number, d("0.06"));
                assert_eq!(t.postings[1].account, "Income:Interest");
                assert_eq!(t.postings[1].units.as_ref().unwrap().number, d("-0.06"));
            }
            _ => panic!("expected merged transaction"),
        }
        match &result[1] {
            Directive::Transaction(t) => assert_eq!(t.narration, "groceries"),
            _ => panic!("expected groceries transaction"),
        }
    }

    #[test]
    fn test_compress_trailing_run() {
        let entries = vec![
            Directive::Transaction(txn(
                date(2015, 1, 1),
                "groceries",
                vec![
                    posting("Expenses:Food", "10.00", "USD"),
                    posting("Assets:Cash", "-10.00", "USD"),
                ],
            )),
            Directive::Transaction(txn(
                date(2015, 1, 2),
                "interest",
                vec![
                    posting("Income:Interest", "-0.02", "USD"),
                    posting("Assets:Cash", "0.02", "USD"),
                ],
            )),
            Directive::Transaction(txn(
                date(2015, 1, 3),
                "interest",
                vec![
                    posting("Income:Interest", "-0.03", "USD"),
                    posting("Assets:Cash", "0.03", "USD"),
                ],
            )),
        ];
        let result = compress(&entries, |e| match e {
            Directive::Transaction(t) => t.narration == "interest",
            _ => false,
        });
        assert_eq!(result.len(), 2);
        match &result[1] {
            Directive::Transaction(t) => {
                assert_eq!(t.date, date(2015, 1, 3));
                assert_eq!(t.postings[1].units.as_ref().unwrap().number, d("-0.05"));
            }
            _ => panic!("expected merged transaction"),
        }
    }
}
