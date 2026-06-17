# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased] - 2026-06-17

### Security

- Upgraded `pyo3` 0.22 → 0.29, clearing **RUSTSEC-2026-0177** (the pyo3 0.22
  advisory). This is an API-migration-only change; no behavioral changes.
  Full parity retained: upstream `pytest beancount/` = **1096 passed / 0
  failed**; cargo test = **591 lib + 27 bin** green. `deny.toml` unchanged —
  the advisory clears naturally because pyo3 0.29 is unaffected.

---

## [0.1.0] - 2026-05-16

Initial public release of the Rust port of Beancount v3.2.2.

### Added

- **M1** — `_parser.so` drop-in: Rust port of upstream's flex/bison parser via
  `logos` + `lalrpop`. Upstream `pytest beancount/parser/` passes against the
  Rust-built `_parser.abi3.so`.
- **M2** — Booking algorithm in Rust: FIFO/LIFO/HIFO/STRICT/STRICT_WITH_SIZE/NONE
  methods plus posting-amount interpolation. AVERAGE method ports upstream's stub
  ("AVERAGE method is not supported"); a real implementation lands when upstream
  does.
- **M3** — Core value types in Rust: `Amount`, `Cost`, `CostSpec`, `Position`,
  `Inventory`, `Decimal` (`rust_decimal`), and `Account`/`Currency` aliases. PyO3
  converters at the boundary; full PyClass wrappers deferred.
- **M4** — Pure-Rust loader + ops: `loader.rs` and all 8 `ops/*.rs` modules
  (`balance`, `pad`, `documents`, `validation`, `summarize`, `compress`,
  `lifetimes`, `find_prices`, `basicops`) run on M3 native types.
- **M5** — Plugin system: 16 built-in plugins ported (`auto`, `auto_accounts`,
  `check_commodity`, `nounused`, `noduplicates`, `pedantic`, `sellgains`,
  `leafonly`, …). External user plugins continue to route through the PyO3
  bridge.
- **M6** — Realization, prices, display: `realization.py`, `prices.py`,
  `convert.py`, `display_context.py`, `getters.py`, `interpolate.py`,
  `compare.py`, `distribution.py` ported.
- **M7** — CLI binaries: `bean-check`, `bean-format`, `bean-doctor`,
  `bean-example` ship in `crates/beancount-bin/`.
- **M8** — Release: workspace polish, full release metadata, READMEs,
  CHANGELOG, `cargo publish --dry-run` verified. Streaming I/O surface
  (`parse_string` / `parse_reader` / `load_file_streaming`) plus a criterion
  benchmark showing the Rust parser at **8.0× the upstream C parser** on
  `examples/example.beancount` (Rust 3.13 ms vs C 25.04 ms).

### Fixed

- `test_very_small_number` (printer residual at 1e-25). Resolved via
  boundary-quantize (`round_dp(25)` at the `@@`-residual emit site in
  `parser/booking_full.rs`); upstream pytest moved from 1095/1 → **1096/0**.
- 2 PyO3 `TestReferenceCounting` failures (M7 Group 8).
- `realization_test::TestRealOther::test_get_postings` (M7 Group 9).

### Known limitations

See [KNOWN_LIMITATIONS.md](docs/superpowers/specs/KNOWN_LIMITATIONS.md) for the
authoritative list. Headline items:

- Pickle cache: upstream writes a pickle cache from `load_file`; the Rust loader
  does not. Re-load is fast enough that the cache is a perf optimization, not
  a correctness guarantee.
- Encryption: `load_file_encrypted` continues to route through upstream Python
  for GPG-encrypted ledgers.
- `bean-example` byte parity: upstream uses Python `random.shuffle` +
  `dateutil.rrule`; the Rust port produces a valid ledger but not the byte-
  identical output of upstream `bean-example`.
- AVERAGE booking method: ports upstream's stub.
- Rust-native user plugins: only the 16 built-in plugins run pure-Rust;
  user-authored Python plugins continue to route through the PyO3 bridge.

[0.1.0]: https://github.com/beancount/beancount-rs/releases/tag/v0.1.0
