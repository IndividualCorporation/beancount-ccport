# beancount-py

PyO3 facade — packages the Rust `beancount` crate as a CPython extension. Provides a
drop-in replacement for upstream Beancount's `_parser.so` C extension.

## Install

Distributed as a PyPI wheel built with `maturin`:

```sh
pip install beancount-py
```

Or build from source:

```sh
maturin develop --release
```

## Integration with upstream

The wheel installs `_parser.abi3.so` alongside upstream's `beancount/parser/`. A bootstrap
script (`_parser_bootstrap.py`) monkey-patches the upstream loader to dispatch
parsing/booking/printing through the Rust implementation.

## License

GPL-2.0-only.
