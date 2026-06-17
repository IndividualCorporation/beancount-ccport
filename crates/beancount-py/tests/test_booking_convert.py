"""M2 Group 5 round-trip pytests for `booking_convert.rs`.

Driven via the upstream venv:
    cd ../beancount && uv run pytest \
        ../beancount-rs/crates/beancount-py/tests/test_booking_convert.py -v

Each test calls a Rust `_test_*_roundtrip` helper that runs
`py_to_X` then `X_to_py` and returns the result; we assert equality
(or identity for `MISSING`).
"""

from __future__ import annotations

import datetime
from decimal import Decimal

import beancount.parser._parser as p


def test_decimal_roundtrip_passes_through():
    out = p._test_decimal_roundtrip(Decimal("123.456"))
    assert isinstance(out, Decimal)
    assert out == Decimal("123.456")


def test_missing_sentinel_is_preserved():
    from beancount.core.number import MISSING

    out = p._test_missing_roundtrip(MISSING)
    assert out is MISSING


def test_date_roundtrip():
    out = p._test_date_roundtrip(datetime.date(2024, 5, 13))
    assert out == datetime.date(2024, 5, 13)


def test_amount_roundtrip():
    from beancount.core.amount import Amount

    a = Amount(Decimal("10.50"), "USD")
    out = p._test_amount_roundtrip(a)
    assert out == a


def test_cost_roundtrip_full():
    from beancount.core.position import Cost

    c = Cost(Decimal("100"), "USD", datetime.date(2024, 1, 1), "lbl")
    out = p._test_cost_roundtrip(c)
    assert out == c


def test_cost_roundtrip_none_label():
    from beancount.core.position import Cost

    c = Cost(Decimal("100"), "USD", datetime.date(2024, 1, 1), None)
    out = p._test_cost_roundtrip(c)
    assert out == c


def test_costspec_roundtrip_partial_missing():
    from beancount.core.number import MISSING
    from beancount.core.position import CostSpec

    cs = CostSpec(MISSING, None, "USD", None, None, None)
    out = p._test_costspec_roundtrip(cs)
    assert out == cs
    assert out.number_per is MISSING


def test_costspec_roundtrip_fully_specified():
    from beancount.core.position import CostSpec

    cs = CostSpec(
        Decimal("100"),
        Decimal("500"),
        "USD",
        datetime.date(2024, 1, 1),
        "lbl",
        True,
    )
    out = p._test_costspec_roundtrip(cs)
    assert out == cs


def test_position_roundtrip():
    from beancount.core.amount import Amount
    from beancount.core.position import Cost, Position

    p_obj = Position(
        Amount(Decimal("5"), "HOOL"),
        Cost(Decimal("100"), "USD", datetime.date(2024, 1, 1), None),
    )
    out = p._test_position_roundtrip(p_obj)
    assert out == p_obj


def test_position_roundtrip_no_cost():
    from beancount.core.amount import Amount
    from beancount.core.position import Position

    p_obj = Position(Amount(Decimal("100"), "USD"), None)
    out = p._test_position_roundtrip(p_obj)
    assert out == p_obj


def test_posting_roundtrip_preserves_meta_account_flag():
    from beancount.core.amount import Amount
    from beancount.core.data import Posting

    meta = {"filename": "x.beancount", "lineno": 3, "tag": "foo"}
    p_in = Posting(
        "Assets:Cash",
        Amount(Decimal("100"), "USD"),
        None,
        None,
        None,
        meta,
    )
    p_out = p._test_posting_roundtrip(p_in)
    assert p_out.meta == meta
    assert p_out.account == "Assets:Cash"
    assert p_out.units == p_in.units
    assert p_out.cost is None
    assert p_out.price is None
    assert p_out.flag is None


def test_posting_roundtrip_with_cost_and_price():
    from beancount.core.amount import Amount
    from beancount.core.data import Posting
    from beancount.core.position import Cost

    cost = Cost(Decimal("100"), "USD", datetime.date(2024, 1, 1), None)
    price = Amount(Decimal("110"), "USD")
    p_in = Posting(
        "Assets:HOOL",
        Amount(Decimal("5"), "HOOL"),
        cost,
        price,
        "*",
        {"filename": "x.beancount", "lineno": 7},
    )
    p_out = p._test_posting_roundtrip(p_in)
    assert p_out == p_in


def test_posting_roundtrip_with_costspec_preserves_missing():
    from beancount.core.amount import Amount
    from beancount.core.data import Posting
    from beancount.core.number import MISSING
    from beancount.core.position import CostSpec

    cs = CostSpec(MISSING, None, "USD", None, None, None)
    p_in = Posting(
        "Assets:HOOL",
        Amount(Decimal("5"), "HOOL"),
        cs,
        None,
        None,
        {"filename": "x.beancount", "lineno": 1},
    )
    p_out = p._test_posting_roundtrip(p_in)
    assert p_out == p_in
    assert p_out.cost.number_per is MISSING


def test_inventory_roundtrip_single_lot():
    from beancount.core.amount import Amount
    from beancount.core.inventory import Inventory

    inv = Inventory()
    inv.add_amount(Amount(Decimal("100"), "USD"))
    out = p._test_inventory_roundtrip(inv)
    assert len(out) == 1
    assert out.get_only_position().units == Amount(Decimal("100"), "USD")


def test_inventory_roundtrip_multi_lot():
    from beancount.core.amount import Amount
    from beancount.core.inventory import Inventory
    from beancount.core.position import Cost

    inv = Inventory()
    inv.add_amount(
        Amount(Decimal("5"), "HOOL"),
        Cost(Decimal("100"), "USD", datetime.date(2024, 1, 1), None),
    )
    inv.add_amount(
        Amount(Decimal("3"), "HOOL"),
        Cost(Decimal("110"), "USD", datetime.date(2024, 1, 2), None),
    )
    inv.add_amount(Amount(Decimal("200"), "USD"))
    out = p._test_inventory_roundtrip(inv)
    assert len(out) == 3
    # Equality on Inventory compares as multiset.
    assert out == inv


def test_booking_enum_roundtrip_all_variants():
    from beancount.core.data import Booking

    for variant in Booking:
        out = p._test_booking_roundtrip(variant)
        assert out is variant
