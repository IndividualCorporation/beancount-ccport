"""Spike M8 2.2 + Group 5 — audit Parser.lex output against upstream
`lexer_test.py::EXPECTED` constants.

Mirrors every case in `../beancount/beancount/parser/lexer_test.py` that
asserts on a literal token-tuple list. Drives Group 5 Task 5.1 (adapter only)
vs Task 5.2 (canonical lexer fix). Always passes — observational; writes a
JSON summary that records per-case divergence counts.
"""

import datetime
import io
import json
import os
import sys
import textwrap
from decimal import Decimal
from pathlib import Path

UPSTREAM = Path(
    os.environ.get(
        "BEANCOUNT_UPSTREAM", "/home/luckyuro/workspace/beancount-port/beancount"
    )
)
sys.path.insert(0, str(UPSTREAM))

from beancount.parser import _parser  # noqa: E402

D = Decimal


def _lex(src: str):
    p = _parser.Parser(io.BytesIO(src.encode("utf-8")))
    return list(p.lex(io.BytesIO(src.encode("utf-8"))))


# Each entry: (label, source, expected-tokens-or-None). `None` skips the
# expected-list comparison but still records the actual shape (for cases
# upstream asserts only on error-presence rather than the token list).
CASES = [
    ("empty", "", []),
    (
        "simple_open",
        "2014-01-01 open Assets:US:Cash USD\n",
        [
            ("DATE", 1, b"2014-01-01", datetime.date(2014, 1, 1)),
            ("OPEN", 1, b"open", None),
            ("ACCOUNT", 1, b"Assets:US:Cash", "Assets:US:Cash"),
            ("CURRENCY", 1, b"USD", "USD"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "number_decimal",
        "2014-01-01 balance Assets:Foo  100.00 USD\n",
        [
            ("DATE", 1, b"2014-01-01", datetime.date(2014, 1, 1)),
            ("BALANCE", 1, b"balance", None),
            ("ACCOUNT", 1, b"Assets:Foo", "Assets:Foo"),
            ("NUMBER", 1, b"100.00", Decimal("100.00")),
            ("CURRENCY", 1, b"USD", "USD"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "comment",
        ";; foo\n2014-01-01 open Assets:X USD\n",
        [
            ("EOL", 2, b"\n", None),
            ("DATE", 2, b"2014-01-01", datetime.date(2014, 1, 1)),
            ("OPEN", 2, b"open", None),
            ("ACCOUNT", 2, b"Assets:X", "Assets:X"),
            ("CURRENCY", 2, b"USD", "USD"),
            ("EOL", 3, b"\n", None),
        ],
    ),
    # --- Below: every literal EXPECTED list in `lexer_test.py` ---
    (
        "lex_iter",
        textwrap.dedent(
            """\
              2013-05-18 2014-01-02 2014/01/02
              Assets:US:Bank:Checking
              Liabilities:US:Bank:Credit
              Other:Bank
              USD HOOL TEST_D TEST_3 TEST-D TEST-3 NT.TO V P V12
              /NQH21 /NQH21_QNEG21C13100 /6A /6J8 ABC.TO /3.2
              "Nice dinner at Mermaid Inn"
              ""
              123 123.45 123.456789 -123 -123.456789
              #sometag123
              ^sometag123
              somekey:
              % # V C
            """
        ),
        [
            ("DATE", 1, b"2013-05-18", datetime.date(2013, 5, 18)),
            ("DATE", 1, b"2014-01-02", datetime.date(2014, 1, 2)),
            ("DATE", 1, b"2014/01/02", datetime.date(2014, 1, 2)),
            ("EOL", 2, b"\n", None),
            ("ACCOUNT", 2, b"Assets:US:Bank:Checking", "Assets:US:Bank:Checking"),
            ("EOL", 3, b"\n", None),
            ("ACCOUNT", 3, b"Liabilities:US:Bank:Credit", "Liabilities:US:Bank:Credit"),
            ("EOL", 4, b"\n", None),
            ("ACCOUNT", 4, b"Other:Bank", "Other:Bank"),
            ("EOL", 5, b"\n", None),
            ("CURRENCY", 5, b"USD", "USD"),
            ("CURRENCY", 5, b"HOOL", "HOOL"),
            ("CURRENCY", 5, b"TEST_D", "TEST_D"),
            ("CURRENCY", 5, b"TEST_3", "TEST_3"),
            ("CURRENCY", 5, b"TEST-D", "TEST-D"),
            ("CURRENCY", 5, b"TEST-3", "TEST-3"),
            ("CURRENCY", 5, b"NT.TO", "NT.TO"),
            ("CAPITAL", 5, b"V", None),
            ("CAPITAL", 5, b"P", None),
            ("CURRENCY", 5, b"V12", "V12"),
            ("EOL", 6, b"\n", None),
            ("CURRENCY", 6, b"/NQH21", "/NQH21"),
            ("CURRENCY", 6, b"/NQH21_QNEG21C13100", "/NQH21_QNEG21C13100"),
            ("CURRENCY", 6, b"/6A", "/6A"),
            ("CURRENCY", 6, b"/6J8", "/6J8"),
            ("CURRENCY", 6, b"ABC.TO", "ABC.TO"),
            ("SLASH", 6, b"/", None),
            ("NUMBER", 6, b"3.2", Decimal("3.2")),
            ("EOL", 7, b"\n", None),
            ("STRING", 7, b'"Nice dinner at Mermaid Inn"', "Nice dinner at Mermaid Inn"),
            ("EOL", 8, b"\n", None),
            ("STRING", 8, b'""', ""),
            ("EOL", 9, b"\n", None),
            ("NUMBER", 9, b"123", Decimal("123")),
            ("NUMBER", 9, b"123.45", Decimal("123.45")),
            ("NUMBER", 9, b"123.456789", Decimal("123.456789")),
            ("MINUS", 9, b"-", None),
            ("NUMBER", 9, b"123", Decimal("123")),
            ("MINUS", 9, b"-", None),
            ("NUMBER", 9, b"123.456789", Decimal("123.456789")),
            ("EOL", 10, b"\n", None),
            ("TAG", 10, b"#sometag123", "sometag123"),
            ("EOL", 11, b"\n", None),
            ("LINK", 11, b"^sometag123", "sometag123"),
            ("EOL", 12, b"\n", None),
            ("KEY", 12, b"somekey", "somekey"),
            ("COLON", 12, b":", None),
            ("EOL", 13, b"\n", None),
            ("EOL", 14, b"\n", None),
        ],
    ),
    (
        "lex_unicode_account",
        textwrap.dedent(
            """\
              Other:Bank Óthяr:Bあnk
              abc1:abc1 ΑβγⅠ:ΑβγⅠ ابجا:ابجا
            """
        ),
        [
            ("ACCOUNT", 1, b"Other:Bank", "Other:Bank"),
            ("ACCOUNT", 1, "Óthяr:Bあnk".encode("utf8"), "Óthяr:Bあnk"),
            ("EOL", 2, b"\n", None),
            ("KEY", 2, b"abc1", "abc1"),
            ("COLON", 2, b":", None),
            ("error", 2, b"abc1", None),
            ("ACCOUNT", 2, "ΑβγⅠ:ΑβγⅠ".encode("utf8"), "ΑβγⅠ:ΑβγⅠ"),
            ("ACCOUNT", 2, "ابجا:ابجا".encode("utf8"), "ابجا:ابجا"),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "lex_indent",
        textwrap.dedent(
            """\
              ; comment
              2014-07-05 *
                Equity:Something
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("DATE", 2, b"2014-07-05", datetime.date(2014, 7, 5)),
            ("ASTERISK", 2, b"*", None),
            ("EOL", 3, b"\n", None),
            ("INDENT", 3, b"  ", None),
            ("ACCOUNT", 3, b"Equity:Something", "Equity:Something"),
            ("EOL", 4, b"\n", None),
        ],
    ),
    (
        "comma_currencies",
        "USD,CAD,AUD\n",
        [
            ("CURRENCY", 1, b"USD", "USD"),
            ("COMMA", 1, b",", None),
            ("CURRENCY", 1, b"CAD", "CAD"),
            ("COMMA", 1, b",", None),
            ("CURRENCY", 1, b"AUD", "AUD"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "currency_number",
        "555.00 CAD.11\n",
        [
            ("NUMBER", 1, b"555.00", D("555.00")),
            ("CURRENCY", 1, b"CAD.11", "CAD.11"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "currency_dash",
        "TEST-DA\n",
        [
            ("CURRENCY", 1, b"TEST-DA", "TEST-DA"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "bad_date",
        "2013-12-98\n",
        [
            ("error", 1, b"2013-12-98", None),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "date_followed_by_number",
        "2013-12-228\n",
        [
            ("error", 1, b"2013-12-228", None),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "single_letter_account",
        "Assets:A\n",
        [
            ("ACCOUNT", 1, b"Assets:A", "Assets:A"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "account_names_with_numbers",
        textwrap.dedent(
            """\
              Assets:Vouchers:99Ranch
              Assets:99Test
              Assets:signals
            """
        ),
        [
            ("ACCOUNT", 1, b"Assets:Vouchers:99Ranch", "Assets:Vouchers:99Ranch"),
            ("EOL", 2, b"\n", None),
            ("ACCOUNT", 2, b"Assets:99Test", "Assets:99Test"),
            ("EOL", 3, b"\n", None),
            ("error", 3, b"Assets:signals", None),
            ("EOL", 4, b"\n", None),
        ],
    ),
    (
        "account_names_with_dash",
        "Equity:Beginning-Balances\n",
        [
            ("ACCOUNT", 1, b"Equity:Beginning-Balances", "Equity:Beginning-Balances"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "invalid_directive",
        "2008-03-01 check Assets:BestBank:Savings 2340.19 USD\n",
        [
            ("DATE", 1, b"2008-03-01", datetime.date(2008, 3, 1)),
            ("error", 1, b"check", None),
            ("ACCOUNT", 1, b"Assets:BestBank:Savings", "Assets:BestBank:Savings"),
            ("NUMBER", 1, b"2340.19", D("2340.19")),
            ("CURRENCY", 1, b"USD", "USD"),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "no_final_newline",
        "2014-01-01 open Assets:Temporary ",
        [
            ("DATE", 1, b"2014-01-01", datetime.date(2014, 1, 1)),
            ("OPEN", 1, b"open", None),
            ("ACCOUNT", 1, b"Assets:Temporary", "Assets:Temporary"),
        ],
    ),
    (
        "string_escaped",
        textwrap.dedent(
            r"""
            "The Great \"Juju\""
            "The Great \t\n\r\f\b"
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("STRING", 2, rb'"The Great \"Juju\""', 'The Great "Juju"'),
            ("EOL", 3, b"\n", None),
            ("STRING", 3, rb'"The Great \t\n\r\f\b"', "The Great \t\n\r\x0c\x08"),
            ("EOL", 4, b"\n", None),
        ],
    ),
    (
        "string_newline_long",
        textwrap.dedent(
            """
            "Forty
            world
            leaders
            and
            hundreds"
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            (
                "STRING",
                6,
                b'"Forty\nworld\nleaders\nand\nhundreds"',
                "Forty\nworld\nleaders\nand\nhundreds",
            ),
            ("EOL", 7, b"\n", None),
        ],
    ),
    (
        "popmeta",
        textwrap.dedent(
            """
            popmeta location:
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("POPMETA", 2, b"popmeta", None),
            ("KEY", 2, b"location", "location"),
            ("COLON", 2, b":", None),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "null_true_false",
        textwrap.dedent(
            """
            TRUE FALSE NULL
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("BOOL", 2, b"TRUE", None),
            ("BOOL", 2, b"FALSE", None),
            ("NONE", 2, b"NULL", None),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "ignored_long_comment",
        textwrap.dedent(
            """
            ;; Long comment line about something something.
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "ignored_indented_comment",
        textwrap.dedent(
            """
            option "title" "The Title"
              ;; Something something.
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("OPTION", 2, b"option", None),
            ("STRING", 2, b'"title"', "title"),
            ("STRING", 2, b'"The Title"', "The Title"),
            ("EOL", 3, b"\n", None),
            ("INDENT", 3, b"  ", None),
            ("EOL", 4, b"\n", None),
        ],
    ),
    (
        "ignored_something_else",
        textwrap.dedent(
            """
            Regular prose appearing mid-file.
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("error", 2, b"Regular", None),
            ("error", 2, b"prose", None),
            ("error", 2, b"appearing", None),
            ("error", 2, b"mid-file.", None),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "ignored_org_mode_title",
        textwrap.dedent(
            """
            * This sentence is an org-mode title.
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "ignored_org_mode_drawer",
        textwrap.dedent(
            """
            :PROPERTIES:
            :this: is an org-mode property drawer
            :END:
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("EOL", 3, b"\n", None),
            ("EOL", 4, b"\n", None),
            ("EOL", 5, b"\n", None),
        ],
    ),
    (
        "lexer_invalid_token",
        textwrap.dedent(
            """
            2000-01-01 open ` USD
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("DATE", 2, b"2000-01-01", datetime.date(2000, 1, 1)),
            ("OPEN", 2, b"open", None),
            ("error", 2, b"`", None),
            ("CURRENCY", 2, b"USD", "USD"),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "lexer_exception_recovery",
        textwrap.dedent(
            """
            2000-13-32 open Assets:Something

            2000-01-02 open Assets:Working
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("error", 2, b"2000-13-32", None),
            ("OPEN", 2, b"open", None),
            ("ACCOUNT", 2, b"Assets:Something", "Assets:Something"),
            ("EOL", 3, b"\n", None),
            ("EOL", 4, b"\n", None),
            ("DATE", 4, b"2000-01-02", datetime.date(2000, 1, 2)),
            ("OPEN", 4, b"open", None),
            ("ACCOUNT", 4, b"Assets:Working", "Assets:Working"),
            ("EOL", 5, b"\n", None),
        ],
    ),
    (
        "lexer_exception_DATE",
        textwrap.dedent(
            """
            2000-13-32 open Assets:Something
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("error", 2, b"2000-13-32", None),
            ("OPEN", 2, b"open", None),
            ("ACCOUNT", 2, b"Assets:Something", "Assets:Something"),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "lexer_exception_substring_with_quotes",
        textwrap.dedent(
            """
              2016-07-15 query "hotels" "SELECT * WHERE account ~ 'Expenses:Accommodation'"
            """
        ),
        [
            ("EOL", 2, b"\n", None),
            ("DATE", 2, b"2016-07-15", datetime.date(2016, 7, 15)),
            ("QUERY", 2, b"query", None),
            ("STRING", 2, b'"hotels"', "hotels"),
            (
                "STRING",
                2,
                b"\"SELECT * WHERE account ~ 'Expenses:Accommodation'\"",
                "SELECT * WHERE account ~ 'Expenses:Accommodation'",
            ),
            ("EOL", 3, b"\n", None),
        ],
    ),
    (
        "valid_commas_in_number",
        "45,234.00\n",
        [
            ("NUMBER", 1, b"45,234.00", D("45234.00")),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "invalid_commas_in_integral",
        "452,34.00\n",
        [
            ("error", 1, b"452,34.00", None),
            ("EOL", 2, b"\n", None),
        ],
    ),
    (
        "invalid_commas_in_fractional",
        "45234.000,000\n",
        [
            ("NUMBER", 1, b"45234.000", D("45234.000")),
            ("COMMA", 1, b",", None),
            ("NUMBER", 1, b"000", D("0")),
            ("EOL", 2, b"\n", None),
        ],
    ),
]


def shape_of(tok):
    if not isinstance(tok, tuple):
        return {"type": type(tok).__name__, "ok": False, "reason": "not a tuple"}
    fields = [type(x).__name__ for x in tok]
    return {"len": len(tok), "fields": fields, "sample": repr(tok)[:200]}


def compare(actual, expected):
    """Return list of divergences (strings)."""
    if expected is None:
        return []
    divs = []
    if len(actual) != len(expected):
        divs.append(f"count: actual={len(actual)} expected={len(expected)}")
    for i, (a, e) in enumerate(zip(actual, expected)):
        if not isinstance(a, tuple) or len(a) != 4:
            divs.append(f"#{i}: shape mismatch actual={a!r}")
            continue
        if a[0] != e[0]:
            divs.append(f"#{i}: name actual={a[0]!r} expected={e[0]!r}")
        if a[1] != e[1]:
            divs.append(f"#{i}: lineno actual={a[1]!r} expected={e[1]!r}")
        if a[2] != e[2]:
            divs.append(f"#{i}: bytes actual={a[2]!r} expected={e[2]!r}")
        if a[3] != e[3]:
            divs.append(f"#{i}: value actual={a[3]!r} expected={e[3]!r}")
    return divs


def test_spike_audit_lex_shapes():
    """Run the audit; write JSON summary. Always passes — observational."""
    results = {}
    total_divs = 0
    for label, src, expected in CASES:
        try:
            actual = _lex(src)
            divs = compare(actual, expected)
            results[label] = {
                "count": len(actual),
                "expected_count": len(expected) if expected is not None else None,
                "first_shapes": [shape_of(t) for t in actual[:5]],
                "divergences": divs,
            }
            total_divs += len(divs)
        except Exception as e:  # noqa: BLE001
            results[label] = {"error": repr(e)}
            total_divs += 1

    out_path = (
        Path(__file__).resolve().parent.parent.parent
        / "beancount"
        / "src"
        / "m8_spikes"
        / "lex_audit_results.json"
    )
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps({"results": results, "total_divergences": total_divs}, indent=2, default=str)
    )
    print(json.dumps({"results": results, "total_divergences": total_divs}, indent=2, default=str))
    print(f"wrote {out_path}")


if __name__ == "__main__":
    test_spike_audit_lex_shapes()
