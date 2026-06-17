# M4 — Pure-Rust loader + ops Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port `beancount/loader.py` → `crates/beancount/src/loader.rs` and the built-in transform passes `beancount/ops/{pad,balance,documents,validation,basicops,compress,lifetimes,find_prices}.py` → `crates/beancount/src/ops/*.rs`, with a Python-boundary integration seam (mirroring M2's `_parser_bootstrap` monkey-patch) so the loader pipeline — recursive `include` resolution, options aggregation, booking dispatch, plugin orchestration, the default `ops` passes, and validation — runs in Rust while user plugins (M5) and the M6-deferred `realization`/`interpolate` helpers continue running in Python. Upstream `pytest beancount/` must stay at the **M3 baseline (1076 passed / 20 failed / 21 skipped / 2 xfailed)**.

**Architecture:** M4 is a *pipeline-orchestration* milestone, not a from-scratch rewrite of every dependency. The Rust loader operates on **M3 native types** (`crate::core::data::Directive`, `Meta`, etc.) internally; it round-trips at the Python boundary only where a dependency is still Python: (1) the parser — `parser.parse_file` / `parse_string` already produce Python NamedTuples, consumed via `core_convert::py_to_directive_list`; (2) user plugins — M5 work, still imported and called via `importlib` through a thin PyO3 callback; (3) `realization.py` and `interpolate.py` — M6 work, so `ops/pad.rs` and `ops/balance.rs` reimplement the *small slices* of realization they need (a flat `postings_by_account` map and a subtree-balance fold) as private Rust helpers inside the ops modules rather than waiting for the full `core/realization.rs` port. The loader is exposed to upstream by monkey-patching `beancount.loader._load` (the internal entry point that both `load_file` and `load_string` funnel through), keeping upstream's `load_file`/`load_string`/`load_doc` public wrappers, encryption handling, and pickle cache **unchanged and in Python**. A parallel Rust-native `beancount::loader::load_file(path) -> (Vec<Directive>, Vec<Error>, OptionsMap)` is the pure-Rust API; in M4 it shells out to the Python parser via PyO3 for the parse step (the parser is `beancount-py`-resident until a future pure-Rust parser entry point), but every downstream stage is pure Rust.

**Tech Stack:** Rust (stable, workspace-pinned), `pyo3` 0.22 (`abi3-py39`) for the loader seam and the parser-call boundary, `rust_decimal` 1.x, `chrono::NaiveDate`, `glob` 0.3 (port of upstream's `glob.glob(recursive=True)` for `include` expansion), `md-5` 0.10 (already a dep — reused for `compute_input_hash`), `regex` 1.x (already a dep — `documents.rs` dated-filename match). New: `crate::core::account::walk` feature flag flipped **on** (M3 gated it off; `documents.rs` needs it). Test oracle: upstream `pytest beancount/` at the M3 baseline with the Rust loader active, PLUS `loader_test.py` / `ops/{pad,balance,documents,validation,basicops,compress,lifetimes,find_prices}_test.py` exercised through the Rust path, PLUS a new differential pytest `crates/beancount-py/tests/test_loader_diff.py` that compares Rust-loaded vs upstream-loaded `(entries, errors, options_map)` on `examples/example.beancount`, PLUS new Rust `#[test]` coverage in each ops module.

**Upstream pinned at:** v3.2.2 (`../beancount/beancount/VERSION`).

---

## File structure to be created in M4

```
beancount-rs/
├── crates/
│   ├── beancount/
│   │   └── src/
│   │       ├── lib.rs                             # MODIFY: add `pub mod loader;`, extend `pub mod ops;`
│   │       ├── loader.rs                          # NEW — port of loader.py
│   │       │                                      #   load_file / load_string / load_doc-equivalent entry points (Rust-native)
│   │       │                                      #   _parse_recursive (include resolution, cycle detection, glob expansion)
│   │       │                                      #   aggregate_options_map, compute_input_hash, needs_refresh
│   │       │                                      #   _load (parse → sort → book → run_transformations → validate)
│   │       │                                      #   run_transformations (PLUGINS_PRE → user plugins → PLUGINS_AUTO → PLUGINS_POST)
│   │       │                                      #   LoadError struct
│   │       ├── parser/
│   │       │   ├── options.rs                     # NEW — port of options.py (OPTIONS_DEFAULTS, OptionsMap struct, the
│   │       │   │                                  #   subset needed by the loader/ops: include, plugin, operating_currency,
│   │       │   │                                  #   plugin_processing_mode, tolerance_multiplier, documents, filename,
│   │       │   │                                  #   insert_pythonpath, dcontext, input_hash, allow_deprecated_none_*)
│   │       │   └── mod.rs                          # MODIFY: add `pub mod options;`
│   │       ├── core/
│   │       │   └── account.rs                     # MODIFY: flip `walk` from feature-gated to always-on (documents.rs needs it)
│   │       └── ops/
│   │           ├── mod.rs                         # MODIFY: declare the eight new ops modules + the ParseFn/PluginFn seam types
│   │           ├── balance.rs                     # NEW — port of balance.py (check, get_balance_tolerance,
│   │           │                                  #   + private subtree-balance helper standing in for realization.compute_balance)
│   │           ├── pad.rs                         # NEW — port of pad.py (pad, PadError,
│   │           │                                  #   + private postings_by_account helper standing in for realization)
│   │           ├── documents.rs                   # NEW — port of documents.py (process_documents,
│   │           │                                  #   verify_document_files_exist, find_documents, DocumentError)
│   │           ├── validation.rs                  # NEW — port of validation.py (validate + the 7 BASIC_VALIDATIONS;
│   │           │                                  #   validate_check_transaction_balances uses parser/interpolate_helpers.rs)
│   │           ├── basicops.rs                    # NEW — port of basicops.py (filter_tag, filter_link, filter_meta,
│   │           │                                  #   get_common_accounts, rename_accounts, count_accounts)
│   │           ├── compress.rs                    # NEW — port of compress.py (compress, merge predicate)
│   │           ├── lifetimes.rs                   # NEW — port of lifetimes.py (get_commodity_lifetimes,
│   │           │                                  #   compress_lifetimes_days, required_weekly_prices, trim_intervals)
│   │           └── find_prices.rs                 # NEW — port of find_prices.py (find_currencies_at_cost,
│   │                                              #   find_currencies_converted, find_currencies_priced,
│   │                                              #   find_balance_currencies)
│   └── beancount-py/
│       ├── src/lib.rs                             # MODIFY: add `#[pyfunction] _load(...)` (the loader seam),
│       │                                          #   plus parser-call PyO3 glue + a user-plugin callback bridge
│       ├── _parser_bootstrap.py                   # MODIFY: monkey-patch `beancount.loader._load` (extends install_rust_booking)
│       └── tests/
│           └── test_loader_diff.py                # NEW — differential pytest: Rust-loaded vs upstream-loaded triple equality
└── scripts/
    └── install_into_upstream.sh                  # MODIFY: no structural change expected; re-run validates the new seam
```

Each Rust file has one clear responsibility:

- `loader.rs` — owns the parse→book→plugins→validate pipeline. `_parse_recursive` does the work-stack `include` walk: a `Vec<(Source, bool)>` stack, an `HashSet<PathBuf>` of seen absolute filenames for cycle detection, `glob` expansion of each `include` pattern relative to the including file's directory, and a `LoadError` for missing/duplicate/non-matching globs (exact upstream message strings). `aggregate_options_map` merges `operating_currency` (uniquified), folds child `dcontext`s into the top-level one, and builds `pythonpath`. `_load` sorts entries by `entry_sortkey`, calls `booking::book` (the M2 booker), runs `run_transformations`, then `validation::validate`, then sets `input_hash`. `run_transformations` builds the plugin iterator (`PLUGINS_PRE` + user plugins + `PLUGINS_AUTO` + `PLUGINS_POST` for `default` mode; just `options.plugin` for `raw` mode), and for each entry dispatches to either a built-in Rust ops function (matched by module name string, e.g. `"beancount.ops.pad"` → `ops::pad::pad`) or — for user plugins — a Python callback through the PyO3 bridge. Re-sorts entries after each plugin.
- `parser/options.rs` — `OptionsMap` struct with the fields the loader and ops actually read (not the full 80-key upstream surface — M6/M7 finish that). `OPTIONS_DEFAULTS` as a `Default` impl. The loader gets the parsed options from the Python parser at the boundary (`core_convert` already handles `dcontext`); `options.rs` is the Rust-side typed view + the defaults used when `options_map is None` (empty input).
- `ops/balance.rs` — `check(entries, options_map) -> (Vec<Directive>, Vec<BalanceError>)` and `get_balance_tolerance(balance_entry, options_map) -> Decimal`. Upstream's `check` uses `realization.RealAccount` + `compute_balance(leaf_only=False)` to get subtree balances; M4 reimplements just that slice as a private `fn subtree_balance(entries, account, currency) -> Inventory` that folds postings for the account and all its children — no `RealAccount` tree, no M6 dependency. Failing balances get a new `Balance` directive with `diff_amount` set (M3's `Balance` struct already has the field).
- `ops/pad.rs` — `pad(entries, options_map) -> (Vec<Directive>, Vec<PadError>)`. Groups `Pad` directives by account, walks each account's postings (incl. children) in sort order maintaining a running `Inventory`, synthesizes padding `Transaction`s at `Balance` checkpoints. Reuses `ops::balance::get_balance_tolerance`. The private `postings_by_account` helper is the realization slice it needs.
- `ops/documents.rs` — `process_documents` (auto-discover dated files under `options.documents` dirs), `verify_document_files_exist`, `find_documents` (uses `core::account::walk` — the feature flag must be flipped on in Group 1). `DocumentError` with exact upstream messages.
- `ops/validation.rs` — `validate(entries, options_map, extra_validations) -> Vec<ValidationError>` running the 7 `BASIC_VALIDATIONS`: `validate_open_close`, `validate_active_accounts`, `validate_currency_constraints`, `validate_duplicate_balances`, `validate_duplicate_commodities`, `validate_documents_paths`, `validate_check_transaction_balances`. The last one calls `compute_residual` + `infer_tolerances` — already available in `parser/interpolate_helpers.rs` from M2. `validate_data_types` (HARDCORE) is **not** in the default `VALIDATIONS` list; port it as a stub returning `vec![]` and note it Deferred.
- `ops/basicops.rs` — pure stream-filter helpers (`filter_tag`, `filter_link`, `filter_meta`, `get_common_accounts`, `rename_accounts`, `count_accounts`). No loader dependency; ported because `basicops_test.py` is in the suite and `find_prices.rs` imports nothing from it but `summarize` does — see Deferred note on `summarize`.
- `ops/compress.rs` — `compress(entries, predicate)`. `predicate` is `impl Fn(&Directive) -> bool`. Collapses consecutive matching `Transaction`s into one.
- `ops/lifetimes.rs` — `get_commodity_lifetimes`, `compress_lifetimes_days`, `required_weekly_prices`, `trim_intervals`. Operates on `&[Directive]` + `Inventory`.
- `ops/find_prices.rs` — `find_currencies_at_cost`, `find_currencies_converted`, `find_currencies_priced`, `find_balance_currencies`. Upstream `find_prices.py` imports `ops.summarize`; the function M4 needs (`balance_by_account` slice) is reimplemented inline rather than porting all 763 lines of `summarize.py` (see Deferred).
- `beancount-py/src/lib.rs` — adds `#[pyfunction] _load(sources, log_timings, extra_validations, encoding)` mirroring upstream `loader._load`'s signature; converts the Python `sources` list, calls `beancount::loader` internals, and for the parse step calls back into `parser.parse_file`/`parse_string` through PyO3. The user-plugin bridge: a `PyObject` callback that `run_transformations` invokes for any plugin name not in the built-in registry.
- `_parser_bootstrap.py` — extends `install_rust_booking()` with `install_rust_loader()` that does `beancount.loader._load = lambda *a: _p._load(*a)` and saves `_orig_load`. Idempotent, same pattern as M2.

---

## Task groups overview

The plan is split into **8 ordered groups**. Group 1 is bootstrap (empty modules wired through `mod.rs`, `walk` feature flag flipped on, deps pinned, `cargo build` clean). Group 2 front-loads the **four highest-risk M4 unknowns** as spikes — they must pass before any production code is written. Groups 3–6 grow the ports bottom-up: standalone ops with no loader dependency first (Group 3), then the realization-dependent default-pipeline ops (Group 4), then `parser/options.rs` + the loader core (Group 5), then `run_transformations` plugin orchestration + the PyO3 seam (Group 6). Group 7 wires `_parser_bootstrap.py` and the differential pytest. Group 8 re-runs upstream pytest at the M3 baseline, deletes spike modules, updates docs, marks M4 done.

1. **Bootstrap** — empty `loader.rs`, `parser/options.rs`, eight `ops/*.rs` files, all `mod`-wired; flip `core::account::walk` feature on; pin `glob`; `cargo build` clean.
2. **De-risk spikes** — four proofs-of-concept:
   - 2.1 Loader seam: monkey-patching `beancount.loader._load` is observable end-to-end and `load_file`/`load_string` route through it.
   - 2.2 Parser-call-back boundary: a Rust `#[pyfunction]` can call `parser.parse_file` and convert the result via `core_convert::py_to_directive_list`.
   - 2.3 Realization slice: a private `subtree_balance` / `postings_by_account` helper in Rust reproduces `realization.compute_balance(leaf_only=False)` for a 3-level account tree, vs the Python oracle.
   - 2.4 User-plugin callback bridge: `run_transformations` can invoke a still-Python user plugin (`importlib`-imported) via a `PyObject` callback and get back `(entries, errors)`.
3. **Standalone ops** — `ops/basicops.rs`, `ops/compress.rs`, `ops/lifetimes.rs`, `ops/find_prices.rs`. Pure Rust over `&[Directive]`, no loader/realization dependency. Rust `#[test]` coverage each.
4. **Default-pipeline ops** — `ops/documents.rs`, `ops/balance.rs`, `ops/pad.rs`, `ops/validation.rs`. These are the `PLUGINS_PRE`/`PLUGINS_POST` passes; `balance`/`pad` use the Group 2.3 realization slice; `validation` uses M2's `interpolate_helpers`.
5. **Loader core** — `parser/options.rs` (typed `OptionsMap` + defaults), then `loader.rs`: `LoadError`, `_parse_recursive` (include/cycle/glob), `aggregate_options_map`, `compute_input_hash`, `needs_refresh`, `_load` skeleton (parse→sort→book→validate, plugins stubbed).
6. **Plugin orchestration + PyO3 seam** — `loader::run_transformations` (built-in registry dispatch + user-plugin callback), `beancount-py` `_load` `#[pyfunction]` + parser-callback + plugin-callback bridges.
7. **Integration wiring** — extend `_parser_bootstrap.py` with `install_rust_loader()`, update `install_into_upstream.sh` validation, write `tests/test_loader_diff.py` differential pytest.
8. **Verification & M4 DoD** — re-install Rust extension, run upstream pytest at the M3 baseline, run `loader_test.py`/`ops/*_test.py` through the Rust path, run the differential pytest, `bean-check examples/example.beancount` exits 0, delete spike modules, update CLAUDE.md + PROGRESS.md, mark M4 done.

---

## Group 1 — Bootstrap

### Task 1.1: Create empty ops/ and loader files

**Files:**
- Create: `crates/beancount/src/loader.rs`
- Create: `crates/beancount/src/parser/options.rs`
- Create: `crates/beancount/src/ops/balance.rs`, `pad.rs`, `documents.rs`, `validation.rs`, `basicops.rs`, `compress.rs`, `lifetimes.rs`, `find_prices.rs`
- Modify: `crates/beancount/src/ops/mod.rs`, `crates/beancount/src/parser/mod.rs`, `crates/beancount/src/lib.rs`

- [x] **Step 1: Create each new file with a module doc comment and nothing else**

Each file gets a one-line `//!` doc comment naming the upstream file it ports, e.g. `loader.rs`:

```rust
//! Port of `beancount/loader.py` — the main ledger load entry point.
```

- [x] **Step 2: Wire modules**

In `crates/beancount/src/ops/mod.rs`:

```rust
pub mod balance;
pub mod basicops;
pub mod compress;
pub mod documents;
pub mod find_prices;
pub mod lifetimes;
pub mod pad;
pub mod validation;
```

In `crates/beancount/src/parser/mod.rs` add `pub mod options;`. In `crates/beancount/src/lib.rs` add `pub mod loader;`.

- [x] **Step 3: Verify build**

Run: `cargo build -p beancount`
Expected: clean build (empty modules compile).

- [x] **Step 4: Commit**

```bash
git add crates/beancount/src/loader.rs crates/beancount/src/parser/options.rs crates/beancount/src/ops/ crates/beancount/src/ops/mod.rs crates/beancount/src/parser/mod.rs crates/beancount/src/lib.rs
git commit -m "M4: bootstrap empty loader + ops modules"
```

### Task 1.2: Flip the `walk` feature on

**Files:**
- Modify: `crates/beancount/Cargo.toml`
- Modify: `crates/beancount/src/core/account.rs:` (the `#[cfg(feature = "walk")]` gates)

- [x] **Step 1: Make `walk` a default feature**

In `crates/beancount/Cargo.toml`, move `walk` (and its `unicode-normalization` dep) into the default feature set:

```toml
[features]
default = ["walk"]
walk = ["dep:unicode-normalization"]
```

- [x] **Step 2: Verify `account::walk` compiles by default**

Run: `cargo build -p beancount`
Expected: clean — `account::walk` and its tests now compile without `--features walk`.

- [x] **Step 3: Run the existing account tests**

Run: `cargo test -p beancount --lib core::account`
Expected: all M3 account tests pass, including the `walk` tests previously gated.

- [x] **Step 4: Commit**

```bash
git add crates/beancount/Cargo.toml crates/beancount/src/core/account.rs
git commit -m "M4: enable core::account::walk by default (documents.rs needs it)"
```

### Task 1.3: Pin the `glob` dependency

**Files:**
- Modify: `Cargo.toml` (workspace), `crates/beancount/Cargo.toml`

- [x] **Step 1: Add `glob` to the workspace dependency table**

In the workspace `Cargo.toml` `[workspace.dependencies]`:

```toml
glob = "0.3"
```

In `crates/beancount/Cargo.toml` `[dependencies]`:

```toml
glob = { workspace = true }
```

- [x] **Step 2: Verify**

Run: `cargo build -p beancount`
Expected: clean build, `glob` resolved.

- [x] **Step 3: Commit**

```bash
git add Cargo.toml crates/beancount/Cargo.toml Cargo.lock
git commit -m "M4: pin glob crate for include-directive expansion"
```

---

## Group 2 — De-risk spikes

> All four spikes live in a single throwaway module `crates/beancount/src/loader_spikes.rs` (gated `#[cfg(feature = "spikes")]`) plus throwaway pytest helpers. They are **deleted in Group 8 Task 8.5**. Each spike must pass before the corresponding production task starts.

### Task 2.1: Spike — loader seam is observable end-to-end

**Risk addressed:** M2 monkey-patched `beancount.parser.booking.book`. The loader seam must patch `beancount.loader._load` — verify `load_file` and `load_string` (which both funnel through `_load`) actually route through the patched function, and that upstream's encryption/pickle-cache wrappers stay above the seam untouched.

**Files:**
- Create: `crates/beancount-py/tests/test_loader_seam_spike.py`

- [x] **Step 1: Write the spike test**

```python
"""Spike: confirm monkey-patching beancount.loader._load is observable
through both load_file and load_string, and that the pickle cache and
encryption wrappers sit ABOVE the seam (untouched)."""
import beancount.loader as loader


def test_load_funnels_through_underscore_load(tmp_path):
    calls = []
    orig = loader._load
    def spy(sources, *a, **kw):
        calls.append(sources)
        return orig(sources, *a, **kw)
    loader._load = spy
    try:
        # load_string path
        loader.load_string('2020-01-01 open Assets:Cash\n', dedent=True)
        # load_file path (cache disabled to keep it simple)
        f = tmp_path / "l.beancount"
        f.write_text("2020-01-01 open Assets:Cash\n")
        loader.initialize(use_cache=False)
        loader.load_file(str(f))
    finally:
        loader._load = orig
        loader.initialize(use_cache=False)
    # Both paths funneled through _load.
    assert len(calls) == 2
    assert calls[0][0][1] is False   # load_string -> is_file False
    assert calls[1][0][1] is True    # load_file   -> is_file True
```

- [x] **Step 2: Run it**

Run: `cd ../beancount && uv run pytest ../beancount-rs/crates/beancount-py/tests/test_loader_seam_spike.py -v`
Expected: PASS — confirms `_load` is the correct seam and `load_file`/`load_string` both hit it.

- [x] **Step 3: Commit**

```bash
git add crates/beancount-py/tests/test_loader_seam_spike.py
git commit -m "M4 spike: loader._load is the correct monkey-patch seam"
```

### Task 2.2: Spike — Rust can call back into the Python parser

**Risk addressed:** the Rust loader needs parsed directives, but the parser entry point `parser.parse_file`/`parse_string` is Python-resident (it lives in upstream's `parser.py`, which calls the Rust `_parser` extension). The loader must call *up* into Python from Rust, then convert the NamedTuple result with `core_convert::py_to_directive_list`.

**Files:**
- Modify: `crates/beancount/src/loader_spikes.rs` (create)
- Modify: `crates/beancount-py/src/lib.rs` (add `_spike_parse_via_python`)

- [x] **Step 1: Add the spike pyfunction**

In `crates/beancount-py/src/lib.rs`, behind `#[cfg(feature = "spikes")]`:

```rust
#[cfg(feature = "spikes")]
#[pyfunction]
fn _spike_parse_via_python(py: Python<'_>, filename: String) -> PyResult<usize> {
    // Call up into the Python parser, then convert via core_convert.
    let parser_mod = py.import_bound("beancount.parser.parser")?;
    let result = parser_mod.call_method1("parse_file", (filename,))?;
    let entries = result.get_item(0)?;
    let rs = beancount::parser::core_convert::py_to_directive_list(py, &entries)?;
    Ok(rs.len())
}
```

Register it in the `#[pymodule]` block behind the same `cfg`.

- [x] **Step 2: Build with the spikes feature**

Run: `cd crates/beancount-py && maturin build --release --features spikes` then install into upstream venv (`scripts/install_into_upstream.sh` accepts a `MATURIN_FEATURES=spikes` env override — add it if missing).

- [x] **Step 3: Write & run a pytest probe**

```python
def test_rust_can_parse_via_python_callback():
    import beancount.parser._parser as _p
    n = _p._spike_parse_via_python("../beancount/examples/example.beancount")
    assert n > 100   # example.beancount has hundreds of directives
```

Run: `cd ../beancount && uv run pytest .../test_loader_parse_spike.py -v`
Expected: PASS — Rust→Python→Rust round-trip for parsing works.

- [x] **Step 4: Commit**

```bash
git add crates/beancount/src/loader_spikes.rs crates/beancount-py/src/lib.rs crates/beancount-py/tests/test_loader_parse_spike.py
git commit -m "M4 spike: Rust loader can call Python parser and convert results"
```

### Task 2.3: Spike — Rust realization slice matches `compute_balance`

**Risk addressed:** `ops/pad.py` and `ops/balance.py` both depend on `core/realization.py` (M6 — not yet ported). Rather than block M4 on M6, reimplement the *small slice* they use — `postings_by_account` and a `leaf_only=False` subtree balance fold — as private Rust helpers. Prove the slice matches the Python oracle for a 3-level account tree.

**Files:**
- Modify: `crates/beancount/src/loader_spikes.rs`

- [x] **Step 1: Write the Rust spike fn + a `#[test]`**

In `loader_spikes.rs`:

```rust
#[cfg(feature = "spikes")]
pub fn subtree_balance_spike(
    entries: &[crate::core::data::Directive],
    account: &str,
) -> crate::core::inventory::Inventory {
    // Fold every posting whose account == `account` OR is a child of it.
    use crate::core::account::parent_matcher;
    let is_child = parent_matcher(account);
    let mut inv = crate::core::inventory::Inventory::new();
    for d in entries {
        if let crate::core::data::Directive::Transaction(t) = d {
            for p in &t.postings {
                if p.account == account || is_child(&p.account) {
                    inv.add_position(&p.clone().into());
                }
            }
        }
    }
    inv
}

#[cfg(all(test, feature = "spikes"))]
mod spike_tests {
    // Build a 3-level tree (Assets, Assets:Bank, Assets:Bank:Checking),
    // post amounts at each level, assert subtree_balance("Assets")
    // sums all three — matching realization.compute_balance(leaf_only=False).
}
```

- [x] **Step 2: Run the Rust test**

Run: `cargo test -p beancount --features spikes --lib loader_spikes`
Expected: PASS.

- [x] **Step 3: Cross-check against the Python oracle**

Add a pytest that builds the same entries via `load_string`, calls upstream `realization.realize` + `compute_balance`, and asserts the same currency totals. Run it.
Expected: PASS — the Rust slice reproduces the realization behavior pad/balance need.

- [x] **Step 4: Commit**

```bash
git add crates/beancount/src/loader_spikes.rs crates/beancount-py/tests/test_realization_slice_spike.py
git commit -m "M4 spike: Rust realization slice matches compute_balance for pad/balance"
```

### Task 2.4: Spike — user-plugin callback bridge

**Risk addressed:** user plugins are M5 work and stay Python in M4. `run_transformations` must, for any non-built-in plugin name, `importlib.import_module` it and call its `__plugins__` functions — that has to happen through a `PyObject` callback because the loader runs in Rust. Prove the round-trip: Rust calls a Python plugin, gets `(entries, errors)` back.

**Files:**
- Modify: `crates/beancount-py/src/lib.rs` (add `_spike_run_user_plugin`)

- [x] **Step 1: Add the spike pyfunction**

```rust
#[cfg(feature = "spikes")]
#[pyfunction]
fn _spike_run_user_plugin(
    py: Python<'_>, plugin_name: String, entries: PyObject, options_map: PyObject,
) -> PyResult<(PyObject, PyObject)> {
    let importlib = py.import_bound("importlib")?;
    let module = importlib.call_method1("import_module", (plugin_name,))?;
    let plugins: Vec<String> = module.getattr("__plugins__")?.extract()?;
    let mut entries = entries;
    let mut all_errors: Vec<PyObject> = Vec::new();
    for fname in plugins {
        let cb = module.getattr(fname.as_str())?;
        let res = cb.call1((entries.clone_ref(py), options_map.clone_ref(py)))?;
        entries = res.get_item(0)?.into();
        // collect res.get_item(1) errors...
    }
    Ok((entries, /* errors list */ py.None()))
}
```

- [x] **Step 2: Build with spikes, probe with a real built-in plugin**

```python
def test_rust_can_run_python_plugin():
    import beancount.parser._parser as _p
    from beancount import loader
    entries, _, opts = loader.load_string("2020-01-01 open Assets:Cash\n", dedent=True)
    # auto_accounts is a real upstream plugin; running it is a no-op-ish here.
    out, errs = _p._spike_run_user_plugin("beancount.plugins.auto_accounts",
                                          entries, opts)
    assert isinstance(out, list)
```

Run: `cd ../beancount && uv run pytest .../test_user_plugin_spike.py -v`
Expected: PASS — Rust can drive a Python plugin and get directives back.

- [x] **Step 3: Commit**

```bash
git add crates/beancount-py/src/lib.rs crates/beancount-py/tests/test_user_plugin_spike.py
git commit -m "M4 spike: Rust run_transformations can call Python user plugins"
```

---

## Group 3 — Standalone ops

> These four ops have **no loader or realization dependency** — pure functions over `&[Directive]`. Each task: write the failing Rust test, port the function, pass. Reference the upstream `*_test.py` for fixture cases.

### Task 3.1: `ops/basicops.rs`

**Files:**
- Modify: `crates/beancount/src/ops/basicops.rs`
- Reference: `../beancount/beancount/ops/basicops.py`, `basicops_test.py`

- [x] **Step 1: Write failing tests** for `filter_tag`, `filter_link`, `filter_meta`, `get_common_accounts`, `rename_accounts`, `count_accounts` — port the assertion cases from `basicops_test.py` into `#[test]` fns. Each builds a small `Vec<Directive>` and asserts the filtered/aggregated result.

```rust
#[test]
fn test_filter_tag_yields_matching_transactions() {
    // build 3 transactions, one tagged "trip", assert filter_tag("trip", ..)
    // returns exactly that one.
}
```

- [x] **Step 2: Run** `cargo test -p beancount --lib ops::basicops` → FAIL (functions not defined).
- [x] **Step 3: Port the six functions.** `filter_tag`/`filter_link` are iterator filters over `Directive::Transaction` checking `tags`/`links` membership. `get_common_accounts` intersects posting-account sets. `rename_accounts` rebuilds directives with substituted account strings. `count_accounts` is a frequency map. Signatures: `pub fn filter_tag<'a>(tag: &str, entries: &'a [Directive]) -> impl Iterator<Item = &'a Directive>`.
- [x] **Step 4: Run** `cargo test -p beancount --lib ops::basicops` → PASS.
- [x] **Step 5: Commit** `git add crates/beancount/src/ops/basicops.rs && git commit -m "M4: port ops/basicops.py"`

### Task 3.2: `ops/compress.rs`

**Files:**
- Modify: `crates/beancount/src/ops/compress.rs`
- Reference: `../beancount/beancount/ops/compress.py`, `compress_test.py`

- [x] **Step 1: Write failing test** — port `compress_test.py`'s cases: consecutive matching transactions collapse into one at the last date, postings merge by `(account, currency, cost)`.

```rust
#[test]
fn test_compress_collapses_consecutive_matching_transactions() {
    // 3 daily interest txns matching the predicate -> 1 txn, postings summed.
}
```

- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port `compress(entries, predicate)`** where `predicate: impl Fn(&Directive) -> bool`. Walk entries; accumulate runs of matching `Transaction`s; for each run build one `Transaction` dated at the last entry with postings merged via a `HashMap<(Account, Currency, Option<Cost>), Decimal>`.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/compress.py"`

### Task 3.3: `ops/lifetimes.rs`

**Files:**
- Modify: `crates/beancount/src/ops/lifetimes.rs`
- Reference: `../beancount/beancount/ops/lifetimes.py`, `lifetimes_test.py`

- [x] **Step 1: Write failing tests** for `get_commodity_lifetimes`, `compress_lifetimes_days`, `required_weekly_prices`, `trim_intervals` — port the interval cases from `lifetimes_test.py`.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port the four functions.** `get_commodity_lifetimes` walks transactions maintaining a per-account `Inventory`, recording `(start, end)` date pairs per `(currency, cost-currency)` as commodities enter/leave the books. `compress_lifetimes_days` merges intervals closer than N days. `required_weekly_prices` enumerates Fridays in each interval. `trim_intervals` clamps to a date window. Return type: `HashMap<(Currency, Option<Currency>), Vec<(NaiveDate, NaiveDate)>>`.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/lifetimes.py"`

### Task 3.4: `ops/find_prices.rs`

**Files:**
- Modify: `crates/beancount/src/ops/find_prices.rs`
- Reference: `../beancount/beancount/ops/find_prices.py`, `find_prices_test.py`

- [x] **Step 1: Write failing tests** for `find_currencies_at_cost`, `find_currencies_converted`, `find_currencies_priced`, `find_balance_currencies` — port `find_prices_test.py` cases.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port the four functions.** `find_currencies_at_cost` collects `(units.currency, cost.currency)` from postings with a cost. `find_currencies_converted` collects from `price` annotations. `find_currencies_priced` from `Price` directives. `find_balance_currencies` needs a per-account balance at a date — reimplement that slice inline (a fold over transactions up to `date`) rather than importing `summarize.balance_by_account` (see Deferred item: `summarize.py` is not ported in M4).
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/find_prices.py"`

---

## Group 4 — Default-pipeline ops

> These four are the `PLUGINS_PRE`/`PLUGINS_POST` passes. `documents` needs `account::walk` (Group 1.2). `balance`/`pad` use the Group 2.3 realization slice (promote it from `loader_spikes.rs` into a real private helper). `validation` uses M2's `parser/interpolate_helpers.rs`.

### Task 4.1: `ops/documents.rs`

**Files:**
- Modify: `crates/beancount/src/ops/documents.rs`
- Reference: `../beancount/beancount/ops/documents.py`, `documents_test.py`

- [x] **Step 1: Write failing tests** for `find_documents` (dated-filename discovery under a temp dir tree), `verify_document_files_exist`, `process_documents` — port `documents_test.py`'s `tmp_path` fixture cases. Use `tempfile` for the directory trees.

```rust
#[test]
fn test_find_documents_discovers_dated_files() {
    // create tmpdir/Assets/Bank/2020-01-15.statement.pdf, assert one
    // Document directive with date 2020-01-15 and account "Assets:Bank".
}
```

- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port the three functions.** `find_documents(directory, input_filename, accounts_only, strict)` resolves the directory relative to `input_filename`, returns a `DocumentError` if it doesn't exist, else `account::walk`s it matching `(\d\d\d\d)-(\d\d)-(\d\d).(.*)` filenames, builds `Document` directives. `verify_document_files_exist` checks `path::exists` for each `Document`. `process_documents(entries, options_map)` runs `find_documents` for each `options.documents` dir, restricted to `getters::get_accounts(entries)`, merges + re-sorts. `DocumentError` struct with exact upstream message strings.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/documents.py"`

### Task 4.2: Promote the realization slice into `ops` private helpers

**Files:**
- Modify: `crates/beancount/src/ops/balance.rs` (add a private `realize` submodule or `mod realize_slice`)

- [x] **Step 1: Write failing tests** for `postings_by_account(entries) -> HashMap<Account, Vec<TxnPostingOrDirective>>` and `subtree_balance(entries, account, currency) -> Amount` — the two slices `pad`/`balance` need, ported from the Group 2.3 spike but now production code.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port the helpers** into a `pub(crate) mod realize_slice` inside `balance.rs` (or a shared `ops/realize_slice.rs` if cleaner — implementer's call, but keep it private to `ops`). `postings_by_account` groups `TxnPosting`s, `Pad`s, and `Balance`s by account. `subtree_balance` folds an `Inventory` for an account + all children (`parent_matcher`), then extracts `get_currency_units(currency)`.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port realization slice needed by pad/balance ops"`

### Task 4.3: `ops/balance.rs`

**Files:**
- Modify: `crates/beancount/src/ops/balance.rs`
- Reference: `../beancount/beancount/ops/balance.py`, `balance_test.py`

- [x] **Step 1: Write failing tests** for `get_balance_tolerance` and `check` — port `balance_test.py` cases: passing assertion, failing assertion (gets `diff_amount` set + a `BalanceError`), tolerance from explicit `~` syntax, tolerance inferred from exponent, invalid-currency error, unknown-account error.

```rust
#[test]
fn test_check_failing_balance_sets_diff_amount_and_error() {
    // open + txn + balance asserting wrong amount -> one BalanceError,
    // the returned Balance directive has diff_amount = Some(..).
}
```

- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port `get_balance_tolerance` and `check`.** `get_balance_tolerance`: explicit `tolerance` field wins; else if exponent < 0, `tolerance_multiplier * 2 * 10^expo`; else `ZERO`. `check`: for each `Balance`, look up the account's `Open` (currency-constraint check), compute `subtree_balance` via the Group 4.2 helper, diff against expected, compare to tolerance — on failure append a `BalanceError` (exact upstream message) and replace the directive with one carrying `diff_amount`. `BalanceError` reuses M2/M3's error shape (`source`, `message`, `entry`).
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/balance.py"`

### Task 4.4: `ops/pad.rs`

**Files:**
- Modify: `crates/beancount/src/ops/pad.rs`
- Reference: `../beancount/beancount/ops/pad.py`, `pad_test.py`

- [x] **Step 1: Write failing tests** for `pad` — port `pad_test.py` cases: pad inserts a synthesized transaction before a failing balance, unused pad generates an error, pad-at-cost generates an error, pad doesn't cross already-padded lots.

```rust
#[test]
fn test_pad_inserts_transaction_for_balance_difference() {
    // open + pad + balance(100 USD) with no other txns -> a synthesized
    // FLAG_PADDING transaction for 100 USD inserted right after the pad.
}
```

- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port `pad`.** Group `Pad`s by account; for each account, get `postings_by_account` slice (incl. children, sorted by `posting_sortkey`); walk maintaining a running `Inventory`; at each `Balance` checkpoint, if `|diff| > tolerance` and an `active_pad` exists for an un-padded lot, synthesize a `FLAG_PADDING` `Transaction` with two postings (pad account + source account), record it for insertion after the pad; emit a `PadError` for pad-at-cost and for unused pads. `PadError` struct, exact upstream messages and narration string format.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/pad.py"`

### Task 4.5: `ops/validation.rs`

**Files:**
- Modify: `crates/beancount/src/ops/validation.rs`
- Reference: `../beancount/beancount/ops/validation.py`, `validation_test.py`

- [x] **Step 1: Write failing tests** for each of the 7 `BASIC_VALIDATIONS` + the `validate` driver — port `validation_test.py` cases: duplicate open/close, close-before-open, unopened-close, inactive/unknown account reference, currency-constraint violation, duplicate balance with differing amounts, duplicate commodity, relative document path, unbalanced transaction post-plugins.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port the 7 validations + `validate`.** `validate_open_close`, `validate_active_accounts` (with `ALLOW_AFTER_CLOSE = [Balance, Document, Note]`), `validate_currency_constraints`, `validate_duplicate_balances`, `validate_duplicate_commodities`, `validate_documents_paths`, `validate_check_transaction_balances` (uses `parser::interpolate_helpers::{compute_residual, infer_tolerances}` from M2). `validate(entries, options_map, extra_validations)` runs `BASIC_VALIDATIONS ++ extra_validations`, collects all errors. `ValidationError` struct. Port `validate_data_types` as a stub returning `vec![]` (not in default `VALIDATIONS` — note in Deferred).
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port ops/validation.py"`

---

## Group 5 — Loader core

### Task 5.1: `parser/options.rs` — typed OptionsMap + defaults

**Files:**
- Modify: `crates/beancount/src/parser/options.rs`
- Reference: `../beancount/beancount/parser/options.py` (only the keys the loader/ops read)

- [x] **Step 1: Write failing tests** — `OptionsMap::default()` returns the upstream `OPTIONS_DEFAULTS` for the loader-relevant keys; a round-trip from a Python options dict via `core_convert` preserves `include`, `plugin`, `operating_currency`, `documents`, `filename`, `plugin_processing_mode`, `tolerance_multiplier`, `insert_pythonpath`.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Define `OptionsMap`.** A struct with the loader/ops-relevant fields (NOT the full 80-key upstream surface — M6/M7 finish that):

```rust
pub struct OptionsMap {
    pub filename: Option<String>,
    pub include: Vec<String>,
    pub plugin: Vec<(String, Option<String>)>,
    pub plugin_processing_mode: PluginProcessingMode, // Default | Raw
    pub operating_currency: Vec<String>,
    pub documents: Vec<String>,
    pub tolerance_multiplier: Decimal,
    pub insert_pythonpath: bool,
    pub pythonpath: Vec<String>,
    pub input_hash: Option<String>,
    pub allow_deprecated_none_for_tags_and_links: bool,
    pub dcontext: crate::core::display_context::DisplayContext,
    // ... add keys only as ops/loader code references them
}
```

`Default` impl matches `OPTIONS_DEFAULTS` (`tolerance_multiplier = 0.5`, `plugin_processing_mode = Default`, etc.). Add `py_to_options_map` / `options_map_to_py` adapters in `parser/core_convert.rs` if M3's coverage is incomplete for these keys.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port parser/options.py (loader-relevant subset)"`

### Task 5.2: `loader.rs` — LoadError + `_parse_recursive`

**Files:**
- Modify: `crates/beancount/src/loader.rs`
- Reference: `../beancount/beancount/loader.py:376-529`, `loader_test.py`

- [x] **Step 1: Write failing tests** — port `loader_test.py` cases for include resolution: a file including another merges entries; a duplicate include yields a "Duplicate filename parsed" `LoadError`; a missing include yields a `File ... does not exist`; an include glob matching nothing yields `File glob ... does not match any files`; an include cycle terminates (no infinite loop). Use `tempfile` directory trees. The parse step itself is mocked via a `ParseFn` closure injected into `_parse_recursive` (so this task has no PyO3 dependency).
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port `LoadError` + `_parse_recursive`.** `_parse_recursive` takes the `sources` list and a `parse_fn: &dyn Fn(&str, bool) -> (Vec<Directive>, Vec<Error>, OptionsMap)` (injected — the Python parser callback is wired in Group 6). Work-stack loop: pop a source, parse it, merge entries/errors, capture the top-level `OptionsMap`, expand each `include` via `glob::glob` relative to the including file's dir, push matched absolute normalized paths, skip duplicates via an `HashSet<PathBuf>` (cycle detection). On `options_map is None` use `OptionsMap::default()`. Set `options_map.include = sorted(filenames_seen)`. Exact upstream `LoadError` messages.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port loader _parse_recursive (include/cycle/glob)"`

### Task 5.3: `loader.rs` — `aggregate_options_map`, `compute_input_hash`, `needs_refresh`

**Files:**
- Modify: `crates/beancount/src/loader.rs`
- Reference: `../beancount/beancount/loader.py:309-338, 532-560`

- [x] **Step 1: Write failing tests** — `aggregate_options_map` uniquifies `operating_currency` across child maps and builds `pythonpath` from `insert_pythonpath` dirs; `compute_input_hash` is a deterministic MD5 over sorted filenames + `(mtime_ns, size)` — assert it's stable and changes when a file is touched; `needs_refresh` returns true when `input_hash` differs.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port the three functions.** `compute_input_hash` uses `md-5` (already a dep) over `filename.as_bytes()` then `struct.pack("dd", mtime_ns, size)` equivalent (`f64::to_le_bytes` ×2 — match upstream's `struct.pack("dd", ...)` byte layout exactly; note upstream packs `st_mtime_ns` (an int) into a `d` (double) — replicate that quirk). `aggregate_options_map` folds child `dcontext`s via `DisplayContext::update_from` (M3), uniquifies currencies, sorts `pythonpath`. `needs_refresh` recomputes the hash and compares.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port loader options aggregation + input hashing"`

### Task 5.4: `loader.rs` — `_load` skeleton (plugins stubbed)

**Files:**
- Modify: `crates/beancount/src/loader.rs`
- Reference: `../beancount/beancount/loader.py:563-636`

- [x] **Step 1: Write a failing test** — `_load` on a simple two-file ledger (no user plugins) parses, sorts by `entry_sortkey`, books via M2's `booking::book`, runs the default `ops` pipeline (`documents` → `pad` → `balance`), validates, and sets `input_hash`. Assert the entry count, the presence of a synthesized pad transaction, and a non-empty `input_hash`.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port `_load`** with `run_transformations` stubbed to run *only* the built-in ops (`PLUGINS_PRE` = `documents`, `PLUGINS_POST` = `pad`, `balance`) — user-plugin dispatch is Task 6.1. Sequence: `_parse_recursive` → `entries.sort_by_key(entry_sortkey)` → `booking::book` → `run_transformations` (stub) → `validation::validate` → set `input_hash`. Return `(Vec<Directive>, Vec<Error>, OptionsMap)`.
- [x] **Step 4: Run** → PASS.
- [x] **Step 5: Commit** `git commit -m "M4: port loader _load skeleton (built-in ops only)"`

---

## Group 6 — Plugin orchestration + PyO3 seam

### Task 6.1: `loader::run_transformations` — full plugin dispatch

**Files:**
- Modify: `crates/beancount/src/loader.rs`
- Reference: `../beancount/beancount/loader.py:639-742`

- [x] **Step 1: Write failing tests** — `run_transformations` in `default` mode runs `PLUGINS_PRE` (documents) → user plugins → `PLUGINS_AUTO` → `PLUGINS_POST` (pad, balance) in order, re-sorting after each; in `raw` mode runs only `options.plugin`; an unknown plugin name routed to the user-plugin callback that returns an error appends it; entries are re-sorted after every plugin.
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Port `run_transformations`.** Build the plugin iterator per `plugin_processing_mode`. For each `(plugin_name, config)`: if `plugin_name` is in the **built-in registry** (`"beancount.ops.documents"` → both `process_documents` and `verify_document_files_exist`; `"beancount.ops.pad"` → `pad::pad`; `"beancount.ops.balance"` → `balance::check`), call the Rust function directly; otherwise call the injected `user_plugin_fn: &dyn Fn(&str, entries, options) -> (entries, errors)` (wired to Python in Task 6.2). Collect errors, re-sort entries via `entry_sortkey` after each plugin.
- [x] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `git commit -m "M4: port loader run_transformations (built-in registry + user-plugin hook)"`

### Task 6.2: `beancount-py` `_load` pyfunction + parser/plugin callback bridges

**Files:**
- Modify: `crates/beancount-py/src/lib.rs`
- Reference: M2's `book` pyfunction pattern (lib.rs:470-507)

- [x] **Step 1: Write a failing pytest** — `_p._load([(string, False)], None, None, None)` returns a `(entries, errors, options_map)` triple equal to what upstream's unpatched `_load` returns for a small ledger. (`crates/beancount-py/tests/test_loader_load.py`)
- [x] **Step 2: Run** → FAIL.
- [x] **Step 3: Add the `_load` pyfunction.** Signature mirrors upstream `loader._load(sources, log_timings, extra_validations, encoding)`. Converts the Python `sources` list to Rust; builds a `parse_fn` closure that calls `parser.parse_file`/`parse_string` up in Python and converts via `core_convert::py_to_directive_list` + `py_to_options_map`; builds a `user_plugin_fn` closure using the Group 2.4 `importlib` bridge; calls `beancount::loader::_load`; converts the result back via `directive_list_to_py` + `options_map_to_py` + `errors_to_py`. Register in the `#[pymodule]` block.
- [x] **Step 4: Run** → PASS. Fixes en route: registered `_load` in the `#[pymodule]` block; `py_to_posting_data` collapses the bare `MISSING` sentinel (pre-booking auto-postings) to `units/cost/price = None`; `MetaValue::Other` now stores Python `repr()` and `meta_to_py` re-`eval`s it (so booking's `__tolerances__` dict round-trips); `display_context_to_py` replays representative Decimals carrying `integer_max` integer digits so the rebuilt context keeps the observed integer width.
- [ ] **Step 5: Commit** `git commit -m "M4: expose _parser._load with parser + user-plugin callback bridges"`

---

## Group 7 — Integration wiring

### Task 7.1: Extend `_parser_bootstrap.py` with `install_rust_loader`

**Files:**
- Modify: `crates/beancount-py/_parser_bootstrap.py`
- Modify: `scripts/install_into_upstream.sh` (if the install line needs `install_rust_loader()` appended)

- [x] **Step 1: Add `install_rust_loader()`** — idempotent, mirrors `install_rust_booking()`:

```python
def install_rust_loader():
    if getattr(_loader, "_rust_loader_installed", False):
        return
    _loader._orig_load = _loader._load
    def _load(sources, log_timings, extra_validations, encoding):
        return _p._load(sources, log_timings, extra_validations, encoding)
    _loader._load = _load
    _loader._rust_loader_installed = True
```

Call both `install_rust_booking()` and `install_rust_loader()` from a combined `install_all()`; update the install-hook line in `install_into_upstream.sh` to call `install_all()`.

- [x] **Step 2: Re-build and install**

Run: `scripts/install_into_upstream.sh`
Expected: `_parser*.so` + `_parser_bootstrap.py` land in the upstream venv; the install hook calls `install_all()`.

Note: `beancount.loader` imports `beancount.parser.booking` mid-body, so the
`parser/__init__.py` hook fires while `loader` is still mid-import (`loader._load`
undefined). The install script therefore also appends `install_rust_loader()` to
`beancount/__init__.py` (runs after `from .api import *`, i.e. after loader is
fully imported → eager patch). `install_rust_loader()` also registers a
`_LoaderPatchFinder` meta-path finder as a fallback for any import ordering.

- [x] **Step 3: Smoke test**

Run: `cd ../beancount && uv run python -c "import beancount.loader as l; print(l._rust_loader_installed)"`
Expected: `True`. ✓ (`_rust_loader_installed=True`, `_orig_load` saved, `_load` patched).

- [ ] **Step 4: Commit** `git add crates/beancount-py/_parser_bootstrap.py scripts/install_into_upstream.sh && git commit -m "M4: ship install_rust_loader seam in _parser_bootstrap"`

### Task 7.2: Differential pytest `test_loader_diff.py`

**Files:**
- Create: `crates/beancount-py/tests/test_loader_diff.py`

- [x] **Step 1: Write the differential test** — load `examples/example.beancount` twice: once via upstream's saved `_loader._orig_load`, once via the Rust `_p._load`; assert `(entries, errors, options_map)` equality (entries by `compare.hash_entries`, errors by message-list equality, options_map by key-subset equality on the loader-relevant keys).

```python
def test_loader_differential_on_example_ledger():
    from beancount import loader
    import beancount.parser._parser as _p
    sources = [(path_to_example, True)]
    rs_entries, rs_errors, rs_opts = _p._load(sources, None, None, None)
    up_entries, up_errors, up_opts = loader._orig_load(sources, None, None, None)
    assert len(rs_entries) == len(up_entries)
    # hash_entries equality, error-message equality, opts key-subset equality
```

- [x] **Step 2: Run** `cd ../beancount && uv run pytest .../test_loader_diff.py -v` → PASS (1 passed; Rust `_load` of `example.beancount` matches `_orig_load` on entry hashes, error messages, and loader option keys).
- [ ] **Step 3: Commit** `git add crates/beancount-py/tests/test_loader_diff.py && git commit -m "M4: differential loader test on example.beancount"`

---

## Group 8 — Verification & M4 DoD

### Task 8.1: Re-run upstream pytest at the M3 baseline

- [x] **Step 1: Rebuild + install** — `scripts/install_into_upstream.sh`.
- [x] **Step 2: Run the full suite** — `cd ../beancount && uv run pytest beancount/ -q`. Expected: **1076 passed, 20 failed, 21 skipped, 2 xfailed** (the M3 baseline). For each *new* failure: root-cause in the Rust loader/ops, fix, rebuild, rerun. Pay special attention to `loader_test.py`, `ops/pad_test.py`, `ops/balance_test.py`, `ops/documents_test.py`, `ops/validation_test.py`.
- [x] **Step 3: Record the count** in PROGRESS.md notes.

### Task 8.2: Run the Rust cargo test suite

- [x] **Step 1: Run** `cargo test -p beancount --lib`. Expected: M3's count (≥260) + M4's new ops/loader tests, all green, no `unimplemented!()` reachable.
- [x] **Step 2: Run** `cargo test --workspace` to confirm `beancount-py` integration tests still pass.

### Task 8.3: Run the differential pytest + bean-check

- [x] **Step 1: Run** `cd ../beancount && uv run pytest ../beancount-rs/crates/beancount-py/tests/test_loader_diff.py -v` → PASS.
- [x] **Step 2: Run** `cd ../beancount && uv run bean-check examples/example.beancount` → exits 0.

### Task 8.4: Delete spike modules

**Files:**
- Delete: `crates/beancount/src/loader_spikes.rs` + its `mod` line in `lib.rs`
- Delete: the `#[cfg(feature = "spikes")]` pyfunctions in `crates/beancount-py/src/lib.rs`
- Delete: `crates/beancount-py/tests/test_loader_seam_spike.py`, `test_loader_parse_spike.py`, `test_realization_slice_spike.py`, `test_user_plugin_spike.py`
- Modify: remove the `spikes` feature from both `Cargo.toml`s

- [x] **Step 1: Delete** the files and `cfg` blocks listed above.
- [x] **Step 2: Verify** `cargo build --workspace && cargo test -p beancount --lib` (no `--features spikes`) is the canonical command and is green.
- [x] **Step 3: Commit** `git commit -m "M4: remove de-risk spike modules"` (parent loop owns commit)

### Task 8.5: Update docs + mark M4 done

**Files:**
- Modify: `CLAUDE.md` (the "Rust project conventions" section — add loader/ops build notes)
- Modify: `docs/superpowers/specs/PROGRESS.md`
- Modify: this plan file (check all `[x]`)

- [x] **Step 1: Update CLAUDE.md** — note that `loader.rs` + `ops/*.rs` are ported and the loader seam is `install_rust_loader()`.
- [x] **Step 2: Update PROGRESS.md** — flip M4 status to `done`, bump `iteration`, append the iteration row, update `current_milestone` to M5.
- [x] **Step 3: Check all plan checkboxes** `[x]`.
- [x] **Step 4: Commit** `git commit -m "M4: docs + PROGRESS update, M4 done"` (parent loop owns commit)

---

## Definition of done

1. **Upstream parity preserved.** `cd /home/luckyuro/workspace/beancount-port/beancount && uv run pytest beancount/ -q` reports **1076 passed, 20 failed, 21 skipped, 2 xfailed** — exactly the M3 baseline, with the Rust loader (`install_rust_loader()`) active. No new failures. (If the 20 deferred-baseline failures shrink for unrelated reasons, that's fine; M4 must not make them larger.)
2. **Loader/ops tests exercise the Rust path.** `loader_test.py` and `ops/{pad,balance,documents,validation,basicops,compress,lifetimes,find_prices}_test.py` all pass with the Rust loader installed — these are the upstream oracles for the ported modules.
3. **Rust-native coverage.** `cargo test -p beancount --lib` is green with M3's count plus M4's new ops + loader unit tests. No `unimplemented!()` reachable from any test.
4. **Differential test.** `crates/beancount-py/tests/test_loader_diff.py` passes — Rust-loaded vs upstream-loaded `(entries, errors, options_map)` are equal on `examples/example.beancount`.
5. **Bean-check parity.** `cd ../beancount && uv run bean-check examples/example.beancount` exits 0 (same as the M3 close).
6. **Spike cleanup.** `crates/beancount/src/loader_spikes.rs` and all spike pyfunctions/tests deleted; `cargo test -p beancount --lib` (no `--features spikes`) is the canonical command and is green.
7. **Docs current.** CLAUDE.md and PROGRESS.md updated; M4 plan checkboxes all `[x]`.

---

## Deferred / open questions

1. **Architecture decision for native-Rust vs Python-boundary pipeline (roadmap question #2):** M4 runs the loader pipeline on **M3 native types internally**, round-tripping at the Python boundary only at the three points where a dependency is still Python: (a) the **parser** — `parser.parse_file`/`parse_string` are called *up* into Python and converted via `core_convert`; (b) **user plugins** — M5 work, invoked via an `importlib` PyO3 callback; (c) **`realization.py` / `interpolate.py`** — M6 work, so `ops/pad.rs` and `ops/balance.rs` reimplement only the *small slices* they need (`postings_by_account`, subtree-balance fold) as private `ops` helpers, and `ops/validation.rs` reuses M2's `parser/interpolate_helpers.rs`. This was chosen over a full pure-Rust pipeline because the latter would require pulling M5 (plugins) and M6 (realization) forward — expanding M4's scope by ~1500 lines — and over a pure-Python-NamedTuple pipeline because that would throw away M3's native types and force every ops pass to round-trip per directive. The seam is the same monkey-patch pattern M2 proved (`beancount.loader._load`).
2. **Encryption + pickle cache stay in Python (roadmap question #4).** Upstream's `load_file` wraps `_load` with `is_encrypted_file` handling and `pickle_cache_function`/`delete_cache_function`. M4 patches *only* `_load` — the encryption and pickle-cache wrappers sit **above** the seam and continue running unmodified in Python. Porting `encryption.py` and a Rust-native cache format is **deferred to M8** (release) — the roadmap's "Open questions / risks" already flags pickle-cache compat as a late-stage concern, and M3 deferred its pickle work for the same reason. The Group 2.1 spike confirms the wrappers stay untouched.
3. **`ops/summarize.py` is NOT ported in M4.** It is 763 lines, not in the default loader pipeline (`PLUGINS_PRE`/`PLUGINS_POST` don't include it), and `find_prices.py` only uses one slice of it (`balance_by_account`) which Task 3.4 reimplements inline. Full `summarize.py` port is **deferred to M6** alongside `realization.py` (they share the account-tree-folding machinery).
4. **`validate_data_types` (HARDCORE_VALIDATIONS) ported as a stub.** It is not in the default `VALIDATIONS` list (`VALIDATIONS = BASIC_VALIDATIONS`), so no upstream test in the default path exercises it. Task 4.5 ports it as `fn validate_data_types(..) -> Vec<ValidationError> { vec![] }` with a TODO; full port deferred until a milestone enables `HARDCORE_VALIDATIONS`.
5. **`parser/options.rs` is a loader-relevant subset, not the full options surface.** Upstream `options.py` is 849 lines with ~80 option keys. M4 ports only the keys the loader and the eight ops modules actually read (~13 keys). The full `options.py` port — option-directive *parsing*, validation of option values, `get_account_types`, etc. — is **deferred to M6/M7** when the pure-Rust parser owns option-directive handling end to end.
6. **`load_doc` decorator equivalent.** Upstream `load_doc` is a test-helper decorator (parses a docstring). It is Python test infrastructure, not loader logic — M4 does **not** port it; the Rust-native `loader::load_string` covers the underlying capability and the Python `load_doc` keeps working unchanged (it calls `load_string`, which funnels through the patched `_load`).
7. **`combine_plugins` / `RENAMED_MODULES`.** `combine_plugins` builds plugins-of-plugins; `RENAMED_MODULES` is an empty dict in v3.2.2. M4 ports `RENAMED_MODULES` as an empty static and skips `combine_plugins` (no upstream default-pipeline code path uses it) — note it as a thin follow-up if M5 needs it.
8. **`compute_input_hash` `struct.pack("dd", ...)` quirk.** Upstream packs `st_mtime_ns` (a Python `int`) into a `d` format char (C `double`) — a lossy int→float coercion. Task 5.3 must replicate the *exact same lossy coercion* (`st_mtime_ns as f64`) so the hash matches byte-for-byte; if the differential test (Task 7.2) shows `input_hash` divergence, this is the first suspect.
9. **`log_timings` is accepted but ignored.** Upstream threads a `log_timings` callback through every stage via `misc_utils.log_time`. M4's `_load` accepts the parameter (for signature compatibility at the seam) but does **not** emit timings — porting `misc_utils.log_time` is deferred to M7 (when the CLI scripts want `--timings` output).
10. **Re-sort stability.** Upstream re-sorts entries with `data.entry_sortkey` after booking and after *every* plugin. M3's `core::data::entry_sortkey` must produce a *stable* sort matching Python's `list.sort()` (stable). If the differential test shows entry-order divergence, confirm `sort_by_key` (stable in Rust's std) is used, not `sort_unstable_by_key`.
