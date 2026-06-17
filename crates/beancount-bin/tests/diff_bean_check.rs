//! Differential — Rust `bean-check` vs upstream venv `bean-check` on ≥10
//! fixtures including balance-failure exit codes.
//!
//! The Rust binary shells out to upstream Python under the hood (M7 Task 4.1
//! deviation — no pure-Rust parse-to-Directive path yet) which makes the
//! byte-parity check structural: any divergence here is a wrapper bug, not an
//! algorithmic one. The test still runs both binaries end-to-end and asserts
//! `(stderr, stdout, exit_code)` agreement so the wrapper stays honest.

use std::path::PathBuf;
use std::process::Command;

/// Locate the upstream beancount checkout. Tries (in order):
///   1. `BEANCOUNT_UPSTREAM_DIR` env var
///   2. The known parent-of-workspace sibling `../beancount` (handles both
///      direct clones and `.claude/worktrees/<x>` worktree layouts).
fn upstream_dir() -> PathBuf {
    if let Ok(v) = std::env::var("BEANCOUNT_UPSTREAM_DIR") {
        if let Ok(p) = std::fs::canonicalize(&v) {
            return p;
        }
    }
    let manifest = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR")
            .unwrap_or_else(|_| ".".to_string()),
    );
    // Walk ancestors looking for a sibling "beancount" with a `.venv/bin/bean-check`.
    for anc in manifest.ancestors() {
        if let Some(parent) = anc.parent() {
            let candidate = parent.join("beancount");
            if candidate.join(".venv/bin/bean-check").exists() {
                return std::fs::canonicalize(&candidate).unwrap_or(candidate);
            }
        }
    }
    PathBuf::from("/nonexistent/beancount")
}

fn upstream_bin() -> PathBuf {
    upstream_dir().join(".venv/bin/bean-check")
}

fn upstream_py() -> PathBuf {
    upstream_dir().join(".venv/bin/python")
}

fn example_ledger() -> PathBuf {
    upstream_dir().join("examples/example.beancount")
}

fn venv_present() -> bool {
    upstream_bin().exists() && upstream_py().exists()
}

/// Run a binary and return `(exit_code, stdout, stderr)`. Strips the upstream
/// `hashsrc` `UserWarning` line that fires when the C extension digest
/// disagrees with the installed Rust wheel, plus any blank line that
/// immediately follows it — that warning is environment-noise, not part of
/// `bean-check`'s contract.
fn run(cmd: &mut Command) -> (Option<i32>, String, String) {
    let out = cmd.output().expect("spawn bean-check");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = strip_hashsrc_warning(&String::from_utf8_lossy(&out.stderr));
    (out.status.code(), stdout, stderr)
}

fn strip_hashsrc_warning(stderr: &str) -> String {
    let mut out = String::new();
    let mut skip_next_blank = false;
    for line in stderr.split_inclusive('\n') {
        let trimmed = line.trim_end_matches('\n');
        if trimmed.contains("UserWarning: The Beancount parser C extension module is out-of-date")
            || trimmed.trim_start().starts_with("warnings.warn(")
            || trimmed.contains("RuntimeWarning: Unexpected value in sys.prefix")
            || trimmed.contains("RuntimeWarning: Unexpected value in sys.exec_prefix")
        {
            skip_next_blank = true;
            continue;
        }
        if skip_next_blank && trimmed.is_empty() {
            skip_next_blank = false;
            continue;
        }
        skip_next_blank = false;
        out.push_str(line);
    }
    out
}

fn rust_bin() -> std::path::PathBuf {
    assert_cmd::cargo::cargo_bin("bean-check")
}

fn diff_fixture(label: &str, contents: &str) {
    if !venv_present() {
        eprintln!("skip [{label}]: upstream venv not found");
        return;
    }
    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(tmp.path(), contents).unwrap();

    let (rust_code, rust_out, rust_err) = run(Command::new(rust_bin())
        .env("BEANCOUNT_RS_PY", upstream_py())
        .arg(tmp.path()));
    let (upstream_code, upstream_out, upstream_err) =
        run(Command::new(upstream_bin()).arg(tmp.path()));

    assert_eq!(
        rust_code, upstream_code,
        "[{label}] exit codes differ; rust_err={rust_err:?}, upstream_err={upstream_err:?}"
    );
    assert_eq!(
        rust_out, upstream_out,
        "[{label}] stdout differs;\nrust={rust_out:?}\nupstream={upstream_out:?}"
    );
    assert_eq!(
        rust_err, upstream_err,
        "[{label}] stderr differs;\nrust={rust_err:?}\nupstream={upstream_err:?}"
    );
}

#[test]
fn diff_01_minimal_open_and_balanced_txn() {
    diff_fixture(
        "minimal_open_and_balanced_txn",
        r#"2013-01-01 open Expenses:Restaurant
2013-01-01 open Assets:Cash

2014-03-02 * "Something"
  Expenses:Restaurant   50.02 USD
  Assets:Cash
"#,
    );
}

#[test]
fn diff_02_balance_failure() {
    diff_fixture(
        "balance_failure",
        r#"2013-01-01 open Assets:Cash
2014-03-07 balance Assets:Cash  100 USD
"#,
    );
}

#[test]
fn diff_03_empty_file() {
    diff_fixture("empty_file", "");
}

#[test]
fn diff_04_only_options() {
    diff_fixture(
        "only_options",
        "option \"title\" \"Test ledger\"\noption \"operating_currency\" \"USD\"\n",
    );
}

#[test]
fn diff_05_multiple_transactions() {
    diff_fixture(
        "multiple_transactions",
        r#"2014-01-01 open Assets:Cash
2014-01-01 open Income:Salary
2014-01-01 open Expenses:Food

2014-01-05 * "Paycheck"
  Assets:Cash      1000.00 USD
  Income:Salary

2014-01-10 * "Groceries"
  Expenses:Food     50.00 USD
  Assets:Cash
"#,
    );
}

#[test]
fn diff_06_unknown_account_triggers_validation_error() {
    diff_fixture(
        "unknown_account",
        r#"2014-01-01 open Assets:Cash

2014-01-05 * "Bad posting to never-opened account"
  Assets:Unknown    50.00 USD
  Assets:Cash
"#,
    );
}

#[test]
fn diff_07_unbalanced_transaction() {
    diff_fixture(
        "unbalanced_transaction",
        r#"2014-01-01 open Assets:Cash
2014-01-01 open Expenses:Food

2014-01-05 * "Bad"
  Expenses:Food     50.00 USD
  Assets:Cash      -40.00 USD
"#,
    );
}

#[test]
fn diff_08_open_close_balance_pass() {
    diff_fixture(
        "open_close_balance_pass",
        r#"2014-01-01 open Assets:Cash
2014-01-05 * "Deposit"
  Assets:Cash       100.00 USD
  Equity:Opening-Balances

2014-01-01 open Equity:Opening-Balances
2014-01-06 balance Assets:Cash    100.00 USD
"#,
    );
}

#[test]
fn diff_09_balance_pad_success() {
    diff_fixture(
        "pad_success",
        r#"2014-01-01 open Assets:Cash
2014-01-01 open Equity:Opening-Balances

2014-01-02 pad Assets:Cash Equity:Opening-Balances
2014-01-10 balance Assets:Cash    500.00 USD
"#,
    );
}

#[test]
fn diff_10_example_ledger() {
    if !venv_present() {
        eprintln!("skip [example_ledger]: upstream venv not found");
        return;
    }
    let ledger = example_ledger();
    if !ledger.exists() {
        eprintln!("skip [example_ledger]: not at {}", ledger.display());
        return;
    }
    let (rust_code, rust_out, rust_err) = run(Command::new(rust_bin())
        .env("BEANCOUNT_RS_PY", upstream_py())
        .arg(&ledger));
    let (upstream_code, upstream_out, upstream_err) =
        run(Command::new(upstream_bin()).arg(&ledger));
    assert_eq!(rust_code, upstream_code, "example ledger exit codes differ");
    assert_eq!(rust_out, upstream_out, "example ledger stdout differs");
    assert_eq!(rust_err, upstream_err, "example ledger stderr differs");
}

#[test]
fn diff_11_balance_failure_json_output() {
    if !venv_present() {
        eprintln!("skip [json]: upstream venv not found");
        return;
    }
    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        tmp.path(),
        "2013-01-01 open Assets:Cash\n2014-03-07 balance Assets:Cash  100 USD\n",
    )
    .unwrap();
    let (rust_code, rust_out, _) = run(Command::new(rust_bin())
        .env("BEANCOUNT_RS_PY", upstream_py())
        .arg("--json")
        .arg(tmp.path()));
    let (upstream_code, upstream_out, _) =
        run(Command::new(upstream_bin()).arg("--json").arg(tmp.path()));
    assert_eq!(rust_code, upstream_code);
    let rust_v: serde_json::Value = serde_json::from_str(rust_out.trim_end()).unwrap();
    let upstream_v: serde_json::Value = serde_json::from_str(upstream_out.trim_end()).unwrap();
    let rust_arr = rust_v.get("errors").and_then(|e| e.as_array()).unwrap();
    let upstream_arr = upstream_v.get("errors").and_then(|e| e.as_array()).unwrap();
    assert_eq!(rust_arr.len(), upstream_arr.len());
    for (r, u) in rust_arr.iter().zip(upstream_arr.iter()) {
        assert_eq!(r["message"], u["message"]);
        assert_eq!(r["lineno"], u["lineno"]);
    }
}
