"""Regression test for Cat-A: user plugins legitimately return tuple(entries),
not list(entries). The bridge must normalize to a list before re-passing into
the next plugin / before py_to_directive_list at the end.
"""

import sys
import textwrap

import beancount.parser._parser as _p

PLUGIN_SRC = textwrap.dedent('''
__plugins__ = ("my_plugin",)
def my_plugin(entries, options_map):
    return tuple(entries), []   # tuple, not list
''')


def test_bridge_accepts_tuple_return(tmp_path):
    plugin_dir = tmp_path / "p"
    plugin_dir.mkdir()
    (plugin_dir / "myplug.py").write_text(PLUGIN_SRC)
    sys.path.insert(0, str(plugin_dir))
    try:
        SRC = 'plugin "myplug"\n2024-01-01 open Assets:Cash\n'
        _, errors, _ = _p._load([(SRC, False)], None, None, None)
        assert not [e for e in errors if "tuple" in str(e.message)], \
            f"unexpected tuple-related errors: {errors}"
    finally:
        sys.path.pop(0)
