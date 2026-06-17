"""M6 Group 10 byte-parity differential for `core::realization::realize`.

Loads `examples/example.beancount` and realizes the resulting entry list twice:

  - via upstream Python `beancount.core.realization.realize`
  - via the Rust `_parser._realize` binding

Asserts the dumped tree shapes match line-for-line (including alphabetical
child ordering on the dump path).

Driven via the upstream venv:
    cd ../beancount && uv run pytest \\
        ../beancount-rs/crates/beancount-py/tests/test_realization_diff.py -v
"""

from __future__ import annotations

import os

import beancount.parser._parser as _p
from beancount import loader
from beancount.core import realization as py_real


_EXAMPLE = os.path.normpath(
    os.path.join(
        os.path.dirname(__file__),
        "..", "..", "..", "..", "beancount", "examples", "example.beancount",
    )
)


def test_realize_byte_parity():
    if not hasattr(_p, "_realize"):
        import pytest
        pytest.skip("Rust _realize not exposed")

    entries, errors, _ = loader.load_file(_EXAMPLE)
    assert not errors, f"load errors: {errors[:3]}"

    py_root = py_real.realize(entries)
    rs_root = _p._realize(entries)

    py_lines = py_real.dump(py_root)
    rs_lines = _p._realize_dump(rs_root)

    assert len(py_lines) == len(rs_lines), (
        f"line counts differ: PY={len(py_lines)} RS={len(rs_lines)}"
    )
    for i, ((pf, pc, pra), (rf, rc, rra)) in enumerate(zip(py_lines, rs_lines)):
        assert pf == rf, f"line {i}: first prefix mismatch\n  PY: {pf!r}\n  RS: {rf!r}"
        assert pc == rc, f"line {i}: cont prefix mismatch\n  PY: {pc!r}\n  RS: {rc!r}"
        assert pra.account == rra, (
            f"line {i}: account mismatch\n  PY: {pra.account!r}\n  RS: {rra!r}"
        )
