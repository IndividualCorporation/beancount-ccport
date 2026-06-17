# beancount

A Rust port of [Beancount](https://github.com/beancount/beancount) v3.2.2 — a double-entry
plain-text accounting system.

Provides a Rust-native library for parsing `.beancount` files, running the booking
algorithm (FIFO/LIFO/HIFO/STRICT/STRICT_WITH_SIZE), validating ledgers, and applying
plugins.

## Usage

```rust
use beancount::loader::{load_file, LoadOptions};
use std::path::Path;

let path = Path::new("ledger.beancount");
let (entries, errors, options) = load_file(path, &LoadOptions::default())?;
println!("Parsed {} directives, {} errors", entries.len(), errors.len());
```

## Status

Mirrors upstream's behavior. The full upstream pytest suite passes against this
crate via the `beancount-py` PyO3 facade. See [CHANGELOG](../../CHANGELOG.md) for
the per-milestone delta and [KNOWN_LIMITATIONS](../../docs/superpowers/specs/KNOWN_LIMITATIONS.md)
for caveats.

## Features

- `walk` (default) — enable account-tree walking via `unicode-normalization` + `walkdir`.
- `printer-bigdecimal` (optional) — use `bigdecimal` for printer residual rendering.
  Use this if you depend on byte-parity with Python `Decimal` at the 28th digit.

## License

GPL-2.0-only (matches upstream Beancount).
