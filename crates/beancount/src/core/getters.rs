//! Port of `beancount/core/getters.py`.

use crate::core::account;
use crate::core::data::{Directive, MetaValue};
use chrono::{Datelike, NaiveDate};
use std::collections::{BTreeSet, HashMap};

/// (first-use-date, last-use-date) maps; keys are identical.
pub type AccountsUseMap = (HashMap<String, NaiveDate>, HashMap<String, NaiveDate>);

fn entry_accounts<'a>(entry: &'a Directive) -> Box<dyn Iterator<Item = &'a str> + 'a> {
    match entry {
        Directive::Transaction(t) => Box::new(t.postings.iter().map(|p| p.account.as_str())),
        Directive::Pad(p) => {
            Box::new([p.account.as_str(), p.source_account.as_str()].into_iter())
        }
        Directive::Open(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Close(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Balance(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Note(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Document(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Commodity(_)
        | Directive::Event(_)
        | Directive::Query(_)
        | Directive::Price(_)
        | Directive::Custom(_) => Box::new(std::iter::empty()),
    }
}

pub fn get_accounts_use_map(entries: &[Directive]) -> AccountsUseMap {
    let mut first = HashMap::<String, NaiveDate>::new();
    let mut last = HashMap::<String, NaiveDate>::new();
    for entry in entries {
        let date = entry.date();
        for acct in entry_accounts(entry) {
            first.entry(acct.to_string()).or_insert(date);
            last.insert(acct.to_string(), date);
        }
    }
    (first, last)
}

pub fn get_accounts(entries: &[Directive]) -> BTreeSet<String> {
    let (_, last) = get_accounts_use_map(entries);
    last.keys().cloned().collect()
}

pub fn get_entry_accounts(entry: &Directive) -> BTreeSet<String> {
    entry_accounts(entry).map(String::from).collect()
}

pub fn get_account_components(entries: &[Directive]) -> Vec<String> {
    let accounts = get_accounts(entries);
    let mut components = BTreeSet::new();
    for a in &accounts {
        for c in account::split(a) {
            components.insert(c.to_string());
        }
    }
    components.into_iter().collect()
}

pub fn get_all_tags(entries: &[Directive]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for e in entries {
        if let Directive::Transaction(t) = e {
            for tag in &t.tags {
                all.insert(tag.clone());
            }
        }
    }
    all.into_iter().collect()
}

pub fn get_all_payees(entries: &[Directive]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for e in entries {
        if let Directive::Transaction(t) = e {
            if let Some(p) = &t.payee {
                all.insert(p.clone());
            }
        }
    }
    all.into_iter().collect()
}

pub fn get_all_links(entries: &[Directive]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for e in entries {
        if let Directive::Transaction(t) = e {
            for l in &t.links {
                all.insert(l.clone());
            }
        }
    }
    all.into_iter().collect()
}

pub fn get_min_max_dates(
    entries: &[Directive],
    types: Option<&[&str]>,
) -> (Option<NaiveDate>, Option<NaiveDate>) {
    let matches = |e: &Directive| -> bool {
        let Some(types) = types else {
            return true;
        };
        let kind = match e {
            Directive::Open(_) => "Open",
            Directive::Close(_) => "Close",
            Directive::Commodity(_) => "Commodity",
            Directive::Pad(_) => "Pad",
            Directive::Balance(_) => "Balance",
            Directive::Transaction(_) => "Transaction",
            Directive::Note(_) => "Note",
            Directive::Event(_) => "Event",
            Directive::Query(_) => "Query",
            Directive::Price(_) => "Price",
            Directive::Document(_) => "Document",
            Directive::Custom(_) => "Custom",
        };
        types.contains(&kind)
    };
    let first = entries.iter().find(|e| matches(e)).map(|e| e.date());
    let last = entries.iter().rev().find(|e| matches(e)).map(|e| e.date());
    (first, last)
}

pub fn get_active_years(entries: &[Directive]) -> Vec<i32> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut prev = None;
    for e in entries {
        let y = e.date().year();
        if Some(y) != prev {
            assert!(!seen.contains(&y), "year already seen — entries not date-sorted");
            seen.insert(y);
            out.push(y);
            prev = Some(y);
        }
    }
    out
}

pub fn get_account_open_close(
    entries: &[Directive],
) -> HashMap<String, (Option<crate::core::data::Open>, Option<crate::core::data::Close>)> {
    let mut map: HashMap<
        String,
        (Option<crate::core::data::Open>, Option<crate::core::data::Close>),
    > = HashMap::new();
    for e in entries {
        match e {
            Directive::Open(o) => {
                let entry = map.entry(o.account.clone()).or_insert((None, None));
                if let Some(prev) = &entry.0 {
                    if prev.date <= o.date {
                        continue;
                    } // keep earlier
                }
                entry.0 = Some(o.clone());
            }
            Directive::Close(c) => {
                let entry = map.entry(c.account.clone()).or_insert((None, None));
                if let Some(prev) = &entry.1 {
                    if prev.date <= c.date {
                        continue;
                    }
                }
                entry.1 = Some(c.clone());
            }
            _ => {}
        }
    }
    map
}

pub fn get_commodity_directives(
    entries: &[Directive],
) -> HashMap<String, crate::core::data::Commodity> {
    let mut out = HashMap::new();
    for e in entries {
        if let Directive::Commodity(c) = e {
            out.insert(c.currency.clone(), c.clone());
        }
    }
    out
}

pub fn get_values_meta(
    name_to_entries: &HashMap<String, Option<Directive>>,
    meta_keys: &[&str],
    default: Option<&MetaValue>,
) -> HashMap<String, Vec<MetaValue>> {
    let mut out = HashMap::new();
    let default_val = default.cloned().unwrap_or(MetaValue::None);
    for (key, entry) in name_to_entries {
        let mut values = Vec::new();
        for mkey in meta_keys {
            let v = match entry {
                Some(e) => e.meta().get(*mkey).cloned().unwrap_or(default_val.clone()),
                None => default_val.clone(),
            };
            values.push(v);
        }
        out.insert(key.clone(), values);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{
        empty_set, new_metadata, Balance, Close, Commodity, Open, Pad, Posting, Transaction,
    };
    use crate::core::number::d_parse;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn meta() -> crate::core::data::Meta {
        new_metadata("test.beancount", 1, None)
    }

    fn amt(n: &str, c: &str) -> Amount {
        Amount::new(d_parse(n).unwrap(), c.to_string())
    }

    fn txn(date: NaiveDate, accounts: &[&str]) -> Directive {
        Directive::Transaction(Transaction {
            meta: meta(),
            date,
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
    fn accounts_use_map_first_and_last() {
        let entries = vec![
            txn(ymd(2024, 1, 1), &["Assets:Cash"]),
            txn(ymd(2024, 3, 1), &["Assets:Cash", "Expenses:Food"]),
        ];
        let (first, last) = get_accounts_use_map(&entries);
        assert_eq!(first["Assets:Cash"], ymd(2024, 1, 1));
        assert_eq!(last["Assets:Cash"], ymd(2024, 3, 1));
        assert_eq!(first["Expenses:Food"], ymd(2024, 3, 1));
    }

    #[test]
    fn get_accounts_collects_all() {
        let entries = vec![txn(ymd(2024, 1, 1), &["Assets:Cash", "Expenses:Food"])];
        let accounts = get_accounts(&entries);
        assert!(accounts.contains("Assets:Cash"));
        assert!(accounts.contains("Expenses:Food"));
        assert_eq!(accounts.len(), 2);
    }

    #[test]
    fn entry_accounts_for_pad() {
        let pad = Directive::Pad(Pad {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            source_account: "Equity:Opening".into(),
        });
        let accounts = get_entry_accounts(&pad);
        assert!(accounts.contains("Assets:Cash"));
        assert!(accounts.contains("Equity:Opening"));
        assert_eq!(accounts.len(), 2);
    }

    #[test]
    fn account_components_includes_roots() {
        let entries = vec![txn(ymd(2024, 1, 1), &["Expenses:Food:Restaurant"])];
        let comps = get_account_components(&entries);
        assert!(comps.contains(&"Expenses".to_string()));
        assert!(comps.contains(&"Food".to_string()));
        assert!(comps.contains(&"Restaurant".to_string()));
    }

    #[test]
    fn all_tags_payees_links() {
        let t = Directive::Transaction(Transaction {
            meta: meta(),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: Some("Store".into()),
            narration: "n".into(),
            tags: ["tag1".to_string(), "tag2".to_string()].into_iter().collect(),
            links: ["link1".to_string()].into_iter().collect(),
            postings: vec![],
        });
        assert_eq!(get_all_tags(std::slice::from_ref(&t)), vec!["tag1", "tag2"]);
        assert_eq!(get_all_payees(std::slice::from_ref(&t)), vec!["Store"]);
        assert_eq!(get_all_links(std::slice::from_ref(&t)), vec!["link1"]);
    }

    #[test]
    fn min_max_dates_with_and_without_filter() {
        let entries = vec![
            Directive::Open(Open {
                meta: meta(),
                date: ymd(2024, 1, 1),
                account: "Assets:Cash".into(),
                currencies: None,
                booking: None,
            }),
            txn(ymd(2024, 6, 1), &["Assets:Cash"]),
            Directive::Close(Close {
                meta: meta(),
                date: ymd(2024, 12, 31),
                account: "Assets:Cash".into(),
            }),
        ];
        assert_eq!(
            get_min_max_dates(&entries, None),
            (Some(ymd(2024, 1, 1)), Some(ymd(2024, 12, 31)))
        );
        assert_eq!(
            get_min_max_dates(&entries, Some(&["Transaction"])),
            (Some(ymd(2024, 6, 1)), Some(ymd(2024, 6, 1)))
        );
    }

    #[test]
    fn active_years_unique_in_order() {
        let entries = vec![
            txn(ymd(2022, 1, 1), &["Assets:Cash"]),
            txn(ymd(2022, 5, 1), &["Assets:Cash"]),
            txn(ymd(2023, 2, 1), &["Assets:Cash"]),
            txn(ymd(2024, 3, 1), &["Assets:Cash"]),
        ];
        assert_eq!(get_active_years(&entries), vec![2022, 2023, 2024]);
    }

    #[test]
    fn account_open_close_keeps_earliest() {
        let entries = vec![
            Directive::Open(Open {
                meta: meta(),
                date: ymd(2024, 1, 1),
                account: "Assets:Cash".into(),
                currencies: None,
                booking: None,
            }),
            Directive::Open(Open {
                meta: meta(),
                date: ymd(2024, 6, 1),
                account: "Assets:Cash".into(),
                currencies: None,
                booking: None,
            }),
            Directive::Close(Close {
                meta: meta(),
                date: ymd(2024, 12, 31),
                account: "Assets:Cash".into(),
            }),
        ];
        let map = get_account_open_close(&entries);
        let (open, close) = &map["Assets:Cash"];
        assert_eq!(open.as_ref().unwrap().date, ymd(2024, 1, 1));
        assert_eq!(close.as_ref().unwrap().date, ymd(2024, 12, 31));
    }

    #[test]
    fn commodity_directives_map() {
        let entries = vec![
            Directive::Commodity(Commodity {
                meta: meta(),
                date: ymd(2024, 1, 1),
                currency: "USD".into(),
            }),
            Directive::Commodity(Commodity {
                meta: meta(),
                date: ymd(2024, 1, 1),
                currency: "EUR".into(),
            }),
        ];
        let map = get_commodity_directives(&entries);
        assert_eq!(map.len(), 2);
        assert_eq!(map["USD"].currency, "USD");
    }

    #[test]
    fn values_meta_extracts_keys_with_default() {
        let mut kv = crate::core::data::Meta::new();
        kv.insert("name".into(), MetaValue::Str("Cash account".into()));
        let open = Directive::Open(Open {
            meta: new_metadata("test.beancount", 1, Some(&kv)),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        let mut name_to_entries: HashMap<String, Option<Directive>> = HashMap::new();
        name_to_entries.insert("Assets:Cash".into(), Some(open));
        name_to_entries.insert("Assets:Missing".into(), None);
        let result = get_values_meta(&name_to_entries, &["name"], None);
        assert_eq!(
            result["Assets:Cash"],
            vec![MetaValue::Str("Cash account".into())]
        );
        assert_eq!(result["Assets:Missing"], vec![MetaValue::None]);
    }

    #[test]
    fn balance_directive_account_collected() {
        let entries = vec![Directive::Balance(Balance {
            meta: meta(),
            date: ymd(2024, 1, 1),
            account: "Assets:Cash".into(),
            amount: amt("100.00", "USD"),
            tolerance: None,
            diff_amount: None,
        })];
        let accounts = get_accounts(&entries);
        assert!(accounts.contains("Assets:Cash"));
    }
}
