"""M4 Group 7 differential test for the Rust `_parser._load` pipeline.

Loads `examples/example.beancount` twice: once via upstream's saved
`loader._orig_load` (the pristine Python orchestration, stashed by
`_parser_bootstrap.install_rust_loader()` before patching), once via the
Rust `_parser._load`. Asserts `(entries, errors, options_map)` equality:

  - entries  -- by `compare.hash_entries` (metadata excluded; filename and
                lineno are identical here but the costs/positions/dates are
                what matter)
  - errors   -- by message-list equality
  - options  -- by key-subset equality on the loader-relevant keys

Driven via the upstream venv:
    cd ../beancount && uv run pytest \\
        ../beancount-rs/crates/beancount-py/tests/test_loader_diff.py -v
"""

from __future__ import annotations

import os

import beancount.loader as loader
import beancount.parser._parser as _p
from beancount.core import compare

_EXAMPLE = os.path.normpath(
    os.path.join(
        os.path.dirname(__file__),
        "..", "..", "..", "..", "beancount", "examples", "example.beancount",
    )
)

# Option keys the loader is responsible for populating / mutating; the parser
# owns the rest. `input_hash` is volatile by design and excluded.
_LOADER_OPTION_KEYS = [
    "include",
    "plugin",
    "tolerance",
    "inferred_tolerance_default",
]


def _error_messages(errors):
    return [str(getattr(e, "message", e)) for e in errors]


def test_loader_differential_on_example_ledger():
    assert os.path.exists(_EXAMPLE), f"missing fixture: {_EXAMPLE}"
    sources = [(_EXAMPLE, True)]

    rs_entries, rs_errors, rs_opts = _p._load(sources, None, None, None)
    up_entries, up_errors, up_opts = loader._orig_load(sources, None, None, None)

    # Error lists agree by message.
    assert _error_messages(rs_errors) == _error_messages(up_errors), (
        f"rust errors: {_error_messages(rs_errors)}\n"
        f"up errors:   {_error_messages(up_errors)}"
    )

    # Same number of entries.
    assert len(rs_entries) == len(up_entries), (
        f"entry count: rust={len(rs_entries)} up={len(up_entries)}"
    )

    # Entry-set equality via content hashes (metadata excluded).
    rs_hashes, rs_dups = compare.hash_entries(rs_entries, exclude_meta=True)
    up_hashes, up_dups = compare.hash_entries(up_entries, exclude_meta=True)
    assert not rs_dups, f"rust hash dups: {rs_dups}"
    assert not up_dups, f"up hash dups: {up_dups}"
    assert set(rs_hashes) == set(up_hashes), (
        f"hash mismatch: rust-only={len(set(rs_hashes) - set(up_hashes))} "
        f"up-only={len(set(up_hashes) - set(rs_hashes))}"
    )

    # Loader-relevant option keys agree.
    for key in _LOADER_OPTION_KEYS:
        assert rs_opts.get(key) == up_opts.get(key), (
            f"options_map[{key!r}]: rust={rs_opts.get(key)!r} "
            f"up={up_opts.get(key)!r}"
        )
