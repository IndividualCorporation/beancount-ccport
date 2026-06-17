"""Mirror of upstream's TestReferenceCounting cases — used as the iteration oracle
inside this worktree without re-running the full upstream suite."""
import io
import sys

from beancount.parser import _parser, grammar, lexer

REFCOUNT_DISCOUNT = 1 if sys.version_info >= (3, 14) else 0


def test_parser_lex():
    name = object()
    assert sys.getrefcount(name) == 2 - REFCOUNT_DISCOUNT

    f = io.BytesIO(b"")
    f.name = name
    assert sys.getrefcount(name) == 3 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(f) == 2 - REFCOUNT_DISCOUNT

    builder = lexer.LexBuilder()
    parser = _parser.Parser(builder)
    iterator = parser.lex(f)
    assert sys.getrefcount(name) == 4 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(f) == 3 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(parser) == 3 - REFCOUNT_DISCOUNT

    tokens = list(iterator)
    assert len(tokens) == 0
    assert sys.getrefcount(name) == 4 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(f) == 3 - REFCOUNT_DISCOUNT

    del parser
    del iterator
    assert sys.getrefcount(name) == 3 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(f) == 2 - REFCOUNT_DISCOUNT

    del f
    assert sys.getrefcount(name) == 2 - REFCOUNT_DISCOUNT


def test_parser_parse():
    name = object()
    assert sys.getrefcount(name) == 2 - REFCOUNT_DISCOUNT

    f = io.BytesIO(b"")
    f.name = name
    assert sys.getrefcount(f.name) == 3

    builder = grammar.Builder()
    parser = _parser.Parser(builder)
    parser.parse(f)
    assert sys.getrefcount(f) == 3 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(name) == 5 - REFCOUNT_DISCOUNT
    builder.options = {}
    assert sys.getrefcount(name) == 4 - REFCOUNT_DISCOUNT

    del parser
    assert sys.getrefcount(name) == 3 - REFCOUNT_DISCOUNT
    assert sys.getrefcount(f) == 2 - REFCOUNT_DISCOUNT
