//! Smoke — every Rust binary runs to completion on the canonical
//! `examples/example.beancount` ledger (or seedable input for bean-example).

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
            if candidate.join("examples/example.beancount").exists() {
                return std::fs::canonicalize(&candidate).unwrap_or(candidate);
            }
        }
    }
    PathBuf::from("/nonexistent/beancount")
}

fn ledger() -> PathBuf {
    upstream_dir().join("examples/example.beancount")
}

fn upstream_py() -> PathBuf {
    upstream_dir().join(".venv/bin/python")
}

fn ledger_present() -> bool {
    ledger().exists()
}

#[test]
fn bean_check_exits_0() {
    if !ledger_present() {
        eprintln!("skip: example ledger not found");
        return;
    }
    let bin = assert_cmd::cargo::cargo_bin("bean-check");
    let status = Command::new(&bin)
        .env("BEANCOUNT_RS_PY", upstream_py())
        .arg(ledger())
        .status()
        .expect("spawn bean-check");
    assert!(status.success(), "bean-check exited {:?}", status.code());
}

#[test]
fn bean_format_runs_without_panic() {
    if !ledger_present() {
        eprintln!("skip: example ledger not found");
        return;
    }
    let bin = assert_cmd::cargo::cargo_bin("bean-format");
    let status = Command::new(&bin)
        .arg(ledger())
        .status()
        .expect("spawn bean-format");
    assert!(status.success(), "bean-format exited {:?}", status.code());
}

#[test]
fn bean_doctor_lex_runs_without_panic() {
    if !ledger_present() {
        eprintln!("skip: example ledger not found");
        return;
    }
    let bin = assert_cmd::cargo::cargo_bin("bean-doctor");
    let status = Command::new(&bin)
        .args(["lex"])
        .arg(ledger())
        .status()
        .expect("spawn bean-doctor lex");
    assert!(
        status.success(),
        "bean-doctor lex exited {:?}",
        status.code()
    );
}

#[test]
fn bean_doctor_print_options_runs_without_panic() {
    if !ledger_present() {
        eprintln!("skip: example ledger not found");
        return;
    }
    let bin = assert_cmd::cargo::cargo_bin("bean-doctor");
    let status = Command::new(&bin)
        .env("BEANCOUNT_RS_PY", upstream_py())
        .args(["print-options"])
        .arg(ledger())
        .status()
        .expect("spawn bean-doctor print-options");
    assert!(
        status.success(),
        "bean-doctor print-options exited {:?}",
        status.code()
    );
}

#[test]
fn bean_example_seeded_runs_without_panic() {
    let bin = assert_cmd::cargo::cargo_bin("bean-example");
    let status = Command::new(&bin)
        .args(["--seed", "0"])
        .status()
        .expect("spawn bean-example");
    assert!(
        status.success(),
        "bean-example --seed 0 exited {:?}",
        status.code()
    );
}
