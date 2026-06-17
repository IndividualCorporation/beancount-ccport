"""Monkey-patches upstream Beancount's Python booking module with the Rust
booker exposed by the _parser extension. Idempotent; safe to import many
times.
"""

import sys

import beancount.parser._parser as _p
from beancount.parser import booking as _booking

_INSTALLED_FLAG = "_rust_booking_installed"

_orig_book = _booking.book


def install_rust_booking():
    if getattr(_booking, _INSTALLED_FLAG, False):
        return

    def book(entries, options_map, initial_balances=None):
        return _p.book(entries, options_map, initial_balances)

    _booking.book = book
    setattr(_booking, _INSTALLED_FLAG, True)
    # Expose the patched booking module on the `_parser` extension so callers
    # can introspect `_parser.booking._rust_booking_installed` without
    # re-importing `beancount.parser.booking` explicitly.
    setattr(_p, "booking", _booking)


def _patch_loader_load(_loader):
    if getattr(_loader, "_rust_loader_installed", False):
        return
    _loader._orig_load = _loader._load

    def _load(sources, log_timings, extra_validations, encoding):
        return _p._load(sources, log_timings, extra_validations, encoding)

    _loader._load = _load
    _loader._rust_loader_installed = True


class _LoaderPatchFinder:
    """Meta-path finder that patches `beancount.loader._load` the moment the
    loader module finishes importing.

    The install hook fires from `beancount.parser.__init__` while
    `beancount.loader` is still mid-import (its body imports
    `beancount.parser.booking`), so `loader._load` is not defined yet and
    eager patching is impossible. This finder wraps the loader module's
    `exec_module` so the patch lands -- saving `_orig_load` first -- right
    after the module body completes.
    """

    _NAME = "beancount.loader"

    def find_spec(self, name, path=None, target=None):
        if name != self._NAME:
            return None
        for finder in sys.meta_path:
            if finder is self:
                continue
            spec = finder.find_spec(name, path, target)
            if spec is not None:
                break
        else:
            return None
        orig_exec = spec.loader.exec_module

        def exec_module(module):
            orig_exec(module)
            _patch_loader_load(module)

        spec.loader.exec_module = exec_module
        return spec


def install_rust_loader():
    loader_mod = sys.modules.get("beancount.loader")
    if loader_mod is not None and hasattr(loader_mod, "_load"):
        # Loader already fully imported -- patch eagerly.
        _patch_loader_load(loader_mod)
        return
    # Loader not imported (or mid-import): register a one-shot meta-path
    # finder that patches it on import completion.
    if any(isinstance(f, _LoaderPatchFinder) for f in sys.meta_path):
        return
    sys.meta_path.insert(0, _LoaderPatchFinder())


def install_all():
    install_rust_booking()
    install_rust_loader()
