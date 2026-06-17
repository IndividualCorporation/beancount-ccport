#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
echo "=== cargo clippy ==="
cargo clippy --workspace --all-targets -- -D warnings
echo "=== cargo doc ==="
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
echo "=== cargo machete ==="
cargo machete
echo "=== cargo deny check ==="
cargo deny check
echo "=== cargo test (beancount + beancount-bin) ==="
# beancount-py cannot link Python symbols at `cargo test` time (extension-module
# cdylib), so we exclude it; its surface is exercised by upstream pytest via the
# built .so wheel.
cargo test -p beancount -p beancount-bin
echo "=== ALL AUDITS PASSED ==="
