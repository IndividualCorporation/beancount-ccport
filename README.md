# beancount-rs

A Rust port of [Beancount](https://github.com/beancount/beancount) v3.2.2 — the
double-entry plain-text accounting system. This is **the** Rust implementation;
upstream pytest passes against the Rust-built CPython extension.

## Status

| Milestone | Description                                          | Status |
| --------- | ---------------------------------------------------- | ------ |
| M1        | `_parser.so` PyO3 drop-in (`logos` + `lalrpop`)      | done   |
| M2        | Booking algorithm (FIFO/LIFO/HIFO/STRICT/...)        | done   |
| M3        | Core value types (`Amount`, `Position`, `Inventory`) | done   |
| M4        | Pure-Rust loader + ops                               | done   |
| M5        | Plugin system (16 built-in plugins)                  | done   |
| M6        | Realization, prices, display                         | done   |
| M7        | CLI binaries                                         | done   |
| M8        | Release (this milestone)                             | done   |

Pinned upstream version: **v3.2.2**.

Upstream `pytest beancount/`: **1096 passed** with the Rust `_parser.abi3.so`
installed via `scripts/install_into_upstream.sh`.

Parser performance: the Rust parser runs at **8.0× the upstream C parser** on
`examples/example.beancount` (Rust 3.13 ms vs C 25.04 ms, criterion
`benches/parser_bench.rs`).

## Workspace layout

```
crates/
├── beancount/        # main library (Rust-native)
├── beancount-py/     # PyO3 facade — drop-in for upstream's _parser.so
└── beancount-bin/    # bean-check / bean-format / bean-doctor / bean-example
```

## Install (Rust users)

```sh
cargo install --locked --path crates/beancount-bin
```

Or from crates.io once published:

```sh
cargo install --locked beancount-bin
```

## Install (Python users — PyO3 facade)

```sh
pip install beancount-py
```

## Build from source

```sh
cargo build --workspace --release
cargo test  --workspace
cargo bench -p beancount       # parser benchmark vs upstream C
```

## Test against upstream pytest

```sh
./scripts/install_into_upstream.sh           # builds + installs Rust .so into ../beancount
cd ../beancount && uv run pytest beancount/  # the spine of the port's correctness
```

## Release process

```sh
./scripts/release/audit_workspace.sh         # clippy / doc / machete / deny / test
./scripts/release/publish_dryrun.sh          # cargo publish --dry-run all crates
./scripts/release/install_cli_smoke.sh       # cargo install + 4-binary smoke test
```

## License

GPL-2.0-only. See `COPYING`.
