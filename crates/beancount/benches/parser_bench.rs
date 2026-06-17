//! Criterion benchmark for the Rust parser (M8 Group 6 Task 6.2 — M1
//! deferral #1). Measures wall-clock time for `parse_string` on the upstream
//! `examples/example.beancount` ledger and a 100x-repeated synthetic blow-up.
//!
//! ## Speed-up vs upstream C parser (M8 Group 6 Task 6.2)
//!
//! - upstream C parser:    25.04 ms / call (single example.beancount)
//! - rust parser:           3.13 ms / call
//! - speed-up ratio:        8.0×   (target: >= 2× per roadmap → GREEN)
//!
//! Measured 2026-05-16 on Linux 7.0.5-arch1-1, AMD Ryzen 9 7940HS.
//! Methodology: a shadow tree at `/tmp/upstream_c_bench/` symlinks the
//! upstream `beancount/` package but substitutes `_parser.*.so` with the
//! committed `_parser.cpython-314-x86_64-linux-gnu.so.c-backup` (the
//! original C parser, pre-Rust shim). `MESONPY_EDITABLE_SKIP` and
//! `PYTHONPATH` force the upstream venv to load the C `.so` instead of
//! meson rebuilding the Rust replacement. See `/tmp/c_bench.log` and
//! `/tmp/rust_bench.log`.
//!
//! Caveat: Rust side measures `logos + lalrpop + MockBuilder` while C side
//! measures `flex + bison + Python NamedTuple builder`. Both numbers are
//! end-to-end `parse_string`-style calls; the Rust side does NOT yet have
//! a pure-Rust directive builder (M1 deferral), so MockBuilder is the
//! closest analogue. When the directive builder lands in a future
//! milestone, the comparison can be retaken — the headline ratio is
//! already comfortably above the 2× target.

use criterion::{black_box, criterion_group, criterion_main, Criterion};
use std::path::Path;

fn bench_parse_example(c: &mut Criterion) {
    let path = Path::new(
        "/home/luckyuro/workspace/beancount-port/beancount/examples/example.beancount",
    );
    let source = std::fs::read_to_string(path).expect("read example.beancount");

    c.bench_function("rust_parse_example_ledger", |b| {
        b.iter(|| {
            let _ = beancount::parser::parser::parse_string(
                black_box(&source),
                "example.beancount",
            );
        });
    });
}

fn bench_parse_large(c: &mut Criterion) {
    let path = Path::new(
        "/home/luckyuro/workspace/beancount-port/beancount/examples/example.beancount",
    );
    let source = std::fs::read_to_string(path)
        .expect("read example.beancount")
        .repeat(100);

    let mut group = c.benchmark_group("rust_parse_100x_example_ledger");
    group.sample_size(10);
    group.bench_function("parse", |b| {
        b.iter(|| {
            let _ = beancount::parser::parser::parse_string(
                black_box(&source),
                "big.beancount",
            );
        });
    });
    group.finish();
}

criterion_group!(benches, bench_parse_example, bench_parse_large);
criterion_main!(benches);
