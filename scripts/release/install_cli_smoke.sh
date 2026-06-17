#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

EXAMPLE=/home/luckyuro/workspace/beancount-port/beancount/examples/example.beancount
INSTALL_ROOT="$(mktemp -d /tmp/beancount-cli-XXXXXX)"

echo "=== cargo install --locked --path crates/beancount-bin --root $INSTALL_ROOT ==="
cargo install --locked --path crates/beancount-bin --root "$INSTALL_ROOT"

BIN="$INSTALL_ROOT/bin"
for b in bean-check bean-format bean-doctor bean-example; do
  test -x "$BIN/$b" || { echo "FAIL: $b not installed"; exit 1; }
done

echo "=== bean-check ==="
"$BIN/bean-check" "$EXAMPLE"

echo "=== bean-format ==="
"$BIN/bean-format" "$EXAMPLE" > /dev/null

echo "=== bean-doctor list-options ==="
"$BIN/bean-doctor" list-options > /dev/null

echo "=== bean-example ==="
"$BIN/bean-example" > /tmp/m8_install_smoke.beancount
test -s /tmp/m8_install_smoke.beancount

echo "=== ALL 4 BINARIES INSTALLED AND SMOKED ==="
rm -rf "$INSTALL_ROOT"
