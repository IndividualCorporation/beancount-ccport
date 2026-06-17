"""M6 Group 6 byte-parity differential for `parser::printer::print_entries`.

Loads `examples/example.beancount` (and any additional fixtures), then prints
the resulting directive list twice:

  - via upstream Python `beancount.parser.printer.print_entries`
  - via the Rust `_parser._print_entries` binding

Asserts byte-equality. Any diff is rendered as a line-by-line context dump so
the failure points at the first divergence.

Driven via the upstream venv:
    cd ../beancount && uv run pytest \\
        ../beancount-rs/crates/beancount-py/tests/test_printer_diff.py -v
"""

from __future__ import annotations

import io
import os

import beancount.parser._parser as _p
from beancount import loader
from beancount.parser import printer as py_printer

_EXAMPLE = os.path.normpath(
    os.path.join(
        os.path.dirname(__file__),
        "..", "..", "..", "..", "beancount", "examples", "example.beancount",
    )
)

FIXTURES = [_EXAMPLE]


def _diff(a: str, b: str) -> str:
    al, bl = a.splitlines(), b.splitlines()
    out = []
    for i, (x, y) in enumerate(zip(al, bl)):
        if x != y:
            out.append(f"line {i+1}:\n  PY: {x!r}\n  RS: {y!r}")
            if len(out) >= 10:
                break
    if len(al) != len(bl):
        out.append(f"line counts differ: PY={len(al)} RS={len(bl)}")
    return "\n".join(out)


def test_printer_byte_parity():
    if not hasattr(_p, "_print_entries"):
        import pytest
        pytest.skip("Rust _print_entries not exposed")

    for path in FIXTURES:
        entries, errors, options_map = loader.load_file(path)
        assert not errors, f"{path}: load errors: {errors[:3]}"

        py_buf = io.StringIO()
        py_printer.print_entries(entries, dcontext=options_map.get("dcontext"), file=py_buf)
        py_out = py_buf.getvalue()

        rs_out = _p._print_entries(entries, options_map.get("dcontext"))

        assert rs_out == py_out, "\n" + _diff(py_out, rs_out)
