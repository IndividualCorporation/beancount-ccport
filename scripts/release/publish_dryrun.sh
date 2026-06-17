#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Per M8 Group 2 spike 2.4 decision, the publish set may be:
#   - {beancount, beancount-bin}   (if beancount-py can't go to crates.io)
#   - {beancount, beancount-py, beancount-bin}  (if all three pass dry-run)
#
# We always try all three; downstream tooling (and the spike doc) handles the
# beancount-py-only-on-PyPI case.

for crate in beancount beancount-py beancount-bin; do
  echo "=== cargo publish --dry-run -p $crate ==="
  if cargo publish --dry-run -p "$crate" --allow-dirty 2>&1 | tee "/tmp/publish_dryrun_${crate}.log"; then
    echo "PASS: $crate"
  else
    echo "FAIL: $crate — see /tmp/publish_dryrun_${crate}.log"
    if [ "$crate" = "beancount-py" ]; then
      echo "  (expected if cdylib + extension-module cannot publish to crates.io;"
      echo "   beancount-py ships via PyPI wheel through maturin instead.)"
    else
      exit 1
    fi
  fi
done

echo "=== DRY-RUN AUDIT COMPLETE ==="
