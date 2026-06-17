//! Port of `beancount/core/inventory.py::Inventory`.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::core::amount::Amount;
use crate::core::number::{same_sign, ZERO};
use crate::core::position::{Cost, Position};

/// Tolerance argument for `Inventory::is_small`. Mirrors upstream's accepting
/// either a scalar `Decimal` or a `dict` of currency to epsilon precision.
#[derive(Debug, Clone)]
pub enum Tolerances {
    Scalar(Decimal),
    PerCurrency(HashMap<String, Decimal>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchResult {
    Created,
    Reduced,
    Augmented,
    Ignored,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inventory {
    map: HashMap<(String, Option<Cost>), Position>,
}

impl Inventory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Port of `Inventory.add_amount`. Returns `(prev_position_before_mutation,
    /// MatchResult)`.
    pub fn add_amount(
        &mut self,
        units: Amount,
        cost: Option<Cost>,
    ) -> (Option<Position>, MatchResult) {
        let key = (units.currency.clone(), cost.clone());
        if let Some(existing) = self.map.get(&key).cloned() {
            let booking = if !same_sign(existing.units.number, units.number) {
                MatchResult::Reduced
            } else {
                MatchResult::Augmented
            };
            let number = existing.units.number + units.number;
            if number == ZERO {
                self.map.remove(&key);
            } else {
                self.map.insert(
                    key,
                    Position {
                        units: Amount::new(number, &units.currency),
                        cost: cost.clone(),
                    },
                );
            }
            (Some(existing), booking)
        } else if units.number == ZERO {
            (None, MatchResult::Ignored)
        } else {
            self.map.insert(
                key,
                Position {
                    units: units.clone(),
                    cost: cost.clone(),
                },
            );
            (None, MatchResult::Created)
        }
    }

    pub fn add_position(&mut self, pos: &Position) -> (Option<Position>, MatchResult) {
        self.add_amount(pos.units.clone(), pos.cost.clone())
    }

    /// Port of `Inventory.__iadd__(other)` — add every position of `other` into
    /// `self`. Used by `realization::compute_balance` to fold subtree balances.
    pub fn add_inventory(&mut self, other: &Inventory) {
        for pos in other.iter() {
            self.add_position(pos);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Position> {
        self.map.values()
    }

    /// Mirror of `Inventory.is_reduced_by(ramount)`.
    pub fn is_reduced_by(&self, ramount: &Amount) -> bool {
        if ramount.number == ZERO {
            return false;
        }
        for pos in self.iter() {
            if pos.units.currency == ramount.currency
                && !same_sign(pos.units.number, ramount.number)
            {
                return true;
            }
        }
        false
    }

    pub fn is_mixed(&self) -> bool {
        let mut signs: HashMap<String, bool> = HashMap::new();
        for pos in self.iter() {
            let sign = pos.units.number >= ZERO;
            match signs.get(pos.units.currency.as_str()) {
                Some(prev) if *prev != sign => return true,
                None => {
                    signs.insert(pos.units.currency.clone(), sign);
                }
                _ => {}
            }
        }
        false
    }

    pub fn currencies(&self) -> HashSet<String> {
        self.map.keys().map(|(c, _)| c.clone()).collect()
    }

    pub fn cost_currencies(&self) -> HashSet<String> {
        self.map
            .keys()
            .filter_map(|(_, c)| c.as_ref().map(|c| c.currency.clone()))
            .collect()
    }

    /// Port of `Inventory.__neg__`.
    pub fn neg(&self) -> Inventory {
        let mut inv = Inventory::new();
        for (key, pos) in &self.map {
            inv.map.insert(key.clone(), pos.negated());
        }
        inv
    }

    /// Port of `Inventory.__abs__`.
    pub fn abs(&self) -> Inventory {
        let mut inv = Inventory::new();
        for ((_, cost), pos) in &self.map {
            let units = pos.units.abs();
            inv.map.insert(
                (units.currency.clone(), cost.clone()),
                Position {
                    units,
                    cost: cost.clone(),
                },
            );
        }
        inv
    }

    /// Port of `Inventory.__mul__`.
    pub fn mul(&self, scalar: Decimal) -> Inventory {
        let mut inv = Inventory::new();
        for (key, pos) in &self.map {
            inv.map.insert(
                key.clone(),
                Position {
                    units: pos.units.mul_decimal(scalar),
                    cost: pos.cost.clone(),
                },
            );
        }
        inv
    }

    /// Port of `Inventory.split`. Groups positions by their unit currency.
    pub fn split(&self) -> HashMap<String, Inventory> {
        let mut per_currency: HashMap<String, Inventory> = HashMap::new();
        for pos in self.iter() {
            per_currency
                .entry(pos.units.currency.clone())
                .or_default()
                .add_position(pos);
        }
        per_currency
    }

    /// Port of `Inventory.segregate_units`. Buckets positions whose unit
    /// currency is in `keep`, with everything else under the `None` key.
    pub fn segregate_units(&self, keep: &[&str]) -> HashMap<Option<String>, Inventory> {
        let mut per_currency: HashMap<Option<String>, Inventory> = HashMap::new();
        for currency in keep {
            per_currency
                .entry(Some((*currency).to_string()))
                .or_default();
        }
        per_currency.entry(None).or_default();
        for pos in self.iter() {
            let currency = pos.units.currency.as_str();
            let key = if keep.contains(&currency) {
                Some(currency.to_string())
            } else {
                None
            };
            per_currency.entry(key).or_default().add_position(pos);
        }
        per_currency
    }

    /// Port of `Inventory.get_currency_units`. Sums the units of all positions
    /// in the given currency.
    pub fn get_currency_units(&self, currency: &str) -> Amount {
        let mut total = ZERO;
        for pos in self.iter() {
            if pos.units.currency == currency {
                total += pos.units.number;
            }
        }
        Amount::new(total, currency)
    }

    /// Port of `Inventory.currency_pairs`.
    pub fn currency_pairs(&self) -> BTreeSet<(String, Option<String>)> {
        self.iter()
            .map(|pos| {
                (
                    pos.units.currency.clone(),
                    pos.cost.as_ref().map(|c| c.currency.clone()),
                )
            })
            .collect()
    }

    /// Port of `Inventory.get_only_position`. Returns the sole position, `None`
    /// if empty. Panics (like upstream's `AssertionError`) if there is more
    /// than one.
    pub fn get_only_position(&self) -> Option<Position> {
        match self.map.len() {
            0 => None,
            1 => self.map.values().next().cloned(),
            _ => panic!("Inventory has more than one expected position"),
        }
    }

    /// Port of `Inventory.is_small`.
    pub fn is_small(&self, tolerances: &Tolerances) -> bool {
        match tolerances {
            Tolerances::PerCurrency(map) => {
                for pos in self.iter() {
                    let tolerance = map.get(&pos.units.currency).copied().unwrap_or(ZERO);
                    if pos.units.number.abs() > tolerance {
                        return false;
                    }
                }
                true
            }
            Tolerances::Scalar(tolerance) => {
                !self.iter().any(|pos| pos.units.number.abs() > *tolerance)
            }
        }
    }

    /// Port of `Inventory.reduce`. Maps each position through `reducer` and
    /// re-accumulates the resulting amounts into a fresh inventory.
    pub fn reduce<F: Fn(&Position) -> Amount>(&self, reducer: F) -> Inventory {
        let mut inv = Inventory::new();
        for pos in self.iter() {
            inv.add_amount(reducer(pos), None);
        }
        inv
    }

    /// Port of `Inventory.average`. Averages all lots of the same
    /// currency-pair together, using the minimum lot date.
    pub fn average(&self) -> Inventory {
        let mut groups: HashMap<(String, Option<String>), Vec<&Position>> = HashMap::new();
        for pos in self.iter() {
            let key = (
                pos.units.currency.clone(),
                pos.cost.as_ref().map(|c| c.currency.clone()),
            );
            groups.entry(key).or_default().push(pos);
        }

        let mut average_inventory = Inventory::new();
        for ((currency, cost_currency), positions) in groups {
            let total_units: Decimal = positions.iter().map(|p| p.units.number).sum();
            if total_units == ZERO {
                continue;
            }
            let units_amount = Amount::new(total_units, &currency);

            let cost = if let Some(cost_currency) = cost_currency {
                let total_cost: Decimal = positions
                    .iter()
                    .map(|p| match &p.cost {
                        Some(c) => c.number * p.units.number,
                        None => p.units.number,
                    })
                    .sum();
                let cost_number = total_cost / total_units;
                let mut min_date: Option<NaiveDate> = None;
                for pos in &positions {
                    if let Some(c) = &pos.cost {
                        if c.date != NaiveDate::default() {
                            min_date = Some(match min_date {
                                Some(d) => d.min(c.date),
                                None => c.date,
                            });
                        }
                    }
                }
                Some(Cost {
                    number: cost_number,
                    currency: cost_currency,
                    date: min_date.unwrap_or_default(),
                    label: None,
                })
            } else {
                None
            };

            average_inventory.add_amount(units_amount, cost);
        }

        average_inventory
    }

    /// Port of `Inventory.__lt__`. Lexicographic comparison of the sorted
    /// position lists.
    pub fn lt(&self, other: &Inventory) -> bool {
        let mut a: Vec<&Position> = self.iter().collect();
        let mut b: Vec<&Position> = other.iter().collect();
        a.sort();
        b.sort();
        a < b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn empty_inventory() {
        let inv = Inventory::new();
        assert!(inv.is_empty());
    }

    #[test]
    fn add_amount_creates_new_position() {
        let mut inv = Inventory::new();
        let (prev, res) = inv.add_amount(Amount::new(d("100"), "USD"), None);
        assert!(prev.is_none());
        assert_eq!(res, MatchResult::Created);
        assert!(!inv.is_empty());
    }

    #[test]
    fn add_amount_augments_same_key() {
        let mut inv = Inventory::new();
        inv.add_amount(Amount::new(d("100"), "USD"), None);
        let (prev, res) = inv.add_amount(Amount::new(d("50"), "USD"), None);
        assert!(prev.is_some());
        assert_eq!(res, MatchResult::Augmented);
    }

    #[test]
    fn add_amount_reduces_opposite_sign() {
        let mut inv = Inventory::new();
        inv.add_amount(Amount::new(d("100"), "USD"), None);
        let (_, res) = inv.add_amount(Amount::new(d("-30"), "USD"), None);
        assert_eq!(res, MatchResult::Reduced);
    }

    #[test]
    fn add_amount_zero_to_empty_is_ignored() {
        let mut inv = Inventory::new();
        let (_, res) = inv.add_amount(Amount::new(d("0"), "USD"), None);
        assert_eq!(res, MatchResult::Ignored);
        assert!(inv.is_empty());
    }

    #[test]
    fn add_amount_to_zero_removes_position() {
        let mut inv = Inventory::new();
        inv.add_amount(Amount::new(d("100"), "USD"), None);
        inv.add_amount(Amount::new(d("-100"), "USD"), None);
        assert!(inv.is_empty());
    }

    #[test]
    fn keys_distinguished_by_cost() {
        let mut inv = Inventory::new();
        let c1 = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            label: None,
        };
        let c2 = Cost {
            number: d("101"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 2).unwrap(),
            label: None,
        };
        inv.add_amount(Amount::new(d("1"), "HOOL"), Some(c1.clone()));
        inv.add_amount(Amount::new(d("1"), "HOOL"), Some(c2.clone()));
        assert_eq!(inv.len(), 2);
    }

    #[test]
    fn is_reduced_by_opposite_sign() {
        let mut inv = Inventory::new();
        inv.add_amount(Amount::new(d("100"), "USD"), None);
        assert!(inv.is_reduced_by(&Amount::new(d("-30"), "USD")));
        assert!(!inv.is_reduced_by(&Amount::new(d("30"), "USD")));
        assert!(!inv.is_reduced_by(&Amount::new(d("-30"), "CAD")));
    }

    #[test]
    fn is_mixed_detects_pos_and_neg_lots() {
        let mut inv = Inventory::new();
        let c1 = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            label: None,
        };
        let c2 = Cost {
            number: d("101"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 2).unwrap(),
            label: None,
        };
        inv.add_amount(Amount::new(d("5"), "HOOL"), Some(c1));
        inv.add_amount(Amount::new(d("-3"), "HOOL"), Some(c2));
        assert!(inv.is_mixed());
    }

    #[test]
    fn currencies_and_cost_currencies() {
        let mut inv = Inventory::new();
        let c = Cost {
            number: d("100"),
            currency: "USD".into(),
            date: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            label: None,
        };
        inv.add_amount(Amount::new(d("5"), "HOOL"), Some(c));
        inv.add_amount(Amount::new(d("100"), "USD"), None);
        let curs = inv.currencies();
        assert!(curs.contains("HOOL"));
        assert!(curs.contains("USD"));
        let cost_curs = inv.cost_currencies();
        assert_eq!(cost_curs.len(), 1);
        assert!(cost_curs.contains("USD"));
    }

    #[test]
    fn add_position_delegates_to_add_amount() {
        let mut inv = Inventory::new();
        let pos = Position {
            units: Amount::new(d("10"), "USD"),
            cost: None,
        };
        let (_, res) = inv.add_position(&pos);
        assert_eq!(res, MatchResult::Created);
    }

    #[test]
    fn clone_is_deep() {
        let mut inv = Inventory::new();
        inv.add_amount(Amount::new(d("100"), "USD"), None);
        let clone = inv.clone();
        inv.add_amount(Amount::new(d("50"), "USD"), None);
        assert_eq!(clone.len(), 1);
        assert_eq!(inv.len(), 1);
        let clone_units: Decimal = clone.iter().next().unwrap().units.number;
        assert_eq!(clone_units, d("100"));
    }

    // --- Group 7: helpers ---

    fn cost(number: &str, currency: &str, date: Option<(i32, u32, u32)>) -> Cost {
        Cost {
            number: d(number),
            currency: currency.into(),
            date: match date {
                Some((y, m, dd)) => NaiveDate::from_ymd_opt(y, m, dd).unwrap(),
                None => NaiveDate::default(),
            },
            label: None,
        }
    }

    fn from_positions(positions: &[Position]) -> Inventory {
        let mut inv = Inventory::new();
        for p in positions {
            inv.add_position(p);
        }
        inv
    }

    fn pos(number: &str, currency: &str, cost: Option<Cost>) -> Position {
        Position {
            units: Amount::new(d(number), currency),
            cost,
        }
    }

    fn sorted_units(inv: &Inventory) -> Vec<(Decimal, String)> {
        let mut v: Vec<(Decimal, String)> = inv
            .iter()
            .map(|p| (p.units.number, p.units.currency.clone()))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn op_neg() {
        let inv = from_positions(&[
            pos("1.50", "JPY", None),
            pos("1.51", "USD", None),
            pos("1.52", "CAD", None),
        ]);
        let ninv = inv.neg();
        assert_eq!(
            sorted_units(&ninv),
            vec![
                (d("-1.52"), "CAD".into()),
                (d("-1.51"), "USD".into()),
                (d("-1.50"), "JPY".into()),
            ]
        );
        assert_eq!(sorted_units(&ninv.neg()), sorted_units(&inv));
    }

    #[test]
    fn op_neg_keeps_cost() {
        let c = cost("100", "USD", Some((2024, 1, 1)));
        let inv = from_positions(&[pos("5", "HOOL", Some(c.clone()))]);
        let ninv = inv.neg();
        let p = ninv.iter().next().unwrap();
        assert_eq!(p.units.number, d("-5"));
        assert_eq!(p.cost.as_ref().unwrap(), &c);
    }

    #[test]
    fn op_abs() {
        let inv = from_positions(&[
            pos("3.50", "USD", None),
            pos("-1.52", "CAD", None),
        ]);
        let a = inv.abs();
        assert_eq!(
            sorted_units(&a),
            vec![(d("1.52"), "CAD".into()), (d("3.50"), "USD".into())]
        );
    }

    #[test]
    fn op_mul() {
        let inv = from_positions(&[
            pos("10", "HOOL", Some(cost("1.11", "USD", None))),
            pos("2.22", "CAD", None),
        ]);
        let inv2 = inv.mul(d("3"));
        assert_eq!(
            sorted_units(&inv2),
            vec![(d("6.66"), "CAD".into()), (d("30"), "HOOL".into())]
        );
        let hool = inv2
            .iter()
            .find(|p| p.units.currency == "HOOL")
            .unwrap();
        assert_eq!(hool.cost.as_ref().unwrap().number, d("1.11"));
    }

    #[test]
    fn get_only_position_returns_sole() {
        let inv = from_positions(&[pos("10", "HOOL", Some(cost("1.11", "USD", None)))]);
        assert_eq!(inv.get_only_position().unwrap().units, Amount::new(d("10"), "HOOL"));
    }

    #[test]
    fn get_only_position_empty_is_none() {
        let inv = Inventory::new();
        assert!(inv.get_only_position().is_none());
    }

    #[test]
    #[should_panic]
    fn get_only_position_multiple_panics() {
        let inv = from_positions(&[
            pos("10", "HOOL", Some(cost("1.11", "USD", None))),
            pos("2.22", "CAD", None),
        ]);
        inv.get_only_position();
    }

    #[test]
    fn get_currency_units_sums() {
        let inv = from_positions(&[
            pos("40.50", "JPY", None),
            pos("40.51", "USD", Some(cost("1.01", "CAD", None))),
            pos("40.52", "CAD", None),
        ]);
        assert_eq!(inv.get_currency_units("JPY"), Amount::new(d("40.50"), "JPY"));
        assert_eq!(inv.get_currency_units("USD"), Amount::new(d("40.51"), "USD"));
        assert_eq!(inv.get_currency_units("CAD"), Amount::new(d("40.52"), "CAD"));
        assert_eq!(inv.get_currency_units("AUD"), Amount::new(d("0"), "AUD"));
    }

    #[test]
    fn segregate_units_buckets() {
        let inv = from_positions(&[
            pos("2.2", "HOOL", Some(cost("532.43", "USD", None))),
            pos("2.3", "HOOL", Some(cost("564.00", "USD", Some((2015, 7, 14))))),
            pos("3.41", "CAD", None),
            pos("101.20", "USD", None),
        ]);
        let map = inv.segregate_units(&["HOOL", "USD", "EUR"]);
        assert_eq!(sorted_units(&map[&None]), vec![(d("3.41"), "CAD".into())]);
        assert_eq!(
            sorted_units(&map[&Some("USD".to_string())]),
            vec![(d("101.20"), "USD".into())]
        );
        assert!(map[&Some("EUR".to_string())].is_empty());
        assert_eq!(map[&Some("HOOL".to_string())].len(), 2);
    }

    #[test]
    fn split_groups_by_currency() {
        let inv = from_positions(&[
            pos("2.2", "HOOL", Some(cost("532.43", "USD", None))),
            pos("2.3", "HOOL", Some(cost("564.00", "USD", Some((2015, 7, 14))))),
            pos("3.41", "CAD", None),
            pos("101.20", "USD", None),
        ]);
        let map = inv.split();
        assert_eq!(map.len(), 3);
        assert_eq!(sorted_units(&map["CAD"]), vec![(d("3.41"), "CAD".into())]);
        assert_eq!(sorted_units(&map["USD"]), vec![(d("101.20"), "USD".into())]);
        assert_eq!(map["HOOL"].len(), 2);
    }

    #[test]
    fn currency_pairs_set() {
        let empty = Inventory::new();
        assert!(empty.currency_pairs().is_empty());

        let inv = from_positions(&[
            pos("40", "USD", Some(cost("1.01", "CAD", None))),
            pos("40", "USD", None),
        ]);
        let pairs = inv.currency_pairs();
        assert!(pairs.contains(&("USD".to_string(), Some("CAD".to_string()))));
        assert!(pairs.contains(&("USD".to_string(), None)));
        assert_eq!(pairs.len(), 2);
    }

    #[test]
    fn is_small_scalar() {
        let inv = from_positions(&[
            pos("1.50", "JPY", None),
            pos("1.51", "USD", None),
            pos("1.52", "CAD", None),
        ]);
        for inv in [inv.clone(), inv.neg()] {
            assert!(!inv.is_small(&Tolerances::Scalar(d("1.49"))));
            assert!(!inv.is_small(&Tolerances::Scalar(d("1.50"))));
            assert!(inv.is_small(&Tolerances::Scalar(d("1.52"))));
            assert!(inv.is_small(&Tolerances::Scalar(d("1.53"))));
        }
    }

    #[test]
    fn is_small_dict() {
        let inv = from_positions(&[
            pos("0.03", "JPY", None),
            pos("0.003", "USD", None),
        ]);
        let tol = |pairs: &[(&str, &str)]| {
            Tolerances::PerCurrency(
                pairs
                    .iter()
                    .map(|(c, n)| (c.to_string(), d(n)))
                    .collect(),
            )
        };
        for inv in [inv.clone(), inv.neg()] {
            assert!(inv.is_small(&tol(&[("JPY", "0.05"), ("USD", "0.005")])));
            assert!(!inv.is_small(&tol(&[("JPY", "0.005"), ("USD", "0.0005")])));
            assert!(inv.is_small(&tol(&[("JPY", "0.03"), ("USD", "0.003")])));
            assert!(!inv.is_small(&tol(&[("JPY", "0.02999999999999"), ("USD", "0.003")])));
            // Missing precisions default to ZERO.
            assert!(!inv.is_small(&tol(&[("JPY", "0.05")])));
            // Extra precisions are harmless.
            assert!(inv.is_small(&tol(&[("JPY", "0.05"), ("USD", "0.005"), ("CAD", "0.0005")])));
            // No precisions at all.
            assert!(!inv.is_small(&tol(&[])));
        }
    }

    #[test]
    fn reduce_coalesces_units() {
        let get_units = |p: &Position| p.units.clone();
        let inv = from_positions(&[
            pos("2", "HOOL", Some(cost("400", "USD", None))),
            pos("3", "HOOL", Some(cost("410", "USD", None))),
        ]);
        let reduced = inv.reduce(get_units);
        assert_eq!(sorted_units(&reduced), vec![(d("5"), "HOOL".into())]);

        let inv = from_positions(&[
            pos("2", "HOOL", Some(cost("400", "USD", None))),
            pos("-3", "HOOL", Some(cost("410", "USD", None))),
        ]);
        assert_eq!(
            sorted_units(&inv.reduce(get_units)),
            vec![(d("-1"), "HOOL".into())]
        );
    }

    #[test]
    fn reduce_get_cost() {
        let get_cost = |p: &Position| match &p.cost {
            Some(c) => Amount::new(c.number * p.units.number, &c.currency),
            None => p.units.clone(),
        };
        let inv = from_positions(&[
            pos("40.50", "USD", None),
            pos("40.50", "USD", Some(cost("1.10", "CAD", None))),
            pos("40.50", "USD", Some(cost("1.10", "CAD", Some((2012, 1, 1))))),
            pos("50.00", "CAD", None),
        ]);
        let reduced = inv.reduce(get_cost);
        assert_eq!(
            sorted_units(&reduced),
            vec![(d("40.50"), "USD".into()), (d("139.100"), "CAD".into())]
        );
    }

    #[test]
    fn average_identity_no_aggregation() {
        let inv = from_positions(&[
            pos("40.50", "JPY", None),
            pos("40.51", "USD", Some(cost("1.01", "CAD", None))),
            pos("40.52", "CAD", None),
        ]);
        assert_eq!(sorted_units(&inv.average()), sorted_units(&inv));
    }

    #[test]
    fn average_aggregates_same_pair() {
        let inv = from_positions(&[
            pos("40", "USD", Some(cost("1.01", "CAD", None))),
            pos("40", "USD", Some(cost("1.02", "CAD", None))),
        ]);
        let avg = inv.average();
        assert_eq!(avg.len(), 1);
        let p = avg.iter().next().unwrap();
        assert_eq!(p.units, Amount::new(d("80"), "USD"));
        assert_eq!(p.cost.as_ref().unwrap().number, d("1.015"));
        assert_eq!(p.cost.as_ref().unwrap().currency, "CAD");
    }

    #[test]
    fn average_more_units() {
        let inv = from_positions(&[
            pos("2", "HOOL", Some(cost("500", "USD", None))),
            pos("3", "HOOL", Some(cost("520", "USD", None))),
            pos("4", "HOOL", Some(cost("530", "USD", None))),
        ]);
        let avg = inv.average();
        let p = avg.iter().next().unwrap();
        assert_eq!(p.units, Amount::new(d("9"), "HOOL"));
        assert_eq!(p.cost.as_ref().unwrap().number, d("520"));
    }

    #[test]
    fn average_zero_units_skipped() {
        let mut inv = from_positions(&[pos("2", "HOOL", Some(cost("500", "USD", None)))]);
        inv.add_amount(
            Amount::new(d("-2"), "HOOL"),
            Some(cost("500", "USD", None)),
        );
        assert!(inv.average().is_empty());
    }

    #[test]
    fn op_lt_equal_inventories_not_less() {
        let inv1 = from_positions(&[pos("100", "USD", None), pos("100", "CAD", None)]);
        let inv2 = from_positions(&[pos("100", "CAD", None), pos("100", "USD", None)]);
        assert!(!inv1.lt(&inv2));
        assert!(!inv2.lt(&inv1));
    }

    #[test]
    fn op_lt_orders_by_position() {
        let inv1 = from_positions(&[pos("100", "USD", None), pos("100", "CAD", None)]);
        let inv3 = from_positions(&[pos("200", "USD", None), pos("100", "CAD", None)]);
        assert!(inv1.lt(&inv3));
        assert!(!inv3.lt(&inv1));

        let inv4 = from_positions(&[pos("100", "USD", None), pos("100", "JPY", None)]);
        assert!(inv4.lt(&inv1));
    }
}
