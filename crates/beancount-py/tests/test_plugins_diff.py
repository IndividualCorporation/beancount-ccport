"""M5 Group 7 per-plugin differential test.

For each of the 16 leaf plugins ported in M5 Groups 3-5 (the meta-plugins
`auto` and `pedantic` are expanded into their leaves before the dispatch
loop, so they are not routable through the disable toggle), a small fixture
ledger is loaded twice in the same process:

  - Path A: registry active -- the Rust dispatch arm fires (native Rust
    implementation in `crates/beancount/src/plugins/<name>.rs`).
  - Path B: registry disabled via `_set_plugin_registry_disabled(name, True)`
    -- the arm falls through to the user-plugin Python bridge, which imports
    the upstream `beancount.plugins.<name>` module and runs its `__plugins__`
    callbacks.

The two `(entries, errors, options_map)` triples are compared for equality:
entries via `compare.hash_entries(_, exclude_meta=True)` (set equality of
content hashes), errors via message-list equality. Driven via the upstream
venv:

    cd ../beancount && uv run pytest \\
        ../beancount-rs/crates/beancount-py/tests/test_plugins_diff.py -v
"""

from __future__ import annotations

import textwrap

import beancount.parser._parser as _p
from beancount.core import compare


def load_via_rust(src: str):
    return _p._load([(src, False)], None, None, None)


def load_via_python_bridge(src: str, plugin_name: str):
    _p._set_plugin_registry_disabled(plugin_name, True)
    try:
        return _p._load([(src, False)], None, None, None)
    finally:
        _p._set_plugin_registry_disabled(plugin_name, False)


def _error_messages(errors):
    return [str(getattr(e, "message", e)) for e in errors]


def _error_kinds(errors):
    return [type(e).__name__ for e in errors]


def assert_equal(rust, py, *, compare_messages: bool = True):
    re, rerr, _ = rust
    pe, perr, _ = py
    rh, _ = compare.hash_entries(re, exclude_meta=True)
    ph, _ = compare.hash_entries(pe, exclude_meta=True)
    assert set(rh.keys()) == set(ph.keys()), (
        f"entry hash sets differ: only-in-rust={set(rh) - set(ph)}, "
        f"only-in-py={set(ph) - set(rh)}"
    )
    if compare_messages:
        assert _error_messages(rerr) == _error_messages(perr), (
            f"error messages differ:\n  rust: {_error_messages(rerr)}\n  "
            f"py:   {_error_messages(perr)}"
        )
    else:
        assert _error_kinds(rerr) == _error_kinds(perr), (
            f"error kinds differ:\n  rust: {_error_kinds(rerr)}\n  "
            f"py:   {_error_kinds(perr)}"
        )


def _run_diff(src: str, plugin_name: str, *, compare_messages: bool = True):
    src = textwrap.dedent(src)
    assert_equal(
        load_via_rust(src),
        load_via_python_bridge(src, plugin_name),
        compare_messages=compare_messages,
    )


def test_diff_nounused():
    _run_diff(
        """
        plugin "beancount.plugins.nounused"

        2024-01-01 open Assets:Cash
        2024-01-01 open Assets:Unused
        2024-01-02 *
          Assets:Cash    10 USD
          Income:Source -10 USD
        """,
        "beancount.plugins.nounused",
    )


def test_diff_noduplicates():
    _run_diff(
        """
        plugin "beancount.plugins.noduplicates"

        2014-01-01 open Assets:Investments:Stock
        2014-01-01 open Assets:Investments:Cash

        2014-06-24 * "Go negative from zero"
          Assets:Investments:Stock    1 HOOL {500 USD}
          Assets:Investments:Cash  -500 USD

        2014-06-24 * "Go negative from zero"
          Assets:Investments:Stock    1 HOOL {500 USD}
          Assets:Investments:Cash  -500 USD
        """,
        "beancount.plugins.noduplicates",
        compare_messages=False,
    )


def test_diff_coherent_cost():
    _run_diff(
        """
        plugin "beancount.plugins.coherent_cost"

        2014-01-01 open Assets:Invest:Shares
        2014-01-01 open Assets:Invest:Cash

        2014-02-01 *
          Assets:Invest:Shares       2 HOOL {700.01 USD}
          Assets:Invest:Cash     -1400.02 USD

        2014-03-02 *
          Assets:Invest:Shares       1 HOOL @ 720.00 USD
          Assets:Invest:Cash      -720.00 USD
        """,
        "beancount.plugins.coherent_cost",
    )


def test_diff_unique_prices():
    _run_diff(
        """
        plugin "beancount.plugins.unique_prices"

        2000-01-01 price HOOL 500.00 USD
        2000-01-01 price HOOL 500.01 USD
        """,
        "beancount.plugins.unique_prices",
    )


def test_diff_onecommodity():
    _run_diff(
        """
        plugin "beancount.plugins.onecommodity" "Assets:.*"

        2011-01-01 open Expenses:Restaurant
        2011-01-01 open Assets:Other

        2011-05-17 * "Something"
          Expenses:Restaurant   1.00 USD
          Assets:Other         -1.00 USD

        2011-05-17 * "Something"
          Expenses:Restaurant   1.00 CAD
          Assets:Other         -1.00 USD @ 1.00 CAD
        """,
        "beancount.plugins.onecommodity",
    )


def test_diff_leafonly():
    _run_diff(
        """
        plugin "beancount.plugins.leafonly"

        2011-01-01 open Expenses:Food
        2011-01-01 open Expenses:Food:Restaurant
        2011-01-01 open Assets:Other

        2011-05-17 * "Something"
          Expenses:Food:Restaurant   1.00 USD
          Assets:Other              -1.00 USD

        2011-05-17 * "Something"
          Expenses:Food         1.00 USD
          Assets:Other         -1.00 USD
        """,
        "beancount.plugins.leafonly",
    )


def test_diff_auto_accounts():
    _run_diff(
        """
        plugin "beancount.plugins.auto_accounts"

        2014-02-01 *
          Assets:US:Bank:Checking     100 USD
          Assets:US:Bank:Savings     -100 USD

        2014-03-11 *
          Assets:US:Bank:Checking     100 USD
          Equity:Something           -100 USD
        """,
        "beancount.plugins.auto_accounts",
    )


def test_diff_implicit_prices():
    _run_diff(
        """
        plugin "beancount.plugins.auto_accounts"
        plugin "beancount.plugins.implicit_prices"

        2013-04-01 * "A transaction with a price conversion."
          Assets:Account1             150 USD @ 1.12 CAD
          Assets:Other               -168 CAD

        2013-04-02 * "A transaction with a cost."
          Assets:Account1             1500 HOOL {520 USD}
          Assets:Other             -780000 USD
        """,
        "beancount.plugins.implicit_prices",
    )


def test_diff_check_closing():
    _run_diff(
        """
        plugin "beancount.plugins.check_closing"

        2018-02-16 open Assets:US:Brokerage:Main:Cash
        2018-02-16 open Assets:US:Brokerage:Main:Options
        2018-02-16 open Expenses:Financial:Commissions
        2018-02-16 open Expenses:Financial:Fees
        2018-02-16 open Income:US:Brokerage:Main:PnL

        2018-02-16 * "SOLD -14 QQQ"
          Assets:US:Brokerage:Main:Options     -1400 QQQ180216C160 {2.70 USD} @ 5.31 USD
            closing: TRUE
          Expenses:Financial:Commissions       17.45 USD
          Expenses:Financial:Fees               0.42 USD
          Assets:US:Brokerage:Main:Cash      7416.13 USD
          Income:US:Brokerage:Main:PnL      -3654.00 USD
        """,
        "beancount.plugins.check_closing",
    )


def test_diff_check_drained():
    _run_diff(
        """
        plugin "beancount.plugins.check_drained"

        2018-01-01 open Assets:Something:Cash
        2018-01-01 open Income:Donations
        2018-01-01 open Expenses:Splurge

        2018-02-16 * "Do something"
          Income:Donations        -1.00 USD
          Assets:Something:Cash    1.00 USD

        2018-12-25 * "Spend it all"
          Assets:Something:Cash   -1.00 USD
          Expenses:Splurge         1.00 USD

        2019-01-01 close Assets:Something:Cash
        """,
        "beancount.plugins.check_drained",
    )


def test_diff_close_tree():
    _run_diff(
        """
        plugin "beancount.plugins.close_tree"

        2014-01-01 open Assets:XBank
        2014-01-01 open Assets:XBank:AAPL
        2015-01-01 close Assets:XBank
        """,
        "beancount.plugins.close_tree",
    )


def test_diff_check_commodity():
    _run_diff(
        """
        plugin "beancount.plugins.check_commodity"

        2011-01-01 open Expenses:Restaurant
        2011-01-01 open Assets:Other

        2011-05-17 * "Something"
          Expenses:Restaurant   1.00 USD
          Assets:Other         -1.00 USD

        2011-05-17 * "Something"
          Expenses:Restaurant   1.00 CAD
          Assets:Other         -1.00 USD @ 1.00 CAD
        """,
        "beancount.plugins.check_commodity",
    )


def test_diff_commodity_attr():
    _run_diff(
        """
        plugin "beancount.plugins.commodity_attr" "{'strategy': None}"

        2018-08-02 commodity AAPL
          strategy: "bigtech"

        2018-08-02 commodity BND
        """,
        "beancount.plugins.commodity_attr",
    )


def test_diff_currency_accounts():
    _run_diff(
        """
        plugin "beancount.plugins.currency_accounts" ""

        2018-01-01 open Assets:Checking
        2018-01-01 open Income:Salary

        2018-03-01 * ""
          Assets:Checking    100.00 USD
          Income:Salary     -100.00 USD

        2018-03-02 * ""
          Assets:Checking    1200.00 CAD
          Income:Salary     -1000.00 USD @ 1.2 CAD
        """,
        "beancount.plugins.currency_accounts",
    )


def test_diff_check_average_cost():
    _run_diff(
        """
        plugin "beancount.plugins.check_average_cost"
        plugin "beancount.plugins.auto_accounts"

        2018-01-01 open Assets:US:Cash
        2018-01-01 open Assets:US:Retirement         "NONE"
        2018-01-01 open Income:US:Retirement:Pnl

        2018-05-01 * "Buy"
          Assets:US:Retirement            100 MSFT {56.00 USD}
          Assets:US:Retirement            100 MSFT {60.00 USD}
          Assets:US:Cash               -11600 USD

        2018-09-04 * "Above and out of range."
          Assets:US:Retirement            -50 MSFT {58.00 * 1.02 USD} @ 61.00 USD
          Assets:US:Cash              3050.00 USD
          Income:US:Retirement:Pnl
        """,
        "beancount.plugins.check_average_cost",
    )


def test_diff_sellgains():
    _run_diff(
        """
        plugin "beancount.plugins.auto_accounts"
        plugin "beancount.plugins.sellgains"

        1999-07-31 * "Sell"
          Assets:US:Company:ESPP          -81 ADSK {26.3125 USD} @ 26.4375 USD
          Assets:US:Company:Cash      2141.36 USD
          Expenses:Financial:Fees        0.08 USD
          Income:US:Company:ESPP:PnL
        """,
        "beancount.plugins.sellgains",
    )
