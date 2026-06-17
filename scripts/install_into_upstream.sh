#!/usr/bin/env bash
# scripts/install_into_upstream.sh
#
# Builds the Rust `_parser` extension and drops the resulting
# `_parser*.so` into `../beancount/beancount/parser/` so upstream
# Python imports the Rust implementation instead of the C one.
#
# Used by M1 Task 7.4 during the PyO3 facade bring-up; on every
# milestone the same script can be re-run after grammar / builder
# changes to re-sync the upstream tree.

set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
UPSTREAM="$ROOT/../beancount"
PYTHON="${PYTHON:-$UPSTREAM/.venv/bin/python3}"

cd "$ROOT"

# Build a release wheel pinned to the upstream venv's interpreter so the abi3
# tag matches what Python will load. `MATURIN_FEATURES` (e.g. `spikes`) is an
# optional comma-separated cargo feature list forwarded to the build.
mkdir -p target/wheels
FEATURE_ARGS=()
if [[ -n "${MATURIN_FEATURES:-}" ]]; then
    FEATURE_ARGS=(--features "$MATURIN_FEATURES")
fi
maturin build --release \
    --out target/wheels \
    --interpreter "$PYTHON" \
    "${FEATURE_ARGS[@]}"

# Latest wheel produced by the build.
WHEEL=$(ls -1t "$ROOT/target/wheels/"*.whl | head -1)
if [[ -z "$WHEEL" ]]; then
    echo "no wheel produced" >&2
    exit 1
fi

TMP=$(mktemp -d)
trap "rm -rf $TMP" EXIT

unzip -q "$WHEEL" -d "$TMP"
SO=$(find "$TMP" -name "_parser*.so" | head -1)
if [[ -z "$SO" ]]; then
    echo "no _parser*.so in wheel" >&2
    exit 1
fi

DEST="$UPSTREAM/beancount/parser/$(basename "$SO")"
cp "$SO" "$DEST"
echo "installed: $DEST"

# The upstream tree is installed editable via meson-python; its loader
# resolves `beancount.parser._parser` through `intro-install_plan.json`
# which points at the meson build dir's C-built `.so`. We overwrite that
# `.so` with the Rust extension so plain `pytest beancount/` picks up the
# Rust implementation without needing `MESONPY_EDITABLE_SKIP` set.
for BUILD_SO in "$UPSTREAM"/build/cp*/_parser.cpython-*.so; do
    if [[ -f "$BUILD_SO" ]]; then
        cp "$SO" "$BUILD_SO"
        echo "shadowed:  $BUILD_SO"
    fi
done

# M2 Group 8: monkey-patch upstream `beancount.parser.booking.book` via the
# `_parser_bootstrap` shim. The shim is shipped into the upstream venv's
# site-packages as a top-level module (the editable install of upstream uses
# a meson `intro-install_plan.json` manifest, so files dropped inside
# `beancount/` aren't resolvable as submodules), and
# `beancount/parser/__init__.py` is patched with an idempotent import line
# that calls `install_rust_booking()` on first import.
SITE_PKGS="$("$PYTHON" -c 'import sysconfig; print(sysconfig.get_paths()["purelib"])')"
cp "$ROOT/crates/beancount-py/_parser_bootstrap.py" \
   "$SITE_PKGS/_parser_bootstrap.py"
INIT="$UPSTREAM/beancount/parser/__init__.py"
OLD_LINE='from _parser_bootstrap import install_rust_booking; install_rust_booking()'
LINE='from _parser_bootstrap import install_all; install_all()'
# Idempotent: drop any prior M2-era hook line, then ensure the M4 one is present.
if grep -qxF "$OLD_LINE" "$INIT"; then
    grep -vxF "$OLD_LINE" "$INIT" > "$INIT.tmp" && mv "$INIT.tmp" "$INIT"
fi
grep -qxF "$LINE" "$INIT" || echo "$LINE" >> "$INIT"
echo "installed: $SITE_PKGS/_parser_bootstrap.py"
echo "patched:   $INIT"

# `beancount.loader` imports `beancount.parser.booking` mid-body, so the
# `parser/__init__.py` hook above fires while `beancount.loader` is still
# being imported -- too late to wrap that in-flight import. Register the
# loader-patch meta-path finder from `beancount/__init__.py` as well, which
# runs before `beancount.loader` is first imported. Idempotent.
PKG_INIT="$UPSTREAM/beancount/__init__.py"
PKG_LINE='from _parser_bootstrap import install_rust_loader; install_rust_loader()'
grep -qxF "$PKG_LINE" "$PKG_INIT" || echo "$PKG_LINE" >> "$PKG_INIT"
echo "patched:   $PKG_INIT"
