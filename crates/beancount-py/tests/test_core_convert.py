"""M3 Group 8 round-trip pytests for `parser/core_convert.rs`.

Driven via the upstream venv:
    cd ../beancount && PYTHONPATH=/home/luckyuro/workspace/beancount-port/beancount \
        MESONPY_EDITABLE_SKIP=/home/luckyuro/workspace/beancount-port/beancount/build/cp314 \
        uv run pytest ../beancount-rs/crates/beancount-py/tests/test_core_convert.py -v

Each test calls a Rust `_test_*_roundtrip` helper that runs `py_to_X`
then `X_to_py` and returns the result; we assert equality.
"""

from __future__ import annotations

import datetime
from decimal import Decimal

import beancount.parser._parser as p
from beancount.core.amount import Amount
from beancount.core.data import (
    Balance,
    Booking,
    Close,
    Commodity,
    Custom,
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

D = Decimal
DATE = datetime.date(2024, 5, 14)


def test_meta_roundtrip_mixed_values():
    meta = {
        "filename": "test.beancount",
        "lineno": 42,
        "rate": D("1.50"),
        "asof": datetime.date(2024, 1, 1),
        "approved": True,
        "missing": None,
    }
    out = p._test_meta_roundtrip(meta)
    assert out == meta


def test_open_roundtrip():
    o = Open({"filename": "t", "lineno": 1}, DATE, "Assets:Cash", ["USD"], Booking.STRICT)
    assert p._test_open_roundtrip(o) == o


def test_open_roundtrip_none_fields():
    o = Open({"filename": "t", "lineno": 1}, DATE, "Assets:Cash", None, None)
    assert p._test_open_roundtrip(o) == o


def test_close_roundtrip():
    c = Close({"filename": "t", "lineno": 2}, DATE, "Assets:Cash")
    assert p._test_close_roundtrip(c) == c


def test_commodity_roundtrip():
    c = Commodity({"filename": "t", "lineno": 3}, DATE, "USD")
    assert p._test_commodity_roundtrip(c) == c


def test_pad_roundtrip():
    pad = Pad({"filename": "t", "lineno": 4}, DATE, "Assets:Cash", "Equity:Opening")
    assert p._test_pad_roundtrip(pad) == pad


def test_balance_roundtrip():
    b = Balance(
        {"filename": "t", "lineno": 5},
        DATE,
        "Assets:Cash",
        Amount(D("100.00"), "USD"),
        D("0.01"),
        None,
    )
    assert p._test_balance_roundtrip(b) == b


def test_note_roundtrip():
    n = Note({"filename": "t", "lineno": 6}, DATE, "Assets:Cash", "called bank", None, None)
    assert p._test_note_roundtrip(n) == n


def test_event_roundtrip():
    e = Event({"filename": "t", "lineno": 7}, DATE, "location", "Paris")
    assert p._test_event_roundtrip(e) == e


def test_query_roundtrip():
    q = Query({"filename": "t", "lineno": 8}, DATE, "by-month", "SELECT date")
    assert p._test_query_roundtrip(q) == q


def test_price_roundtrip():
    pr = Price({"filename": "t", "lineno": 9}, DATE, "HOOL", Amount(D("1200.12"), "USD"))
    assert p._test_price_roundtrip(pr) == pr


def test_document_roundtrip():
    d = Document(
        {"filename": "t", "lineno": 10},
        DATE,
        "Assets:Cash",
        "/tmp/statement.pdf",
        None,
        None,
    )
    assert p._test_document_roundtrip(d) == d


def test_custom_roundtrip():
    from beancount.parser.grammar import ValueType
    import beancount.core.account as account

    c = Custom(
        {"filename": "t", "lineno": 11},
        DATE,
        "budget",
        [
            ValueType("Food", str),
            ValueType(D("100.50"), Decimal),
            ValueType(datetime.date(2024, 1, 1), datetime.date),
            ValueType(True, bool),
            ValueType(Amount(D("5"), "USD"), Amount),
            ValueType("Assets:Cash", account.TYPE),
        ],
    )
    assert p._test_custom_roundtrip(c) == c


def test_posting_data_roundtrip():
    posting = Posting("Assets:Cash", Amount(D("10"), "USD"), None, None, None, None)
    assert p._test_posting_data_roundtrip(posting) == posting


def test_posting_data_roundtrip_with_cost_and_meta():
    from beancount.core.position import Cost

    posting = Posting(
        "Assets:Stock",
        Amount(D("5"), "HOOL"),
        Cost(D("100"), "USD", datetime.date(2024, 1, 1), None),
        Amount(D("120"), "USD"),
        "*",
        {"lineno": 99, "filename": "t"},
    )
    assert p._test_posting_data_roundtrip(posting) == posting


def test_transaction_roundtrip():
    txn = Transaction(
        {"filename": "t", "lineno": 12},
        DATE,
        "*",
        "Store",
        "Bought stuff",
        frozenset(["food"]),
        frozenset(["trip"]),
        [
            Posting("Expenses:Food", Amount(D("10"), "USD"), None, None, None, None),
            Posting("Assets:Cash", Amount(D("-10"), "USD"), None, None, None, None),
        ],
    )
    assert p._test_transaction_roundtrip(txn) == txn


def test_directive_roundtrip_dispatch():
    # Each of the 12 directive types dispatches through py_to_directive.
    directives = [
        Open({"filename": "t", "lineno": 1}, DATE, "Assets:Cash", None, None),
        Close({"filename": "t", "lineno": 2}, DATE, "Assets:Cash"),
        Commodity({"filename": "t", "lineno": 3}, DATE, "USD"),
        Pad({"filename": "t", "lineno": 4}, DATE, "Assets:Cash", "Equity:Opening"),
        Balance(
            {"filename": "t", "lineno": 5},
            DATE,
            "Assets:Cash",
            Amount(D("1"), "USD"),
            None,
            None,
        ),
        Transaction(
            {"filename": "t", "lineno": 6}, DATE, "*", None, "n", frozenset(), frozenset(), []
        ),
        Note({"filename": "t", "lineno": 7}, DATE, "Assets:Cash", "note", None, None),
        Event({"filename": "t", "lineno": 8}, DATE, "location", "Paris"),
        Query({"filename": "t", "lineno": 9}, DATE, "q", "SELECT 1"),
        Price({"filename": "t", "lineno": 10}, DATE, "HOOL", Amount(D("1"), "USD")),
        Document(
            {"filename": "t", "lineno": 11}, DATE, "Assets:Cash", "/tmp/x.pdf", None, None
        ),
        Custom({"filename": "t", "lineno": 12}, DATE, "budget", []),
    ]
    for d in directives:
        assert p._test_directive_roundtrip(d) == d


def test_directive_list_roundtrip():
    entries = [
        Open({"filename": "t", "lineno": 1}, DATE, "Assets:Cash", None, None),
        Price({"filename": "t", "lineno": 2}, DATE, "HOOL", Amount(D("1"), "USD")),
    ]
    out = p._test_directive_list_roundtrip(entries)
    assert out == entries


def test_account_types_roundtrip():
    from beancount.core.account_types import DEFAULT_ACCOUNT_TYPES

    out = p._test_account_types_roundtrip(DEFAULT_ACCOUNT_TYPES)
    assert out == DEFAULT_ACCOUNT_TYPES


def test_price_map_roundtrip():
    from beancount.core.prices import build_price_map

    entries = [
        Price({"filename": "t", "lineno": 1}, datetime.date(2024, 1, 1), "HOOL", Amount(D("100"), "USD")),
        Price({"filename": "t", "lineno": 2}, datetime.date(2024, 2, 1), "HOOL", Amount(D("125"), "USD")),
    ]
    pm = build_price_map(entries)
    out = p._test_price_map_roundtrip(pm)
    # forward_pairs round-trips exactly; the forward (base, quote) entries
    # round-trip value-exact. Inverse pairs carry rust_decimal-vs-Python
    # repeating-decimal precision drift (a documented M3 deviation), so we
    # compare only the forward pairs here.
    assert sorted(out.forward_pairs) == sorted(pm.forward_pairs)
    for pair in pm.forward_pairs:
        assert out[pair] == pm[pair]


def test_display_context_roundtrip_snapshot():
    from beancount.core.display_context import DisplayContext, Precision

    dc = DisplayContext()
    for n in ["1.23", "45.67", "100.005", "0.50"]:
        dc.update(D(n), "USD")
    for n in ["3", "12", "9"]:
        dc.update(D(n), "JPY")
    out = p._test_display_context_roundtrip(dc)
    # Snapshot semantics: quantize() outputs match for every seen currency.
    for cur in ("USD", "JPY"):
        for prec in (Precision.MOST_COMMON, Precision.MAXIMUM):
            assert out.quantize(D("123.456789"), cur, prec) == dc.quantize(
                D("123.456789"), cur, prec
            )
