//! Differential — Rust `bean-doctor lex` vs upstream venv `bean-doctor
//! dump-lexer`. The spike-2.3 oracle locked in the upstream byte format; this
//! test re-runs both binaries on the same temp ledger and asserts stdout
//! equality.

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
            if candidate.join(".venv/bin/bean-doctor").exists() {
                return std::fs::canonicalize(&candidate).unwrap_or(candidate);
            }
        }
    }
    PathBuf::from("/nonexistent/beancount")
}

fn upstream_bin() -> PathBuf {
    upstream_dir().join(".venv/bin/bean-doctor")
}

fn venv_present() -> bool {
    upstream_bin().exists()
}

fn rust_bin() -> PathBuf {
    assert_cmd::cargo::cargo_bin("bean-doctor")
}

#[test]
fn diff_doctor_lex_matches_upstream() {
    if !venv_present() {
        eprintln!("skip: upstream venv not found");
        return;
    }
    let input = "2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant   50.02 USD\n  Assets:Cash\n";
    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(tmp.path(), input).unwrap();

    let our_out = Command::new(rust_bin())
        .args(["lex"])
        .arg(tmp.path())
        .output()
        .expect("spawn rust bean-doctor");
    let up_out = Command::new(upstream_bin())
        .args(["dump-lexer"])
        .arg(tmp.path())
        .output()
        .expect("spawn upstream bean-doctor");

    let our_stdout = String::from_utf8_lossy(&our_out.stdout).into_owned();
    let up_stdout = String::from_utf8_lossy(&up_out.stdout).into_owned();
    assert_eq!(
        our_stdout, up_stdout,
        "stdout differs;\nrust={our_stdout:?}\nupstream={up_stdout:?}"
    );
}
