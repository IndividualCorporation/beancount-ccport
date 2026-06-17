//! Port of `beancount/scripts/example.py` — synthetic ledger generator.
//!
//! Scope-narrowed: produces a deterministic-from-seed ledger that loads
//! without errors. Byte parity with upstream's generator is explicitly NOT
//! a goal (upstream uses `dateutil.rrule` and Python `random.shuffle` which
//! don't have deterministic Rust equivalents).

use chrono::NaiveDate;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

pub struct ExampleOptions {
    pub date_begin: NaiveDate,
    pub date_end: NaiveDate,
    pub date_birth: NaiveDate,
    pub seed: u64,
    pub reformat: bool,
}

impl Default for ExampleOptions {
    fn default() -> Self {
        Self {
            date_begin: NaiveDate::from_ymd_opt(2024, 1, 1).unwrap(),
            date_end: NaiveDate::from_ymd_opt(2026, 5, 16).unwrap(),
            date_birth: NaiveDate::from_ymd_opt(1980, 5, 12).unwrap(),
            seed: 0,
            reformat: true,
        }
    }
}

pub fn generate(opts: &ExampleOptions) -> String {
    let mut rng = ChaCha8Rng::seed_from_u64(opts.seed);
    let mut out = String::new();
    write_preamble(&mut out, opts);
    write_equity_section(&mut out, opts);
    write_banking_section(&mut out, opts, &mut rng);
    write_expense_section(&mut out, opts, &mut rng);
    write_prices_section(&mut out, opts, &mut rng);
    if opts.reformat {
        return crate::scripts::format::align_beancount(&out, None, None, None);
    }
    out
}

fn write_preamble(out: &mut String, opts: &ExampleOptions) {
    out.push_str(&format!(
        "option \"title\" \"Example Ledger\"\n\
         option \"operating_currency\" \"USD\"\n\n\
         ;; * Birth: {}\n\n",
        opts.date_birth
    ));
}

fn write_equity_section(out: &mut String, opts: &ExampleOptions) {
    let date = opts.date_begin;
    out.push_str(&format!("{date} open Equity:Opening-Balances\n"));
    out.push_str(&format!("{date} open Assets:US:BofA:Checking USD\n"));
    out.push_str(&format!("{date} open Expenses:Food:Restaurant USD\n"));
    out.push_str(&format!("{date} open Expenses:Food:Groceries USD\n"));
    out.push_str(&format!("{date} open Expenses:Transportation USD\n\n"));
    out.push_str(&format!("{date} * \"Opening Balance\"\n"));
    out.push_str("  Assets:US:BofA:Checking  10000.00 USD\n");
    out.push_str("  Equity:Opening-Balances\n\n");
}

fn write_banking_section(out: &mut String, opts: &ExampleOptions, rng: &mut ChaCha8Rng) {
    use rand::Rng;
    let mut date = opts.date_begin.succ_opt().unwrap();
    while date <= opts.date_end {
        let category_pick = rng.gen_range(0..3u8);
        let (account, narration) = match category_pick {
            0 => ("Expenses:Food:Restaurant", "Lunch"),
            1 => ("Expenses:Food:Groceries", "Groceries"),
            _ => ("Expenses:Transportation", "Bus fare"),
        };
        let amount: u32 = rng.gen_range(5..50);
        out.push_str(&format!(
            "{date} * \"{narration}\"\n  {account}  {amount}.00 USD\n  Assets:US:BofA:Checking\n\n",
        ));
        date = date
            .checked_add_signed(chrono::Duration::days(rng.gen_range(2..10) as i64))
            .unwrap_or(opts.date_end);
        if date > opts.date_end {
            break;
        }
    }
}

fn write_expense_section(_out: &mut String, _opts: &ExampleOptions, _rng: &mut ChaCha8Rng) {}

fn write_prices_section(_out: &mut String, _opts: &ExampleOptions, _rng: &mut ChaCha8Rng) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::builder::mock::MockBuilder;
    use crate::parser::layout::Layout;
    use crate::parser::parser::grammar;

    #[test]
    fn deterministic_for_same_seed() {
        let opts1 = ExampleOptions {
            seed: 42,
            ..ExampleOptions::default()
        };
        let opts2 = ExampleOptions {
            seed: 42,
            ..ExampleOptions::default()
        };
        assert_eq!(generate(&opts1), generate(&opts2));
    }

    #[test]
    fn different_for_different_seed() {
        let opts1 = ExampleOptions {
            seed: 42,
            ..ExampleOptions::default()
        };
        let opts2 = ExampleOptions {
            seed: 43,
            ..ExampleOptions::default()
        };
        assert_ne!(generate(&opts1), generate(&opts2));
    }

    fn parses_clean(source: &str) {
        let mut b = MockBuilder::default();
        let parser = grammar::FileParser::new();
        let r = parser.parse(&mut b, "example.beancount", Layout::new(source));
        assert!(r.is_ok(), "grammar rejected generated ledger: {r:?}");
        assert!(
            b.trace.borrow().iter().any(|s| s == "store_result"),
            "expected store_result trace entry"
        );
    }

    #[test]
    fn generated_output_loads_without_errors() {
        let opts = ExampleOptions {
            seed: 1,
            ..ExampleOptions::default()
        };
        let output = generate(&opts);
        parses_clean(&output);
    }

    #[test]
    fn generated_output_with_birth_date_loads_without_errors() {
        let opts = ExampleOptions {
            seed: 2,
            date_birth: NaiveDate::from_ymd_opt(1988, 7, 1).unwrap(),
            ..ExampleOptions::default()
        };
        let output = generate(&opts);
        parses_clean(&output);
    }
}
