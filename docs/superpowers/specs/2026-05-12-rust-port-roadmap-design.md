# Beancount → Rust port: roadmap design

Date: 2026-05-12
Status: design, awaiting review
Upstream pinned at: Beancount v3.2.2 (see `../beancount/beancount/VERSION`)

## Goal

Port the Python+C implementation of Beancount to Rust in two phases:

1. **Phase 1 — PyO3 drop-in.** Replace upstream's Python parser, booking, and core value types with a Rust implementation exposed as a CPython extension. Upstream's `ops/`, `plugins/`, `scripts/`, and `loader.py` continue running on top, unchanged. The user-visible artifact at the end of Phase 1 is "upstream Beancount with the C/Python hot path swapped for Rust."
2. **Phase 2 — pure-Rust parity.** Port the remaining Python layers (`ops`, `plugins`, `loader`, `scripts`) into Rust. End state: a standalone `beancount` crate plus `bean-check`, `bean-format`, `bean-example`, `bean-doctor` CLI binaries, with no Python runtime required. The PyO3 facade from Phase 1 stays maintained as an opt-in compatibility layer.

Definition of "done" for the overall port: `cargo test` covers the same behavioral surface as upstream's `pytest beancount`, both binaries reproduce upstream output byte-for-byte on a representative corpus (`examples/example.beancount` + a synthetic stress ledger), and a published `beancount` crate parses & books a 1M-posting ledger faster than the current C/Python implementation.

## Non-goals

- Reimplementing tools that upstream v3 already moved out of the core repo (importers, web UI, query language, `fava`). Those have their own projects.
- Maintaining a Python-2-style `_parser.so` API surface beyond what upstream v3 actually uses.
- Tracking upstream changes that ship after v3.2.2 during the active port. We freeze on v3.2.2 as the target, then catch up once Phase 2 is closing.
- Rewriting the Bison/flex grammar from scratch in a different language than its current intent. We match upstream syntax exactly.

## Strategy: thin-wedge, layer-by-layer

Phase 1 ships three independent drop-ins, each landed and verified against the same falsifiable signal:

> Running `make build && make test` inside `../beancount/` with the Rust-built extension swapped in passes the full upstream `pytest beancount` suite.

This makes upstream's own test corpus the spine of the roadmap. Every milestone either passes it or doesn't — there is no "almost done" state.

The alternative considered ("vertical wedge": build the whole parse→book→directives flow in Rust as a separate crate, integrate at the end) was rejected. It defers integration risk for months, gives no signal until the very end, and produces a much bigger merge. Layer-by-layer pays for that risk earlier in smaller installments.

## Phase 1 milestones

### M1 — `_parser.so` drop-in

**Scope.** Rust replacement for the CPython extension built from `beancount/parser/{lexer.l,grammar.y,parser.c,tokens.c,decimal.c}`. Same Python-facing API as upstream's `_parser` (called from `beancount/parser/parser.py`): given a filename or string, return a list of Python directive objects (`Open`, `Close`, `Transaction` with `Posting`s, `Balance`, `Price`, `Pad`, `Document`, `Note`, `Event`, `Query`, `Commodity`, `Custom`), plus errors and an options map.

**Tech.**

- **Lexer:** `logos` 0.14+. The flex lexer's modes (INITIAL, default, ACCOUNT/CURRENCY disambiguation, INVALID recovery) port to logos's mode-by-extra-context pattern. Indent-significant tokens (NL, INDENT/DEDENT for postings under transactions) handled by a post-lexer state-machine layer, not by logos itself.
- **Parser:** `lalrpop` 0.20+. `grammar.y` is ~911 lines of LALR(1) — translates mostly mechanically. Action code that builds Python objects with `Py_BuildValue` becomes Rust constructors emitting `PyObject` via `pyo3`.
- **Decimal:** `rust_decimal` (128-bit, 28-29 significant digits). Upstream `decimal.c` re-implements a small subset of Python's `Decimal` for the parser hot path; we replace that with `rust_decimal` parsing. Conversion to Python `Decimal` at the FFI boundary uses `decimal.Decimal(str)` round-trip.
- **PyO3:** `pyo3` 0.22+ with `abi3-py39` (matches upstream's `requires-python = ">=3.9"`). Builds via `maturin`. The output `.so` gets dropped in at `../beancount/beancount/parser/_parser.cpython-*.so`, replacing the C-built artifact.

**Definition of done.**

1. `cd ../beancount && make build` is replaced with a `maturin develop --release` of the Rust crate that produces a compatible `_parser*.so`.
2. `cd ../beancount && uv run pytest beancount/parser/` is green.
3. `cd ../beancount && uv run pytest beancount/` (full suite, including loader and ops tests that depend on the parser) is green.
4. A `differential` Rust integration test parses `../beancount/examples/example.beancount` with both the pure-upstream extension and the Rust extension and asserts entries/errors/options_map equality.
5. Parser micro-benchmark on `examples/example.beancount` ≥ 2× the speed of upstream's C parser (sanity check that we haven't regressed the only thing that was already fast).

**Out of scope for M1.** Booking interpolation, lot matching, balance/pad operations. Those continue running in Python on top of the Rust-parsed directives.

### M2 — Booking in Rust

**Scope.** Port `beancount/parser/booking.py`, `booking_full.py`, `booking_method.py` (~2000 lines combined). These run *after* parsing and before validation, resolving:

- Posting amount interpolation (the one missing leg of a transaction).
- Cost-basis lot matching against existing inventory, per the booking method on the account (`STRICT`, `STRICT_WITH_SIZE`, `FIFO`, `LIFO`, `HIFO`, `AVERAGE`, `NONE`).
- `CostSpec` → `Cost` resolution (turning a partially-specified cost on a posting into a fully-specified one against the inventory).

**Tech.** Plain Rust functions over the directive types still defined in Python (we have not yet ported `core/data.py` — M2 reads Python `NamedTuple`s via PyO3, mutates and returns new Python objects). This is intentional Python-shaped seam; M3 cleans it up.

**Definition of done.**

1. `uv run pytest beancount/parser/booking_test.py beancount/parser/booking_full_test.py beancount/parser/booking_method_test.py` is green with Rust booking swapped in.
2. Full `uv run pytest beancount/` still green.
3. Differential test extended: full `load_file` output (entries, errors, options_map) compared between pure-upstream and Rust-swapped builds on `examples/example.beancount`.

**Risks.** Booking has the highest behavioral subtlety of any subsystem (HIFO ordering, AVERAGE rounding, ambiguous-match error messages). Plan for the differential test to surface mismatches; treat each as a bug to fix in Rust, not a reason to diverge.

### M3 — Core value types in Rust

**Scope.** Port `beancount/core/{number.py, amount.py, position.py, inventory.py}` and the supporting helpers in `account.py`, `account_types.py`, `flags.py`. These become Rust structs with `pyo3::PyClass` wrappers so Python code that does `Amount(Decimal("10.50"), "USD")` keeps working.

**Tech.**

- `Amount`, `Position`, `Cost`, `CostSpec`, `Inventory` are Rust structs. Their PyO3 wrappers preserve upstream's NamedTuple-ish ergonomics (`amount.number`, `amount.currency`, `position.units`, etc.) and pickling support.
- `Inventory` operations (`add_position`, `add_amount`, `is_small`, `cost_aggregate`, …) move into Rust.
- `Decimal` at the Rust layer is `rust_decimal::Decimal`. The boundary keeps round-tripping through Python `Decimal` for now; Phase 2 will reconsider.

**Definition of done.**

1. `uv run pytest beancount/core/` green with Rust-backed types.
2. Full `uv run pytest beancount/` green.
3. Differential test still passes.
4. Inventory microbenchmark on a 1M-posting synthetic ledger ≥ 5× faster than upstream.

**Phase 1 close-out.** At the end of M3, upstream Beancount runs with Rust under the hood for parsing, booking, and all core value-type arithmetic. Python plugins, ops, and scripts continue to work unmodified. The `beancount-py` crate is the published surface (a CPython extension); the main `beancount` crate is built but not yet published to crates.io — its non-Python public API is not stable until Phase 2 closes.

## Phase 2 milestones (sketch — to be refined when Phase 1 closes)

### M4 — Pure-Rust loader + ops

Port `beancount/loader.py` → `crates/beancount/src/loader.rs` (file I/O, `include` directive resolution, plugin dispatch, error aggregation, optional pickle cache) and the `beancount/ops/*.py` modules → `crates/beancount/src/ops/*.rs` (`balance`, `pad`, `documents`, `validation`, `summarize`, `compress`, `lifetimes`, `find_prices`, `basicops`). At this point a Rust-only `beancount::load_file(path)` returns `(entries, errors, options)` without Python in the loop. The PyO3 facade gets a parallel Rust-native API.

### M5 — Plugin system

Decide and implement the Rust plugin extension model inside `crates/beancount/src/plugins/` (built-in registry + `Box<dyn Plugin>` trait is the lead candidate; dynamic loading via `libloading` is rejected for now). Port the built-in plugins one by one — one Python file under `beancount/plugins/` maps to one Rust file under `crates/beancount/src/plugins/` — starting with the ones in the default pipeline (`auto`, `auto_accounts`, `check_commodity`, `nounused`, `noduplicates`, `pedantic`, `sellgains`, …). Pure-Python plugins that users have written outside upstream are out of scope until M6.

### M6 — Realization, prices, display

Port the remaining `beancount/core/*.py` files into `crates/beancount/src/core/*.rs`: `realization.py` (linear stream → account tree), `prices.py`, `convert.py`, `display_context.py`, `getters.py`, `interpolate.py`, `compare.py`, `distribution.py`. After M6 the Python `beancount/` package becomes a thin shim over the Rust crate.

### M7 — scripts (CLI binaries)

Port `beancount/scripts/check.py`, `format.py`, `example.py`, `doctor.py` into `crates/beancount/src/scripts/{check,format,example,doctor}.rs` (library implementations) plus thin binary entry points in `crates/beancount-bin/src/bin/bean-{check,format,example,doctor}.rs`. Each ships with a differential test that compares its stdout to the Python script's stdout on a fixture corpus.

### M8 — Release

Publish `beancount` (the main library) and `beancount-py` (the PyO3 facade) to crates.io. Cut a 1.0.

## Workspace layout

**Guiding principle: mirror upstream.** The Rust tree should look structurally like `../beancount/beancount/` so anyone familiar with the Python codebase can navigate it, and so one Python file maps to one Rust file. We deviate only when Rust forces our hand (separate `cdylib` crate for the PyO3 artifact; separate binary crate for CLIs in Phase 2).

```
beancount-rs/
├── Cargo.toml                  # workspace
├── crates/
│   ├── beancount/              # mirrors ../beancount/beancount/ — the main library crate
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs          # mirrors __init__.py: re-exports the api module
│   │       ├── api.rs          # mirrors api.py: the v3 public surface
│   │       ├── loader.rs       # mirrors loader.py
│   │       ├── core/           # mirrors core/
│   │       │   ├── mod.rs
│   │       │   ├── data.rs
│   │       │   ├── number.rs
│   │       │   ├── amount.rs
│   │       │   ├── position.rs
│   │       │   ├── inventory.rs
│   │       │   ├── account.rs
│   │       │   ├── account_types.rs
│   │       │   ├── flags.rs
│   │       │   ├── prices.rs
│   │       │   ├── convert.rs
│   │       │   ├── display_context.rs
│   │       │   ├── distribution.rs
│   │       │   ├── compare.rs
│   │       │   ├── getters.rs
│   │       │   ├── interpolate.rs
│   │       │   └── realization.rs
│   │       ├── parser/         # mirrors parser/ (booking lives here, NOT as its own crate)
│   │       │   ├── mod.rs
│   │       │   ├── lexer.rs    # mirrors lexer.l (logos)
│   │       │   ├── grammar.lalrpop  # mirrors grammar.y (lalrpop)
│   │       │   ├── parser.rs   # mirrors parser.py: orchestration over the generated parser
│   │       │   ├── booking.rs
│   │       │   ├── booking_full.rs
│   │       │   ├── booking_method.rs
│   │       │   ├── options.rs
│   │       │   ├── printer.rs
│   │       │   ├── context.rs
│   │       │   ├── cmptest.rs
│   │       │   ├── hashsrc.rs
│   │       │   └── version.rs
│   │       ├── ops/            # mirrors ops/ — populated in Phase 2 M4
│   │       │   └── mod.rs
│   │       ├── plugins/        # mirrors plugins/ — populated in Phase 2 M5
│   │       │   └── mod.rs
│   │       ├── scripts/        # mirrors scripts/ — populated in Phase 2 M7
│   │       │   └── mod.rs
│   │       └── utils/          # mirrors utils/
│   │           └── mod.rs
│   ├── beancount-py/           # PyO3 facade crate (cdylib) — port-specific, no Python analogue
│   │   ├── Cargo.toml
│   │   └── src/lib.rs
│   └── beancount-bin/          # Phase 2 binaries (bean-check / -format / -example / -doctor)
│       ├── Cargo.toml
│       └── src/
│           └── bin/
│               ├── bean-check.rs
│               ├── bean-format.rs
│               ├── bean-example.rs
│               └── bean-doctor.rs
├── examples/
└── docs/
    └── superpowers/specs/
```

**Mapping from upstream Python to Rust (file-for-file):**

| Upstream path                          | Rust path                                          | Milestone |
| -------------------------------------- | -------------------------------------------------- | --------- |
| `beancount/__init__.py`                | `crates/beancount/src/lib.rs`                      | M1        |
| `beancount/api.py`                     | `crates/beancount/src/api.rs`                      | M3        |
| `beancount/loader.py`                  | `crates/beancount/src/loader.rs`                   | M4        |
| `beancount/core/*.py`                  | `crates/beancount/src/core/*.rs`                   | M3 / M6   |
| `beancount/parser/lexer.l`             | `crates/beancount/src/parser/lexer.rs`             | M1        |
| `beancount/parser/grammar.y`           | `crates/beancount/src/parser/grammar.lalrpop`      | M1        |
| `beancount/parser/parser.py`           | `crates/beancount/src/parser/parser.rs`            | M1        |
| `beancount/parser/booking*.py`         | `crates/beancount/src/parser/booking*.rs`          | M2        |
| `beancount/parser/{printer,options,…}` | `crates/beancount/src/parser/{printer,options,…}`  | M6        |
| `beancount/ops/*.py`                   | `crates/beancount/src/ops/*.rs`                    | M4        |
| `beancount/plugins/*.py`               | `crates/beancount/src/plugins/*.rs`                | M5        |
| `beancount/scripts/*.py`               | `crates/beancount/src/scripts/*.rs`                | M7        |
| `beancount/utils/*.py`                 | `crates/beancount/src/utils/*.rs`                  | as needed |
| (no analogue)                          | `crates/beancount-py/src/lib.rs`                   | M1        |
| `bin/bean-*`                           | `crates/beancount-bin/src/bin/bean-*.rs`           | M7        |

`beancount-py` is the only crate built in Phase 1 with a user-visible end-product (the `.so` dropped into `../beancount/beancount/parser/`). The main `beancount` crate grows file-by-file as milestones land. `beancount-bin` stays empty until Phase 2 M7.

## Test oracle strategy

Three layers, in order of decreasing fidelity:

1. **Upstream suite, swapped extension.** The load-bearing signal. After each milestone, `cd ../beancount && uv run pytest beancount` must be green with the Rust-built `.so` in place. This catches regressions that Rust unit tests can't see because they involve Python-side glue.
2. **Differential harness.** Rust integration test (`beancount-py/tests/differential.rs`) that, for each fixture, calls `load_file` twice — once via pure-upstream, once via Rust-swapped — and asserts `(entries, errors, options_map)` equality. Fixtures: `examples/example.beancount`, plus a corpus we grow as we encounter bugs. Each bug becomes a fixture.
3. **Rust-side unit tests.** Per-crate `#[test]` coverage. These exist mostly so failing CI points at the right crate; the truth is in layers 1 and 2.

In Phase 2, layer 1 fades as Python disappears; layer 2 stays as a regression net (running the v3.2.2 upstream as the oracle) until the Rust implementation has a full year of production use, then can be retired.

## Open questions / risks

- **Indent-significant lexing.** Beancount postings are indented under their transaction. Upstream handles this in the flex lexer with a custom INDENT-tracking column counter. The `logos` port needs to replicate this exactly, including the way blank lines and comments interact with indent tracking. This is the highest-uncertainty piece of M1 — budget a spike before committing to logos.
- **Decimal precision.** `rust_decimal` caps at 28-29 significant digits. Most beancount ledgers use ≤10 decimal places, so this is comfortable, but a stress test against a high-precision FX ledger should run before M3. If it fails, swap to `bigdecimal` (with the performance hit) at the M3 boundary, not earlier.
- **Pickle cache compatibility.** Upstream's loader writes a `pickle` cache of parsed entries. Rust-built Python objects must pickle/unpickle identically. PyO3 `__reduce__` support is mature but worth a spike inside M3.
- **Error message parity.** Upstream tests assert on error message strings in some places. We will need to either reproduce exact strings or update those tests. Prefer reproducing exact strings during Phase 1 to keep the test suite untouched; revisit in Phase 2 when we own the test files.
- **Bison error recovery.** The Bison grammar uses `error` productions for recovery. lalrpop has `!` error recovery but it works differently. The translation is not 1:1 and will likely change which inputs produce one-error-per-file vs. cascading errors. Budget time for this in M1.
- **`grammar.py` action layer.** Upstream's `grammar.y` action code calls into `beancount/parser/grammar.py` (Python-side helpers that build the directive objects). Our Rust port absorbs both layers. Verify nothing else in upstream imports `grammar.py` directly before deleting it.

## Out of scope for this design doc

- Detailed milestone-internal task breakdown — that goes into per-milestone implementation plans (writing-plans skill, one plan per milestone).
- CI/CD setup, release process, versioning policy — addressed at M8.
- Documentation strategy for the Rust crate — addressed at M8.
- License audit (upstream is GPL-2.0-only; the Rust port inherits that, but we should formalize a `COPYING` file at repo init).
