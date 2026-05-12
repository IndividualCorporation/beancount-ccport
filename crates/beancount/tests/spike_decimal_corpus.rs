#![cfg(feature = "spikes")]

use beancount::parser::spikes::decimal_corpus;
use std::path::PathBuf;

#[test]
fn rust_decimal_handles_full_example_corpus() {
    // Cargo runs tests with CWD = workspace member dir
    // (crates/beancount), so the relative hop is ../../beancount/...
    let p = PathBuf::from("../../../beancount/examples/example.beancount");
    assert!(p.exists(), "expected upstream example at {p:?}");
    let n = decimal_corpus::run(&p).expect("decimal parse failed");
    eprintln!("rust_decimal parsed {n} numeric literals from example.beancount");
    assert!(n > 1000, "fewer numbers than expected: {n}");
}
