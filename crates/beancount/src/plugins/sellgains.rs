//! Port of `beancount/plugins/sellgains.py`.

use crate::core::account_types::{get_account_type, AccountTypes};
use crate::core::amount::Amount;
use crate::core::data::{Directive, PostingCost, Posting, Transaction};
use crate::core::inventory::Inventory;
use crate::core::number::ZERO;
use crate::parser::interpolate_helpers::{
    infer_tolerances, ToleranceMode, ToleranceOptions, TolerancePosting,
};
use crate::parser::options::OptionsMap;
use rust_decimal::Decimal;
use std::collections::HashMap;

const EXTRA_TOLERANCE_MULTIPLIER: i64 = 2;

fn proceed_types(acc_types: &AccountTypes) -> [&str; 4] {
    [
        &acc_types.assets,
        &acc_types.liabilities,
        &acc_types.equity,
        &acc_types.expenses,
    ]
}

fn get_weight(posting: &Posting) -> Option<Amount> {
    let units = posting.units.as_ref()?;
    match &posting.cost {
        Some(PostingCost::Cost(c)) => {
            Some(Amount::new(units.number * c.number, &c.currency))
        }
        _ => {
            if let Some(price) = &posting.price {
                Some(Amount::new(units.number * price.number, &price.currency))
            } else {
                Some(units.clone())
            }
        }
    }
}

fn tolerance_posting<'a>(posting: &'a Posting) -> TolerancePosting<'a> {
    let cost = match &posting.cost {
        Some(PostingCost::Cost(c)) => Some(c),
        _ => None,
    };
    TolerancePosting {
        units: posting.units.as_ref(),
        cost,
        cost_spec: None,
        price: posting.price.as_ref(),
        auto_meta: false,
    }
}

fn inventory_to_map(inv: &Inventory) -> HashMap<String, Decimal> {
    let mut out = HashMap::new();
    for pos in inv.iter() {
        out.insert(pos.units.currency.clone(), pos.units.number);
    }
    out
}

fn inventory_display(inv: &Inventory) -> String {
    let mut pieces: Vec<String> = inv
        .iter()
        .map(|p| format!("{} {}", p.units.number, p.units.currency))
        .collect();
    pieces.sort();
    format!("({})", pieces.join(", "))
}

pub fn validate_sell_gains(
    entries: Vec<Directive>,
    options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut errors = Vec::new();
    let acc_types = AccountTypes::default();
    let p_types = proceed_types(&acc_types);

    let tol_options = ToleranceOptions {
        use_cost: options_map.infer_tolerance_from_cost,
        tolerance_multiplier: options_map.tolerance_multiplier,
        default_tolerances: options_map.inferred_tolerance_default.clone(),
    };

    for entry in &entries {
        let txn: &Transaction = match entry {
            Directive::Transaction(t) => t,
            _ => continue,
        };
        let postings_at_cost: Vec<&Posting> = txn
            .postings
            .iter()
            .filter(|p| matches!(p.cost, Some(PostingCost::Cost(_))))
            .collect();
        if postings_at_cost.is_empty() {
            continue;
        }
        if !postings_at_cost.iter().all(|p| p.price.is_some()) {
            continue;
        }

        let mut total_price = Inventory::new();
        let mut total_proceeds = Inventory::new();
        for posting in &txn.postings {
            if matches!(posting.cost, Some(PostingCost::Cost(_))) {
                let price = posting.price.as_ref().expect("price present");
                let units = posting.units.as_ref().expect("units present");
                let amt = Amount::new(price.number * -units.number, &price.currency);
                total_price.add_amount(amt, None);
            } else {
                let atype = get_account_type(&posting.account);
                if p_types.contains(&atype) {
                    if let Some(w) = get_weight(posting) {
                        total_proceeds.add_amount(w, None);
                    }
                }
            }
        }

        let dict_price = inventory_to_map(&total_price);
        let mut dict_proceeds = inventory_to_map(&total_proceeds);

        let tol_postings: Vec<TolerancePosting<'_>> =
            txn.postings.iter().map(tolerance_posting).collect();
        let (tolerances, _default) =
            infer_tolerances(&tol_postings, &tol_options, ToleranceMode::Max);

        let multiplier = Decimal::from(EXTRA_TOLERANCE_MULTIPLIER);
        let mut invalid = false;
        for (currency, price_number) in &dict_price {
            let tolerance =
                tolerances.get(currency).copied().unwrap_or(ZERO) * multiplier;
            let proceeds_number = dict_proceeds.remove(currency).unwrap_or(ZERO);
            let diff = (*price_number - proceeds_number).abs();
            if diff > tolerance {
                invalid = true;
                break;
            }
        }

        if invalid || !dict_proceeds.is_empty() {
            errors.push(super::PluginError {
                source: txn.meta.clone(),
                message: format!(
                    "Invalid price vs. proceeds/gains: {} vs. {}",
                    inventory_display(&total_price),
                    inventory_display(&total_proceeds)
                ),
                entry: Some(entry.clone()),
                kind: "beancount.plugins.sellgains.SellGainsError",
            });
        }
    }

    (entries, errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::data::{empty_set, new_metadata, Posting, PostingCost, Transaction};
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn ymd(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn posting(
        account: &str,
        n: &str,
        c: &str,
        cost: Option<(&str, &str)>,
        price: Option<(&str, &str)>,
    ) -> Posting {
        Posting {
            meta: None,
            account: account.into(),
            units: Some(Amount::new(d(n), c)),
            units_incomplete: None,
            cost: cost.map(|(cn, cc)| {
                PostingCost::Cost(Cost {
                    number: d(cn),
                    currency: cc.into(),
                    date: ymd(2024, 1, 1),
                    label: None,
                })
            }),
            price: price.map(|(pn, pc)| Amount::new(d(pn), pc)),
            price_incomplete: None,
            flag: None,
        }
    }

    fn txn(postings: Vec<Posting>) -> Directive {
        Directive::Transaction(Transaction {
            meta: new_metadata("<t>", 1, None),
            date: ymd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "".into(),
            tags: empty_set(),
            links: empty_set(),
            postings,
        })
    }

    #[test]
    fn matching_proceeds_passes() {
        let entries = vec![txn(vec![
            posting(
                "Assets:ESPP",
                "-81",
                "ADSK",
                Some(("26.3125", "USD")),
                Some(("26.4375", "USD")),
            ),
            posting("Assets:Cash", "2141.36", "USD", None, None),
            posting("Expenses:Fees", "0.08", "USD", None, None),
            posting("Income:PnL", "-10.0", "USD", None, None),
        ])];
        let (_, errs) = validate_sell_gains(entries, &OptionsMap::default());
        // 81 * 26.4375 = 2141.4375; proceeds = 2141.36 + 0.08 = 2141.44; diff = 0.0025 < tol.
        assert!(errs.is_empty(), "errors: {:?}", errs);
    }

    #[test]
    fn mismatched_proceeds_flagged() {
        let entries = vec![txn(vec![
            posting(
                "Assets:ESPP",
                "-81",
                "ADSK",
                Some(("26.3125", "USD")),
                Some(("26.4375", "USD")),
            ),
            posting("Assets:Cash", "1000.00", "USD", None, None),
            posting("Expenses:Fees", "0.08", "USD", None, None),
            posting("Income:PnL", "-10.0", "USD", None, None),
        ])];
        let (_, errs) = validate_sell_gains(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Invalid price vs. proceeds"));
    }

    #[test]
    fn txn_without_cost_and_price_skipped() {
        // postings have cost but no price → skipped.
        let entries = vec![txn(vec![
            posting("Assets:ESPP", "-81", "ADSK", Some(("26.3125", "USD")), None),
            posting("Assets:Cash", "2131.31", "USD", None, None),
        ])];
        let (_, errs) = validate_sell_gains(entries, &OptionsMap::default());
        assert!(errs.is_empty());
        // No cost-bearing postings at all.
        let entries = vec![txn(vec![
            posting("Assets:Cash", "100", "USD", None, None),
            posting("Income:Salary", "-100", "USD", None, None),
        ])];
        let (_, errs) = validate_sell_gains(entries, &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
