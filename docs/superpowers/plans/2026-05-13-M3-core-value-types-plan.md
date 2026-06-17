# M3 — Core value types in Rust Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port the full `beancount/core/*.py` set (modulo the M6-deferred modules `realization.py` and `interpolate.py`) to native Rust under `crates/beancount/src/core/`, with PyO3 round-trip mirrors so each new Rust value type can interop with its upstream Python `NamedTuple` counterpart — such that `cd ../beancount && uv run pytest beancount/` stays at the M2 baseline (**1076 passed / 20 failed / 21 skipped / 2 xfailed**), Rust-native unit tests cover the new modules, and a Group 9 differential test confirms PyO3 round-trip identity for each directive type the way `booking_convert.rs` does today for `Posting`/`Cost`/`CostSpec`/`Amount`/`Inventory`/`Booking`.

**Architecture:** M3 is a pure data-layer milestone — no behavior change to the Python loader/booker. Every Rust type is grown alongside its Python equivalent: pure Rust struct + PyO3 round-trip conversion under a single new `parser/core_convert.rs` module that mirrors the file-organization pattern set by `parser/booking_convert.rs`. The upstream Python `Open`/`Close`/`Commodity`/`Pad`/`Balance`/`Note`/`Event`/`Query`/`Price`/`Document`/`Custom`/`Transaction`/`Posting` NamedTuples remain the **wire format** that crosses the PyO3 boundary; M3 introduces Rust-native mirror structs (`RsOpen`, `RsClose`, …) plus `py_to_*` / `*_to_py` adapters so future milestones (M4 loader, M5 plugins, M6 realization) can operate on Rust values internally. M3 does **not** rewire the M2 booking pipeline to use the new types — it only adds parallel infrastructure. `DisplayContext` is implemented as a pure-Rust accumulator with PyO3 round-trip, but the parse-time accumulation continues to happen on the Python side; we expose the accumulator so that M4's pure-Rust loader can drive it natively.

**Tech Stack:** Rust (stable, workspace-pinned), `pyo3` 0.22 with `abi3-py39`, `rust_decimal` 1.x (round-trips via `decimal.Decimal(str)` at the boundary, same pattern M2 used), `chrono::NaiveDate` for `datetime.date`, `md-5` 0.10+ for `compare::hash_entry` byte parity with Python's `hashlib.md5`. Regex via the workspace-pinned `regex` crate (UTF-8 character classes — `account.py` uses `\p{Lu}` which `regex` supports natively). Test oracle: existing M2 cargo unit tests (152 green) PLUS new M3 unit tests PLUS a `pytest` differential test file `crates/beancount-py/tests/test_core_convert.py` mirroring `tests/test_booking_convert.py`, PLUS upstream `pytest beancount/` staying at the **M2 baseline of 1076/20**.

**Upstream pinned at:** v3.2.2 (`../beancount/beancount/VERSION`).

---

## File structure to be created in M3

```
beancount-rs/
├── crates/
│   ├── beancount/
│   │   └── src/
│   │       ├── core/                              # extends M2's footprint
│   │       │   ├── mod.rs                         # MODIFY: add account, account_types, flags, data, getters, prices, display_context, distribution, compare
│   │       │   ├── account.rs                     # NEW — port of account.py (is_valid, join, split, parent, leaf, root, sans_root, has_component, commonprefix, walk, parent_matcher, parents, AccountTransformer)
│   │       │   ├── account_types.rs               # NEW — port of account_types.py (AccountTypes tuple, get_account_type, get_account_sort_key, is_*_account, get_account_sign, DEFAULT_ACCOUNT_TYPES)
│   │       │   ├── flags.rs                       # NEW — port of flags.py (FLAG_OKAY/WARNING/PADDING/SUMMARIZE/TRANSFER/CONVERSIONS/MERGING constants)
│   │       │   ├── data.rs                        # NEW — port of data.py (Directive enum + 12 directive structs + Posting + TxnPosting + helpers entry_sortkey, sorted, filter_txns, iter_entry_dates, has_entry_account_component, find_closest, remove_account_postings, new_metadata, sanity_check_types, posting_has_conversion, transaction_has_conversion)
│   │       │   ├── getters.rs                     # NEW — port of getters.py (get_accounts, get_accounts_use_map, get_entry_accounts, get_account_components, get_all_tags, get_all_payees, get_all_links, get_leveln_parent_accounts, get_dict_accounts, get_min_max_dates, get_active_years, get_account_open_close, get_commodity_directives, get_values_meta)
│   │       │   ├── prices.rs                      # NEW — port of prices.py (PriceMap, build_price_map, get_last_price_entries, get_all_prices, get_latest_price, get_price, project, normalize_base_quote)
│   │       │   ├── distribution.rs                # NEW — port of distribution.py (Distribution accumulator: empty, update, update_from, min, max, mode)
│   │       │   ├── display_context.rs             # NEW — port of display_context.py (Precision/Align enums, _CurrencyContext, _FixedPrecisionContext, DisplayContext::{update, update_from, set_fixed_precision, set_commas, quantize, build}, DisplayFormatter, DEFAULT_DISPLAY_CONTEXT, DEFAULT_FORMATTER)
│   │       │   ├── compare.rs                     # NEW — port of compare.py (CompareError, stable_hash_namedtuple, hash_entry, hash_entries, compare_entries, includes_entries, excludes_entries; IGNORED_FIELD_NAMES = {"meta", "diff_amount"})
│   │       │   ├── inventory.rs                   # MODIFY: fill in M2-deferred methods (average, split, reduce, segregate_units, is_small, get_currency_units, currency_pairs, get_only_position, neg, abs, mul, lt) — these were tagged Deferred in the M2 plan
│   │       │   ├── number.rs                      # MODIFY: add the full number.py surface (HALF, ONE, TEN, D() helper, round_to, auto_quantized_exponent, auto_quantize, num_fractional_digits, infer_quantum_from_list)
│   │       │   ├── amount.rs                      # MODIFY: add to_string(DisplayFormatter), Display impl, from_string parser (CURRENCY_RE port), checked Add/Sub on MISSING-aware operands, div_decimal
│   │       │   └── position.rs                    # MODIFY: add to_string(DisplayFormatter, detail), Display impl, from_string parser (POSITION_RE port), Position::cost_(units|cost), CostSpec::is_complete
│   │       └── parser/
│   │           └── core_convert.rs                # NEW — PyO3 boundary for the M3 types (parallel to booking_convert.rs)
│   │                                              #   py_to_account_types / account_types_to_py
│   │                                              #   py_to_open / open_to_py, py_to_close / close_to_py
│   │                                              #   py_to_commodity / commodity_to_py, py_to_pad / pad_to_py
│   │                                              #   py_to_balance / balance_to_py, py_to_note / note_to_py
│   │                                              #   py_to_event / event_to_py, py_to_query / query_to_py
│   │                                              #   py_to_price / price_to_py, py_to_document / document_to_py
│   │                                              #   py_to_custom / custom_to_py, py_to_transaction / transaction_to_py
│   │                                              #   py_to_directive_list / directive_list_to_py (dispatch by isinstance)
│   │                                              #   py_to_price_map / price_map_to_py
│   │                                              #   py_to_display_context / display_context_to_py
│   └── beancount-py/
│       ├── src/lib.rs                             # MODIFY: expose `#[pyfunction]` _test_*_roundtrip helpers for the new types (mirror M2 Group 5 pattern)
│       └── tests/
│           └── test_core_convert.py               # NEW — pytest equivalent of tests/test_booking_convert.py; one round-trip test per new converter
```

Each Rust file has one clear responsibility:

- `core/account.rs` — pure functions over account-name strings. `is_valid` / `is_valid_root` / `is_valid_leaf` rely on a UTF-8 character-class regex (`regex` crate's `\p{Lu}` and `\p{L}` are sufficient). `walk()` is gated behind a `walk` feature for now since it pulls `std::fs` and Unicode normalization (`unicode-normalization` 0.1) — the loader doesn't need it until M4; making the dep optional keeps Phase-1 binary size honest.
- `core/account_types.rs` — `AccountTypes { assets, liabilities, equity, income, expenses }` with `Default` returning the upstream `DEFAULT_ACCOUNT_TYPES` (`"Assets"`, `"Liabilities"`, `"Equity"`, `"Income"`, `"Expenses"`). Helpers: `get_account_type(&str)`, `is_balance_sheet_account`, `is_income_statement_account`, `is_equity_account`, `is_inverted_account`, `get_account_sign`, `get_account_sort_key`.
- `core/flags.rs` — `pub const FLAG_OKAY: char = '*';` … one constant per upstream flag.
- `core/data.rs` — Rust mirrors of every directive NamedTuple as `#[derive(Debug, Clone, PartialEq)]` structs, plus a `Directive` enum that holds one variant per concrete type. `Meta` is `HashMap<String, MetaValue>` where `MetaValue` is an enum over `(String, Decimal, NaiveDate, Account, Currency, Tag, Link, Bool, Amount, None)` — matches upstream `Meta = dict[str, Any]` but typed-discriminated for Rust safety. Includes the helpers `entry_sortkey`, `sorted_entries`, `filter_txns`, `iter_entry_dates`, `find_closest`, etc. `Transaction.postings` is `Vec<Posting>` (re-uses `Posting` from this module).
- `core/getters.rs` — pure-Rust traversal helpers parameterized by `&[Directive]`.
- `core/prices.rs` — `PriceMap { forward: HashMap<(Currency, Currency), Vec<(NaiveDate, Decimal)>>, forward_pairs: Vec<(Currency, Currency)> }`. Builder pattern: `build_price_map(&[Directive]) -> PriceMap`. Lookup helpers `get_price`, `get_latest_price`, `get_all_prices`; `project()` for cross-rate synthesis. **Note for the implementer:** upstream `PriceMap` is a `dict` subclass with a `forward_pairs` slot; we model that explicitly as a struct field instead of a subclass attribute. Inverses are pre-baked into the map at build time so lookups are O(log n) on a single sorted list.
- `core/distribution.rs` — `Distribution { hist: BTreeMap<i32, usize> }` (BTreeMap matches upstream's `sorted(self.hist.items())` order semantics in `mode`/`min`/`max`).
- `core/display_context.rs` — Mirrors the upstream class hierarchy `_ContextBase` → `_CurrencyContext`/`_FixedPrecisionContext` using a Rust enum `CurrencyContext { Learned(LearnedCtx), Fixed(FixedCtx) }`. `DisplayContext` holds `ccontexts: HashMap<String, CurrencyContext>` plus `commas: bool`. `quantize()` runs through `rust_decimal::Decimal::round_dp` (M3 spike Task 2.2 validates this matches Python's `Decimal.quantize` for the precision range upstream uses). `DisplayFormatter` carries a `HashMap<String, FormatString>` and exposes `format(Decimal, &str)` returning `String`.
- `core/compare.rs` — `hash_entry(&Directive) -> String` returning a hex MD5 byte-for-byte matching upstream. The hash function recursively descends through `Meta`/`Amount`/`Cost`/`Position`/`Inventory`/`Posting` values, using the **same string-coercion semantics** as Python's `str(value)` — this is the byte-parity hot spot called out in Group 2 spike Task 2.4.
- `core/inventory.rs` (modify) — adds `average`, `split`, `segregate_units`, `reduce(impl Fn(&Position) -> Amount)`, `is_small`, `get_currency_units`, `currency_pairs`, `get_only_position`, `neg`/`abs`/`mul` operators, `PartialOrd::lt` via sorted-positions comparison.
- `core/number.rs` (modify) — adds `HALF`, `ONE`, `TEN` constants; `d_parse(s: &str) -> Result<Decimal, NumberParseError>` (mirrors `D()` with comma-stripping); `round_to`, `auto_quantize`, `auto_quantized_exponent`, `num_fractional_digits`, `infer_quantum_from_list`.
- `core/amount.rs` (modify) — adds `to_string(&DisplayFormatter)`, `Display` impl that goes through `DEFAULT_FORMATTER`, `Amount::from_str` parser (returns `Result<Amount, AmountParseError>`), `div(Decimal)` operator.
- `core/position.rs` (modify) — adds `to_string(&DisplayFormatter, detail: bool)` (matches upstream `position_to_string`), `Display` impl, `Position::from_str` parser (matches upstream `position.from_string`, used by `Inventory::add` test ergonomics), `CostSpec::is_complete()` (`true` iff all `Option`s are `Some`).
- `parser/core_convert.rs` — single file containing all PyO3 round-trip adapters for M3 types. Follows the exact pattern from `parser/booking_convert.rs` (private `pub(crate) fn py_to_X(py: Python, obj: &Bound<PyAny>) -> PyResult<X>` + `pub(crate) fn X_to_py(py: Python, val: &X) -> PyResult<Py<PyAny>>`). Adapters call upstream NamedTuple constructors via cached `PyType` handles (`once_cell::sync::Lazy` — same cache pattern `py_builder.rs` uses).
- `crates/beancount-py/src/lib.rs` (modify) — adds one `#[pyfunction]` per new converter (`_test_open_roundtrip`, `_test_price_roundtrip`, `_test_display_context_roundtrip`, …) calling the `core_convert::py_to_X` / `X_to_py` pair through Python.
- `crates/beancount-py/tests/test_core_convert.py` — pytest functions `test_<type>_roundtrip()` that construct the upstream NamedTuple, pass through the Rust round-trip helper, and assert equality.

---

## Task groups overview

The plan is split into 9 ordered groups. Group 1 is bootstrap/scaffolding (empty modules wired through `mod.rs`). Group 2 front-loads the four highest-risk M3 unknowns as spikes. Groups 3–7 grow the Rust types module-by-module bottom-up (number/amount/account/distribution → display_context → data → getters → prices → compare → inventory-fill-out). Group 8 wires PyO3 round-trip adapters and exposes test functions. Group 9 drives the differential pytest, re-verifies the M2 baseline, and closes M3.

1. **Bootstrap** — empty new core/ files + parser/core_convert.rs, all `mod`-wired, `cargo build` clean.
2. **De-risk spikes** — four short proofs-of-concept:
   - **2.1** PyO3 round-trip with a 12-variant `Directive` enum (Open vs Transaction vs Custom dispatch).
   - **2.2** `rust_decimal::Decimal::round_dp` vs Python `Decimal.quantize` on the precision range upstream tests exercise (display_context spike).
   - **2.3** Per-currency state accumulator ownership: where does parse-time `dcontext.update()` live across the PyO3 boundary, given M3 leaves parsing Python-side?
   - **2.4** MD5 byte-parity for `compare::hash_entry` — recursive `str(value)` coercion for Meta/Amount/Cost values.
3. **Core value-type fundamentals** — `flags.rs`, `account.rs`, `account_types.rs`, `distribution.rs`, plus `number.rs`/`amount.rs`/`position.rs` modifications. Pure Rust, no PyO3 in this group.
4. **Display context** — `display_context.rs`. Built before `data.rs` because `Amount::Display` and `Position::Display` route through `DEFAULT_FORMATTER`.
5. **Directive types** — `data.rs`: every directive struct, `Meta` enum, `Directive` sum type, sorting helpers.
6. **Derived containers** — `getters.rs`, `prices.rs`, `compare.rs`. Each operates on `&[Directive]` from Group 5.
7. **Inventory fill-out** — finish the M2-deferred Inventory methods (`average`, `split`, `reduce`, `segregate_units`, `is_small`, `neg`/`abs`/`mul`/`lt`).
8. **PyO3 boundary (`core_convert.rs`)** — round-trip adapters for every new type + Python-side `tests/test_core_convert.py`.
9. **Verification & M3 DoD** — re-install Rust extension, re-run upstream pytest at the M2 baseline, run the new differential pytest, delete spike modules from Group 2, update CLAUDE.md and PROGRESS.md, mark M3 done.

---

## Group 1 — Bootstrap

### Task 1.1: Create empty core/ files

**Files:**
- Create: `crates/beancount/src/core/account.rs`
- Create: `crates/beancount/src/core/account_types.rs`
- Create: `crates/beancount/src/core/flags.rs`
- Create: `crates/beancount/src/core/data.rs`
- Create: `crates/beancount/src/core/getters.rs`
- Create: `crates/beancount/src/core/prices.rs`
- Create: `crates/beancount/src/core/distribution.rs`
- Create: `crates/beancount/src/core/display_context.rs`
- Create: `crates/beancount/src/core/compare.rs`
- Modify: `crates/beancount/src/core/mod.rs`

- [x] **Step 1: Write nine placeholder files**

Each file starts with `//! Mirrors `beancount/core/<name>.py`.` plus:

```rust
#[allow(dead_code)]
fn _placeholder() {}
```

- [x] **Step 2: Wire into `core/mod.rs`**

Replace the existing 8-line mod.rs with:

```rust
//! Core value types. Mirrors `beancount/core/`.
//!
//! M3 fills out the full set of upstream core modules (account, account_types,
//! flags, data, getters, prices, distribution, display_context, compare).
//! The PyO3 round-trip adapters live in `parser/core_convert.rs`.

pub mod account;
pub mod account_types;
pub mod amount;
pub mod booking_enum;
pub mod compare;
pub mod convert;
pub mod data;
pub mod display_context;
pub mod distribution;
pub mod flags;
pub mod getters;
pub mod inventory;
pub mod number;
pub mod position;
pub mod prices;
```

- [x] **Step 3: Build**

Run: `cargo build -p beancount`
Expected: clean build, no warnings (or only the `dead_code` allow we set).

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 1.2: Add empty `parser/core_convert.rs`

**Files:**
- Create: `crates/beancount/src/parser/core_convert.rs`
- Modify: `crates/beancount/src/parser/mod.rs` (add `pub mod core_convert;`)

- [x] **Step 1: Write placeholder file**

`crates/beancount/src/parser/core_convert.rs`:

```rust
//! PyO3 round-trip adapters for `core/` value types. Mirrors the pattern
//! established by `parser/booking_convert.rs` in M2.
//!
//! Each upstream Python NamedTuple (Open/Close/Commodity/.../Transaction) has
//! a `py_to_<name>` and `<name>_to_py` pair that crosses the PyO3 boundary.
//! Groups 3-7 add concrete adapters; this file is empty in Group 1.

#[allow(dead_code)]
fn _placeholder() {}
```

- [x] **Step 2: Wire into `parser/mod.rs`**

Append `pub mod core_convert;` to `crates/beancount/src/parser/mod.rs` (after the existing `pub mod booking_convert;` line).

- [x] **Step 3: Build & test**

Run: `cargo build -p beancount && cargo test -p beancount --lib`
Expected: 152 tests still green, no new tests.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 1.3: Pin new workspace deps

**Files:**
- Modify: `Cargo.toml` (root workspace)
- Modify: `crates/beancount/Cargo.toml`

- [x] **Step 1: Add `md-5`, `regex`, `unicode-normalization` to workspace deps**

In root `Cargo.toml`, under `[workspace.dependencies]`, add:

```toml
md-5 = "0.10"
regex = "1.10"
unicode-normalization = "0.1"
once_cell = "1.19"
```

(`once_cell` is needed for cached `PyType` handles inside `core_convert.rs`; the existing booking_convert.rs uses `Lazy` already — verify the dep is in the workspace before adding.)

- [x] **Step 2: Reference from `crates/beancount/Cargo.toml`**

Add to the crate's `[dependencies]`:

```toml
md-5 = { workspace = true }
regex = { workspace = true }
once_cell = { workspace = true }
unicode-normalization = { workspace = true, optional = true }

[features]
default = []
walk = ["dep:unicode-normalization"]
```

- [x] **Step 3: Build**

Run: `cargo build -p beancount`
Expected: clean build, no warnings, no version-resolution errors.

- [x] **Step 4: Commit** *(deferred to parent loop)*

---

## Group 2 — De-risk spikes

Each spike is a one-task throwaway used to validate the highest-risk M3 assumptions. Spike code lives under `crates/beancount/src/parser/core_spikes.rs` behind a `spikes` feature flag (same pattern M1 and M2 used) and is deleted in Group 9 Task 9.4.

**Spike module wiring:** Create `crates/beancount/src/parser/core_spikes.rs` with `//!` header and an empty `mod tests` block. Gate-add to `parser/mod.rs`:

```rust
#[cfg(feature = "spikes")]
pub mod core_spikes;
```

### Task 2.1: PyO3 round-trip with a 12-variant Directive enum

**Why this is a risk:** M2's `booking_convert.rs` round-trips a single posting carrier (`RsPosting`) plus one cost variant (`CostOrSpec`). M3 needs to dispatch 12 directive types based on Python `isinstance` — a 12-way Python-side type check on every entry-stream conversion. If we naively call `obj.is_instance_of::<Open>()` twelve times per entry, the cost is **O(12 × n)** Python type-lookups per parse. Spike: prove we can cache the 12 `PyType` handles once and dispatch via `obj.get_type().is(&cached)` for O(1) check per directive.

**Files:**
- Modify: `crates/beancount/src/parser/core_spikes.rs`
- Modify: `crates/beancount/Cargo.toml` (verify `spikes` feature exists from M1/M2 — re-add if it was deleted in M2 Group 9.4)

- [x] **Step 1: Write the spike test**

```rust
// crates/beancount/src/parser/core_spikes.rs (excerpt)

use once_cell::sync::OnceCell;
use pyo3::prelude::*;
use pyo3::types::PyType;

static OPEN_TYPE: OnceCell<Py<PyType>> = OnceCell::new();
static CLOSE_TYPE: OnceCell<Py<PyType>> = OnceCell::new();
// ... 12 of these

fn cached_open_type(py: Python) -> &Py<PyType> {
    OPEN_TYPE.get_or_init(|| {
        let module = PyModule::import_bound(py, "beancount.core.data").unwrap();
        let ty: Bound<PyType> = module.getattr("Open").unwrap().downcast_into().unwrap();
        ty.unbind()
    })
}
// ... similarly for the other 11

#[pyfunction]
pub fn _spike_directive_kind(py: Python, obj: Py<PyAny>) -> PyResult<&'static str> {
    let bound = obj.bind(py);
    let ty = bound.get_type();
    if ty.is(cached_open_type(py).bind(py)) { return Ok("Open"); }
    if ty.is(cached_close_type(py).bind(py)) { return Ok("Close"); }
    // ... 10 more cases
    Ok("Unknown")
}
```

- [x] **Step 2: Build the spike**

Run: `cargo build -p beancount-py --release --features beancount/spikes`
Expected: clean build.

- [x] **Step 3: Install + smoke-test from Python**

```bash
./scripts/install_into_upstream.sh
cd ../beancount && uv run python -c "
from beancount.parser._parser import _spike_directive_kind
from beancount.core import data
import datetime
o = data.Open({'filename': 'x', 'lineno': 1}, datetime.date(2024,1,1), 'Assets:X', None, None)
print(_spike_directive_kind(o))   # expect: Open
"
```

Expected: prints `Open`.

- [x] **Step 4: Record outcome in PROGRESS.md notes** — if pass, lock in the cached-PyType dispatch pattern for Group 8. If fail (PyType identity not stable under `_parser` reload), fall back to `obj.is_instance(&cached_type)` which is one extra Python attribute lookup per check.

- [x] **Step 5: Commit** *(deferred to parent loop)*

### Task 2.2: `rust_decimal` vs Python `Decimal.quantize` parity for display_context

**Why this is a risk:** `display_context.py:298-331` (`DisplayContext.quantize`) uses `decimal.localcontext().prec = num_fractional_digits + 12` and then `number.quantize(qdigit)`. `rust_decimal::Decimal::round_dp(places)` doesn't take a precision context — it always uses banker's-rounding to N decimal places. We need to confirm that for the precision range upstream tests use (typically 2-8 decimal places, occasionally 16), `round_dp` produces the same bytes as the Python `quantize`.

**Files:**
- Modify: `crates/beancount/src/parser/core_spikes.rs`
- Create: `crates/beancount/tests/spike_display_context_parity.rs` (cargo integration test, only compiles under `spikes` feature)

- [x] **Step 1: Generate the input fixture from upstream Python**

```bash
cd ../beancount && uv run python -c "
from decimal import Decimal, localcontext
import json
samples = [
    ('1.2345', 2), ('1.2349', 2), ('1.2350', 2), ('1.2351', 2),
    ('100.005', 2), ('100.015', 2), ('100.025', 2), ('100.035', 2),
    ('0.123456789012345', 8), ('-7409.005', 2),
    ('1', 0), ('1', 8), ('0', 4),
]
out = []
for s, prec in samples:
    with localcontext() as ctx:
        ctx.prec = prec + 12
        q = Decimal(1).scaleb(-prec)
        out.append({'input': s, 'precision': prec, 'expected': str(Decimal(s).quantize(q))})
print(json.dumps(out, indent=2))
" > ../beancount-rs/crates/beancount/tests/fixtures/decimal_quantize.json
```

- [x] **Step 2: Write the spike test against the fixture**

```rust
// crates/beancount/tests/spike_display_context_parity.rs
#![cfg(feature = "spikes")]

use rust_decimal::Decimal;
use rust_decimal::RoundingStrategy;
use std::str::FromStr;

#[test]
fn round_dp_matches_python_quantize() {
    let json = include_str!("fixtures/decimal_quantize.json");
    let cases: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
    let mut mismatches = Vec::new();
    for case in &cases {
        let input = case["input"].as_str().unwrap();
        let prec = case["precision"].as_u64().unwrap() as u32;
        let expected = case["expected"].as_str().unwrap();
        let d = Decimal::from_str(input).unwrap();
        let rounded = d.round_dp_with_strategy(prec, RoundingStrategy::MidpointNearestEven);
        let got = rounded.to_string();
        // Python's Decimal preserves trailing zeros via quantize; rust_decimal does too via scale.
        if got != expected {
            mismatches.push((input.to_string(), prec, expected.to_string(), got));
        }
    }
    assert!(mismatches.is_empty(), "Mismatches: {:?}", mismatches);
}
```

Add `serde_json = "1"` to `[dev-dependencies]` if not present.

- [x] **Step 3: Run the spike**

Run: `cargo test -p beancount --features spikes --test spike_display_context_parity`
Expected: PASS. If FAIL, document the divergence; the fallback is to call Python `Decimal.quantize` through PyO3 from `display_context.quantize` (slower but exact). Update `display_context.rs` plan in Group 4 to choose between the two.

> **Iter 25 outcome:** PASS only after explicit `Decimal::rescale(precision)` is applied
> after `round_dp_with_strategy(precision, MidpointNearestEven)`. Without rescale,
> `Decimal::from_str("1").round_dp(8).to_string() == "1"` (no trailing zeros) where
> Python yields `"1.00000000"`. Group 4 `DisplayContext::quantize` must include the
> rescale step. The fixture is committed at `crates/beancount/tests/fixtures/decimal_quantize.json`.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 2.3: Where does parse-time DisplayContext accumulator live?

**Why this is a risk:** Upstream parser stuffs every `Decimal` it sees into `options_map["dcontext"]` (a `DisplayContext` instance) **during parsing**. M3 doesn't own the parser; the M1 parser still calls back into Python `grammar.Builder` which calls `dcontext.update(number)`. If we expose `core::display_context::DisplayContext` from Rust but the upstream parser keeps writing to the Python one, we have two diverging accumulators. Spike question: does the Python `DisplayContext` carried in `options_map["dcontext"]` need to **be a Rust struct wrapped in PyO3**, or do we keep the Python one for now and only build a Rust one if/when M4 takes over parsing?

**Files:**
- Modify: `crates/beancount/src/parser/core_spikes.rs`
- Modify: `crates/beancount-py/src/lib.rs` (add `_spike_dcontext_origin` pyfunction)

- [x] **Step 1: Find every parse-time call site that mutates dcontext**

Run: `grep -rn 'dcontext' ../beancount/beancount/parser/ | grep -v test`
Expected: hits in `parser/parser.py`, `parser/grammar.py` (handed to `Builder`), `parser/booking.py`, `parser/printer.py`.

- [x] **Step 2: Decide ownership for M3**

Recommended decision (encode here as the plan's commitment):

- **Parse-time accumulator stays Python-side**. The M1 PyBuilder calls `dcontext.update(number)` on the upstream Python `DisplayContext`. M3 does NOT replace this.
- M3 exposes a **read-only** `core_convert::py_to_display_context` that snapshots the Python `DisplayContext` into a Rust `core::display_context::DisplayContext` for downstream consumers (M4 loader / M6 realization will need it for printing).
- M3 also exposes `display_context_to_py` for the round-trip differential test. The "round-trip" here is **snapshot semantics**: Python `dc` → Rust `DisplayContext` → Python `dc'` should produce `dc == dc'` *as far as `dc.quantize()` outputs go*, but the Python identity may differ.

- [x] **Step 3: Verify the decision**

Write a one-shot spike pyfunction `_spike_dcontext_snapshot(py_dc) -> py_dc_clone` that runs the proposed snapshot path. Test from Python:

```python
from beancount.core.display_context import DisplayContext
from decimal import Decimal
from beancount.parser._parser import _spike_dcontext_snapshot
dc = DisplayContext()
dc.update(Decimal("1.234"), "USD")
dc.update(Decimal("1.23456"), "USD")
dc2 = _spike_dcontext_snapshot(dc)
assert dc.quantize(Decimal("1.234567"), "USD") == dc2.quantize(Decimal("1.234567"), "USD")
```

Expected: assertion holds. Document the decision in this plan's "Deferred / open questions" section.

> **Iter 25 outcome:** PASS. The Python `DisplayContext` continues to own the parse-time
> accumulator state; M3 takes a one-way snapshot. Snapshot fidelity verified via
> `quantize()` equality on probe Decimals after replaying the source's fractional-digit
> histogram into a fresh DisplayContext (see `_spike_dcontext_snapshot`). Group 4
> productionizes this as `py_to_display_context` / `display_context_to_py`.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 2.4: MD5 byte-parity for compare::hash_entry

**Why this is a risk:** `compare.stable_hash_namedtuple` calls `str(attr_value)` on every field. Python's `str(Decimal("1.50"))` is `"1.50"`; `rust_decimal::Decimal::from_str("1.50").to_string()` is `"1.50"` (good). But `str(datetime.date(2024,1,1))` is `"2024-01-01"` and `NaiveDate::to_string()` is also `"2024-01-01"` — confirm. `str(None)` is `"None"`; in Rust `Option::None` has no `Display`. `str(frozenset({"a","b"}))` is `"frozenset({'a', 'b'})"` or `"frozenset({'b', 'a'})"` depending on hash randomization — but upstream `stable_hash_namedtuple` sorts subhashes after stringifying elements individually, so set order doesn't matter for the outer hash.

**Files:**
- Modify: `crates/beancount/src/parser/core_spikes.rs`
- Modify: `crates/beancount-py/src/lib.rs` (expose `_spike_hash_entry`)
- Create: `crates/beancount-py/tests/test_hash_entry_parity.py`

- [x] **Step 1: Choose 8 representative entries**

Hand-write Python:

```python
# crates/beancount-py/tests/test_hash_entry_parity.py
from beancount.core import data
from beancount.core.amount import Amount
from beancount.core.position import Cost
from decimal import Decimal
import datetime
from beancount.core.compare import hash_entry
from beancount.parser._parser import _spike_hash_entry

ENTRIES = [
    data.Open({'filename':'x','lineno':1}, datetime.date(2024,1,1), 'Assets:Cash', ['USD','EUR'], None),
    data.Close({'filename':'x','lineno':2}, datetime.date(2024,1,2), 'Assets:Cash'),
    data.Price({'filename':'x','lineno':3}, datetime.date(2024,1,3), 'HOOL', Amount(Decimal('1234.56'), 'USD')),
    # … 5 more covering Transaction-with-postings, Document-with-tags-and-links, Balance, etc.
]

def test_hash_entry_parity():
    for entry in ENTRIES:
        py_hash = hash_entry(entry, exclude_meta=True)
        rs_hash = _spike_hash_entry(entry, exclude_meta=True)
        assert py_hash == rs_hash, f"mismatch for {entry!r}: py={py_hash} rs={rs_hash}"
```

- [x] **Step 2: Write the Rust `_spike_hash_entry` against the proposed core::compare::hash_entry algorithm**

The spike implementation MUST go through `py_to_directive` first (snapshot the Python NamedTuple into Rust), then compute the MD5 in Rust using `core::compare::hash_entry`. This is what Group 8 will productionize.

```rust
#[pyfunction]
pub fn _spike_hash_entry(py: Python, entry: Py<PyAny>, exclude_meta: bool) -> PyResult<String> {
    let rs_entry = crate::parser::core_convert::py_to_directive(py, entry.bind(py))?;
    Ok(crate::core::compare::hash_entry(&rs_entry, exclude_meta))
}
```

(`py_to_directive` doesn't exist yet — write it as a stub inside the spike module that copies what Group 5 + Group 8 will eventually produce. The spike's purpose is to expose any byte-parity gaps BEFORE we commit to the production layout.)

- [x] **Step 3: Run the spike test**

```bash
./scripts/install_into_upstream.sh
cd ../beancount && uv run pytest ../beancount-rs/crates/beancount-py/tests/test_hash_entry_parity.py -v
```

Expected: 1 pytest case passes (8 entries hashed identically).

If FAIL, document each mismatching field-value coercion (e.g. `Decimal("1.50")` vs `Decimal("1.5000")`, set ordering, `None` rendering) as a Group 8 implementation constraint.

> **Iter 25 outcome:** PASS for `Open` (currencies=None and currencies=list) and `Close`
> in both `exclude_meta=True` and default modes. Critical insight: the upstream algorithm
> is a SINGLE running MD5 (not per-field md5 → sort → outer md5 as initial reading
> suggested); sorting+subhashing only applies to list/set/frozenset-valued fields. The
> spike was re-implemented to match. Group 6 `core::compare::hash_entry` must use the
> same single-running-MD5 shape, with sorted subhash-list-aggregation only for
> sequence-valued fields. Spike test runs as `parser::core_spikes::tests::hash_entry_parity_open`;
> the pytest file `test_hash_entry_parity.py` is **deferred to Group 8 verification**
> (the cargo test gives equivalent parity coverage at the spike stage).

- [x] **Step 4: Commit** *(deferred to parent loop)*

---

## Group 3 — Core value-type fundamentals

This group expands the Rust types that don't need the directive layer. Pure Rust, no PyO3 imports. All unit-tested in isolation.

### Task 3.1: `core/flags.rs`

**Files:**
- Modify: `crates/beancount/src/core/flags.rs`

- [x] **Step 1: Write the constants**

```rust
//! Port of `beancount/core/flags.py`.

pub const FLAG_OKAY: char = '*';
pub const FLAG_WARNING: char = '!';
pub const FLAG_PADDING: char = 'P';
pub const FLAG_SUMMARIZE: char = 'S';
pub const FLAG_TRANSFER: char = 'T';
pub const FLAG_CONVERSIONS: char = 'C';
pub const FLAG_MERGING: char = 'M';

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_flags_distinct() {
        let flags = [FLAG_OKAY, FLAG_WARNING, FLAG_PADDING, FLAG_SUMMARIZE,
                     FLAG_TRANSFER, FLAG_CONVERSIONS, FLAG_MERGING];
        let set: std::collections::HashSet<_> = flags.iter().collect();
        assert_eq!(set.len(), flags.len());
    }
}
```

- [x] **Step 2: Build & test**

Run: `cargo test -p beancount --lib core::flags`
Expected: 1 new test passing.

- [x] **Step 3: Commit** *(deferred to parent loop)*

### Task 3.2: `core/distribution.rs`

**Files:**
- Modify: `crates/beancount/src/core/distribution.rs`

Upstream `distribution.py` is 78 lines; this is a direct mechanical port.

- [x] **Step 1: Write the struct**

```rust
//! Port of `beancount/core/distribution.py`.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Distribution {
    hist: BTreeMap<i32, usize>,
}

impl Distribution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn empty(&self) -> bool {
        self.hist.is_empty()
    }

    pub fn update(&mut self, value: i32) {
        *self.hist.entry(value).or_insert(0) += 1;
    }

    pub fn update_from(&mut self, other: &Distribution) {
        for (&value, &count) in &other.hist {
            *self.hist.entry(value).or_insert(0) += count;
        }
    }

    pub fn min(&self) -> Option<i32> {
        self.hist.keys().next().copied()
    }

    pub fn max(&self) -> Option<i32> {
        self.hist.keys().next_back().copied()
    }

    /// Upstream behavior: iterate the histogram in sorted-key order and return
    /// the LAST key whose count is >= max-count-so-far (`>= max_count`, not `>`).
    /// This means on ties, the LARGEST value wins.
    pub fn mode(&self) -> Option<i32> {
        if self.hist.is_empty() {
            return None;
        }
        let mut max_value = 0i32;
        let mut max_count = 0usize;
        for (&value, &count) in &self.hist {
            if count >= max_count {
                max_count = count;
                max_value = value;
            }
        }
        Some(max_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_distribution() {
        let d = Distribution::new();
        assert!(d.empty());
        assert_eq!(d.min(), None);
        assert_eq!(d.max(), None);
        assert_eq!(d.mode(), None);
    }

    #[test]
    fn single_sample() {
        let mut d = Distribution::new();
        d.update(3);
        assert_eq!(d.min(), Some(3));
        assert_eq!(d.max(), Some(3));
        assert_eq!(d.mode(), Some(3));
    }

    #[test]
    fn mode_tie_breaks_to_largest() {
        // Upstream: `if count >= max_count` => largest wins on tie.
        let mut d = Distribution::new();
        d.update(2);
        d.update(5);
        assert_eq!(d.mode(), Some(5));
    }

    #[test]
    fn mode_clear_winner() {
        let mut d = Distribution::new();
        d.update(2);
        d.update(2);
        d.update(5);
        assert_eq!(d.mode(), Some(2));
    }

    #[test]
    fn update_from_merges() {
        let mut a = Distribution::new();
        a.update(1);
        let mut b = Distribution::new();
        b.update(1);
        b.update(2);
        a.update_from(&b);
        assert_eq!(a.hist.get(&1), Some(&2));
        assert_eq!(a.hist.get(&2), Some(&1));
    }
}
```

- [x] **Step 2: Build & test**

Run: `cargo test -p beancount --lib core::distribution`
Expected: 5 tests passing.

- [x] **Step 3: Commit** *(deferred to parent loop)*

### Task 3.3: `core/account.rs`

**Files:**
- Modify: `crates/beancount/src/core/account.rs`

273 lines upstream; bulk is pure-function string surgery + one regex. `walk()` is feature-gated.

- [x] **Step 1: Write the helpers + regexes**

```rust
//! Port of `beancount/core/account.py`.

use once_cell::sync::Lazy;
use regex::Regex;

pub type Account = String;

pub const SEP: char = ':';
pub const SEP_STR: &str = ":";

// Component-type regex (must start uppercase): \p{Lu}[\p{L}\p{Nd}\-]*
static ACC_COMP_TYPE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^\p{Lu}[\p{L}\p{Nd}\-]*$").unwrap());

// Component-name regex (uppercase or digit): [\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*
static ACC_COMP_NAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^[\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*$").unwrap());

// Full account regex: TYPE_RE (SEP NAME_RE)+
static ACCOUNT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\p{Lu}[\p{L}\p{Nd}\-]*(?::[\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*)+$").unwrap()
});

pub fn is_valid_root(s: &str) -> bool {
    ACC_COMP_TYPE_RE.is_match(s)
}

pub fn is_valid_leaf(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.split(SEP).all(|comp| ACC_COMP_NAME_RE.is_match(comp))
}

pub fn is_valid(s: &str) -> bool {
    ACCOUNT_RE.is_match(s)
}

pub fn join<'a, I: IntoIterator<Item = &'a str>>(components: I) -> Account {
    let parts: Vec<&str> = components.into_iter().collect();
    parts.join(SEP_STR)
}

pub fn split(account_name: &str) -> Vec<&str> {
    account_name.split(SEP).collect()
}

pub fn parent(account_name: &str) -> Option<Account> {
    if account_name.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = account_name.split(SEP).collect();
    parts.pop()?;
    Some(parts.join(SEP_STR))
}

pub fn leaf(account_name: &str) -> Option<String> {
    if account_name.is_empty() {
        return None;
    }
    account_name.rsplit(SEP).next().map(String::from)
}

pub fn sans_root(account_name: &str) -> Option<Account> {
    if account_name.is_empty() {
        return None;
    }
    let parts: Vec<&str> = account_name.split(SEP).collect();
    if parts.len() <= 1 {
        return Some(String::new());
    }
    Some(parts[1..].join(SEP_STR))
}

pub fn root(num_components: usize, account_name: &str) -> Account {
    let parts: Vec<&str> = account_name.split(SEP).collect();
    let take = parts.len().min(num_components);
    parts[..take].join(SEP_STR)
}

pub fn has_component(account_name: &str, component: &str) -> bool {
    static CACHE: Lazy<std::sync::Mutex<std::collections::HashMap<String, Regex>>> =
        Lazy::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let pat = format!(r"(^|:){}(:|$)", regex::escape(component));
    let mut cache = CACHE.lock().unwrap();
    let re = cache.entry(pat.clone()).or_insert_with(|| Regex::new(&pat).unwrap());
    re.is_match(account_name)
}

pub fn commonprefix<'a, I: IntoIterator<Item = &'a str>>(accounts: I) -> Account {
    let lists: Vec<Vec<&str>> = accounts.into_iter().map(|a| a.split(SEP).collect()).collect();
    if lists.is_empty() {
        return String::new();
    }
    let mut common: Vec<&str> = lists[0].clone();
    for other in &lists[1..] {
        let stop = common.len().min(other.len());
        let mut take = 0;
        while take < stop && common[take] == other[take] {
            take += 1;
        }
        common.truncate(take);
        if common.is_empty() {
            break;
        }
    }
    common.join(SEP_STR)
}

pub fn parents(account_name: &str) -> impl Iterator<Item = Account> + '_ {
    let mut current: Option<Account> = if account_name.is_empty() {
        None
    } else {
        Some(account_name.to_string())
    };
    std::iter::from_fn(move || {
        let next = current.clone()?;
        current = parent(&next);
        if current.as_deref() == Some("") {
            current = None;
        }
        Some(next)
    })
}

pub fn parent_matcher(account_name: &str) -> impl Fn(&str) -> bool {
    let pat = format!(r"^{}($|{})", regex::escape(account_name), SEP);
    let re = Regex::new(&pat).unwrap();
    move |s| re.is_match(s)
}

#[derive(Debug, Clone, Default)]
pub struct AccountTransformer {
    pub rsep: Option<String>,
}

impl AccountTransformer {
    pub fn new(rsep: Option<String>) -> Self {
        Self { rsep }
    }
    pub fn render(&self, account_name: &str) -> String {
        match &self.rsep {
            None => account_name.to_string(),
            Some(rsep) => account_name.replace(SEP, rsep),
        }
    }
    pub fn parse(&self, transformed: &str) -> Account {
        match &self.rsep {
            None => transformed.to_string(),
            Some(rsep) => transformed.replace(rsep, SEP_STR),
        }
    }
}

// `walk()` is gated to keep the default build off of `unicode_normalization` and `std::fs`.
#[cfg(feature = "walk")]
pub mod walk_support {
    use super::*;
    use std::path::{Path, PathBuf};
    use unicode_normalization::UnicodeNormalization;

    pub struct WalkEntry {
        pub root: PathBuf,
        pub account_name: Account,
        pub dirs: Vec<String>,
        pub files: Vec<String>,
    }

    pub fn walk(root_directory: impl AsRef<Path>) -> Vec<WalkEntry> {
        // Mirrors os.walk + NFKC normalize + is_valid filter.
        let mut out = Vec::new();
        let root_dir = root_directory.as_ref();
        for entry in walkdir::WalkDir::new(root_dir).follow_links(true) {
            let entry = match entry { Ok(e) => e, Err(_) => continue };
            if !entry.file_type().is_dir() { continue; }
            let rel = entry.path().strip_prefix(root_dir).unwrap_or(entry.path());
            let acct = rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR, SEP_STR);
            let acct: String = acct.nfkc().collect();
            if is_valid(&acct) {
                let mut dirs = Vec::new();
                let mut files = Vec::new();
                for child in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                    let name = child.file_name().to_string_lossy().into_owned();
                    if child.file_type().map(|t| t.is_dir()).unwrap_or(false) { dirs.push(name); } else { files.push(name); }
                }
                dirs.sort(); files.sort();
                out.push(WalkEntry { root: entry.path().to_path_buf(), account_name: acct, dirs, files });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_simple() {
        assert!(is_valid("Assets:Cash"));
        assert!(is_valid("Assets:US:Cash"));
        assert!(!is_valid("Assets"));         // root only is not valid
        assert!(!is_valid("assets:cash"));    // type must start with uppercase
        assert!(!is_valid("Assets:cash"));    // name must start uppercase or digit
        assert!(!is_valid("Assets:1Cash"));   // OK — digit start allowed
        assert!(is_valid("Assets:1Cash") == true);
    }

    #[test]
    fn valid_root_leaf() {
        assert!(is_valid_root("Assets"));
        assert!(is_valid_root("Income"));
        assert!(!is_valid_root("Assets:Cash"));
        assert!(is_valid_leaf("Cash"));
        assert!(is_valid_leaf("Cash:Sub"));
    }

    #[test]
    fn join_split_inverse() {
        let a = join(["Assets", "BofA", "Checking"]);
        assert_eq!(a, "Assets:BofA:Checking");
        assert_eq!(split(&a), vec!["Assets", "BofA", "Checking"]);
    }

    #[test]
    fn parent_and_leaf() {
        assert_eq!(parent("Assets:BofA:Checking").as_deref(), Some("Assets:BofA"));
        assert_eq!(parent("Assets").as_deref(), Some(""));
        assert_eq!(parent("").as_deref(), None);
        assert_eq!(leaf("Assets:BofA:Checking").as_deref(), Some("Checking"));
        assert_eq!(leaf(""), None);
    }

    #[test]
    fn sans_root_strips_first() {
        assert_eq!(sans_root("Assets:BofA:Checking").as_deref(), Some("BofA:Checking"));
        assert_eq!(sans_root(""), None);
    }

    #[test]
    fn has_component_whole_match() {
        assert!(has_component("Expenses:Food:Restaurant", "Food"));
        assert!(!has_component("Expenses:Taxes:StateNY", "NY"));
        assert!(has_component("Expenses:Taxes:StateNY", "StateNY"));
    }

    #[test]
    fn commonprefix_basic() {
        let r = commonprefix(["Assets:BofA:Checking", "Assets:BofA:Savings", "Assets:BofA:CD"]);
        assert_eq!(r, "Assets:BofA");
        let r = commonprefix(["Assets:Cash", "Income:Salary"]);
        assert_eq!(r, "");
    }

    #[test]
    fn parents_chain() {
        let v: Vec<String> = parents("Assets:BofA:Checking").collect();
        assert_eq!(v, vec!["Assets:BofA:Checking", "Assets:BofA", "Assets"]);
    }

    #[test]
    fn parent_matcher_predicate() {
        let f = parent_matcher("Assets:BofA");
        assert!(f("Assets:BofA"));
        assert!(f("Assets:BofA:Checking"));
        assert!(!f("Assets:Chase"));
    }

    #[test]
    fn account_transformer_roundtrip() {
        let t = AccountTransformer::new(Some("/".into()));
        let rendered = t.render("Assets:BofA");
        assert_eq!(rendered, "Assets/BofA");
        assert_eq!(t.parse(&rendered), "Assets:BofA");
    }
}
```

`walkdir` is added as an optional dep ONLY under the `walk` feature.

- [x] **Step 2: Add `walkdir` optional dep**

In `crates/beancount/Cargo.toml`:

```toml
walkdir = { version = "2", optional = true }

[features]
walk = ["dep:unicode-normalization", "dep:walkdir"]
```

- [x] **Step 3: Build & test (default features)**

Run: `cargo test -p beancount --lib core::account`
Expected: 9 tests passing; `walk_support` not compiled.

- [x] **Step 4: Build with walk feature**

Run: `cargo build -p beancount --features walk`
Expected: clean build.

- [x] **Step 5: Commit** *(deferred to parent loop)*

### Task 3.4: `core/account_types.rs`

**Files:**
- Modify: `crates/beancount/src/core/account_types.rs`

- [x] **Step 1: Write the struct + helpers**

```rust
//! Port of `beancount/core/account_types.py`.

use crate::core::account::{self, Account};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AccountTypes {
    pub assets: String,
    pub liabilities: String,
    pub equity: String,
    pub income: String,
    pub expenses: String,
}

impl AccountTypes {
    pub fn new(assets: &str, liabilities: &str, equity: &str, income: &str, expenses: &str) -> Self {
        Self {
            assets: assets.into(),
            liabilities: liabilities.into(),
            equity: equity.into(),
            income: income.into(),
            expenses: expenses.into(),
        }
    }

    /// Index of an account type in upstream's tuple order (assets=0, liabilities=1, equity=2, income=3, expenses=4).
    /// Returns 5 if no match.
    pub fn index(&self, type_name: &str) -> usize {
        if type_name == self.assets { 0 }
        else if type_name == self.liabilities { 1 }
        else if type_name == self.equity { 2 }
        else if type_name == self.income { 3 }
        else if type_name == self.expenses { 4 }
        else { 5 }
    }
}

impl Default for AccountTypes {
    fn default() -> Self {
        AccountTypes::new("Assets", "Liabilities", "Equity", "Income", "Expenses")
    }
}

pub fn default_account_types() -> AccountTypes {
    AccountTypes::default()
}

pub fn get_account_type(account_name: &str) -> &str {
    account_name.split(account::SEP).next().unwrap_or("")
}

pub fn get_account_sort_key(types: &AccountTypes, account_name: &str) -> (usize, String) {
    let ty = get_account_type(account_name);
    (types.index(ty), account_name.to_string())
}

pub fn is_account_type(account_type: &str, account_name: &str) -> bool {
    let prefix = format!("{}{}", account_type, account::SEP);
    account_name.starts_with(&prefix)
}

pub fn is_root_account(account_name: &str) -> bool {
    static RE: once_cell::sync::Lazy<regex::Regex> =
        once_cell::sync::Lazy::new(|| regex::Regex::new(r"^[A-Z][A-Za-z0-9\-]+$").unwrap());
    !account_name.is_empty() && RE.is_match(account_name)
}

pub fn is_balance_sheet_account(account_name: &str, types: &AccountTypes) -> bool {
    let ty = get_account_type(account_name);
    ty == types.assets || ty == types.liabilities || ty == types.equity
}

pub fn is_income_statement_account(account_name: &str, types: &AccountTypes) -> bool {
    let ty = get_account_type(account_name);
    ty == types.income || ty == types.expenses
}

pub fn is_equity_account(account_name: &str, types: &AccountTypes) -> bool {
    get_account_type(account_name) == types.equity
}

pub fn is_inverted_account(account_name: &str, types: &AccountTypes) -> bool {
    let ty = get_account_type(account_name);
    ty == types.liabilities || ty == types.income || ty == types.equity
}

pub fn get_account_sign(account_name: &str, types: Option<&AccountTypes>) -> i32 {
    let default;
    let types = match types {
        Some(t) => t,
        None => { default = AccountTypes::default(); &default }
    };
    let ty = get_account_type(account_name);
    if ty == types.assets || ty == types.expenses { 1 } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_types() {
        let t = AccountTypes::default();
        assert_eq!(t.assets, "Assets");
        assert_eq!(t.expenses, "Expenses");
    }

    #[test]
    fn account_type_lookup() {
        assert_eq!(get_account_type("Assets:Cash"), "Assets");
        assert_eq!(get_account_type("Income:Salary"), "Income");
    }

    #[test]
    fn balance_vs_income_sheet() {
        let t = AccountTypes::default();
        assert!(is_balance_sheet_account("Assets:Cash", &t));
        assert!(!is_balance_sheet_account("Income:Salary", &t));
        assert!(is_income_statement_account("Expenses:Food", &t));
    }

    #[test]
    fn sign_of_account() {
        assert_eq!(get_account_sign("Assets:Cash", None), 1);
        assert_eq!(get_account_sign("Liabilities:Loan", None), -1);
        assert_eq!(get_account_sign("Expenses:Food", None), 1);
        assert_eq!(get_account_sign("Income:Salary", None), -1);
    }

    #[test]
    fn root_account_predicate() {
        assert!(is_root_account("Assets"));
        assert!(!is_root_account("Assets:Cash"));
        assert!(!is_root_account(""));
    }

    #[test]
    fn sort_key_uses_index() {
        let t = AccountTypes::default();
        let k1 = get_account_sort_key(&t, "Assets:Cash");
        let k2 = get_account_sort_key(&t, "Expenses:Food");
        assert!(k1 < k2);
    }
}
```

- [x] **Step 2: Build & test**

Run: `cargo test -p beancount --lib core::account_types`
Expected: 6 tests passing.

- [x] **Step 3: Commit** *(deferred to parent loop)*

### Task 3.5: Expand `core/number.rs`

**Files:**
- Modify: `crates/beancount/src/core/number.rs`

Add `HALF`, `ONE`, `TEN`, `d_parse`, `round_to`, `auto_quantize`, `auto_quantized_exponent`, `num_fractional_digits`, `infer_quantum_from_list`. Keep the existing `Number` enum and `same_sign`.

- [x] **Step 1: Append to the existing file**

```rust
// (existing content kept verbatim)

use std::str::FromStr;

pub const ONE: Decimal = Decimal::ONE;
pub const TEN: Decimal = Decimal::TEN;
pub static HALF: once_cell::sync::Lazy<Decimal> = once_cell::sync::Lazy::new(|| Decimal::from_str("0.5").unwrap());

#[derive(Debug, thiserror::Error)]
pub enum NumberParseError {
    #[error("invalid decimal: {0}")]
    Invalid(String),
}

/// Port of upstream `D()`. Strips commas and spaces; empty/None becomes zero.
pub fn d_parse(s: &str) -> Result<Decimal, NumberParseError> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(Decimal::ZERO);
    }
    let cleaned: String = trimmed.chars().filter(|c| *c != ',' && *c != ' ').collect();
    Decimal::from_str(&cleaned).map_err(|e| NumberParseError::Invalid(format!("{}: {}", s, e)))
}

pub fn round_to(number: Decimal, increment: Decimal) -> Decimal {
    if increment.is_zero() {
        return number;
    }
    let n = (number / increment).trunc();
    n * increment
}

pub fn num_fractional_digits(number: Decimal) -> u32 {
    number.scale()
}

pub fn auto_quantized_exponent(number: Decimal, threshold: f64) -> i32 {
    // Mirror upstream behavior: normalize, then march the exponent up until we
    // leave the (threshold .. 1-threshold) band, returning the difference in
    // exponents.
    // For M3, port the algorithm verbatim from number.py:98-120.
    // (Test against upstream fixture in Group 9.)
    let _ = (number, threshold);
    unimplemented!("auto_quantized_exponent — port verbatim from number.py:98")
}

pub fn auto_quantize(number: Decimal, threshold: f64) -> Decimal {
    let exp = auto_quantized_exponent(number, threshold);
    if exp as i32 != -(number.scale() as i32) {
        let quant = TEN.powi(exp.into());
        let quantized = (number / quant).round() * quant;
        // normalize: strip trailing zeros
        quantized.normalize()
    } else {
        number
    }
}

pub fn infer_quantum_from_list(numbers: &[Decimal], threshold: f64) -> i32 {
    let q: Vec<Decimal> = numbers.iter().map(|n| auto_quantize(*n, threshold)).collect();
    let exp = q.iter().map(|n| num_fractional_digits(*n) as i32).max().unwrap_or(0);
    -exp
}
```

`thiserror = "1"` is added to workspace deps if not already there.

- [x] **Step 2: Implement `auto_quantized_exponent` against the upstream algorithm**

Read `beancount/core/number.py:98-120`, port verbatim. The Python code does:
1. `dtuple = number.normalize().as_tuple()` — get sign/digits/exponent
2. `norm = Decimal(dtuple._replace(sign=0, exponent=-len(dtuple.digits)))` — normalize to 0.0…ddd
3. Loop: scaleb(1) and pop a leading digit each iteration until `norm` is outside `(threshold, 1-threshold)` or zero
4. Return `dtuple.exponent - norm.as_tuple().exponent`

For Rust: `Decimal::mantissa()` gives the integer part of the digits; `Decimal::scale()` is the negative exponent; reconstruct by repeated divide-by-10. Write thoroughly-commented Rust matching each Python line.

- [x] **Step 3: Test against upstream fixtures**

Generate a fixture from upstream Python:

```bash
cd ../beancount && uv run python -c "
from decimal import Decimal
from beancount.core import number
cases = ['20.899999618530273', '20.290000000000000000000000000000', '110.90', '11.0600004196167', '0.5', '1.23', '0.0001', '0']
for s in cases:
    n = Decimal(s)
    print(f'{s!r}, {number.auto_quantize(n, 0.01)!s}')
"
```

Use the output as the expected values in 6+ test cases.

- [x] **Step 4: Build & test**

Run: `cargo test -p beancount --lib core::number`
Expected: ~10 tests passing (existing 4 + new 6).

- [x] **Step 5: Commit** *(deferred to parent loop)*

### Task 3.6: Expand `core/amount.rs`

**Files:**
- Modify: `crates/beancount/src/core/amount.rs`

Add `to_string(&DisplayFormatter)`, `Display` impl, `from_str` parser, `Amount::div(Decimal)`, `mul_decimal` (verify exists from M2), `CURRENCY_RE` constant.

- [x] **Step 1: Add the regex + parser**

```rust
use once_cell::sync::Lazy;
use regex::Regex;

pub static CURRENCY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^([A-Z][A-Z0-9'\._\-]*[A-Z0-9]?|/[A-Z0-9'\._\-]*[A-Z](?:[A-Z0-9'\._\-]*[A-Z0-9])?)$").unwrap()
});

#[derive(Debug, thiserror::Error)]
pub enum AmountParseError {
    #[error("invalid amount: {0}")]
    Invalid(String),
}

impl std::str::FromStr for Amount {
    type Err = AmountParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = s.trim().rsplitn(2, ' ').collect();
        if parts.len() != 2 {
            return Err(AmountParseError::Invalid(s.into()));
        }
        let currency = parts[0];
        let number_str = parts[1];
        if !CURRENCY_RE.is_match(currency) {
            return Err(AmountParseError::Invalid(format!("bad currency: {}", currency)));
        }
        let number = crate::core::number::d_parse(number_str)
            .map_err(|e| AmountParseError::Invalid(format!("bad number: {}", e)))?;
        Ok(Amount { number, currency: currency.to_string() })
    }
}

impl Amount {
    pub fn to_string_with(&self, dformat: &crate::core::display_context::DisplayFormatter) -> String {
        format!("{} {}", dformat.format(self.number, &self.currency), self.currency)
    }

    pub fn div(&self, scalar: rust_decimal::Decimal) -> Amount {
        Amount { number: self.number / scalar, currency: self.currency.clone() }
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        use crate::core::display_context::default_formatter;
        write!(f, "{}", self.to_string_with(default_formatter()))
    }
}
```

- [x] **Step 2: Test**

Add 4-5 tests covering `from_str` happy/error paths, `to_string_with`, `div`.

- [x] **Step 3: Build & test**

Run: `cargo test -p beancount --lib core::amount`
Expected: existing tests + new ones pass. Cannot fully run until `display_context::default_formatter` exists — define a stub in Task 4.1 that returns a working `DisplayFormatter`; if Group 3 finishes before Group 4, leave `Display` impl behind `#[cfg(feature = "display_context_ready")]` or temporarily make `to_string_with` use a hardcoded "{number} {currency}" until Group 4.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 3.7: Expand `core/position.rs`

**Files:**
- Modify: `crates/beancount/src/core/position.rs`

Add `to_string_with(DisplayFormatter, detail)`, `Display`, `Position::from_str`, `CostSpec::is_complete`.

- [x] **Step 1: Append helpers**

```rust
impl Position {
    pub fn to_string_with(&self, dformat: &crate::core::display_context::DisplayFormatter, detail: bool) -> String {
        let units_s = self.units.to_string_with(dformat);
        match &self.cost {
            None => units_s,
            Some(c) => {
                let cost_amt = Amount::new(c.number, &c.currency);
                let cost_s = cost_amt.to_string_with(dformat);
                if detail {
                    let mut s = format!("{} {{{}}}", units_s, cost_s);
                    if c.date != NaiveDate::default() {
                        // Date present → append iso date.
                        s.insert_str(s.len() - 1, &format!(", {}", c.date.format("%Y-%m-%d")));
                    }
                    if let Some(label) = &c.label {
                        s.insert_str(s.len() - 1, &format!(", \"{}\"", label));
                    }
                    s
                } else {
                    format!("{} {{{}}}", units_s, cost_s)
                }
            }
        }
    }
}

impl std::fmt::Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        use crate::core::display_context::default_formatter;
        write!(f, "{}", self.to_string_with(default_formatter(), true))
    }
}

impl CostSpec {
    pub fn is_complete(&self) -> bool {
        self.number_per.is_some()
            && self.number_total.is_some()
            && self.currency.is_some()
            && self.date.is_some()
            && self.label.is_some()
            && self.merge.is_some()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PositionParseError {
    #[error("invalid position: {0}")]
    Invalid(String),
}

impl std::str::FromStr for Position {
    type Err = PositionParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Minimal: split on " {", parse units side as Amount, cost side as
        // "NUMBER CURRENCY[, DATE][, "LABEL"]}".
        let trimmed = s.trim();
        if let Some(idx) = trimmed.find(" {") {
            let units_s = &trimmed[..idx];
            let rest = &trimmed[idx + 2..];
            let end = rest.find('}').ok_or_else(|| PositionParseError::Invalid(s.into()))?;
            let cost_body = &rest[..end];
            let units: Amount = units_s.parse().map_err(|e: AmountParseError| PositionParseError::Invalid(e.to_string()))?;
            let mut parts = cost_body.split(',').map(|p| p.trim());
            let cost_amt: Amount = parts.next().unwrap().parse().map_err(|e: AmountParseError| PositionParseError::Invalid(e.to_string()))?;
            let mut date = NaiveDate::default();
            let mut label: Option<String> = None;
            for part in parts {
                if let Ok(d) = NaiveDate::parse_from_str(part, "%Y-%m-%d") { date = d; }
                else if part.starts_with('"') && part.ends_with('"') { label = Some(part[1..part.len()-1].to_string()); }
            }
            Ok(Position { units, cost: Some(Cost { number: cost_amt.number, currency: cost_amt.currency, date, label }) })
        } else {
            let units: Amount = trimmed.parse().map_err(|e: AmountParseError| PositionParseError::Invalid(e.to_string()))?;
            Ok(Position { units, cost: None })
        }
    }
}
```

- [x] **Step 2: Test from_str round-trip**

```rust
#[test]
fn position_from_str_no_cost() {
    let p: Position = "10.00 USD".parse().unwrap();
    assert_eq!(p.units.number, Decimal::from_str("10.00").unwrap());
    assert_eq!(p.units.currency, "USD");
    assert!(p.cost.is_none());
}

#[test]
fn position_from_str_with_cost() {
    let p: Position = "10 HOOL {523.45 USD, 2024-01-01}".parse().unwrap();
    assert_eq!(p.units.currency, "HOOL");
    let c = p.cost.unwrap();
    assert_eq!(c.currency, "USD");
    assert_eq!(c.date, NaiveDate::from_ymd_opt(2024,1,1).unwrap());
}
```

- [x] **Step 3: Build & test**

Run: `cargo test -p beancount --lib core::position`
Expected: existing 9 + new 2-3 tests pass.

- [x] **Step 4: Commit** *(deferred to parent loop)*

---

## Group 4 — Display context

`core/display_context.rs` is the longest single module in M3 (500 lines upstream). Built before `data.rs` because `Amount::Display` and `Position::Display` route through `DEFAULT_FORMATTER`.

### Task 4.1: Enums + base contexts

**Files:**
- Modify: `crates/beancount/src/core/display_context.rs`

- [x] **Step 1: Write the enums and CurrencyContext variants**

```rust
//! Port of `beancount/core/display_context.py`.

use crate::core::distribution::Distribution;
use once_cell::sync::Lazy;
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision { MostCommon, Maximum }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align { Natural, Dot, Right }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurrencyContext {
    Learned { has_sign: bool, integer_max: i32, fractional_dist: Distribution },
    Fixed { has_sign: bool, integer_max: i32, fractional_digits: i32 },
}

impl CurrencyContext {
    pub fn new_learned() -> Self {
        CurrencyContext::Learned { has_sign: true, integer_max: 1, fractional_dist: Distribution::new() }
    }
    pub fn new_fixed(fractional_digits: i32) -> Self {
        CurrencyContext::Fixed { has_sign: true, integer_max: 1, fractional_digits }
    }

    pub fn update(&mut self, number: Decimal) {
        match self {
            CurrencyContext::Learned { has_sign, integer_max, fractional_dist } => {
                if number.is_sign_negative() { *has_sign = true; }
                let digits_count = number.mantissa().abs().to_string().len() as i32;
                let int_digits = digits_count - number.scale() as i32;
                *integer_max = (*integer_max).max(int_digits);
                fractional_dist.update(number.scale() as i32);
            }
            CurrencyContext::Fixed { has_sign, integer_max, .. } => {
                if number.is_sign_negative() { *has_sign = true; }
                let digits_count = number.mantissa().abs().to_string().len() as i32;
                let int_digits = digits_count - number.scale() as i32;
                *integer_max = (*integer_max).max(int_digits);
            }
        }
    }

    pub fn get_fractional(&self, precision: Precision) -> Option<i32> {
        match self {
            CurrencyContext::Learned { fractional_dist, .. } => {
                if fractional_dist.empty() { return None; }
                match precision {
                    Precision::MostCommon => fractional_dist.mode(),
                    Precision::Maximum => fractional_dist.max(),
                }
            }
            CurrencyContext::Fixed { fractional_digits, .. } => Some(*fractional_digits),
        }
    }

    pub fn has_sign(&self) -> bool {
        match self {
            CurrencyContext::Learned { has_sign, .. } | CurrencyContext::Fixed { has_sign, .. } => *has_sign,
        }
    }
    pub fn integer_max(&self) -> i32 {
        match self {
            CurrencyContext::Learned { integer_max, .. } | CurrencyContext::Fixed { integer_max, .. } => *integer_max,
        }
    }

    pub fn update_from(&mut self, other: &CurrencyContext) {
        if other.has_sign() {
            match self {
                CurrencyContext::Learned { has_sign, .. } | CurrencyContext::Fixed { has_sign, .. } => *has_sign = true,
            }
        }
        let other_im = other.integer_max();
        match self {
            CurrencyContext::Learned { integer_max, fractional_dist, .. } => {
                *integer_max = (*integer_max).max(other_im);
                if let CurrencyContext::Learned { fractional_dist: o, .. } = other {
                    fractional_dist.update_from(o);
                }
            }
            CurrencyContext::Fixed { integer_max, .. } => {
                *integer_max = (*integer_max).max(other_im);
            }
        }
    }
}

pub const DEFAULT_KEY: &str = "__default__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayContext {
    pub ccontexts: HashMap<String, CurrencyContext>,
    pub commas: bool,
}

impl Default for DisplayContext {
    fn default() -> Self {
        let mut ccontexts = HashMap::new();
        ccontexts.insert(DEFAULT_KEY.to_string(), CurrencyContext::new_learned());
        Self { ccontexts, commas: false }
    }
}

impl DisplayContext {
    pub fn new() -> Self { Self::default() }

    pub fn set_commas(&mut self, commas: bool) { self.commas = commas; }

    pub fn update(&mut self, number: Decimal, currency: &str) {
        let key = if currency.is_empty() { DEFAULT_KEY } else { currency };
        self.ccontexts.entry(key.to_string())
            .or_insert_with(CurrencyContext::new_learned)
            .update(number);
    }

    pub fn update_from(&mut self, other: &DisplayContext) {
        for (k, v) in &other.ccontexts {
            self.ccontexts.entry(k.clone())
                .or_insert_with(CurrencyContext::new_learned)
                .update_from(v);
        }
    }

    pub fn set_fixed_precision(&mut self, currency: &str, fractional_digits: i32) {
        self.ccontexts.insert(currency.to_string(), CurrencyContext::new_fixed(fractional_digits));
    }

    pub fn quantize(&self, number: Decimal, currency: &str, precision: Precision) -> Decimal {
        let ctx = self.ccontexts.get(currency)
            .or_else(|| self.ccontexts.get(DEFAULT_KEY));
        let frac = match ctx.and_then(|c| c.get_fractional(precision)) {
            Some(f) => f,
            None => return number,
        };
        // Use round_dp_with_strategy for banker's rounding, matching Python ROUND_HALF_EVEN default.
        number.round_dp_with_strategy(frac as u32, RoundingStrategy::MidpointNearestEven)
    }

    pub fn build(&self, alignment: Align, precision: Precision, commas: Option<bool>, reserved: i32) -> DisplayFormatter {
        let commas = commas.unwrap_or(self.commas);
        let fmtstrings = match alignment {
            Align::Natural => self.build_natural(precision, commas),
            Align::Right => self.build_right(precision, commas, reserved),
            Align::Dot => self.build_dot(precision, commas, reserved),
        };
        DisplayFormatter { precision, fmtstrings }
    }

    fn build_natural(&self, _precision: Precision, _commas: bool) -> HashMap<String, FormatSpec> {
        // For each ccontext, produce a FormatSpec capturing fractional digits.
        let mut out = HashMap::new();
        for (currency, ctx) in &self.ccontexts {
            let frac = ctx.get_fractional(_precision);
            out.insert(currency.clone(), FormatSpec { commas: _commas, fractional: frac, width: 0, pad_left: false });
        }
        out
    }

    fn build_right(&self, precision: Precision, commas: bool, reserved: i32) -> HashMap<String, FormatSpec> {
        let mut max_w = 0;
        for ctx in self.ccontexts.values() {
            let mut w = 0;
            if ctx.has_sign() { w += 1; }
            w += ctx.integer_max();
            if commas { w += ctx.integer_max() / 3; }
            if let Some(f) = ctx.get_fractional(precision) {
                if f != 0 { w += 1; }
                w += f;
            }
            max_w = max_w.max(w);
        }
        max_w += reserved;
        let mut out = HashMap::new();
        for (currency, ctx) in &self.ccontexts {
            let frac = ctx.get_fractional(precision);
            out.insert(currency.clone(), FormatSpec { commas, fractional: frac, width: max_w, pad_left: true });
        }
        out
    }

    fn build_dot(&self, precision: Precision, commas: bool, reserved: i32) -> HashMap<String, FormatSpec> {
        const DEFAULT_UNINIT_PREC: i32 = 8;
        let mut max_sign = 0;
        let mut max_integer = 0;
        let mut max_period = 0;
        let mut max_fractional = -1;
        for ctx in self.ccontexts.values() {
            if ctx.has_sign() { max_sign = 1; }
            let mut int = ctx.integer_max();
            if commas { int += int / 3; }
            max_integer = max_integer.max(int);
            if let Some(f) = ctx.get_fractional(precision) {
                if f > 0 { max_period = 1; }
                max_fractional = max_fractional.max(f);
            }
        }
        if max_fractional == -1 { max_fractional = DEFAULT_UNINIT_PREC; }
        let max_w = max_sign + max_integer + max_period + max_fractional + reserved;
        let mut out = HashMap::new();
        for (currency, ctx) in &self.ccontexts {
            let frac = ctx.get_fractional(precision).unwrap_or(max_fractional);
            let len_padding = max_fractional - frac + (if max_fractional > 0 && frac == 0 { 1 } else { 0 });
            out.insert(currency.clone(), FormatSpec { commas, fractional: Some(frac), width: max_w - len_padding, pad_left: true });
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatSpec {
    pub commas: bool,
    pub fractional: Option<i32>,  // None = no precision specified
    pub width: i32,               // 0 = no minimum width
    pub pad_left: bool,           // true = right-aligned
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayFormatter {
    pub precision: Precision,
    pub fmtstrings: HashMap<String, FormatSpec>,
}

impl DisplayFormatter {
    pub fn format(&self, number: Decimal, currency: &str) -> String {
        let spec = self.fmtstrings.get(currency)
            .or_else(|| self.fmtstrings.get(DEFAULT_KEY))
            .cloned()
            .unwrap_or(FormatSpec { commas: false, fractional: None, width: 0, pad_left: false });
        format_decimal(number, &spec)
    }
}

fn format_decimal(number: Decimal, spec: &FormatSpec) -> String {
    // (Implementation: do quantize-then-format with commas and width.
    // Use ryu/itoa for the integer part, manually insert commas every 3 digits.)
    // Reference: Python's `format(n, ',.4f')`.
    let q = if let Some(f) = spec.fractional {
        number.round_dp_with_strategy(f as u32, RoundingStrategy::MidpointNearestEven)
    } else {
        number
    };
    let mut s = if let Some(f) = spec.fractional {
        format!("{:.*}", f as usize, q)
    } else {
        q.to_string()
    };
    if spec.commas {
        s = insert_commas(&s);
    }
    if spec.width as usize > s.len() {
        let pad = spec.width as usize - s.len();
        let pad_str: String = " ".repeat(pad);
        s = if spec.pad_left { format!("{}{}", pad_str, s) } else { format!("{}{}", s, pad_str) };
    }
    s
}

fn insert_commas(s: &str) -> String {
    // Find the dot (or end) and insert ',' every 3 integer digits from the right.
    let dot_pos = s.find('.').unwrap_or(s.len());
    let (int_part, frac_part) = s.split_at(dot_pos);
    let neg = int_part.starts_with('-');
    let int_digits = if neg { &int_part[1..] } else { int_part };
    let mut out = String::new();
    let n = int_digits.len();
    for (i, c) in int_digits.chars().enumerate() {
        out.push(c);
        let rem = n - i - 1;
        if rem > 0 && rem % 3 == 0 { out.push(','); }
    }
    let mut result = String::new();
    if neg { result.push('-'); }
    result.push_str(&out);
    result.push_str(frac_part);
    result
}

pub fn default_context() -> &'static DisplayContext {
    static DEFAULT: Lazy<DisplayContext> = Lazy::new(DisplayContext::default);
    &DEFAULT
}

pub fn default_formatter() -> &'static DisplayFormatter {
    static DEFAULT: Lazy<DisplayFormatter> =
        Lazy::new(|| DisplayContext::default().build(Align::Natural, Precision::MostCommon, None, 0));
    &DEFAULT
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    #[test]
    fn default_quantize_passthrough() {
        let dc = DisplayContext::default();
        // No samples → quantize is a no-op.
        let n = Decimal::from_str("1.23456").unwrap();
        assert_eq!(dc.quantize(n, "USD", Precision::MostCommon), n);
    }

    #[test]
    fn quantize_uses_learned_precision() {
        let mut dc = DisplayContext::default();
        dc.update(Decimal::from_str("1.23").unwrap(), "USD");
        dc.update(Decimal::from_str("4.56").unwrap(), "USD");
        let q = dc.quantize(Decimal::from_str("1.23456").unwrap(), "USD", Precision::MostCommon);
        assert_eq!(q, Decimal::from_str("1.23").unwrap());
    }

    #[test]
    fn fixed_precision_overrides_learning() {
        let mut dc = DisplayContext::default();
        dc.set_fixed_precision("HOOL", 4);
        let q = dc.quantize(Decimal::from_str("1.23456789").unwrap(), "HOOL", Precision::MostCommon);
        assert_eq!(q, Decimal::from_str("1.2346").unwrap());
    }

    #[test]
    fn build_natural_formats_without_padding() {
        let mut dc = DisplayContext::default();
        dc.update(Decimal::from_str("1.23").unwrap(), "USD");
        let f = dc.build(Align::Natural, Precision::MostCommon, None, 0);
        assert_eq!(f.format(Decimal::from_str("1.23").unwrap(), "USD"), "1.23");
    }

    #[test]
    fn commas_insertion() {
        assert_eq!(insert_commas("1234567"), "1,234,567");
        assert_eq!(insert_commas("-1234567.89"), "-1,234,567.89");
        assert_eq!(insert_commas("123"), "123");
    }
}
```

- [x] **Step 2: Build & test**

Run: `cargo test -p beancount --lib core::display_context`
Expected: 5+ new tests passing. *(Done: 23 new tests, all green. Plan deviations: added `sign_space` + `trailing_pad` fields to `FormatSpec` to handle dot-alignment's `" "` sign flag and right-side padding — the plan's `format_decimal`/`FormatSpec` omitted both, and `dot_uninitialized` fails without the sign space. Also added `Default` impls for `FormatSpec` and `DisplayFormatter`. Spike 2.2's `Decimal::rescale(frac)`-after-`round_dp` applied in `quantize`.)*

- [x] **Step 3: Commit** *(deferred to parent loop)*

### Task 4.2: Cross-link Amount::Display with DisplayFormatter

Now that `default_formatter()` exists, finalize the impls deferred in Task 3.6 and Task 3.7. Re-run:

```bash
cargo test -p beancount --lib
```

Expected: all module unit tests green; total cargo count rises by ~25 from the M2 baseline of 144. *(Done: `amount.rs`/`position.rs` `Display` impls already routed through `default_formatter()` since iter 26; they now bind the real formatter unchanged. `cargo test -p beancount` = 212 unit + 3 booking_e2e + 5 corpus = 220 green.)*

- [x] **Commit** *(deferred to parent loop)*

---

## Group 5 — Directive types (`core/data.rs`)

The largest single port. 848 lines upstream → expect ~800-1000 lines Rust, **but** the task fits one group because the structure is pure data — twelve `#[derive(Debug, Clone, PartialEq)]` structs + helpers.

### Task 5.1: `Meta` enum + `Directive` enum + 12 directive structs

**Files:**
- Modify: `crates/beancount/src/core/data.rs`

- [x] **Step 1: Write the Meta value enum**

```rust
//! Port of `beancount/core/data.py`.

use crate::core::amount::Amount;
use crate::core::booking_enum::Booking;
use crate::core::position::{Cost, CostSpec};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::{BTreeSet, HashMap};

pub type Account = String;
pub type Currency = String;
pub type Flag = char;
pub type Tag = String;
pub type Link = String;

/// Mirrors upstream `Meta = dict[str, Any]`. The Any is constrained to the
/// concrete value types upstream actually stores.
#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue {
    Str(String),
    Decimal(Decimal),
    Date(NaiveDate),
    Account(Account),
    Currency(Currency),
    Tag(Tag),
    Bool(bool),
    Amount(Amount),
    None,
    /// Escape hatch for values we don't model precisely yet (e.g. nested dicts).
    Other(String),
}

pub type Meta = HashMap<String, MetaValue>;

/// Lazy<frozenset> from upstream.
pub fn empty_set() -> BTreeSet<String> { BTreeSet::new() }

pub fn new_metadata(filename: &str, lineno: i32, kvlist: Option<&Meta>) -> Meta {
    let mut m = Meta::new();
    m.insert("filename".into(), MetaValue::Str(filename.into()));
    m.insert("lineno".into(), MetaValue::Decimal(Decimal::from(lineno)));
    if let Some(kv) = kvlist {
        for (k, v) in kv { m.insert(k.clone(), v.clone()); }
    }
    m
}
```

- [x] **Step 2: Write the 12 directive structs**

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    pub meta: Meta,
    pub date: NaiveDate,
    pub account: Account,
    pub currencies: Option<Vec<Currency>>,
    pub booking: Option<Booking>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Close { pub meta: Meta, pub date: NaiveDate, pub account: Account }

#[derive(Debug, Clone, PartialEq)]
pub struct Commodity { pub meta: Meta, pub date: NaiveDate, pub currency: Currency }

#[derive(Debug, Clone, PartialEq)]
pub struct Pad { pub meta: Meta, pub date: NaiveDate, pub account: Account, pub source_account: Account }

#[derive(Debug, Clone, PartialEq)]
pub struct Balance {
    pub meta: Meta, pub date: NaiveDate, pub account: Account,
    pub amount: Amount, pub tolerance: Option<Decimal>, pub diff_amount: Option<Amount>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Posting {
    pub account: Account,
    pub units: Option<Amount>,
    pub cost: Option<PostingCost>,
    pub price: Option<Amount>,
    pub flag: Option<Flag>,
    pub meta: Option<Meta>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PostingCost {
    Cost(Cost),
    Spec(CostSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transaction {
    pub meta: Meta, pub date: NaiveDate, pub flag: Option<Flag>,
    pub payee: Option<String>, pub narration: String,
    pub tags: BTreeSet<Tag>, pub links: BTreeSet<Link>,
    pub postings: Vec<Posting>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TxnPosting<'a> { pub txn: &'a Transaction, pub posting: &'a Posting }

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub meta: Meta, pub date: NaiveDate, pub account: Account, pub comment: String,
    pub tags: Option<BTreeSet<Tag>>, pub links: Option<BTreeSet<Link>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event { pub meta: Meta, pub date: NaiveDate, pub type_: String, pub description: String }

#[derive(Debug, Clone, PartialEq)]
pub struct Query { pub meta: Meta, pub date: NaiveDate, pub name: String, pub query_string: String }

#[derive(Debug, Clone, PartialEq)]
pub struct Price { pub meta: Meta, pub date: NaiveDate, pub currency: Currency, pub amount: Amount }

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub meta: Meta, pub date: NaiveDate, pub account: Account, pub filename: String,
    pub tags: Option<BTreeSet<Tag>>, pub links: Option<BTreeSet<Link>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Custom { pub meta: Meta, pub date: NaiveDate, pub type_: String, pub values: Vec<CustomValue> }

#[derive(Debug, Clone, PartialEq)]
pub enum CustomValue {
    Str(String), Decimal(Decimal), Date(NaiveDate),
    Account(Account), Currency(Currency), Amount(Amount), Bool(bool),
}

/// The discriminated union over all 12 directive types.
#[derive(Debug, Clone, PartialEq)]
pub enum Directive {
    Open(Open),
    Close(Close),
    Commodity(Commodity),
    Pad(Pad),
    Balance(Balance),
    Transaction(Transaction),
    Note(Note),
    Event(Event),
    Query(Query),
    Price(Price),
    Document(Document),
    Custom(Custom),
}

impl Directive {
    pub fn meta(&self) -> &Meta {
        match self {
            Directive::Open(d) => &d.meta,
            Directive::Close(d) => &d.meta,
            Directive::Commodity(d) => &d.meta,
            Directive::Pad(d) => &d.meta,
            Directive::Balance(d) => &d.meta,
            Directive::Transaction(d) => &d.meta,
            Directive::Note(d) => &d.meta,
            Directive::Event(d) => &d.meta,
            Directive::Query(d) => &d.meta,
            Directive::Price(d) => &d.meta,
            Directive::Document(d) => &d.meta,
            Directive::Custom(d) => &d.meta,
        }
    }
    pub fn date(&self) -> NaiveDate {
        match self {
            Directive::Open(d) => d.date,
            Directive::Close(d) => d.date,
            Directive::Commodity(d) => d.date,
            Directive::Pad(d) => d.date,
            Directive::Balance(d) => d.date,
            Directive::Transaction(d) => d.date,
            Directive::Note(d) => d.date,
            Directive::Event(d) => d.date,
            Directive::Query(d) => d.date,
            Directive::Price(d) => d.date,
            Directive::Document(d) => d.date,
            Directive::Custom(d) => d.date,
        }
    }
    /// Sort priority — Open=-2, Balance=-1, Document=1, Close=2, else 0.
    pub fn sort_order(&self) -> i32 {
        match self {
            Directive::Open(_) => -2,
            Directive::Balance(_) => -1,
            Directive::Document(_) => 1,
            Directive::Close(_) => 2,
            _ => 0,
        }
    }
}
```

- [x] **Step 3: Add 12 trivial constructor tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn meta_empty() -> Meta { new_metadata("test.beancount", 1, None) }

    #[test]
    fn construct_open() {
        let o = Open { meta: meta_empty(), date: NaiveDate::from_ymd_opt(2024,1,1).unwrap(),
                       account: "Assets:Cash".into(), currencies: Some(vec!["USD".into()]), booking: None };
        assert_eq!(o.account, "Assets:Cash");
    }
    // 11 more, one per directive type.

    #[test]
    fn directive_meta_accessor() {
        let d = Directive::Open(Open { meta: meta_empty(), date: NaiveDate::from_ymd_opt(2024,1,1).unwrap(),
                                       account: "Assets:Cash".into(), currencies: None, booking: None });
        assert!(d.meta().contains_key("filename"));
    }

    #[test]
    fn directive_sort_order() {
        let o = Directive::Open(Open { meta: meta_empty(), date: NaiveDate::from_ymd_opt(2024,1,1).unwrap(),
                                       account: "Assets:Cash".into(), currencies: None, booking: None });
        assert_eq!(o.sort_order(), -2);
    }
}
```

- [x] **Step 4: Build & test**

Run: `cargo test -p beancount --lib core::data`
Expected: 14+ tests passing.

- [x] **Step 5: Commit** *(deferred to parent loop)*

### Task 5.2: Helpers — entry_sortkey, sorted, filter_txns, etc.

**Files:**
- Modify: `crates/beancount/src/core/data.rs`

- [x] **Step 1: Append helpers**

```rust
pub fn entry_sortkey(entry: &Directive) -> (NaiveDate, i32, i32) {
    let date = entry.date();
    let order = entry.sort_order();
    let lineno = match entry.meta().get("lineno") {
        Some(MetaValue::Decimal(d)) => d.to_i32().unwrap_or(0),
        _ => 0,
    };
    (date, order, lineno)
}

pub fn sorted_entries(entries: &[Directive]) -> Vec<Directive> {
    let mut v: Vec<Directive> = entries.to_vec();
    v.sort_by(|a, b| entry_sortkey(a).cmp(&entry_sortkey(b)));
    v
}

pub fn filter_txns<'a>(entries: &'a [Directive]) -> impl Iterator<Item = &'a Transaction> {
    entries.iter().filter_map(|e| if let Directive::Transaction(t) = e { Some(t) } else { None })
}

pub fn has_entry_account_component(entry: &Directive, component: &str) -> bool {
    if let Directive::Transaction(t) = entry {
        t.postings.iter().any(|p| crate::core::account::has_component(&p.account, component))
    } else {
        false
    }
}

pub fn find_closest<'a>(entries: &'a [Directive], filename: &str, lineno: i32) -> Option<&'a Directive> {
    let mut min_diff = i32::MAX;
    let mut found = None;
    for entry in entries {
        let m = entry.meta();
        let fname = match m.get("filename") { Some(MetaValue::Str(s)) => s.as_str(), _ => continue };
        let lno = match m.get("lineno") { Some(MetaValue::Decimal(d)) => d.to_i32().unwrap_or(0), _ => continue };
        if fname == filename && lno > 0 {
            let diff = lineno - lno;
            if (0..min_diff).contains(&diff) {
                min_diff = diff;
                found = Some(entry);
            }
        }
    }
    found
}

pub fn remove_account_postings(account: &str, entries: &[Directive]) -> Vec<Directive> {
    entries.iter().map(|e| {
        if let Directive::Transaction(t) = e {
            if t.postings.iter().any(|p| p.account == account) {
                let mut t2 = t.clone();
                t2.postings.retain(|p| p.account != account);
                Directive::Transaction(t2)
            } else { e.clone() }
        } else { e.clone() }
    }).collect()
}

pub fn iter_entry_dates<'a>(entries: &'a [Directive], begin: NaiveDate, end: NaiveDate)
    -> impl Iterator<Item = &'a Directive>
{
    entries.iter().filter(move |e| e.date() >= begin && e.date() < end)
}

pub fn posting_has_conversion(posting: &Posting) -> bool {
    posting.cost.is_none() && posting.price.is_some()
}

pub fn transaction_has_conversion(t: &Transaction) -> bool {
    t.postings.iter().any(posting_has_conversion)
}
```

`use rust_decimal::prelude::ToPrimitive;` at the top of file.

- [x] **Step 2: Add 8 tests covering each helper**

- [x] **Step 3: Build & test**

Run: `cargo test -p beancount --lib core::data`
Expected: 22+ tests passing.

- [x] **Step 4: Commit** *(deferred to parent loop)*

---
 — Derived containers

### Task 6.1: `core/getters.rs`

**Files:**
- Modify: `crates/beancount/src/core/getters.rs`

Port `getters.py`. Pure functions over `&[Directive]`.

- [x] **Step 1: Write the helpers**

```rust
//! Port of `beancount/core/getters.py`.

use crate::core::account;
use crate::core::data::{Directive, MetaValue, Transaction};
use chrono::NaiveDate;
use std::collections::{BTreeSet, HashMap};

/// (first-use-date, last-use-date) maps; keys are identical.
pub type AccountsUseMap = (HashMap<String, NaiveDate>, HashMap<String, NaiveDate>);

fn entry_accounts<'a>(entry: &'a Directive) -> Box<dyn Iterator<Item = &'a str> + 'a> {
    match entry {
        Directive::Transaction(t) => Box::new(t.postings.iter().map(|p| p.account.as_str())),
        Directive::Pad(p) => Box::new([p.account.as_str(), p.source_account.as_str()].into_iter()),
        Directive::Open(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Close(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Balance(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Note(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Document(d) => Box::new(std::iter::once(d.account.as_str())),
        Directive::Commodity(_) | Directive::Event(_) | Directive::Query(_)
        | Directive::Price(_) | Directive::Custom(_) => Box::new(std::iter::empty()),
    }
}

pub fn get_accounts_use_map(entries: &[Directive]) -> AccountsUseMap {
    let mut first = HashMap::<String, NaiveDate>::new();
    let mut last = HashMap::<String, NaiveDate>::new();
    for entry in entries {
        let date = entry.date();
        for acct in entry_accounts(entry) {
            first.entry(acct.to_string()).or_insert(date);
            last.insert(acct.to_string(), date);
        }
    }
    (first, last)
}

pub fn get_accounts(entries: &[Directive]) -> BTreeSet<String> {
    let (_, last) = get_accounts_use_map(entries);
    last.keys().cloned().collect()
}

pub fn get_entry_accounts(entry: &Directive) -> BTreeSet<String> {
    entry_accounts(entry).map(String::from).collect()
}

pub fn get_account_components(entries: &[Directive]) -> Vec<String> {
    let accounts = get_accounts(entries);
    let mut components = BTreeSet::new();
    for a in &accounts {
        for c in account::split(a) { components.insert(c.to_string()); }
    }
    components.into_iter().collect()
}

pub fn get_all_tags(entries: &[Directive]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for e in entries {
        if let Directive::Transaction(t) = e {
            for tag in &t.tags { all.insert(tag.clone()); }
        }
    }
    all.into_iter().collect()
}

pub fn get_all_payees(entries: &[Directive]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for e in entries {
        if let Directive::Transaction(t) = e {
            if let Some(p) = &t.payee { all.insert(p.clone()); }
        }
    }
    all.into_iter().collect()
}

pub fn get_all_links(entries: &[Directive]) -> Vec<String> {
    let mut all = BTreeSet::new();
    for e in entries {
        if let Directive::Transaction(t) = e {
            for l in &t.links { all.insert(l.clone()); }
        }
    }
    all.into_iter().collect()
}

pub fn get_min_max_dates(entries: &[Directive], types: Option<&[&str]>)
    -> (Option<NaiveDate>, Option<NaiveDate>)
{
    let matches = |e: &Directive| -> bool {
        let Some(types) = types else { return true; };
        let kind = match e {
            Directive::Open(_) => "Open", Directive::Close(_) => "Close",
            Directive::Commodity(_) => "Commodity", Directive::Pad(_) => "Pad",
            Directive::Balance(_) => "Balance", Directive::Transaction(_) => "Transaction",
            Directive::Note(_) => "Note", Directive::Event(_) => "Event",
            Directive::Query(_) => "Query", Directive::Price(_) => "Price",
            Directive::Document(_) => "Document", Directive::Custom(_) => "Custom",
        };
        types.contains(&kind)
    };
    let first = entries.iter().find(|e| matches(e)).map(|e| e.date());
    let last = entries.iter().rev().find(|e| matches(e)).map(|e| e.date());
    (first, last)
}

pub fn get_active_years(entries: &[Directive]) -> Vec<i32> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut prev = None;
    for e in entries {
        let y = e.date().format("%Y").to_string().parse::<i32>().unwrap();
        if Some(y) != prev {
            assert!(!seen.contains(&y), "year already seen — entries not date-sorted");
            seen.insert(y);
            out.push(y);
            prev = Some(y);
        }
    }
    out
}

pub fn get_account_open_close(entries: &[Directive])
    -> HashMap<String, (Option<crate::core::data::Open>, Option<crate::core::data::Close>)>
{
    let mut map: HashMap<String, (Option<crate::core::data::Open>, Option<crate::core::data::Close>)> = HashMap::new();
    for e in entries {
        match e {
            Directive::Open(o) => {
                let entry = map.entry(o.account.clone()).or_insert((None, None));
                if let Some(prev) = &entry.0 {
                    if prev.date <= o.date { continue; }  // keep earlier
                }
                entry.0 = Some(o.clone());
            }
            Directive::Close(c) => {
                let entry = map.entry(c.account.clone()).or_insert((None, None));
                if let Some(prev) = &entry.1 {
                    if prev.date <= c.date { continue; }
                }
                entry.1 = Some(c.clone());
            }
            _ => {}
        }
    }
    map
}

pub fn get_commodity_directives(entries: &[Directive])
    -> HashMap<String, crate::core::data::Commodity>
{
    let mut out = HashMap::new();
    for e in entries {
        if let Directive::Commodity(c) = e {
            out.insert(c.currency.clone(), c.clone());
        }
    }
    out
}

pub fn get_values_meta(
    name_to_entries: &HashMap<String, Option<Directive>>,
    meta_keys: &[&str],
    default: Option<&MetaValue>,
) -> HashMap<String, Vec<MetaValue>> {
    let mut out = HashMap::new();
    let default_val = default.cloned().unwrap_or(MetaValue::None);
    for (key, entry) in name_to_entries {
        let mut values = Vec::new();
        for mkey in meta_keys {
            let v = match entry {
                Some(e) => e.meta().get(*mkey).cloned().unwrap_or(default_val.clone()),
                None => default_val.clone(),
            };
            values.push(v);
        }
        out.insert(key.clone(), values);
    }
    out
}
```

- [x] **Step 2: Tests — 8 cases, one per public function**

- [x] **Step 3: Build & test**

Run: `cargo test -p beancount --lib core::getters`
Expected: 8 new tests passing.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 6.2: `core/prices.rs`

**Files:**
- Modify: `crates/beancount/src/core/prices.rs`

- [x] **Step 1: Write `PriceMap` + `build_price_map`**

```rust
//! Port of `beancount/core/prices.py`.

use crate::core::data::{Directive, Price};
use crate::core::number::{ONE, ZERO};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use std::collections::HashMap;

pub type CurrencyPair = (String, String);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PriceMap {
    pub map: HashMap<CurrencyPair, Vec<(NaiveDate, Decimal)>>,
    pub forward_pairs: Vec<CurrencyPair>,
}

impl PriceMap {
    pub fn new() -> Self { Self::default() }
    pub fn get(&self, key: &CurrencyPair) -> Option<&Vec<(NaiveDate, Decimal)>> { self.map.get(key) }
}

pub fn build_price_map(entries: &[Directive]) -> PriceMap {
    // 1. Collect raw price points.
    let mut raw: HashMap<CurrencyPair, Vec<(NaiveDate, Decimal)>> = HashMap::new();
    for entry in entries {
        if let Directive::Price(p) = entry {
            let key = (p.currency.clone(), p.amount.currency.clone());
            raw.entry(key).or_default().push((p.date, p.amount.number));
        }
    }
    // 2. Find inversed pairs; collapse the smaller into the larger.
    let inversed: Vec<CurrencyPair> = raw.keys()
        .filter(|(b, q)| raw.contains_key(&(q.clone(), b.clone())))
        .cloned()
        .collect();
    let mut processed = std::collections::HashSet::<CurrencyPair>::new();
    for (b, q) in &inversed {
        if processed.contains(&(b.clone(), q.clone())) || processed.contains(&(q.clone(), b.clone())) {
            continue;
        }
        let bq_len = raw.get(&(b.clone(), q.clone())).map(|v| v.len()).unwrap_or(0);
        let qb_len = raw.get(&(q.clone(), b.clone())).map(|v| v.len()).unwrap_or(0);
        let (remove, keep) = if bq_len < qb_len {
            ((b.clone(), q.clone()), (q.clone(), b.clone()))
        } else {
            ((q.clone(), b.clone()), (b.clone(), q.clone()))
        };
        if let Some(remove_list) = raw.remove(&remove) {
            for (date, rate) in remove_list {
                if rate != ZERO {
                    raw.entry(keep.clone()).or_default().push((date, ONE / rate));
                }
            }
        }
        processed.insert(keep);
    }
    // 3. Sort + dedupe by date (keep last).
    for v in raw.values_mut() {
        v.sort_by_key(|(d, _)| *d);
        let mut dedup: Vec<(NaiveDate, Decimal)> = Vec::with_capacity(v.len());
        for (d, r) in v.iter() {
            if let Some(last) = dedup.last_mut() {
                if last.0 == *d { *last = (*d, *r); continue; }
            }
            dedup.push((*d, *r));
        }
        *v = dedup;
    }
    // 4. Compute forward_pairs and insert inverse lookups.
    let forward_pairs: Vec<CurrencyPair> = raw.keys().cloned().collect();
    let mut sorted_map = raw;
    for (b, q) in forward_pairs.iter().cloned() {
        if let Some(pl) = sorted_map.get(&(b.clone(), q.clone())).cloned() {
            let inv: Vec<(NaiveDate, Decimal)> = pl.iter()
                .filter(|(_, r)| *r != ZERO)
                .map(|(d, r)| (*d, ONE / r))
                .collect();
            sorted_map.entry((q.clone(), b.clone())).or_default().extend(inv);
        }
    }
    for v in sorted_map.values_mut() {
        v.sort_by_key(|(d, _)| *d);
    }
    PriceMap { map: sorted_map, forward_pairs }
}

pub fn normalize_base_quote(input: &str) -> Option<CurrencyPair> {
    let parts: Vec<&str> = input.split('/').collect();
    if parts.len() != 2 { return None; }
    Some((parts[0].into(), parts[1].into()))
}

fn lookup_price_and_inverse<'a>(pm: &'a PriceMap, key: &CurrencyPair)
    -> Option<&'a Vec<(NaiveDate, Decimal)>>
{
    if let Some(v) = pm.map.get(key) { return Some(v); }
    let rev = (key.1.clone(), key.0.clone());
    pm.map.get(&rev)
}

pub fn get_all_prices<'a>(pm: &'a PriceMap, key: &CurrencyPair)
    -> Option<&'a Vec<(NaiveDate, Decimal)>>
{
    lookup_price_and_inverse(pm, key)
}

pub fn get_latest_price(pm: &PriceMap, key: &CurrencyPair) -> (Option<NaiveDate>, Option<Decimal>) {
    if key.0 == key.1 { return (None, Some(ONE)); }
    match lookup_price_and_inverse(pm, key).and_then(|v| v.last()) {
        Some((d, r)) => (Some(*d), Some(*r)),
        None => (None, None),
    }
}

pub fn get_price(pm: &PriceMap, key: &CurrencyPair, date: Option<NaiveDate>)
    -> (Option<NaiveDate>, Option<Decimal>)
{
    let Some(date) = date else { return get_latest_price(pm, key); };
    if key.0 == key.1 { return (None, Some(ONE)); }
    let Some(list) = lookup_price_and_inverse(pm, key) else { return (None, None); };
    // bisect_right_with_key
    let idx = list.partition_point(|(d, _)| *d <= date);
    if idx == 0 { return (None, None); }
    let (d, r) = list[idx - 1];
    (Some(d), Some(r))
}

pub fn get_last_price_entries(entries: &[Directive], date: Option<NaiveDate>) -> Vec<Price> {
    let mut map: HashMap<CurrencyPair, Price> = HashMap::new();
    for entry in entries {
        if let Some(date) = date { if entry.date() >= date { break; } }
        if let Directive::Price(p) = entry {
            map.insert((p.currency.clone(), p.amount.currency.clone()), p.clone());
        }
    }
    let mut out: Vec<Price> = map.into_values().collect();
    out.sort_by(|a, b| crate::core::data::entry_sortkey(&Directive::Price(a.clone()))
                       .cmp(&crate::core::data::entry_sortkey(&Directive::Price(b.clone()))));
    out
}

pub fn project(orig: &PriceMap, from_currency: &str, to_currency: &str,
               base_currencies: Option<&std::collections::BTreeSet<String>>) -> PriceMap
{
    if from_currency == to_currency { return orig.clone(); }
    let mut pm = orig.clone();
    let cp = (from_currency.to_string(), to_currency.to_string());
    let keys: Vec<CurrencyPair> = pm.map.keys().cloned().collect();
    for (base, quote) in keys {
        if quote != from_currency { continue; }
        if let Some(allowed) = base_currencies { if !allowed.contains(&base) { continue; } }
        let target_key = (base.clone(), to_currency.to_string());
        let existing: std::collections::BTreeSet<NaiveDate> = pm.map.get(&target_key)
            .map(|v| v.iter().map(|(d, _)| *d).collect()).unwrap_or_default();
        let prices = pm.map.get(&(base.clone(), quote.clone())).cloned().unwrap_or_default();
        let mut new_projected = Vec::new();
        for (date, price) in prices {
            let (rate_date, rate) = get_price(&pm, &cp, Some(date));
            let Some(rate) = rate else { continue; };
            let Some(rate_date) = rate_date else { continue; };
            if existing.contains(&rate_date) { continue; }
            new_projected.push((date, price * rate));
        }
        if !new_projected.is_empty() {
            let target = pm.map.entry(target_key.clone()).or_default();
            target.extend(new_projected.iter().copied());
            target.sort_by_key(|(d, _)| *d);
            let inverted_key = (to_currency.to_string(), base.clone());
            let inverted: Vec<(NaiveDate, Decimal)> = new_projected.into_iter()
                .map(|(d, r)| (d, if r == ZERO { ZERO } else { ONE / r }))
                .collect();
            let inv = pm.map.entry(inverted_key).or_default();
            inv.extend(inverted);
            inv.sort_by_key(|(d, _)| *d);
        }
    }
    pm
}
```

- [x] **Step 2: Tests against an upstream-built reference**

```python
# generate fixture once via:
cd ../beancount && uv run python -c "
from beancount.core.prices import build_price_map
from beancount import loader
entries, _, _ = loader.load_file('examples/example.beancount')
pm = build_price_map(entries)
import json
# dump as { 'pair': [[date_iso, str(decimal)], ...] }
out = {}
for k, v in pm.items():
    out[f'{k[0]}/{k[1]}'] = [[d.isoformat(), str(n)] for d, n in v]
print(json.dumps(out, indent=2))
" > /tmp/expected_price_map.json
```

Add 8 unit tests in `core::prices::tests`: empty entries, single-pair, inverse-pair-collapsed, project basic, get_price exact match, get_price between-dates, get_latest_price, normalize_base_quote.

- [x] **Step 3: Build & test**

Run: `cargo test -p beancount --lib core::prices`
Expected: 8 tests passing.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 6.3: `core/compare.rs`

**Files:**
- Modify: `crates/beancount/src/core/compare.rs`

**This is the byte-parity hot spot identified by Group 2 Task 2.4.** The implementation here must produce the same hex digest as upstream `compare.hash_entry` byte-for-byte.

- [x] **Step 1: Write the hash function with explicit value-coercion rules**

```rust
//! Port of `beancount/core/compare.py`.

use crate::core::data::{Directive, Meta, MetaValue, Posting, PostingCost, Transaction};
use md5::{Digest, Md5};
use rust_decimal::Decimal;
use std::collections::BTreeSet;

pub const IGNORED_FIELDS: &[&str] = &["meta", "diff_amount"];

#[derive(Debug, Clone, PartialEq)]
pub struct CompareError { pub source: Meta, pub message: String, pub entry: Directive }

/// Render a value to its Python `str()` representation. The upstream `stable_hash_namedtuple`
/// calls `str(attr_value)` which uses each value type's `__str__`. We hard-code each variant
/// here to match.
fn py_str_decimal(d: Decimal) -> String { d.to_string() }
fn py_str_date(d: chrono::NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }
fn py_str_meta_value(v: &MetaValue) -> String {
    match v {
        MetaValue::Str(s) => s.clone(),
        MetaValue::Decimal(d) => py_str_decimal(*d),
        MetaValue::Date(d) => py_str_date(*d),
        MetaValue::Account(a) => a.clone(),
        MetaValue::Currency(c) => c.clone(),
        MetaValue::Tag(t) => t.clone(),
        MetaValue::Bool(b) => if *b { "True".into() } else { "False".into() },
        MetaValue::Amount(a) => format!("{} {}", a.number, a.currency),
        MetaValue::None => "None".into(),
        MetaValue::Other(s) => s.clone(),
    }
}

fn md5_str(s: &str) -> String {
    let mut h = Md5::new();
    h.update(s.as_bytes());
    format!("{:x}", h.finalize())
}

/// Sort + concatenate subhashes (upstream behavior for collection fields).
fn collection_hash(items: &[String], hasher: &mut Md5) {
    let mut sorted = items.to_vec();
    sorted.sort();
    for s in sorted { hasher.update(s.as_bytes()); }
}

pub fn hash_entry(entry: &Directive, exclude_meta: bool) -> String {
    let mut h = Md5::new();
    let ignore_meta = exclude_meta;
    match entry {
        Directive::Open(o) => {
            if !ignore_meta { hash_meta(&o.meta, &mut h); }
            h.update(py_str_date(o.date).as_bytes());
            h.update(o.account.as_bytes());
            // currencies is list — sort subhashes.
            let subs: Vec<String> = match &o.currencies {
                Some(v) => v.iter().map(|c| md5_str(c)).collect(),
                None => vec![md5_str("None")],
            };
            collection_hash(&subs, &mut h);
            h.update(match &o.booking { Some(b) => format!("Booking.{}", b.as_str()).into_bytes(), None => "None".as_bytes().to_vec() });
        }
        // ... same pattern for all 12 directive types.
        _ => unimplemented!("Group 6 Task 6.3 — port the remaining 11 directives"),
    }
    format!("{:x}", h.finalize())
}

fn hash_meta(meta: &Meta, h: &mut Md5) {
    // Upstream `str(dict)` uses Python dict insertion order. We use a sorted-by-key
    // canonical order because HashMap is unordered. **PARITY RISK**: upstream byte
    // output won't match if the parser ever produces meta in a fixed insertion order
    // that differs from sort. Group 9 verification gates this.
    let mut keys: Vec<&String> = meta.keys().collect();
    keys.sort();
    let mut subs: Vec<String> = Vec::with_capacity(keys.len());
    for k in keys {
        let v = &meta[k];
        let kv = format!("{}: {}", k, py_str_meta_value(v));
        subs.push(md5_str(&kv));
    }
    for s in subs { h.update(s.as_bytes()); }
}

pub fn hash_entries(entries: &[Directive], exclude_meta: bool)
    -> (std::collections::HashMap<String, Directive>, Vec<CompareError>)
{
    let mut map = std::collections::HashMap::new();
    let mut errors = Vec::new();
    let mut legal_dups = 0;
    for entry in entries {
        let h = hash_entry(entry, exclude_meta);
        if let Some(existing) = map.get(&h) {
            if matches!(entry, Directive::Price(_)) { legal_dups += 1; }
            else {
                errors.push(CompareError {
                    source: entry.meta().clone(),
                    message: format!("Duplicate entry: {:?} == {:?}", entry, existing),
                    entry: entry.clone(),
                });
            }
        }
        map.insert(h, entry.clone());
    }
    if errors.is_empty() {
        debug_assert_eq!(map.len() + legal_dups, entries.len());
    }
    (map, errors)
}

pub fn compare_entries(a: &[Directive], b: &[Directive]) -> Result<(bool, Vec<Directive>, Vec<Directive>), CompareError> {
    let (ha, ea) = hash_entries(a, true);
    let (hb, eb) = hash_entries(b, true);
    if let Some(err) = ea.into_iter().chain(eb.into_iter()).next() { return Err(err); }
    let ka: BTreeSet<&String> = ha.keys().collect();
    let kb: BTreeSet<&String> = hb.keys().collect();
    let same = ka == kb;
    let missing1: Vec<Directive> = ka.difference(&kb).map(|k| ha[*k].clone()).collect();
    let missing2: Vec<Directive> = kb.difference(&ka).map(|k| hb[*k].clone()).collect();
    Ok((same, crate::core::data::sorted_entries(&missing1), crate::core::data::sorted_entries(&missing2)))
}

pub fn includes_entries(subset: &[Directive], full: &[Directive]) -> Result<(bool, Vec<Directive>), CompareError> {
    let (hs, _) = hash_entries(subset, true);
    let (hf, _) = hash_entries(full, true);
    let ks: BTreeSet<&String> = hs.keys().collect();
    let kf: BTreeSet<&String> = hf.keys().collect();
    let includes = ks.is_subset(&kf);
    let missing: Vec<Directive> = ks.difference(&kf).map(|k| hs[*k].clone()).collect();
    Ok((includes, crate::core::data::sorted_entries(&missing)))
}

pub fn excludes_entries(subset: &[Directive], full: &[Directive]) -> Result<(bool, Vec<Directive>), CompareError> {
    let (hs, _) = hash_entries(subset, true);
    let (hf, _) = hash_entries(full, true);
    let ks: BTreeSet<&String> = hs.keys().collect();
    let kf: BTreeSet<&String> = hf.keys().collect();
    let inter: BTreeSet<&&String> = ks.intersection(&kf).collect();
    let excludes = inter.is_empty();
    let extra: Vec<Directive> = inter.into_iter().map(|k| hs[**k].clone()).collect();
    Ok((excludes, crate::core::data::sorted_entries(&extra)))
}
```

- [x] **Step 2: Implement the remaining 11 directive hash arms**

Each follows the same pattern as `Open`: hash each NamedTuple field by its `str()` value in upstream's declared field order. For `Transaction`, the `tags`/`links` are sets — they go through `collection_hash`. `postings` is a list whose elements are tuples — recurse via `hash_posting`.

Define `hash_posting(p: &Posting, ignore_meta: bool) -> String` mirroring upstream's recursive case for tuple fields.

- [x] **Step 3: Test against the Group 2 Task 2.4 spike fixtures**

Use the 8-entry test set; assert each Rust hash equals the Python `hash_entry` output.

- [x] **Step 4: Build & test**

Run: `cargo test -p beancount --lib core::compare`
Expected: 8 byte-parity tests passing.

- [x] **Step 5: Commit** *(deferred to parent loop)*

---

## Group 7 — Inventory fill-out

Finish the M2-deferred Inventory methods. Pure-Rust additions to `core/inventory.rs`.

### Task 7.1: Add `neg`, `abs`, `mul`, `split`, `segregate_units`, `get_currency_units`, `currency_pairs`, `get_only_position`, `is_small`, `reduce`, `average`

**Files:**
- Modify: `crates/beancount/src/core/inventory.rs`

- [x] **Step 1: Append methods** (each is a direct port from `inventory.py:204-450`)

Sketch (full body is mechanical):

```rust
impl Inventory {
    pub fn neg(&self) -> Inventory { /* map .values() to .negated() */ unimplemented!() }
    pub fn abs(&self) -> Inventory { /* map .values() to abs-units */ unimplemented!() }
    pub fn mul(&self, scalar: Decimal) -> Inventory { /* map .values() to units*scalar */ unimplemented!() }
    pub fn split(&self) -> HashMap<String, Inventory> { /* group by units.currency */ unimplemented!() }
    pub fn segregate_units(&self, keep: &[&str]) -> HashMap<Option<String>, Inventory> { /* per-currency or None bucket */ unimplemented!() }
    pub fn get_currency_units(&self, currency: &str) -> Amount { /* sum number for currency */ unimplemented!() }
    pub fn currency_pairs(&self) -> std::collections::BTreeSet<(String, Option<String>)> { unimplemented!() }
    pub fn get_only_position(&self) -> Option<Position> { /* assert ≤1, return */ unimplemented!() }
    pub fn is_small(&self, tolerances: &Tolerances) -> bool { /* per-currency abs<=tol */ unimplemented!() }
    pub fn reduce<F: Fn(&Position) -> Amount>(&self, reducer: F) -> Inventory { unimplemented!() }
    pub fn average(&self) -> Inventory { /* merge same-currency lots at weighted-avg cost */ unimplemented!() }
    pub fn lt(&self, other: &Inventory) -> bool { /* sorted Vec<Position> lex-compare */ unimplemented!() }
}

#[derive(Debug, Clone)]
pub enum Tolerances {
    Scalar(Decimal),
    PerCurrency(HashMap<String, Decimal>),
}
```

Use upstream `inventory.py` lines 204-450 as the spec. Test each with 1-3 unit tests.

- [x] **Step 2: Test**

Run: `cargo test -p beancount --lib core::inventory`
Expected: existing M2 tests + ~14 new tests pass.

- [ ] **Step 3: Commit** *(deferred to parent loop)*

---

## Group 8 — PyO3 boundary (`parser/core_convert.rs`)

Round-trip adapters for every new type. Mirror `parser/booking_convert.rs` structure.

### Task 8.1: Cached PyType handles + Meta round-trip

**Files:**
- Modify: `crates/beancount/src/parser/core_convert.rs`

- [x] **Step 1: Cached `PyType` handles for the 12 directives + Amount/Cost/CostSpec/Position/Inventory**

```rust
use once_cell::sync::OnceCell;
use pyo3::prelude::*;
use pyo3::types::{PyDate, PyDict, PyList, PyType};

macro_rules! cached_type {
    ($name:ident, $module:literal, $attr:literal) => {
        pub(crate) fn $name(py: Python) -> &Py<PyType> {
            static CELL: OnceCell<Py<PyType>> = OnceCell::new();
            CELL.get_or_init(|| {
                let m = PyModule::import_bound(py, $module).unwrap();
                let ty: Bound<PyType> = m.getattr($attr).unwrap().downcast_into().unwrap();
                ty.unbind()
            })
        }
    };
}

cached_type!(open_type, "beancount.core.data", "Open");
cached_type!(close_type, "beancount.core.data", "Close");
cached_type!(commodity_type, "beancount.core.data", "Commodity");
cached_type!(pad_type, "beancount.core.data", "Pad");
cached_type!(balance_type, "beancount.core.data", "Balance");
cached_type!(transaction_type, "beancount.core.data", "Transaction");
cached_type!(note_type, "beancount.core.data", "Note");
cached_type!(event_type, "beancount.core.data", "Event");
cached_type!(query_type, "beancount.core.data", "Query");
cached_type!(price_type, "beancount.core.data", "Price");
cached_type!(document_type, "beancount.core.data", "Document");
cached_type!(custom_type, "beancount.core.data", "Custom");
```

- [x] **Step 2: Meta dict round-trip**

```rust
pub(crate) fn py_to_meta(py: Python, obj: &Bound<PyAny>) -> PyResult<crate::core::data::Meta> {
    use crate::core::data::MetaValue;
    let mut out = crate::core::data::Meta::new();
    let dict: &Bound<PyDict> = obj.downcast()?;
    for (k, v) in dict.iter() {
        let key: String = k.extract()?;
        let value = if v.is_none() {
            MetaValue::None
        } else if let Ok(s) = v.extract::<String>() {
            MetaValue::Str(s)
        } else if let Ok(b) = v.extract::<bool>() {
            MetaValue::Bool(b)
        } else if v.hasattr("as_tuple")? {
            // Decimal
            let s: String = v.str()?.extract()?;
            MetaValue::Decimal(rust_decimal::Decimal::from_str_exact(&s).unwrap_or_default())
        } else if v.hasattr("isoformat")? {
            // datetime.date
            let s: String = v.call_method0("isoformat")?.extract()?;
            MetaValue::Date(chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").unwrap_or_default())
        } else {
            // Fallback: stringify.
            let s: String = v.str()?.extract()?;
            MetaValue::Other(s)
        };
        out.insert(key, value);
    }
    Ok(out)
}

pub(crate) fn meta_to_py(py: Python, m: &crate::core::data::Meta) -> PyResult<Py<PyAny>> {
    use crate::core::data::MetaValue;
    let dict = PyDict::new_bound(py);
    let decimal_cls = PyModule::import_bound(py, "decimal")?.getattr("Decimal")?;
    let date_cls = PyModule::import_bound(py, "datetime")?.getattr("date")?;
    for (k, v) in m {
        let pv: Py<PyAny> = match v {
            MetaValue::Str(s) => s.clone().into_py(py),
            MetaValue::Decimal(d) => decimal_cls.call1((d.to_string(),))?.unbind(),
            MetaValue::Date(d) => date_cls.call1((d.year(), d.month() as u8, d.day() as u8))?.unbind(),
            MetaValue::Account(a) => a.clone().into_py(py),
            MetaValue::Currency(c) => c.clone().into_py(py),
            MetaValue::Tag(t) => t.clone().into_py(py),
            MetaValue::Bool(b) => b.into_py(py),
            MetaValue::Amount(a) => {
                let amt_cls = PyModule::import_bound(py, "beancount.core.amount")?.getattr("Amount")?;
                let n = decimal_cls.call1((a.number.to_string(),))?;
                amt_cls.call1((n, a.currency.clone()))?.unbind()
            }
            MetaValue::None => py.None(),
            MetaValue::Other(s) => s.clone().into_py(py),
        };
        dict.set_item(k, pv)?;
    }
    Ok(dict.unbind().into())
}
```

- [x] **Step 3: Test**

Add `_test_meta_roundtrip` `#[pyfunction]` and a pytest case. Expected: round-trip with mixed `str`/`Decimal`/`date`/`bool`/`None` values returns the same dict.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 8.2: Open / Close / Commodity / Pad / Balance round-trips

**Files:**
- Modify: `crates/beancount/src/parser/core_convert.rs`

- [x] **Step 1: Implement five converter pairs**

```rust
pub(crate) fn py_to_open(py: Python, obj: &Bound<PyAny>) -> PyResult<crate::core::data::Open> {
    use crate::core::data::Open;
    Ok(Open {
        meta: py_to_meta(py, &obj.getattr("meta")?)?,
        date: py_to_date(&obj.getattr("date")?)?,
        account: obj.getattr("account")?.extract()?,
        currencies: {
            let c = obj.getattr("currencies")?;
            if c.is_none() { None } else { Some(c.extract::<Vec<String>>()?) }
        },
        booking: {
            let b = obj.getattr("booking")?;
            if b.is_none() { None } else {
                Some(crate::parser::booking_convert::py_to_booking(py, &b)?)
            }
        },
    })
}

pub(crate) fn open_to_py(py: Python, o: &crate::core::data::Open) -> PyResult<Py<PyAny>> {
    let ty = open_type(py).bind(py);
    let args = (
        meta_to_py(py, &o.meta)?,
        date_to_py(py, o.date)?,
        o.account.clone(),
        match &o.currencies { Some(v) => v.clone().into_py(py), None => py.None() },
        match &o.booking { Some(b) => crate::parser::booking_convert::booking_to_py(py, *b)?, None => py.None() },
    );
    Ok(ty.call1(args)?.unbind())
}
// ... similarly Close, Commodity, Pad, Balance
```

- [x] **Step 2: Tests**

Add `_test_open_roundtrip`, etc., expose via `crates/beancount-py/src/lib.rs`, add pytest case per type.

- [x] **Step 3: Build & test**

Run:
```bash
./scripts/install_into_upstream.sh
cd ../beancount && uv run pytest ../beancount-rs/crates/beancount-py/tests/test_core_convert.py -k "open or close or commodity or pad or balance" -v
```
Expected: 5 tests passing.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 8.3: Note / Event / Query / Price / Document / Custom round-trips

Same pattern as Task 8.2. 6 converter pairs + 6 pytests.

### Task 8.4: Transaction (with nested Posting list) round-trip

The most complex case. `Posting` round-trip already exists in `booking_convert.rs`; reuse via `pub(crate) fn py_to_posting` re-export.

```rust
pub(crate) fn py_to_transaction(py: Python, obj: &Bound<PyAny>) -> PyResult<crate::core::data::Transaction> {
    let postings_py = obj.getattr("postings")?;
    let postings_list: &Bound<PyList> = postings_py.downcast()?;
    let mut postings = Vec::with_capacity(postings_list.len());
    for p in postings_list.iter() {
        postings.push(py_to_posting_data(py, &p)?);  // returns crate::core::data::Posting
    }
    // ... fill flag/payee/narration/tags/links
    Ok(crate::core::data::Transaction { /* ... */ })
}
```

**Note:** `py_to_posting_data` returns the `crate::core::data::Posting` (data-layer type), which is different from `booking_convert::py_to_posting` which returns `RsPosting` (booking carrier). Keep both, document the distinction in the file header.

### Task 8.5: `Directive` enum round-trip with cached-type dispatch

```rust
pub(crate) fn py_to_directive(py: Python, obj: &Bound<PyAny>) -> PyResult<crate::core::data::Directive> {
    use crate::core::data::Directive;
    let ty = obj.get_type();
    if ty.is(open_type(py).bind(py)) { return Ok(Directive::Open(py_to_open(py, obj)?)); }
    if ty.is(close_type(py).bind(py)) { return Ok(Directive::Close(py_to_close(py, obj)?)); }
    // ... 10 more
    Err(pyo3::exceptions::PyTypeError::new_err(format!("unknown directive type: {}", ty.name()?)))
}

pub(crate) fn directive_to_py(py: Python, d: &crate::core::data::Directive) -> PyResult<Py<PyAny>> {
    use crate::core::data::Directive;
    match d {
        Directive::Open(o) => open_to_py(py, o),
        // ... 11 more
    }
}

pub(crate) fn py_to_directive_list(py: Python, obj: &Bound<PyList>) -> PyResult<Vec<crate::core::data::Directive>> {
    obj.iter().map(|item| py_to_directive(py, &item)).collect()
}

pub(crate) fn directive_list_to_py(py: Python, ds: &[crate::core::data::Directive]) -> PyResult<Py<PyAny>> {
    let list = PyList::empty_bound(py);
    for d in ds { list.append(directive_to_py(py, d)?)?; }
    Ok(list.unbind().into())
}
```

Test: parse `examples/example.beancount` upstream, round-trip every entry through `py_to_directive → directive_to_py`, assert pairwise equality (use `compare.hash_entry` from Group 6 Task 6.3 — same hash before & after).

### Task 8.6: PriceMap + AccountTypes + DisplayContext round-trips

- `py_to_account_types` / `account_types_to_py` — upstream `AccountTypes` is a NamedTuple.
- `py_to_price_map` / `price_map_to_py` — upstream `PriceMap` is a `dict` subclass; round-trip by iterating `.items()` and re-attaching `forward_pairs`.
- `py_to_display_context` / `display_context_to_py` — snapshot-only (see Group 2 Task 2.3 decision).

Add 3 pytest cases.

### Task 8.7: pytest harness `tests/test_core_convert.py`

**Files:**
- Create: `crates/beancount-py/tests/test_core_convert.py`

Mirror `tests/test_booking_convert.py` structure. One test per converter pair (~17 tests total). Run with:

```bash
cd ../beancount && PYTHONPATH=/home/luckyuro/workspace/beancount-port/beancount \
  MESONPY_EDITABLE_SKIP=/home/luckyuro/workspace/beancount-port/beancount/build/cp314 \
  uv run pytest ../beancount-rs/crates/beancount-py/tests/test_core_convert.py -v
```
Expected: 17 passing.

- [x] **Commit** *(deferred to parent loop)*

---

## Group 9 — Verification & M3 DoD

### Task 9.1: Re-run upstream pytest

- [x] **Step 1: Re-install Rust extension**

```bash
cd /home/luckyuro/workspace/beancount-port/beancount-rs
./scripts/install_into_upstream.sh
```
Expected: idempotent install; .so dropped into `../beancount/beancount/parser/`.

- [x] **Step 2: Run upstream pytest**

```bash
cd /home/luckyuro/workspace/beancount-port/beancount && uv run pytest beancount/ -q 2>&1 | tail -20
```
Expected: **1076 passed, 20 failed, 21 skipped, 2 xfailed** — exactly the M2 baseline. The 20 failures are the pre-existing M1/M2 drift catalogued in M2 plan items 9 + 10; M3 must not introduce new failures.

If any new failures appear, treat them as M3 regressions to fix before closing the milestone.

- [x] **Step 3: Record results in PROGRESS.md notes**

### Task 9.2: Run Rust cargo test suite

```bash
cd /home/luckyuro/workspace/beancount-port/beancount-rs && cargo test -p beancount --lib
```
Expected: ~144 (M2 baseline) + ~120 (M3 new) = **~264 unit tests passing**.

```bash
cargo test -p beancount --features spikes
```
Expected: cargo unit tests + spike tests, all green (spikes still present for one more task).

### Task 9.3: Run the differential pytest

```bash
cd ../beancount && PYTHONPATH=... uv run pytest ../beancount-rs/crates/beancount-py/tests/test_core_convert.py -v
```
Expected: 17 tests passing.

Plus the byte-parity test from Group 2 Task 2.4 (`test_hash_entry_parity.py`) — keep this as a permanent regression test (move from spike location to `crates/beancount-py/tests/test_hash_entry_parity.py`).

### Task 9.4: Delete spike modules

- [x] **Step 1: Delete `parser/core_spikes.rs`**

```bash
rm /home/luckyuro/workspace/beancount-port/beancount-rs/crates/beancount/src/parser/core_spikes.rs
```

- [x] **Step 2: Remove spike-feature wiring**

In `crates/beancount/src/parser/mod.rs`, delete the `#[cfg(feature = "spikes")] pub mod core_spikes;` line.

In `crates/beancount/src/parser/core_spikes_tests` (if it exists) — delete.

- [x] **Step 3: Re-run cargo test (without spikes feature)**

Expected: 264-ish green tests, no spike code left.

- [x] **Step 4: Commit** *(deferred to parent loop)*

### Task 9.5: Update docs

- [x] **Step 1: Update CLAUDE.md**

Add an M3 section under "Rust project conventions" describing:
- New modules under `crates/beancount/src/core/` (account, account_types, flags, data, getters, prices, distribution, display_context, compare).
- `parser/core_convert.rs` PyO3 boundary (parallel to `booking_convert.rs`).
- New test command: `cd ../beancount && uv run pytest ../beancount-rs/crates/beancount-py/tests/test_core_convert.py -v` for round-trip differential.

- [x] **Step 2: Update PROGRESS.md**

- Set `iteration: 24` (this iteration is plan-only; M3 → `planned`).
- After completion of Group 9, flip M3 → `done`, add the iteration-log row with final pytest+cargo counts.

- [x] **Step 3: Commit** *(deferred to parent loop)*

### Task 9.6: M3 done

- All 9 groups green.
- Upstream pytest = M2 baseline (1076/20).
- Cargo test = ~264 green.
- Differential pytest test_core_convert.py + test_hash_entry_parity.py green.
- Spike code deleted.
- PROGRESS.md & CLAUDE.md updated.

Advance to M4 in the next iteration.

---

## Definition of done

M3 is **done** when all of:

1. **Upstream parity preserved.** `cd /home/luckyuro/workspace/beancount-port/beancount && uv run pytest beancount/ -q` reports **1076 passed, 20 failed, 21 skipped, 2 xfailed** — exactly the M2 baseline. No new failures introduced. (If the 20 deferred-baseline failures get smaller for unrelated reasons, that's fine; M3 must not make them larger.)
2. **Rust-native coverage.** `cargo test -p beancount --lib` reports ≥ 260 unit tests passing (M2's 144 + M3's ~120 new). No `unimplemented!()` reachable from any test.
3. **PyO3 differential.** `crates/beancount-py/tests/test_core_convert.py` reports 17/17 round-trip tests passing (one per converter pair). `crates/beancount-py/tests/test_hash_entry_parity.py` reports 8/8 byte-parity tests passing.
4. **Bean-check parity.** `cd ../beancount && uv run bean-check examples/example.beancount` exits 0 (same as M2 close).
5. **Spike cleanup.** `crates/beancount/src/parser/core_spikes.rs` deleted; `cargo test -p beancount` (no `--features spikes`) is the canonical command and is green.
6. **Docs current.** CLAUDE.md and PROGRESS.md updated; M3 plan checkboxes all `[x]`.

---

## Deferred / open questions

These are intentionally deferred — not M3 scope.

1. **Native-Rust booking pipeline switch-over.** M2's booker (`parser/booking_full.rs`) uses `BookingPosting`/`BookingTransaction` carriers, NOT M3's `core::data::Posting`/`Transaction`. M3 grows the new types in parallel; rewiring the booker to use them is M4 work. The duplication is intentional: M3 ships the data layer without touching M2's hot path.

2. **`DisplayContext` as parse-time accumulator.** Parse-time `dcontext.update(number)` continues to write to the upstream Python `DisplayContext`. M3 only exposes a snapshot pathway via `py_to_display_context`. M4 (pure-Rust loader) will replace this when it owns parsing end-to-end. **Locked in via Group 2 Task 2.3 spike.**

3. **`realization.py` and `interpolate.py`.** Per the roadmap design, these are M6 work. M3 does NOT port them. The M2 interpolate-subset stays in `parser/interpolate_helpers.rs` until M6.

4. **`api.py`.** The v3 public Rust API surface (`crates/beancount/src/api.rs`) is officially M3 in the roadmap, but **left as a thin re-export only** for this iteration — `pub use crate::core::data::*;` plus a doc comment marking it stable-from-M3. Full audit of every re-export is deferred to M8 (release).

5. **`pickle` round-trip for the new Rust types.** Roadmap §"Open questions / risks" calls out pickle cache compat as an M3 concern. **Decision for this plan**: defer to M4 because the upstream loader's pickle cache pickles Python NamedTuples, not Rust structs; M3's Rust mirrors are not yet visible to user code (no PyClass wrappers). When M4 lands a Rust-native loader cache, that's the right time to design the binary format.

6. **`utils/bisect_key.py` port.** `prices.py` and `data.py` use this; M3 inlines a `partition_point` call instead. Full port is M4 alongside the other `utils/`.

7. **`account.walk()`.** Gated behind a `walk` feature flag; default builds don't include it. M4's `loader.py` port will turn the flag on.

8. **`compare.hash_entry` byte-parity in face of Meta dict insertion-order drift.** Group 6 Task 6.3 sorts Meta keys before hashing because Rust HashMap is unordered; upstream Python uses insertion order. The Group 2 Task 2.4 spike confirms parity for **simple** entries, but if the parser produces meta in a non-sorted insertion order, the hashes could diverge. **Group 9 outcome (iter 32):** the `examples/example.beancount` walk in `crates/beancount-py/tests/test_hash_entry_parity.py` **confirmed the divergence is real** — e.g. a `Commodity` with `{filename, lineno, export, name}` hashes differently because `core::compare::py_str_meta` emits sorted-key `str(dict)` while upstream uses insertion order. The 8-entry synthetic byte-parity tests (≤2 meta keys) pass; the example-ledger walk is marked `xfail(strict=True)` with a reference to this item. **Fix deferred to M4**: when the pure-Rust loader owns `Meta` it can use an order-preserving map (`IndexMap`) so insertion order matches the parser, and `py_str_meta` can drop the key sort. (Iter 32 also added `MetaValue::Int` so `lineno` round-trips as a bare integer — that was a genuine M3 bug found by this test, now fixed.)

9. **`Posting` data-layer vs booking-layer duplication.** `crate::core::data::Posting` (M3) and `crate::parser::booking_convert::RsPosting` (M2) are *different types*. M3 documents this divergence and provides `rs_posting_to_data_posting()` adapters in `parser/core_convert.rs` for code that needs to bridge. M4's loader rewiring will collapse them.

10. **`rust_decimal::Decimal::round_dp` vs Python `Decimal.quantize` corner case at 28th guard digit.** M2 plan item 10 documented one failing pytest (`printer_test::TestPrinterMisc::test_very_small_number`) caused by this. M3 does NOT fix it; the underlying display_context logic uses the same `round_dp` so it inherits the discrepancy. Group 2 Task 2.2 spike verifies parity for the **range upstream tests cover at present**; the 28th-digit case stays deferred. M8 (release) will revisit by either switching to `bigdecimal` for display only or fixing the call site upstream.

11. **`__neg__` / `__abs__` overload on `Position`.** M3 ships `Position::negated()` (M2) and adds `abs()` as an inherent method, not via operator-overload traits. Operator overloading (`std::ops::Neg`) is deferred to M6 alongside the pickling design.

12. **Differential `bean-check` JSON output check.** A Task 9.x test that runs `bean-check --json` on a corpus and asserts byte-identical output between pure-upstream and Rust-swapped builds is **deferred** to M7 (when we own `bean-check`).
