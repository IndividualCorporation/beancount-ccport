//! Differential — Rust `bean-format` vs upstream venv `bean-format` on the
//! 9 docfile fixtures lifted verbatim from `beancount/scripts/format_test.py`.
//! Each test writes the same input to a tempfile, runs both binaries, and
//! asserts byte-equal stdout.

use std::path::PathBuf;
use std::process::Command;

fn upstream_dir() -> PathBuf {
    if let Ok(v) = std::env::var("BEANCOUNT_UPSTREAM_DIR") {
        if let Ok(p) = std::fs::canonicalize(&v) {
            return p;
        }
    }
    let manifest = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string()),
    );
    for anc in manifest.ancestors() {
        if let Some(parent) = anc.parent() {
            let candidate = parent.join("beancount");
            if candidate.join(".venv/bin/bean-format").exists() {
                return std::fs::canonicalize(&candidate).unwrap_or(candidate);
            }
        }
    }
    PathBuf::from("/nonexistent/beancount")
}

fn upstream_bin() -> PathBuf {
    upstream_dir().join(".venv/bin/bean-format")
}

fn venv_present() -> bool {
    upstream_bin().exists()
}

fn rust_bin() -> PathBuf {
    assert_cmd::cargo::cargo_bin("bean-format")
}

fn diff_format(label: &str, input: &str, extra_args: &[&str]) {
    if !venv_present() {
        eprintln!("skip [{label}]: upstream venv not found");
        return;
    }
    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(tmp.path(), input).unwrap();

    let mut our_cmd = Command::new(rust_bin());
    for a in extra_args {
        our_cmd.arg(a);
    }
    our_cmd.arg(tmp.path());
    let our_out = our_cmd.output().expect("spawn rust bean-format");

    let mut up_cmd = Command::new(upstream_bin());
    for a in extra_args {
        up_cmd.arg(a);
    }
    up_cmd.arg(tmp.path());
    let up_out = up_cmd.output().expect("spawn upstream bean-format");

    let our_stdout = String::from_utf8_lossy(&our_out.stdout).into_owned();
    let up_stdout = String::from_utf8_lossy(&up_out.stdout).into_owned();
    assert_eq!(
        our_stdout, up_stdout,
        "[{label}] stdout differs;\nrust={our_stdout:?}\nupstream={up_stdout:?}"
    );
}

#[test]
fn diff_format_success_fixture() {
    let input = "\n* Section header\n\n;; Accounts (comments)\n2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant   50.02 USD\n  Assets:Cash\n\n2014-03-05 balance   Assets:Cash  -50.02 USD\n\n2014-03-10 * \"Something\"\n  Assets:Other   10 HOOL {500.23} USD ; Bla\n  Assets:Cash\n";
    diff_format("success", input, &[]);
}

#[test]
fn diff_format_align_posting_starts() {
    let input = "\n2014-03-01 * \"Something\"\n  Expenses:Restaurant   50.01 USD\n  Assets:Cash\n\n2014-03-02 * \"Something\"\n Expenses:Restaurant    50.02 USD\n    Assets:Cash\n\n2014-03-03 * \"Something\"\n  Expenses:Restaurant   50.03 USD\n  Assets:Cash\n";
    diff_format("align_posting_starts", input, &[]);
}

#[test]
fn diff_format_open_only_issue80() {
    let input = "\n2015-07-16 open Assets:BoA:checking USD\n";
    diff_format("open_only_issue80", input, &[]);
}

#[test]
fn diff_format_commas() {
    let input = "\n* Section header\n\n;; Accounts (comments)\n2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant   1,050.02 USD\n  Assets:Cash\n\n2014-03-05 balance   Assets:Cash  -1,050.02 USD\n\n2014-03-10 * \"Something\"\n  Assets:Other   10 HOOL {5,000.23 USD} ; Bla\n  Assets:Cash\n";
    diff_format("commas", input, &[]);
}

#[test]
fn diff_format_currency_issue146() {
    let input = "\n1970-01-01 open Equity:Opening-balances\n1970-01-01 open Assets:Investments\n\n2014-03-31 * \"opening\"\n  Assets:Investments                 1.23 FOO_BAR\n  Equity:Opening-balances\n";
    diff_format("currency_issue146", input, &[]);
}

#[test]
fn diff_format_fixed_width() {
    let input = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test     10.00 USD\n  Assets:Test\n";
    diff_format("fixed_width", input, &["--prefix-width=40"]);
}

#[test]
fn diff_format_fixed_column() {
    let input = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n2016-08-01 balance Assets:Test  0.00 USD\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test     10.00 USD\n  Assets:Test\n";
    diff_format("fixed_column", input, &["--currency-column=50"]);
}

#[test]
fn diff_format_metadata_issue400() {
    let input = "\n2020-01-01 open Assets:Test\n\n2020-11-10 * Test\n  payment_amount: 20.00 EUR\n  Assets:Test   10.00 EUR\n  Assets:Test  -10.00 EUR\n";
    diff_format("metadata_issue400", input, &["--currency-column=50"]);
}

#[test]
fn diff_format_parenthesized_binary_expressions() {
    let input = "\n2016-08-01 open Expenses:Test\n2016-08-01 open Assets:Test\n\n2016-08-02 * \"\" \"\"\n  Expenses:Test     10.0 USD\n  Expenses:Test (10.0/2) USD\n  Expenses:Test (10.0+2) USD\n  Expenses:Test (10.0-2) USD\n  Expenses:Test (10.0*2) USD\n  Expenses:Test (-10.0*+2) USD\n  Expenses:Test (-1,000.0*+2.0) USD\n  Assets:Test\n\n2016-08-03 balance Assets:Test 12.27 USD\n2016-08-03 balance Assets:Test (12.27 + 1.00) USD\n";
    diff_format("parenthesized_binary_expressions", input, &[]);
}
