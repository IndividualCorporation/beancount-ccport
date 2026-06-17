"""M4 Group 6 pytest for the `_parser._load` pyfunction.

Driven via the upstream venv:
    cd ../beancount && PYTHONPATH=/home/luckyuro/workspace/beancount-port/beancount \
        MESONPY_EDITABLE_SKIP=/home/luckyuro/workspace/beancount-port/beancount/build/cp314 \
        uv run pytest ../beancount-rs/crates/beancount-py/tests/test_loader_load.py -v

`_parser._load` is the Rust port of `beancount.loader._load`. It drives the
full pipeline natively: `_parse_recursive` -> sort -> `booking.book` ->
`run_transformations` (built-in `ops` registry + user-plugin bridge) ->
validation -> `input_hash`.

The oracle is upstream's unpatched `loader._load` (the Group 7 monkey-patch
that swaps it for the Rust impl is NOT installed yet). Both the Rust `_load`
and upstream `_load` call up into the same (Rust-patched) `parser.parse_*`,
so this isolates the loader-orchestration logic.
"""

from __future__ import annotations

import beancount.loader as loader
import beancount.parser._parser as _p

# A small ledger that exercises: open directives, a balancing transaction,
# a pad + balance pair (so `ops.pad` synthesizes a padding transaction), and
# a commodity directive.
LEDGER = """\
2020-01-01 open Assets:Checking USD
2020-01-01 open Equity:Opening-Balances
2020-01-01 open Expenses:Food

2020-01-01 commodity USD

2020-01-02 pad Assets:Checking Equity:Opening-Balances

2020-01-03 balance Assets:Checking  1000.00 USD

2020-01-04 * "Groceries"
  Expenses:Food      25.00 USD
  Assets:Checking
"""


def _normalize_options(options_map):
    """Drop run-to-run-volatile keys and make `dcontext` comparable.

    `input_hash` is volatile by design. `DisplayContext` has no value
    `__eq__` (compares by identity), so substitute its `str()` dump, which
    captures the observable per-currency formatting decisions.
    """
    out = dict(options_map)
    out.pop("input_hash", None)
    if "dcontext" in out:
        out["dcontext"] = str(out["dcontext"])
    return out


def test_load_matches_upstream_for_small_ledger():
    sources = [(LEDGER, False)]

    rust_entries, rust_errors, rust_options = _p._load(sources, None, None, None)
    up_entries, up_errors, up_options = loader._load(sources, None, None, None)

    # No errors expected from either implementation on this clean ledger.
    assert rust_errors == [], f"rust errors: {rust_errors}"
    assert up_errors == [], f"upstream errors: {up_errors}"

    # Same number of entries (3 opens + 1 commodity + 1 pad + 1 balance
    # + 1 explicit txn + 1 synthesized padding txn).
    assert len(rust_entries) == len(up_entries)

    # Entry-by-entry equality. Directives are NamedTuples with full __eq__.
    for i, (r, u) in enumerate(zip(rust_entries, up_entries)):
        assert type(r) is type(u), f"entry {i}: {type(r)} != {type(u)}"
        assert r == u, f"entry {i} mismatch:\n  rust: {r}\n  up:   {u}"

    # A padding transaction was synthesized by `ops.pad`.
    from beancount.core import data

    pad_txns = [
        e
        for e in rust_entries
        if isinstance(e, data.Transaction) and "Padding" in (e.narration or "")
    ]
    assert len(pad_txns) == 1, "expected one synthesized padding transaction"

    # `input_hash` is set and non-empty.
    assert rust_options.get("input_hash"), "rust input_hash missing/empty"

    # Options maps agree on every key (modulo the volatile `input_hash` and
    # the identity-compared `dcontext`, normalized above).
    assert _normalize_options(rust_options) == _normalize_options(up_options)


def test_load_reports_balance_error_like_upstream():
    """A failing balance assertion should surface as one error in both."""
    bad_ledger = """\
2020-01-01 open Assets:Checking USD
2020-01-01 open Equity:Opening-Balances

2020-01-02 * "Deposit"
  Assets:Checking          100.00 USD
  Equity:Opening-Balances

2020-01-03 balance Assets:Checking  999.00 USD
"""
    sources = [(bad_ledger, False)]

    rust_entries, rust_errors, _ = _p._load(sources, None, None, None)
    up_entries, up_errors, _ = loader._load(sources, None, None, None)

    assert len(rust_errors) == len(up_errors) == 1
    assert len(rust_entries) == len(up_entries)
