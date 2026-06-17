//! Oracle — the deterministic ledger that our `bean-example` generates must
//! load without errors via our own `bean-check`. This pairs the M7 Group 6
//! generator with the M7 Group 4 check binary in a single end-to-end loop.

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
            if candidate.join(".venv/bin/python").exists() {
                return std::fs::canonicalize(&candidate).unwrap_or(candidate);
            }
        }
    }
    PathBuf::from("/nonexistent/beancount")
}

fn upstream_py() -> PathBuf {
    upstream_dir().join(".venv/bin/python")
}

fn venv_present() -> bool {
    upstream_py().exists()
}

#[test]
fn our_example_output_loads_via_our_bean_check() {
    if !venv_present() {
        eprintln!("skip: upstream venv not found");
        return;
    }
    let example = assert_cmd::cargo::cargo_bin("bean-example");
    let out = Command::new(&example)
        .args(["--seed", "1"])
        .output()
        .expect("spawn bean-example");
    assert!(out.status.success(), "bean-example failed: {:?}", out.status);
    assert!(!out.stdout.is_empty(), "bean-example produced empty ledger");

    let tmp = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(tmp.path(), &out.stdout).unwrap();

    let check = assert_cmd::cargo::cargo_bin("bean-check");
    let check_status = Command::new(&check)
        .env("BEANCOUNT_RS_PY", upstream_py())
        .arg(tmp.path())
        .status()
        .expect("spawn bean-check");
    assert!(
        check_status.success(),
        "generated ledger failed bean-check (exit {:?})",
        check_status.code()
    );
}
