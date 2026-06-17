"""M3 Group 9 byte-parity pytests for `core/compare.rs::hash_entry`.

Driven via the upstream venv:
    cd ../beancount && uv run pytest \
        ../beancount-rs/crates/beancount-py/tests/test_hash_entry_parity.py -v

Each test builds an upstream NamedTuple directive, hashes it with the
upstream `compare.hash_entry`, then hashes the same object through the
Rust `_test_hash_entry` helper (which runs `py_to_directive` then
`core::compare::hash_entry`). The two hex MD5 digests must be identical.

`Custom` is excluded: upstream `compare.hash_entry` raises on it (it has
no stable hash reference), matching the M3 deviation noted in iter 29.
"""

from __future__ import annotations

import datetime
import os
from decimal import Decimal

import pytest

import beancount.parser._parser as p
from beancount.core.amount import Amount
from beancount.core.compare import hash_entry
from beancount.core.data import (
    Balance,
    Booking,
    Close,
    Commodity,
    Document,
    Event,
    Note,
    Open,
    Pad,
    Posting,
    Price,
    Query,
    Transaction,
)
from beancount.core.position import Cost

D = Decimal
DATE = datetime.date(2024, 5, 14)


def _entries():
    return [
        Open({"filename": "t", "lineno": 1}, DATE, "Assets:Cash", ["USD"], Booking.STRICT),
        Close({"filename": "t", "lineno": 2}, DATE, "Assets:Cash"),
        Commodity({"filename": "t", "lineno": 3}, DATE, "USD"),
        Pad({"filename": "t", "lineno": 4}, DATE, "Assets:Cash", "Equity:Opening"),
        Balance(
            {"filename": "t", "lineno": 5},
            DATE,
            "Assets:Cash",
            Amount(D("100.00"), "USD"),
            D("0.01"),
            None,
        ),
        Note({"filename": "t", "lineno": 6}, DATE, "Assets:Cash", "called bank", None, None),
        Event({"filename": "t", "lineno": 7}, DATE, "location", "Paris"),
        Query({"filename": "t", "lineno": 8}, DATE, "by-month", "SELECT date"),
        Price({"filename": "t", "lineno": 9}, DATE, "HOOL", Amount(D("1200.12"), "USD")),
        Document(
            {"filename": "t", "lineno": 10}, DATE, "Assets:Cash", "/tmp/x.pdf", None, None
        ),
        Transaction(
            {"filename": "t", "lineno": 11},
            DATE,
            "*",
            "Store",
            "Bought stuff",
            frozenset(["food"]),
            frozenset(["trip"]),
            [
                Posting(
                    "Expenses:Food",
                    Amount(D("10"), "USD"),
                    None,
                    None,
                    None,
                    None,
                ),
                Posting(
                    "Assets:Stock",
                    Amount(D("5"), "HOOL"),
                    Cost(D("100"), "USD", datetime.date(2024, 1, 1), None),
                    Amount(D("120"), "USD"),
                    None,
                    None,
                ),
                Posting(
                    "Assets:Cash",
                    Amount(D("-610"), "USD"),
                    None,
                    None,
                    None,
                    None,
                ),
            ],
        ),
    ]


def test_hash_entry_parity_with_meta():
    for entry in _entries():
        assert p._test_hash_entry(entry, False) == hash_entry(entry, False), entry

    assert len(_entries()) >= 8


def test_hash_entry_parity_exclude_meta():
    for entry in _entries():
        assert p._test_hash_entry(entry, True) == hash_entry(entry, True), entry


def test_hash_entry_parity_example_ledger():
    """Group 8 Task 8.7 mitigation: walk a real ledger and assert byte
    parity for every hashable entry. Catches Meta insertion-order drift."""
    example = os.path.join(
        os.path.dirname(__file__),
        "..",
        "..",
        "..",
        "..",
        "beancount",
        "examples",
        "example.beancount",
    )
    if not os.path.exists(example):
        pytest.skip(f"example ledger not found at {example}")

    from beancount import loader

    entries, _errors, _options = loader.load_file(example)
    checked = 0
    for entry in entries:
        # Custom has no stable-hash reference upstream.
        if type(entry).__name__ == "Custom":
            continue
        assert p._test_hash_entry(entry, False) == hash_entry(entry, False), entry
        assert p._test_hash_entry(entry, True) == hash_entry(entry, True), entry
        checked += 1
    assert checked > 0
