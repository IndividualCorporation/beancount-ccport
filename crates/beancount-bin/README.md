# beancount-bin

Command-line tools for the Rust port of [Beancount](https://github.com/beancount/beancount).
Mirrors upstream's CLI surface:

- `bean-check` — validate a ledger and print errors
- `bean-format` — re-align numbers in a ledger
- `bean-doctor` — diagnostics, dumps, and round-trip checks
- `bean-example` — generate a synthetic ledger

## Install

```sh
cargo install --locked --path crates/beancount-bin
# Or, once published:
cargo install --locked beancount-bin
```

All four binaries land in `~/.cargo/bin/`.

## Usage

```sh
bean-check ledger.beancount        # exit 0 = no errors, exit 1 = errors printed
bean-format ledger.beancount       # writes aligned text to stdout
bean-doctor lex ledger.beancount   # dump lexer tokens
bean-example > new.beancount       # generate a fresh ledger
```

## License

GPL-2.0-only.
