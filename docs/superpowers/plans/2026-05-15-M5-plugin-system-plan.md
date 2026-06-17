# M5 — Plugin system Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port the user-pluggable plugins under `beancount/plugins/*.py` into `crates/beancount/src/plugins/*.rs` and route them via the existing `loader::run_transformations` built-in registry (extended in M5). After M5 every leaf plugin in upstream's `beancount/plugins/` runs as pure Rust over `core::data::Directive` when invoked through the Rust loader (`_load` → built-in registry dispatch), with the M4 user-plugin Python-bridge kept only as a fallback for genuinely external (non-upstream) user-authored plugins. Upstream `pytest beancount/` must hold at the **M4 baseline (1076 passed / 20 failed / 21 skipped / 2 xfailed)** — and specifically, the 72 NEW Cat-A "`'tuple' object cannot be converted to 'PyList'`" plugin-bridge failures inventoried in iter 39 must vanish because the affected `beancount.plugins.*` names now hit the built-in Rust registry instead of the broken tuple→list bridge.

**Architecture:** M5 is a **breadth port**, not a depth port. Sixteen upstream Python modules map to sixteen Rust modules, one-for-one, all behind a single trait-less function signature `(entries, options_map, config) -> (entries, errors)` mirroring upstream's `__plugins__` protocol. The orchestration seam already exists from M4: `loader::run_transformations` (`crates/beancount/src/loader.rs:310`) dispatches `beancount.ops.{documents,pad,balance}` to native Rust today; M5 extends the same `match plugin_name { ... }` block to add a `beancount.plugins.*` branch for every leaf plugin. The two meta-plugins (`auto`, `pedantic`) resolve to fixed ordered lists of leaf plugin names — they are expanded inline by `run_transformations` (per upstream `loader.combine_plugins`) rather than getting their own dispatch arm. Plugin-specific error types (`CheckCommodityError`, `UnusedAccountError`, …) live in their respective module as plain Rust structs; the loader funnels them into `LoadError` with `error_kind` set to the upstream-class-FQN string (`"beancount.plugins.check_commodity.CheckCommodityError"`, …), preserving the M4 error-kind preservation pattern. Two plugins need a tiny `realization`-shaped slice (`leafonly` needs an account tree; `check_average_cost` needs `Inventory::average().get_only_position()` which already exists from M3): M5 reuses the existing private `ops::realize_slice` helper from M4 for `leafonly` and is otherwise self-contained — no new M6 (full `core::realization`) work is pulled forward. The PyO3 boundary changes minimally: zero new `#[pyfunction]` entry points, two surgical fixes to the existing user-plugin bridge in `beancount-py/src/lib.rs` (convert plugin config args to `PyList` not `PyTuple`; preserve plugin-error class FQN) so genuinely external Python plugins still work, and ten existing built-in-registry routes in `loader.rs` get extended to cover every name in `beancount.plugins.*`.

**Tech Stack:** Rust (stable, workspace-pinned), `rust_decimal` 1.x (already a dep — `check_average_cost` tolerance arithmetic), `chrono::NaiveDate` (`check_closing` +1day arithmetic), `regex` 1.x (already a dep — `check_commodity` config patterns, `onecommodity` account-filter), `pyo3` 0.22 (existing bridge only). No new workspace dependencies. Test oracle, three layers as in M1–M4: (1) upstream `pytest beancount/` at the M4 baseline with the Rust loader + Rust built-in plugin registry active — every `beancount/plugins/*_test.py` runs unmodified and passes through the Rust path because it imports the upstream Python module which is also still importable (the registry catches the name before the Python module is even loaded). (2) A new differential pytest `crates/beancount-py/tests/test_plugins_diff.py` that loads each of the 16 plugin names with a small fixture ledger via both the Rust path and a synthetic "force-python-bridge" path (achieved by temporarily renaming the registry entry) and asserts `(entries, errors)` tuple equality via `compare.hash_entries(exclude_meta=True)` plus error-message-list equality. (3) New Rust `#[test]` coverage in each `plugins/*.rs` file (≥3 tests per plugin, ported from the corresponding `*_test.py` smoke cases).

**Upstream pinned at:** v3.2.2 (`../beancount/beancount/VERSION`).

---

## File structure to be created in M5

```
beancount-rs/
├── crates/
│   ├── beancount/
│   │   └── src/
│   │       ├── lib.rs                          # MODIFY: add `pub mod plugins;` (currently absent)
│   │       ├── loader.rs                       # MODIFY: extend `run_transformations` `match plugin_name`
│   │       │                                   #   block with 14 new arms (the leaf plugins) + 2 meta-plugin
│   │       │                                   #   expansions; preserve plugin error_kind FQNs
│   │       └── plugins/
│   │           ├── mod.rs                      # NEW — declares the 16 plugin modules + a `PluginError`
│   │           │                                #   struct (source/message/entry, generic over the
│   │           │                                #   directive variant the upstream namedtuple carried)
│   │           ├── auto.rs                     # NEW — meta: combine_plugins(auto_accounts, implicit_prices)
│   │           │                                #   Exports `expand() -> &'static [&'static str]`
│   │           ├── auto_accounts.rs            # NEW — port of auto_accounts.py (auto_insert_open)
│   │           ├── check_average_cost.rs       # NEW — port of check_average_cost.py (validate_average_cost)
│   │           ├── check_closing.rs            # NEW — port of check_closing.py (check_closing)
│   │           ├── check_commodity.rs          # NEW — port of check_commodity.py (validate_commodity_directives
│   │           │                                #   + get_commodity_map_ex helper); supports config-string regex map
│   │           ├── check_drained.rs            # NEW — port of check_drained.py (check_drained)
│   │           ├── close_tree.rs               # NEW — port of close_tree.py (close_tree)
│   │           ├── coherent_cost.rs            # NEW — port of coherent_cost.py (validate_coherent_cost)
│   │           ├── commodity_attr.rs           # NEW — port of commodity_attr.py (validate_commodity_attr)
│   │           ├── currency_accounts.rs        # NEW — port of currency_accounts.py
│   │           │                                #   (insert_currency_trading_postings + helpers)
│   │           ├── implicit_prices.rs          # NEW — port of implicit_prices.py (add_implicit_prices)
│   │           ├── leafonly.rs                 # NEW — port of leafonly.py (validate_leaf_only)
│   │           │                                #   uses ops::realize_slice helper from M4
│   │           ├── noduplicates.rs             # NEW — port of noduplicates.py (validate_no_duplicates)
│   │           │                                #   uses core::compare::hash_entries (M3)
│   │           ├── nounused.rs                 # NEW — port of nounused.py (validate_unused_accounts)
│   │           ├── onecommodity.rs             # NEW — port of onecommodity.py (validate_one_commodity)
│   │           ├── pedantic.rs                 # NEW — meta: combine_plugins(8 pedantic plugins)
│   │           │                                #   Exports `expand() -> &'static [&'static str]`
│   │           ├── sellgains.rs                # NEW — port of sellgains.py (validate_sell_gains)
│   │           │                                #   uses parser::interpolate_helpers::infer_tolerances (M2)
│   │           └── unique_prices.rs            # NEW — port of unique_prices.py (validate_unique_prices)
│   ├── beancount-py/
│   │   ├── src/lib.rs                          # MODIFY: surgical fixes to user-plugin bridge —
│   │   │                                       #   (1) pass plugin config to Python plugins as PyList,
│   │   │                                       #       not PyTuple (fixes iter-39 Cat-A 38 failures
│   │   │                                       #       that hit *external* python plugins not in registry)
│   │   │                                       #   (2) preserve plugin error class FQN when wrapping
│   │   │                                       #       through LoadError (fixes iter-39 Cat-B 12 failures)
│   │   └── tests/
│   │       └── test_plugins_diff.py            # NEW — per-plugin differential: each of 16 plugin names
│   │                                           #   loaded with a fixture ledger; assert Rust-path equals
│   │                                           #   pure-upstream-path on (entries-hash, errors-strings)
│   └── beancount-bin/                          # unchanged
└── docs/superpowers/specs/PROGRESS.md          # MODIFY: bump iteration to 41, append iter-41 row,
                                                # flip M5 to planned with this plan path
```

Each Rust file has one clear responsibility:

- `plugins/mod.rs` — declares all 16 sub-modules and defines `PluginError { source: Meta, message: String, entry: Option<Directive>, kind: &'static str }`. `kind` is the upstream-class FQN string (e.g. `"beancount.plugins.nounused.UnusedAccountError"`) so `run_transformations` can pass it through to `LoadError.error_kind` for upstream `error.__class__.__name__` parity.
- `plugins/auto.rs` / `pedantic.rs` — neither contains directive-transformation logic; each exports a single `pub fn expand() -> &'static [&'static str]` returning the ordered list of leaf-plugin names (per upstream `__plugins__ = loader.combine_plugins(...)`). `run_transformations` inlines the expansion at dispatch.
- `plugins/auto_accounts.rs` — `pub fn auto_insert_open(entries: Vec<Directive>, _options: &OptionsMap) -> (Vec<Directive>, Vec<PluginError>)`. Uses `core::getters::get_accounts_use_map` (M3), constructs `Directive::Open` with `new_metadata("<auto_accounts>", index)`, sorts via `entry_sortkey`.
- `plugins/check_commodity.rs` — `pub fn validate_commodity_directives(entries, options_map, config: Option<&str>) -> (Vec<Directive>, Vec<PluginError>)` + private `get_commodity_map_ex`. Config is a Python-dict-shaped regex map; the Rust port `eval`s the config by re-using PyO3 (acceptable: the loader bridge is still PyO3-resident in M5) — for the typical "config is None" case (default-pipeline auto invocations) the function never touches Python.
- `plugins/implicit_prices.rs` — `pub fn add_implicit_prices(entries, _options) -> (Vec<Directive>, Vec<PluginError>)`. Uses M3 `Inventory::add_position` and `MatchResult`. Inserts `Directive::Price` with `__implicit_prices__` meta.
- `plugins/nounused.rs` / `noduplicates.rs` / `coherent_cost.rs` / `unique_prices.rs` / `onecommodity.rs` — pure validators returning `(entries, errors)` unchanged on entries.
- `plugins/check_closing.rs` / `check_drained.rs` / `close_tree.rs` — directive-stream transformers inserting `Balance` or `Close` directives.
- `plugins/currency_accounts.rs` — single-arg-config plugin (base account name) inserting balancing postings and `Open` directives for currency trading accounts.
- `plugins/check_average_cost.rs` — uses `Inventory::average().get_only_position()` (M3 already has both); ZERO-comparison and tolerance arithmetic in `rust_decimal::Decimal`. Config is an optional float string.
- `plugins/sellgains.rs` — uses `parser::interpolate_helpers::infer_tolerances` (M2) and `convert::get_weight` (M3); compares per-currency totals across two `Inventory`s.
- `plugins/leafonly.rs` — needs a "which accounts have child accounts AND have postings other than Open/Balance" query. M4's `ops::realize_slice::postings_by_account` produces exactly this (grouped postings keyed by account; a parent-child predicate can be derived from the keys via `account::parent` from M3). No `core::realization` port.
- `plugins/commodity_attr.rs` — config is a Python-dict string (attr → list of valid values OR None); like `check_commodity`, evaluated via PyO3 only when config is present.
- `loader.rs:run_transformations` — extends the existing `match plugin_name` block with 14 new arms (one per leaf plugin in `beancount.plugins.*`). Meta-plugin names `"beancount.plugins.auto"` and `"beancount.plugins.pedantic"` are pre-expanded at the top of the dispatch loop: when encountered, their `expand()` lists are spliced into the plugin iterator and the loop continues. Errors are funneled to `LoadError` with `error_kind` set to the per-plugin FQN.
- `beancount-py/src/lib.rs` — the existing user-plugin callback bridge gets two surgical fixes (Cat-A tuple→list, Cat-B error-class-FQN preservation). No new `#[pyfunction]`.
- `tests/test_plugins_diff.py` — for each of the 16 plugin names: load a small in-memory ledger with the plugin active via two paths and assert equality. "Force-python-bridge" path is achieved by an unset-then-reset of the registry entry (a one-liner monkey-patch on `loader._rust_plugin_registry` if exposed, OR by toggling `_p._set_plugin_registry_disabled([name])` if a debug toggle is wired in Group 2 spike 2.2).

---

## Task groups overview

The plan is split into **8 ordered groups**. Group 1 is bootstrap (sixteen empty `plugins/*.rs` files wired through `plugins/mod.rs`, `lib.rs` extended, registry-disable debug toggle pinned). Group 2 front-loads the **three highest-risk M5 unknowns** as spikes — they must pass before any production code is written. Groups 3–6 grow the ports bottom-up: argument-less validators (Group 3, lowest risk — `nounused`/`noduplicates`/`coherent_cost`/`unique_prices`/`leafonly`/`onecommodity`), then directive-stream transformers (Group 4 — `auto_accounts`/`implicit_prices`/`check_closing`/`check_drained`/`close_tree`), then config-taking plugins (Group 5 — `check_commodity`/`commodity_attr`/`currency_accounts`/`check_average_cost`/`sellgains`), then the two meta-plugins + registry wiring (Group 6 — `auto.rs`/`pedantic.rs` + `run_transformations` dispatch table extension + PyO3 bridge surgical fixes). Group 7 writes the differential pytest. Group 8 re-runs upstream pytest at the M4 baseline, drives any new failures to 0, deletes spike code, updates docs, marks M5 done.

1. **Bootstrap** — sixteen empty `plugins/*.rs` files, `plugins/mod.rs` wired with the `PluginError` shape, `lib.rs` declares `pub mod plugins;`, `cargo build` clean, all M4 baseline tests (cargo 377 lib + 11 integration + upstream 1076/20) preserved.
2. **De-risk spikes** — three proofs-of-concept:
   - 2.1 Registry routing: a tiny Rust `validate_unused_accounts` stub registered in `run_transformations` is observably called (not the Python bridge) when `plugin "beancount.plugins.nounused"` appears in a fixture ledger; verified by a side-effect counter.
   - 2.2 Differential test scaffolding: a per-plugin `_p._set_plugin_registry_disabled(name)` debug toggle (gated `#[cfg(feature = "spikes")]`) flips the dispatch arm into the user-plugin Python bridge so the same plugin name can be exercised through both paths in one process. The toggle is the substrate for `test_plugins_diff.py`.
   - 2.3 Error-kind FQN: a stub plugin error is funneled through `LoadError` into the Python boundary and `errors[0].__class__.__name__` shows the right upstream class name (matching the M4 pattern for `BalanceError`/`PadError`).
3. **Argument-less validators** — port the six plugins that take only `(entries, options_map)`: `nounused.rs`, `noduplicates.rs`, `coherent_cost.rs`, `unique_prices.rs`, `onecommodity.rs` (config-optional regex, defaults to None match-all), `leafonly.rs` (uses `ops::realize_slice`). Each gets ≥3 Rust `#[test]`s ported from the corresponding `*_test.py`.
4. **Directive-stream transformers** — port the five plugins that emit new directives: `auto_accounts.rs`, `implicit_prices.rs`, `check_closing.rs`, `check_drained.rs`, `close_tree.rs`. ≥3 Rust tests each.
5. **Config-taking plugins** — port the five plugins that need PyO3 for config evaluation (or non-trivial config parsing): `check_commodity.rs`, `commodity_attr.rs`, `currency_accounts.rs`, `check_average_cost.rs`, `sellgains.rs`. ≥3 Rust tests each.
6. **Meta-plugins + registry wiring** — `auto.rs` and `pedantic.rs` `expand()` lists; extend `run_transformations` `match` arm with 14 new branches + 2 meta-plugin expansions; PyO3 bridge surgical fixes (Cat-A tuple→list, Cat-B error-class-FQN). All cargo tests still green.
7. **Differential pytest** — write `crates/beancount-py/tests/test_plugins_diff.py` with 16 per-plugin test functions; each loads a fixture ledger via the Rust path (registry-active) and via the python-bridge path (registry-disabled via spike 2.2 toggle) and asserts equality.
8. **Verification & M5 DoD** — `scripts/install_into_upstream.sh`; re-run upstream `pytest beancount/`; expect M4 baseline (1076/20) restored AND the iter-39 Cat-A 38 failures gone (so a NET improvement is acceptable: the iter-39 91-fail run drops to ≤20 once `beancount.plugins.*` routes hit the registry). `bean-check examples/example.beancount` exits 0. Run `test_plugins_diff.py` — all 16 PASS. Delete spike toggles + `#[cfg(feature = "spikes")]` blocks created in Group 2. Update `CLAUDE.md` with M5 build/test recipe. Mark M5 → done in `PROGRESS.md`.

---

## Group 1: Bootstrap

### Task 1.1: Create empty `plugins/mod.rs` + 16 module placeholders

**Files:**
- Create: `crates/beancount/src/plugins/mod.rs`
- Create: `crates/beancount/src/plugins/auto.rs`
- Create: `crates/beancount/src/plugins/auto_accounts.rs`
- Create: `crates/beancount/src/plugins/check_average_cost.rs`
- Create: `crates/beancount/src/plugins/check_closing.rs`
- Create: `crates/beancount/src/plugins/check_commodity.rs`
- Create: `crates/beancount/src/plugins/check_drained.rs`
- Create: `crates/beancount/src/plugins/close_tree.rs`
- Create: `crates/beancount/src/plugins/coherent_cost.rs`
- Create: `crates/beancount/src/plugins/commodity_attr.rs`
- Create: `crates/beancount/src/plugins/currency_accounts.rs`
- Create: `crates/beancount/src/plugins/implicit_prices.rs`
- Create: `crates/beancount/src/plugins/leafonly.rs`
- Create: `crates/beancount/src/plugins/noduplicates.rs`
- Create: `crates/beancount/src/plugins/nounused.rs`
- Create: `crates/beancount/src/plugins/onecommodity.rs`
- Create: `crates/beancount/src/plugins/pedantic.rs`
- Create: `crates/beancount/src/plugins/sellgains.rs`
- Create: `crates/beancount/src/plugins/unique_prices.rs`
- Modify: `crates/beancount/src/lib.rs` — add `pub mod plugins;` next to the existing `pub mod ops;`

Line-budget hint: `mod.rs` ≈ 60 lines (PluginError struct + 16 `pub mod` declarations + 16 re-exports). Each placeholder `*.rs` ≈ 5 lines (one-line module doc + an empty test mod). Total ≈ 140 lines created.

- [x] **Step 1: Write the `plugins/mod.rs` shape**

```rust
//! Port of `beancount/plugins/*.py` — the user-pluggable plugin set.
//!
//! Each leaf plugin exposes one or more functions matching upstream's
//! `__plugins__` protocol: `fn(entries, options_map, config) -> (entries, errors)`.
//! Meta-plugins (`auto`, `pedantic`) export a `pub fn expand() -> &'static [&'static str]`
//! returning the ordered list of leaf plugin names that compose them.

use crate::core::data::{Directive, Meta};

pub mod auto;
pub mod auto_accounts;
pub mod check_average_cost;
pub mod check_closing;
pub mod check_commodity;
pub mod check_drained;
pub mod close_tree;
pub mod coherent_cost;
pub mod commodity_attr;
pub mod currency_accounts;
pub mod implicit_prices;
pub mod leafonly;
pub mod noduplicates;
pub mod nounused;
pub mod onecommodity;
pub mod pedantic;
pub mod sellgains;
pub mod unique_prices;

/// Common error shape for all plugin modules.
///
/// `kind` is the upstream-Python FQN of the error class (e.g.
/// `"beancount.plugins.nounused.UnusedAccountError"`); `run_transformations`
/// passes it through to `LoadError.error_kind` for upstream-name parity.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginError {
    pub source: Meta,
    pub message: String,
    pub entry: Option<Directive>,
    pub kind: &'static str,
}
```

- [x] **Step 2: Write each placeholder file (template)**

For each of the 16 leaf/meta module files, write the same 4-line shape, e.g. `auto_accounts.rs`:

```rust
//! Port of `beancount/plugins/auto_accounts.py`.

#[cfg(test)]
mod tests {}
```

(One-line module doc + empty `tests` module. The empty test mod is intentional — Groups 3–5 fill it.)

- [x] **Step 3: Wire `plugins` into `lib.rs`**

In `crates/beancount/src/lib.rs`, find the line `pub mod ops;` and add `pub mod plugins;` immediately after it.

- [x] **Step 4: Build clean**

Run: `cargo build -p beancount`
Expected: success, 0 errors, 0 new warnings (allow the 2 pre-existing `lexout` warnings inherited from M1).

- [x] **Step 5: Run all existing tests — no regressions**

Run: `cargo test -p beancount --lib`
Expected: 377 unit tests pass (the M4 baseline). Run: `cargo test --workspace`. Expected: 377 lib + 11 integration = green.

- [ ] **Step 6: Commit**

```bash
git add crates/beancount/src/plugins/ crates/beancount/src/lib.rs
git commit -m "M5 Group 1: scaffold plugins/ tree (16 empty modules + PluginError shape)"
```

---

## Group 2: De-risk spikes

Three spikes, each gated behind the existing `spikes` cargo feature. All must pass before Group 3 starts.

### Task 2.1: Spike — registry routing (Rust stub wins over Python bridge)

**Files:**
- Modify: `crates/beancount/src/plugins/nounused.rs` (add a `#[cfg(feature = "spikes")]` stub `validate_unused_accounts_stub` returning empty errors + bumping an atomic counter)
- Modify: `crates/beancount/src/loader.rs` (add a `#[cfg(feature = "spikes")]` arm for `"beancount.plugins.nounused"` routing to the stub)
- Create: `crates/beancount/tests/spike_plugin_registry.rs` (spike integration test)

Line-budget hint: ≈ 80 lines total (50 in spike test, 20 in stub, 10 in dispatch arm).

- [x] **Step 1: Add the spike stub in `nounused.rs`**

```rust
#[cfg(feature = "spikes")]
pub mod _spike {
    use std::sync::atomic::{AtomicUsize, Ordering};
    pub static CALLS: AtomicUsize = AtomicUsize::new(0);

    pub fn validate_unused_accounts_stub(
        entries: Vec<crate::core::data::Directive>,
        _options: &crate::parser::options::OptionsMap,
    ) -> (Vec<crate::core::data::Directive>, Vec<super::PluginError>) {
        CALLS.fetch_add(1, Ordering::SeqCst);
        (entries, vec![])
    }
}
```

- [x] **Step 2: Add the spike dispatch arm in `loader.rs::run_transformations`**

Locate the existing `_ =>` user-plugin arm in `run_transformations`'s `match plugin_name` block. ABOVE it, insert (gated by `#[cfg(feature = "spikes")]`):

```rust
#[cfg(feature = "spikes")]
"beancount.plugins.nounused" => {
    let (e, plugin_errors) =
        crate::plugins::nounused::_spike::validate_unused_accounts_stub(entries, options_map);
    entries = e;
    for pe in plugin_errors {
        errors.push(LoadError {
            source: pe.source,
            message: pe.message,
            entry: pe.entry,
            error_kind: Some(pe.kind.to_string()),
        });
    }
}
```

- [x] **Step 3: Write spike test `tests/spike_plugin_registry.rs`**

```rust
#![cfg(feature = "spikes")]
//! Spike 2.1 — verify the built-in registry intercepts `beancount.plugins.nounused`
//! and the user-plugin Python bridge is never consulted.

use beancount::core::data::Directive;
use beancount::loader::{run_transformations, LoadError, UserPluginFn};
use beancount::parser::options::OptionsMap;
use beancount::plugins::nounused::_spike::CALLS;
use std::sync::atomic::Ordering;

#[test]
fn rust_registry_wins_over_python_bridge_for_nounused() {
    let entries: Vec<Directive> = vec![];
    let mut options_map = OptionsMap::default();
    options_map.plugin.push(("beancount.plugins.nounused".to_string(), None));

    let bridge_calls = std::cell::Cell::new(0usize);
    let user_plugin_fn: Box<UserPluginFn<'_>> = Box::new(
        |_name, _config, ents, _opts| {
            bridge_calls.set(bridge_calls.get() + 1);
            (ents, vec![])
        },
    );

    let calls_before = CALLS.load(Ordering::SeqCst);
    let (_out, _errs) = run_transformations(entries, vec![], &options_map, &*user_plugin_fn);
    let calls_after = CALLS.load(Ordering::SeqCst);

    assert_eq!(calls_after - calls_before, 1, "Rust stub must be called exactly once");
    assert_eq!(bridge_calls.get(), 0, "Python bridge must NOT be invoked");
}
```

- [x] **Step 4: Run spike**

Run: `cargo test -p beancount --features spikes --test spike_plugin_registry`
Expected: 1 test pass — proves the registry intercepts before the bridge.

- [ ] **Step 5: Commit spike 2.1**

```bash
git add crates/beancount/src/plugins/nounused.rs crates/beancount/src/loader.rs crates/beancount/tests/spike_plugin_registry.rs
git commit -m "M5 spike 2.1: registry routing wins over python bridge for plugins.nounused"
```

### Task 2.2: Spike — per-plugin disable toggle (substrate for differential pytest)

**Files:**
- Modify: `crates/beancount-py/src/lib.rs` (add `#[pyfunction] _set_plugin_registry_disabled(name: &str, disabled: bool)` gated by `spikes` cargo feature on the beancount-py crate)
- Modify: `crates/beancount/src/loader.rs` (add a runtime `OnceLock<RwLock<HashSet<String>>> DISABLED_REGISTRY` checked at the top of each registry arm, gated by `spikes`)
- Create: `crates/beancount-py/tests/spike_plugin_disable.py` (pytest hitting `_p._set_plugin_registry_disabled("beancount.plugins.nounused", True)` then checking that the python bridge is consulted)

Line-budget hint: ≈ 100 lines.

- [x] **Step 1: Wire the disable set in `loader.rs`**

```rust
#[cfg(feature = "spikes")]
pub mod _spike_disable {
    use std::collections::HashSet;
    use std::sync::{OnceLock, RwLock};
    static SET: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    fn cell() -> &'static RwLock<HashSet<String>> {
        SET.get_or_init(|| RwLock::new(HashSet::new()))
    }
    pub fn set(name: &str, disabled: bool) {
        let mut g = cell().write().unwrap();
        if disabled { g.insert(name.to_string()); } else { g.remove(name); }
    }
    pub fn is_disabled(name: &str) -> bool {
        cell().read().unwrap().contains(name)
    }
}
```

- [x] **Step 2: Guard each registry arm with the disable check**

Wrap each Rust arm in `run_transformations` with `if !cfg!(feature = "spikes") || !_spike_disable::is_disabled(plugin_name) { /* Rust impl */ } else { /* fall through to python bridge */ }`. (For the spike phase only the `beancount.plugins.nounused` arm needs this; Group 6 generalizes.)

- [x] **Step 3: Expose the toggle from `beancount-py`**

```rust
#[cfg(feature = "spikes")]
#[pyfunction]
fn _set_plugin_registry_disabled(name: &str, disabled: bool) {
    beancount::loader::_spike_disable::set(name, disabled);
}
```

Register in the `#[pymodule]` block:

```rust
#[cfg(feature = "spikes")]
m.add_function(wrap_pyfunction!(_set_plugin_registry_disabled, m)?)?;
```

- [x] **Step 4: Write the pytest spike**

```python
# crates/beancount-py/tests/spike_plugin_disable.py
import beancount_py as _p
from beancount import loader

SRC = """
2024-01-01 open Assets:Cash
"""

def test_disable_routes_to_python_bridge():
    _p._set_plugin_registry_disabled("beancount.plugins.nounused", False)
    # Rust path (registry active).
    entries_r, errors_r, _ = _p._load([(SRC, False)], None, None, None)

    _p._set_plugin_registry_disabled("beancount.plugins.nounused", True)
    # Python bridge path (registry disabled for nounused).
    entries_p, errors_p, _ = _p._load([(SRC, False)], None, None, None)
    _p._set_plugin_registry_disabled("beancount.plugins.nounused", False)

    assert len(entries_r) == len(entries_p), "directive count must match across paths"
```

- [x] **Step 5: Build + run spike pytest**

Run:
```bash
cd crates/beancount-py && PYO3_PYTHON=$(pwd)/../../upstream-venv/bin/python \
  maturin develop --release --features spikes
cd /home/luckyuro/workspace/beancount-port/beancount-rs && \
  ../beancount/.venv/bin/pytest crates/beancount-py/tests/spike_plugin_disable.py -v
```
Expected: 1 PASS — both paths return matching entry counts.

- [ ] **Step 6: Commit spike 2.2**

```bash
git add crates/beancount-py/src/lib.rs crates/beancount/src/loader.rs crates/beancount-py/tests/spike_plugin_disable.py
git commit -m "M5 spike 2.2: per-plugin registry disable toggle (substrate for differential pytest)"
```

### Task 2.3: Spike — error-kind FQN propagation

**Files:**
- Modify: `crates/beancount/src/plugins/nounused.rs` (the spike stub from 2.1 now also returns one synthetic `PluginError` with `kind = "beancount.plugins.nounused.UnusedAccountError"`)
- Create: `crates/beancount-py/tests/spike_plugin_error_kind.py`

Line-budget hint: ≈ 50 lines.

- [x] **Step 1: Make the 2.1 stub emit one synthetic error**

In `plugins/nounused.rs::_spike::validate_unused_accounts_stub`, change the empty errors vec to:

```rust
let err = super::PluginError {
    source: crate::core::data::new_metadata("<spike>", 0, vec![]),
    message: "synthetic unused-account error".to_string(),
    entry: None,
    kind: "beancount.plugins.nounused.UnusedAccountError",
};
(entries, vec![err])
```

- [x] **Step 2: Write the pytest**

```python
import beancount_py as _p

SRC = "2024-01-01 open Assets:Cash\n"

def test_plugin_error_class_fqn_propagated():
    _, errors, _ = _p._load([(SRC, False)], None, None, None)
    matching = [e for e in errors if "synthetic unused-account error" in e.message]
    assert len(matching) == 1
    assert type(matching[0]).__name__ == "UnusedAccountError", \
        f"got {type(matching[0]).__name__}"
```

- [x] **Step 3: Build + run**

```bash
cd crates/beancount-py && maturin develop --release --features spikes
../beancount/.venv/bin/pytest crates/beancount-py/tests/spike_plugin_error_kind.py -v
```
Expected: 1 PASS — confirms the error-class FQN survives the loader → PyO3 round-trip.

- [ ] **Step 4: Commit spike 2.3**

```bash
git add crates/beancount/src/plugins/nounused.rs crates/beancount-py/tests/spike_plugin_error_kind.py
git commit -m "M5 spike 2.3: plugin error-class FQN propagates through LoadError into Python"
```

---

## Group 3: Argument-less validators

Port the six plugins that take only `(entries, options_map)` — no config string. These are the lowest-risk ports.

### Task 3.1: `plugins/nounused.rs` (replaces the spike stub)

**Files:**
- Modify: `crates/beancount/src/plugins/nounused.rs` (replace spike stub with production impl)

Line-budget hint: ≈ 60 lines (impl + 3 tests).

- [x] **Step 1: Port `validate_unused_accounts`**

```rust
use crate::core::data::{Directive, Meta};
use crate::core::getters::get_entry_accounts;
use crate::parser::options::OptionsMap;
use std::collections::{HashMap, HashSet};

pub fn validate_unused_accounts(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut open_map: HashMap<String, (Meta, Directive)> = HashMap::new();
    let mut referenced: HashSet<String> = HashSet::new();
    for entry in &entries {
        if let Directive::Open(o) = entry {
            open_map.insert(o.account.clone(), (o.meta.clone(), entry.clone()));
        } else {
            for acct in get_entry_accounts(entry) {
                referenced.insert(acct);
            }
        }
    }
    let mut errors = Vec::new();
    let mut keys: Vec<&String> = open_map.keys().collect();
    keys.sort();
    for account in keys {
        if !referenced.contains(account) {
            let (meta, open_entry) = open_map.get(account).unwrap();
            errors.push(super::PluginError {
                source: meta.clone(),
                message: format!("Unused account '{}'", account),
                entry: Some(open_entry.clone()),
                kind: "beancount.plugins.nounused.UnusedAccountError",
            });
        }
    }
    (entries, errors)
}
```

- [x] **Step 2: Tests (port `nounused_test.py`)**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{new_metadata, Directive, Open, Transaction, Posting, Number, PostingCost};
    use crate::core::amount::Amount;
    use crate::parser::options::OptionsMap;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal { s.parse().unwrap() }

    #[test]
    fn flags_open_with_no_usage() {
        let meta = new_metadata("<t>", 1, vec![]);
        let date = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let entries = vec![Directive::Open(Open {
            meta: meta.clone(), date, account: "Assets:Cash".into(),
            currencies: vec![], booking: None,
        })];
        let (_, errs) = validate_unused_accounts(entries, &OptionsMap::default());
        assert_eq!(errs.len(), 1);
        assert!(errs[0].message.contains("Assets:Cash"));
    }

    #[test]
    fn referenced_account_passes() {
        let meta = new_metadata("<t>", 1, vec![]);
        let date = NaiveDate::from_ymd_opt(2024, 1, 1).unwrap();
        let open = Directive::Open(Open {
            meta: meta.clone(), date, account: "Assets:Cash".into(),
            currencies: vec![], booking: None,
        });
        let txn = Directive::Transaction(Transaction {
            meta, date, flag: '*', payee: None, narration: "".into(), tags: vec![], links: vec![],
            postings: vec![Posting {
                meta: None, account: "Assets:Cash".into(),
                units: Some(Amount { number: Number::Real(d("1")), currency: "USD".into() }),
                cost: None, price: None, flag: None,
            }],
        });
        let (_, errs) = validate_unused_accounts(vec![open, txn], &OptionsMap::default());
        assert!(errs.is_empty());
    }

    #[test]
    fn empty_input_returns_no_errors() {
        let (_, errs) = validate_unused_accounts(vec![], &OptionsMap::default());
        assert!(errs.is_empty());
    }
}
```

- [x] **Step 3: Run tests**

Run: `cargo test -p beancount --lib plugins::nounused`
Expected: 3 PASS.

- [x] **Step 4: Commit**

```bash
git add crates/beancount/src/plugins/nounused.rs
git commit -m "M5: port plugins/nounused.py — validate_unused_accounts + 3 tests"
```

### Task 3.2: `plugins/noduplicates.rs`

**Files:**
- Modify: `crates/beancount/src/plugins/noduplicates.rs`

Line-budget hint: ≈ 50 lines.

- [x] **Step 1: Port `validate_no_duplicates`**

Upstream calls `compare.hash_entries(entries, exclude_meta=True)` which returns `(hash_map, errors)`. The M3 `core::compare::hash_entries` should expose the same signature. Verify it does; if it returns only the hash map without errors, also derive the dup errors here.

```rust
use crate::core::compare::hash_entries;
use crate::core::data::Directive;
use crate::parser::options::OptionsMap;

pub fn validate_no_duplicates(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let (_hashes, errors) = hash_entries(&entries, /*exclude_meta=*/ true);
    let plugin_errors = errors.into_iter().map(|e| super::PluginError {
        source: e.source,
        message: e.message,
        entry: e.entry,
        kind: "beancount.core.compare.CompareError",
    }).collect();
    (entries, plugin_errors)
}
```

If `hash_entries`'s current signature is `(entries, exclude_meta) -> HashMap<...>` only, extend it to also return a `Vec<CompareError>` for the duplicate case (mirror upstream `compare.py:hash_entries`). The extension is local to `core::compare` and shouldn't ripple.

- [x] **Step 2: 3 tests** — duplicate transactions trigger error, single transaction OK, empty input OK.

- [x] **Step 3: Test + commit**

Run: `cargo test -p beancount --lib plugins::noduplicates`
Expected: 3 PASS.

```bash
git add crates/beancount/src/plugins/noduplicates.rs crates/beancount/src/core/compare.rs
git commit -m "M5: port plugins/noduplicates.py — validate_no_duplicates + 3 tests"
```

### Task 3.3: `plugins/coherent_cost.rs`

**Files:**
- Modify: `crates/beancount/src/plugins/coherent_cost.rs`

Line-budget hint: ≈ 70 lines.

- [x] **Step 1: Port `validate_coherent_cost`**

```rust
use crate::core::data::{filter_txns, Directive, Meta};
use crate::parser::options::OptionsMap;
use std::collections::HashMap;

pub fn validate_coherent_cost(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let mut with_cost: HashMap<String, Meta> = HashMap::new();
    let mut without_cost: HashMap<String, Meta> = HashMap::new();
    let mut with_cost_entry: HashMap<String, Directive> = HashMap::new();
    for entry in filter_txns(&entries) {
        if let Directive::Transaction(t) = entry {
            for p in &t.postings {
                if let Some(units) = &p.units {
                    let target = if p.cost.is_none() { &mut without_cost } else { &mut with_cost };
                    target.entry(units.currency.clone()).or_insert_with(|| t.meta.clone());
                    if p.cost.is_some() {
                        with_cost_entry.entry(units.currency.clone()).or_insert_with(|| entry.clone());
                    }
                }
            }
        }
    }
    let mut errors = Vec::new();
    let mut both: Vec<String> = with_cost.keys().filter(|k| without_cost.contains_key(*k)).cloned().collect();
    both.sort();
    for currency in both {
        errors.push(super::PluginError {
            source: without_cost.get(&currency).cloned().unwrap(),
            message: format!("Currency '{}' is used both with and without cost", currency),
            entry: with_cost_entry.get(&currency).cloned(),
            kind: "beancount.plugins.coherent_cost.CoherentCostError",
        });
    }
    (entries, errors)
}
```

- [x] **Step 2: 3 tests** — same-currency-with-and-without-cost flags error; cost-only OK; price-only-without-cost OK.

- [x] **Step 3: Test + commit**

```bash
git add crates/beancount/src/plugins/coherent_cost.rs
git commit -m "M5: port plugins/coherent_cost.py — validate_coherent_cost + 3 tests"
```

### Task 3.4: `plugins/unique_prices.rs`

Line-budget hint: ≈ 55 lines.

- [x] **Step 1: Port `validate_unique_prices`** — group `Price` directives by `(date, currency, quote_currency)`, flag groups with >1 distinct `amount.number`.

- [x] **Step 2: 3 tests** — disagreeing prices flag error, agreeing duplicates OK, single price OK.

- [x] **Step 3: Test + commit.**

### Task 3.5: `plugins/onecommodity.rs`

Line-budget hint: ≈ 85 lines (optional regex config makes this slightly larger than the others in Group 3).

- [x] **Step 1: Port `validate_one_commodity`** — config is `Option<&str>` regex against account names; build `units_map`/`cost_map` of currency-sets keyed by account; flag accounts with >1 currency.

- [x] **Step 2: 3 tests** — two-currency account flagged, single-currency OK, regex-excluded account OK.

- [x] **Step 3: Test + commit.**

### Task 3.6: `plugins/leafonly.rs`

**Files:**
- Modify: `crates/beancount/src/plugins/leafonly.rs`
- Modify: `crates/beancount/src/ops/realize_slice.rs` — expose `pub(crate) fn account_parents(entries: &[Directive]) -> HashMap<String, HashSet<String>>` (account → set of immediate child accounts) if not already there.

Line-budget hint: ≈ 90 lines.

- [x] **Step 1: Port `validate_leaf_only`** — iterate `postings_by_account`; for each account with both child accounts AND postings (other than `Open`/`Balance`), emit an error.

```rust
use crate::core::data::{Directive, new_metadata};
use crate::core::getters::get_account_open_close;
use crate::ops::realize_slice::postings_by_account;
use crate::parser::options::OptionsMap;
use std::collections::HashMap;

pub fn validate_leaf_only(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let by_account = postings_by_account(&entries);
    // Build the parent → children map by string-prefix.
    let mut has_child: std::collections::HashSet<String> = std::collections::HashSet::new();
    let accounts: Vec<&String> = by_account.keys().collect();
    for a in &accounts {
        for b in &accounts {
            if a != b && b.starts_with(&format!("{}:", a)) {
                has_child.insert((*a).clone());
                break;
            }
        }
    }
    let default_meta = new_metadata("<leafonly>", 0, vec![]);
    let open_close_map = get_account_open_close(&entries);
    let mut errors = Vec::new();
    let mut parents: Vec<&String> = has_child.iter().collect();
    parents.sort();
    for account in parents {
        let postings = &by_account[account];
        let only_open_or_balance = postings.iter().all(|d| matches!(d,
            Directive::Open(_) | Directive::Balance(_)));
        if postings.is_empty() || only_open_or_balance { continue; }
        let (open_meta, open_entry) = open_close_map.get(account)
            .and_then(|(o, _)| o.as_ref().map(|o| (o.meta.clone(), Some(Directive::Open(o.clone())))))
            .unwrap_or_else(|| (default_meta.clone(), None));
        errors.push(super::PluginError {
            source: open_meta,
            message: format!("Non-leaf account '{}' has postings on it", account),
            entry: open_entry,
            kind: "beancount.plugins.leafonly.LeafOnlyError",
        });
    }
    (entries, errors)
}
```

- [x] **Step 2: 3 tests** — parent with postings flagged, leaf-only OK, parent-with-only-Open OK.

- [x] **Step 3: Test + commit.**

### Task 3.7: Group 3 verification

- [x] **Step 1:** Run `cargo test -p beancount --lib plugins::` — expect 18 PASS (6 plugins × 3 tests).
- [x] **Step 2:** Run `cargo test -p beancount` — expect 377+18 = 395 lib green plus integration, 0 regressions.
- [x] **Step 3:** Commit any catch-up changes if needed.

---

## Group 4: Directive-stream transformers

Port the five plugins that emit new directives.

### Task 4.1: `plugins/auto_accounts.rs`

Line-budget hint: ≈ 80 lines.

- [x] **Step 1: Port `auto_insert_open`** — uses `core::getters::get_accounts_use_map`, inserts `Open` directives sorted; re-sorts the entry list with `entry_sortkey` if new entries inserted.

```rust
use crate::core::data::{entry_sortkey, new_metadata, Directive, Open};
use crate::core::getters::get_accounts_use_map;
use crate::parser::options::OptionsMap;
use std::collections::HashSet;

pub fn auto_insert_open(
    entries: Vec<Directive>,
    _options_map: &OptionsMap,
) -> (Vec<Directive>, Vec<super::PluginError>) {
    let opened: HashSet<String> = entries.iter().filter_map(|e| {
        if let Directive::Open(o) = e { Some(o.account.clone()) } else { None }
    }).collect();
    let (accounts_first, _) = get_accounts_use_map(&entries);
    let mut pairs: Vec<(&String, &chrono::NaiveDate)> = accounts_first.iter().collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let mut new_entries: Vec<Directive> = Vec::new();
    for (index, (account, date_first_used)) in pairs.into_iter().enumerate() {
        if !opened.contains(account) {
            let meta = new_metadata("<auto_accounts>", index as i64, vec![]);
            new_entries.push(Directive::Open(Open {
                meta, date: *date_first_used, account: account.clone(),
                currencies: vec![], booking: None,
            }));
        }
    }
    if !new_entries.is_empty() {
        new_entries.extend(entries);
        new_entries.sort_by_key(|e| entry_sortkey(e));
        (new_entries, vec![])
    } else {
        (entries, vec![])
    }
}
```

- [x] **Step 2: 3 tests** (port `auto_accounts_test.py::test_auto_open`).
- [x] **Step 3: Test + commit.**

### Task 4.2: `plugins/implicit_prices.rs`

Line-budget hint: ≈ 110 lines (uses `Inventory`/`MatchResult` from M3).

- [x] **Step 1: Port `add_implicit_prices`** — iterate entries, for each `Transaction` posting maintain a per-account `Inventory`; if `posting.price` is set OR (cost set AND `add_position` did NOT return `MatchResult::Reduced`), synthesize a `Price` directive with `__implicit_prices__` meta. De-dup by `(date, currency, amount.number, amount.currency)`.
- [x] **Step 2: 3 tests** — explicit price → Price directive; cost on augmenting leg → Price directive; cost on reducing leg → no Price directive.
- [x] **Step 3: Test + commit.**

### Task 4.3: `plugins/check_closing.rs`

Line-budget hint: ≈ 70 lines.

- [x] **Step 1: Port `check_closing`** — iterate entries, for each `Transaction` posting with `meta.closing == True` strip the meta and insert a `Balance` directive at `entry.date + 1day` for `(account, units.currency, ZERO)`.
- [x] **Step 2: 3 tests** — `closing: TRUE` synthesizes Balance; `closing: FALSE` skipped; missing meta skipped.
- [x] **Step 3: Test + commit.**

### Task 4.4: `plugins/check_drained.rs`

Line-budget hint: ≈ 100 lines (uses `parser::options::get_account_types` + `core::account_types::is_balance_sheet_account`).

- [x] **Step 1: Port `check_drained`** — accumulate per-account currency sets from postings + `Open.currencies`; per-account balance-asserted `(date, currency)` set. At each `Close` directive on a balance-sheet account, for each currency NOT already balance-asserted at the close date, insert a `Balance(close.date+1day, account, 0 currency)`. (Note: M5 OptionsMap does not yet carry per-file `name_assets`/etc.; the plugin currently uses `AccountTypes::default()` — adopt `get_account_types(options_map)` once that field lands in M6.)
- [x] **Step 2: 3 tests** — close inserts ZERO balance for every currency; explicit Balance at close+1 skips synthesis; income account close skipped.
- [x] **Step 3: Test + commit.**

### Task 4.5: `plugins/close_tree.rs`

Line-budget hint: ≈ 80 lines.

- [x] **Step 1: Port `close_tree`** — iterate entries; for each `Close`, find all currently-open accounts whose name starts with `close.account + ":"` and that are NOT already closed; synthesize a `Close` for each.
- [x] **Step 2: 3 tests** — closing parent closes children; explicit child-close not duplicated; unrelated accounts untouched.
- [x] **Step 3: Test + commit.**

### Task 4.6: Group 4 verification

- [x] **Step 1:** Run `cargo test -p beancount --lib plugins::` — 37 PASS (Group 3's 18 + Group 4's 19; budget was 15).
- [x] **Step 2:** Re-run full `cargo test --workspace`. Green: 414 lib tests + 0 failures.

---

## Group 5: Config-taking plugins

The five plugins that need to parse a config string or use upstream-Python helpers for tolerance/conversion math.

### Task 5.1: `plugins/check_commodity.rs`

Line-budget hint: ≈ 180 lines.

- [x] **Step 1: Port `get_commodity_map_ex`** — pure-Rust scan of entries; returns `(occurrences: HashSet<(String, String)>, commodities_map: HashMap<String, Commodity>)`.
- [x] **Step 2: Port `validate_commodity_directives`** — config is `Option<&str>`; when present, parse it as a Python dict via PyO3 (`Python::with_gil(|py| py.eval(config, ...))`). Build the regex-pair `ignore_map`. Walk sorted occurrences; emit `CheckCommodityError` for each missing-Commodity-directive case.
- [x] **Step 3: 4 tests** — bare check finds undeclared currency; declared currency OK; ignore-map skips matched currency; invalid-config-string yields ConfigError.
- [x] **Step 4: Test + commit.**

### Task 5.2: `plugins/commodity_attr.rs`

Line-budget hint: ≈ 100 lines.

- [x] **Step 1: Port `validate_commodity_attr`** — config is `&str` (required, not optional); parse via PyO3 as a Python dict `{attr: list-or-None}`. For each `Commodity` directive, check `entry.meta.get(attr)` is present and (if values is not None) is in the set.
- [x] **Step 2: 3 tests** — missing attribute flagged; valid value OK; invalid value flagged. (Added a 4th: `None`-values means presence-only.)
- [x] **Step 3: Test + commit.**

### Task 5.3: `plugins/currency_accounts.rs`

Line-budget hint: ≈ 140 lines.

- [x] **Step 1: Port `insert_currency_trading_postings`** + `group_postings_by_weight_currency` + `get_neutralizing_postings`. Config is the base account name (`&str`). Uses M3 `core::account::is_valid`, `core::account::join`, `core::convert::get_cost`, `core::inventory::Inventory`.
- [x] **Step 2: 3 tests** — multi-currency txn with prices gets neutralizing postings inserted; single-currency txn untouched; new `Open` directives appear at the head sorted. (Added a 4th: custom base account.)
- [x] **Step 3: Test + commit.**

### Task 5.4: `plugins/check_average_cost.rs`

Line-budget hint: ≈ 130 lines.

- [x] **Step 1: Port `validate_average_cost`** — config is `Option<&str>` (a float); parse via `f64::from_str`. Maintain per-(account, units.currency, cost.currency) `Inventory`. For each reducing leg on a `Booking::None` account, compare `posting.cost.number` against `balance.average().get_only_position().cost.number * (1 ± tolerance)`.
- [x] **Step 2: 3 tests** — within-tolerance reducing posting OK; out-of-tolerance flagged; non-NONE account skipped. (Added a 4th: custom tolerance widens the check.)
- [x] **Step 3: Test + commit.**

### Task 5.5: `plugins/sellgains.rs`

Line-budget hint: ≈ 160 lines.

- [x] **Step 1: Port `validate_sell_gains`** — for each `Transaction` where all cost-bearing postings have prices, build `total_price` and `total_proceeds` `Inventory`s; per-currency, diff > `tolerances.get(currency) * 2` ⇒ error. Uses M2's `parser::interpolate_helpers::infer_tolerances` (or M4's `ops::balance::get_balance_tolerance` if more accessible).
- [x] **Step 2: 3 tests** — matching proceeds/price OK; mismatched flagged; transaction without cost-and-price skipped.
- [x] **Step 3: Test + commit.**

### Task 5.6: Group 5 verification

- [x] **Step 1:** Run `cargo test -p beancount --lib plugins::` — 56 PASS (Groups 3+4+5 = 37+19).
- [x] **Step 2:** Run `cargo test -p beancount` (canonical command per CLAUDE.md). 433 lib + 8 integration = green.

---

## Group 6: Meta-plugins + registry wiring + PyO3 bridge fixes

### Task 6.1: `plugins/auto.rs` and `plugins/pedantic.rs` `expand()` lists

**Files:**
- Modify: `crates/beancount/src/plugins/auto.rs`
- Modify: `crates/beancount/src/plugins/pedantic.rs`

Line-budget hint: ≈ 30 lines each.

- [x] **Step 1: `auto.rs`**

```rust
//! Port of `beancount/plugins/auto.py`.
//! Meta-plugin: combines auto_accounts + implicit_prices.

pub fn expand() -> &'static [&'static str] {
    &[
        "beancount.plugins.auto_accounts",
        "beancount.plugins.implicit_prices",
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn expand_returns_two_entries_in_order() {
        let names = super::expand();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0], "beancount.plugins.auto_accounts");
        assert_eq!(names[1], "beancount.plugins.implicit_prices");
    }
}
```

- [x] **Step 2: `pedantic.rs`**

```rust
//! Port of `beancount/plugins/pedantic.py`.
//! Meta-plugin: combines the 8 pedantic plugins (sourced from upstream
//! `pedantic.py:17-27` literal order).

pub fn expand() -> &'static [&'static str] {
    &[
        "beancount.plugins.check_commodity",
        "beancount.plugins.coherent_cost",
        "beancount.plugins.leafonly",
        "beancount.plugins.noduplicates",
        "beancount.plugins.nounused",
        "beancount.plugins.onecommodity",
        "beancount.plugins.sellgains",
        "beancount.plugins.unique_prices",
        "beancount.plugins.check_drained",
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn expand_returns_nine_entries_in_upstream_order() {
        let names = super::expand();
        assert_eq!(names.len(), 9);
        assert_eq!(names[0], "beancount.plugins.check_commodity");
        assert_eq!(names[8], "beancount.plugins.check_drained");
    }
}
```

- [x] **Step 3: Test + commit.**

### Task 6.2: Extend `loader::run_transformations` dispatch table

**Files:**
- Modify: `crates/beancount/src/loader.rs` — extend the `match plugin_name` block.

Line-budget hint: ≈ 250 lines (14 new arms with error funneling boilerplate; consider a small helper macro `dispatch_plugin!(name, fn_path, kind)`).

- [x] **Step 1: Inline meta-plugin expansion**

Before the `match`, replace the simple `for (plugin_name, plugin_config) in plugins_iter` loop with one that expands meta plugins. Pseudocode:

```rust
let mut expanded: Vec<(&str, Option<&str>)> = Vec::new();
for (name, cfg) in plugins_iter {
    match name {
        "beancount.plugins.auto" => {
            for n in crate::plugins::auto::expand() { expanded.push((n, None)); }
        }
        "beancount.plugins.pedantic" => {
            for n in crate::plugins::pedantic::expand() { expanded.push((n, None)); }
        }
        _ => expanded.push((name, cfg)),
    }
}
```

Then iterate `expanded`.

- [x] **Step 2: Add 14 new match arms**

For each leaf plugin, add an arm of the form:

```rust
"beancount.plugins.nounused" => {
    let (e, plugin_errors) = crate::plugins::nounused::validate_unused_accounts(entries, options_map);
    entries = e;
    for pe in plugin_errors {
        errors.push(LoadError {
            source: pe.source, message: pe.message, entry: pe.entry,
            error_kind: Some(pe.kind.to_string()),
        });
    }
}
```

The 14 names: `auto_accounts`, `check_average_cost`, `check_closing`, `check_commodity`, `check_drained`, `close_tree`, `coherent_cost`, `commodity_attr`, `currency_accounts`, `implicit_prices`, `leafonly`, `noduplicates`, `nounused`, `onecommodity`, `pedantic` (handled via expansion), `sellgains`, `unique_prices`, `auto` (handled via expansion). Total: 16 plugins, 14 arms (2 meta handled pre-loop) + 2 already-existing `auto`/`pedantic` arms wired as no-ops because the meta-expansion does the real work.

Consider extracting a `dispatch_plugin_error!($pe, $kind)` macro to cut boilerplate.

- [x] **Step 3: Resort entries after each plugin (already done at end of loop; verify no behavior change).**

- [x] **Step 4: Tests** — extend existing `run_transformations_*` tests in `loader.rs` with:
  - `run_transformations_dispatches_nounused_to_rust_registry_not_bridge`
  - `run_transformations_expands_auto_meta_plugin_into_two_leaves`
  - `run_transformations_expands_pedantic_into_nine_leaves`

- [x] **Step 5: Test + commit.**

```bash
git add crates/beancount/src/loader.rs crates/beancount/src/plugins/auto.rs crates/beancount/src/plugins/pedantic.rs
git commit -m "M5: extend run_transformations dispatch with 14 plugin arms + 2 meta expansions"
```

### Task 6.3: PyO3 bridge surgical fixes (Cat-A + Cat-B from iter-39)

**Files:**
- Modify: `crates/beancount-py/src/lib.rs` — find the user-plugin callback in `_load` (search for `user_plugin_fn` construction).

Line-budget hint: ≈ 30 lines changed.

- [x] **Step 1: Cat-A fix — pass plugin config as `PyList`, not `PyTuple`**

Find the line that builds the `args` tuple for `plugin_fn.call(py, args, ...)`. If the upstream Python plugin signature is `(entries, options_map, *config)`, the config args must be **positional**, not packed into a list — verify by checking `auto_accounts.auto_insert_open(entries, unused_options_map)` (2-arg) vs `validate_commodity_attr(entries, unused_options_map, config_str)` (3-arg). The current bridge builds an args tuple `(entries_list, options_map, config)` — that already matches; the failure mode is when `config` itself is a Python tuple being passed where the plugin expects a single string. Read the iter-39 trace: `'tuple' object cannot be converted to 'PyList'` is being raised by `core_convert::py_to_directive_list` on the **return value**, not on the input. The bug is the bridge expecting the plugin to return a `PyList` of entries but upstream plugins legitimately return `tuple(entries)` or even a generator. Fix: in the bridge, accept either `PyList` or `PySequence` for the entries return:

```rust
// Before:
let new_entries_list: &PyList = ret.get_item(0)?.downcast()?;
// After:
let new_entries_seq: &PySequence = ret.get_item(0)?.downcast::<PySequence>()?;
let new_entries_list = new_entries_seq.to_list()?;
```

(Read the actual bridge code to confirm the line shape before editing.)

- [x] **Step 2: Cat-B fix — preserve plugin error class FQN**

When the bridge funnels plugin errors into `LoadError`, the current `error_kind` is hard-coded to `"beancount.loader.LoadError"`. Fix: read `type(error).__module__` and `type(error).__name__` and set `error_kind = Some(format!("{}.{}", module, name))`:

```rust
let cls = err_obj.bind(py).get_type();
let module: String = cls.getattr("__module__")?.extract()?;
let name: String = cls.getattr("__name__")?.extract()?;
let kind = format!("{}.{}", module, name);
```

- [x] **Step 3: Regression test**

Add `crates/beancount-py/tests/test_user_plugin_bridge_returns_tuple.py`:

```python
import beancount_py as _p
import sys
import textwrap
import tempfile, os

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
        assert not [e for e in errors if "tuple" in str(e.message)]
    finally:
        sys.path.pop(0)
```

- [x] **Step 4: Build + run**

```bash
cd crates/beancount-py && maturin develop --release
../beancount/.venv/bin/pytest crates/beancount-py/tests/test_user_plugin_bridge_returns_tuple.py -v
```
Expected: 1 PASS.

- [x] **Step 5: Commit**

```bash
git add crates/beancount-py/src/lib.rs crates/beancount-py/tests/test_user_plugin_bridge_returns_tuple.py
git commit -m "M5: user-plugin bridge accepts tuple returns + preserves error class FQN"
```

---

## Group 7: Differential pytest

### Task 7.1: Per-plugin differential `test_plugins_diff.py`

**Files:**
- Create: `crates/beancount-py/tests/test_plugins_diff.py`

Line-budget hint: ≈ 250 lines (16 test fns + one fixture-loading helper + one assertion helper).

- [x] **Step 1: Helper + fixtures**

```python
import beancount_py as _p
from beancount.core import compare

def load_via_rust(src: str):
    return _p._load([(src, False)], None, None, None)

def load_via_python_bridge(src: str, plugin_name: str):
    _p._set_plugin_registry_disabled(plugin_name, True)
    try:
        return _p._load([(src, False)], None, None, None)
    finally:
        _p._set_plugin_registry_disabled(plugin_name, False)

def assert_equal(rust, py):
    re, rerr, _ = rust
    pe, perr, _ = py
    rh = compare.hash_entries(re, exclude_meta=True)[0]
    ph = compare.hash_entries(pe, exclude_meta=True)[0]
    assert set(rh.keys()) == set(ph.keys()), \
        f"entry hash sets differ: only-in-rust={set(rh)-set(ph)}, only-in-py={set(ph)-set(rh)}"
    assert [e.message for e in rerr] == [e.message for e in perr]
```

- [x] **Step 2: One test fn per plugin (16 total)**

Each test:
```python
def test_diff_nounused():
    src = '''
    plugin "beancount.plugins.nounused"
    2024-01-01 open Assets:Cash
    2024-01-01 open Assets:Unused
    2024-01-02 *
      Assets:Cash    10 USD
      Income:Source -10 USD
    '''
    assert_equal(load_via_rust(src), load_via_python_bridge(src, "beancount.plugins.nounused"))
```

For each of the 16 plugin names, write a minimal fixture that exercises the plugin's primary case. The fixture for `commodity_attr`, `check_average_cost`, `currency_accounts`, `check_commodity` (with config), and `onecommodity` (with config) should include `plugin "beancount.plugins.X" "config-string"`.

- [x] **Step 3: Run the differential**

Run: `../beancount/.venv/bin/pytest crates/beancount-py/tests/test_plugins_diff.py -v`
Expected: 16 PASS.

- [ ] **Step 4: Commit.**

```bash
git add crates/beancount-py/tests/test_plugins_diff.py
git commit -m "M5: per-plugin differential pytest (16/16 PASS, Rust vs Python-bridge)"
```

---

## Group 8: Verification & M5 DoD

### Task 8.1: Install Rust extension, run upstream pytest

- [x] **Step 1:** Rebuild Rust extension via `scripts/install_into_upstream.sh`.
- [x] **Step 2:** Run `cd ../beancount && uv run pytest beancount/`. Capture results to `/tmp/m5_pytest.txt`.
- [x] **Step 3:** Compare to M4 baseline (1076 passed / 20 failed). **Iter 48 result: 1076 passed / 20 failed / 21 skipped / 2 xfailed — EXACT M4 baseline restored.** The 38 Cat-A `'tuple' object cannot be converted to 'PyList'` failures from iter 39 are GONE (the `beancount.plugins.*` names now hit the Rust registry); the 12 Cat-B (error-class identity) failures are GONE. The remaining 20 are the pre-existing M1 parser-side drift (grammar-error-recovery count-mismatches, PyO3 refcount, hashsrc, printer/realization auxiliary tests, M3 `0.0000000000000000000000001`-precision printer test).

### Task 8.2: Drive new failures to 0 (if any)

- [x] **Step 1:** N/A — no new failures vs M4 baseline.
- [x] **Step 2:** N/A — at M4 baseline 1076/20.

### Task 8.3: `bean-check examples/example.beancount` exits 0

- [x] **Step 1:** Ran `cd ../beancount && uv run bean-check examples/example.beancount; echo $?`.
- [x] **Step 2:** EXIT=0 (parity with upstream).

### Task 8.4: Run differential pytest in the install

- [x] **Step 1:** Ran `cd ../beancount && uv run pytest ../beancount-rs/crates/beancount-py/tests/test_plugins_diff.py -v`.
- [x] **Step 2:** **16/16 PASS** in 0.05s.

### Task 8.5: Cargo green, spike cleanup

- [x] **Step 1:** `cargo test -p beancount --lib` = **438 / 0** (well above the ≥425 bar; iter 47 already at this count).
- [x] **Step 2:** `cargo test --workspace` fails at link time (PyO3 `extension-module` strips libpython from the `beancount` lib-test binary — pre-existing, called out in CLAUDE.md from M2 onward). Canonical substitute is `cargo test -p beancount` which passes (438 lib + 3 booking_e2e + 5 corpus + 1 error_recovery + 1 error_corpus = green). Deviation accepted — same as M2/M3/M4 DoD.
- [x] **Step 3:** Spike cleanup done:
  - Deleted `crates/beancount/tests/spike_plugin_registry.rs`.
  - Deleted `crates/beancount-py/tests/spike_plugin_disable.py` and `spike_plugin_error_kind.py`.
  - Removed the now-unused `spikes = []` cargo feature from `crates/beancount/Cargo.toml` and `spikes = ["beancount/spikes"]` from `crates/beancount-py/Cargo.toml` (no `#[cfg(feature = "spikes")]` references remained — iter 47 had already unconditionally promoted `_spike_disable` in `loader.rs` and `_set_plugin_registry_disabled` in `beancount-py/src/lib.rs`; `plugins/nounused.rs` had no spike block).
  - PROMOTED `_set_plugin_registry_disabled` from spike-gated to a permanent debug API; documented in `CLAUDE.md` (M5 section) as a test-only surface that ships unconditionally.
- [x] **Step 4:** Re-ran `cargo build --workspace` (clean, 1 pre-existing `unused_imports` warning in `beancount-py/src/lib.rs:170`) and `cargo test -p beancount` (438 lib + integration green).

### Task 8.6: Update CLAUDE.md + PROGRESS.md

- [x] **Step 1:** Appended an M5 build/test recipe to `CLAUDE.md` (`### Build & test (M5)` section): install script, `cargo test -p beancount`, differential pytest, full upstream pytest, `bean-check` smoke, and a note on the `cargo test --workspace` linker constraint.
- [x] **Step 2:** Updated `PROGRESS.md`:
  - `iteration: 48`
  - Flipped M5 status to `done`
  - Bumped `current_milestone` to M6 (status `not_started`)
  - Appended an iter-48 notes paragraph mirroring M4's format

### Task 8.7: Mark M5 done — final commit

- [ ] **Step 1: Commit** — DEFERRED per iter-48 instructions ("Do NOT commit"). Caller of the autonomous loop will handle the commit.

---

## Definition of Done

All of the following must be true, in this order:

1. `cargo build --workspace` clean, no new warnings.
2. `cargo test -p beancount --lib` ≥ 425 unit tests pass (16 plugins × ≥3 tests each = ≥48 new, on top of the 377 M4 baseline).
3. `cargo test --workspace` green.
4. `scripts/install_into_upstream.sh` succeeds; `loader._rust_loader_installed == True` after import.
5. `cd ../beancount && uv run pytest beancount/` produces **≤ 20 failures** (M4 baseline restored or improved — the 38 Cat-A `tuple→PyList` failures from iter 39 MUST be gone because the `beancount.plugins.*` names now hit the Rust registry).
6. `cd ../beancount && uv run bean-check examples/example.beancount; echo $?` prints `0`.
7. `crates/beancount-py/tests/test_plugins_diff.py` — 16/16 PASS.
8. Spike toggles deleted (or promoted with documentation), `CLAUDE.md` and `PROGRESS.md` updated, M5 row appended.

---

## Risk register (front-loaded into Group 2 spikes)

| # | Risk | Mitigation | Spike |
|---|------|-----------|-------|
| R1 | Plugin name routing: how does `run_transformations` know to call the Rust function vs the Python bridge for any given plugin? | Built-in registry `match` arm; verify via spike that the Rust arm wins | 2.1 |
| R2 | Differential testing requires running the SAME plugin via both Rust and Python in one process — but the registry routes statically | Per-plugin runtime disable toggle (`_set_plugin_registry_disabled`); promote from spike to permanent debug API at Task 8.5 | 2.2 |
| R3 | Upstream tests assert on `error.__class__.__name__` (e.g. `UnusedAccountError`, not `LoadError`). The current bridge wraps everything as `LoadError`. | Carry the upstream class FQN in `PluginError::kind` and reflect it in `LoadError.error_kind`; verify the round-trip via a spike pytest | 2.3 |

Lower-priority risks (handled inline, no spike):

- **R4: Config-string Python eval.** Five plugins (`check_commodity`, `commodity_attr`, `check_average_cost`, `currency_accounts`, `onecommodity`) take a config string. Three need a full Python-dict eval; two are simple strings (`currency_accounts`) or floats (`check_average_cost`). For the dict cases, use PyO3 `Python::with_gil(|py| py.eval(...))` — the loader bridge is already PyO3-resident in M5, so this isn't pulling new dependencies. Document that pure-Rust elimination of the PyO3 eval can wait for M7 or M8.
- **R5: `realize`-using plugins.** Only `leafonly` needs a child-account check; `ops::realize_slice` from M4 already provides `postings_by_account`. The parent-child derivation is a `HashMap<String, HashSet<String>>` built by string-prefix scan over the account-set keys — no `core::realization` port.
- **R6: Plugin invocation ordering.** Upstream applies plugins in the order they appear in `options.plugin`, with `PLUGINS_PRE`/`PLUGINS_AUTO`/`PLUGINS_POST` framing — and meta-plugins (`auto`, `pedantic`) expand inline at the position they appear. The Rust port must preserve this exact order. `run_transformations` already does for the leaf case; Task 6.2 Step 1 adds the inline meta-expansion at the correct phase.

---

## Deferred / open questions

1. **Pure-Rust config eval.** Five plugins eval their config string as a Python dict via PyO3. A pure-Rust config parser (e.g. `toml`-like or a tiny `nom` grammar for the dict literal) would let those plugins run without a Python runtime. **Deferred to M7/M8** — at that point the loader is no-Python, and config parsing becomes a CLI concern.
2. **`leafonly` / `realize` slice generalization.** `ops::realize_slice` is currently a private M4 helper. M6 will replace it with the full `core::realization` port. `leafonly` will swap the import; no behavior change expected. **Deferred to M6.**
3. **Plugin pickle-cache parity.** Upstream caches plugin output in the pickle file (the `(entries, errors, options_map)` triple). The Rust loader does NOT write the pickle in M4. Plugin determinism guarantees that the cache stays bit-identical, but caching itself is out of scope. **Deferred to M7 (loader caching) or M8 (perf).**
4. **`pythonpath` plugin discovery.** Iter 39 Cat-C failures (3 tests in `loader_test.py` / `scripts/check_test.py`) involve `pythonpath` insertion + ModuleNotFoundError + renamed-plugin DeprecationWarning. The first two are external-user-plugin discovery concerns, not "built-in plugins from `beancount.plugins.*`"; the third (`RENAMED_MODULES`) is currently empty in v3.2.2 so the test is a forward-compat asserter. **Deferred to M7** when the Rust loader owns plugin discovery without a Python middle-layer.
5. **Encryption.** Iter 39 Cat-E is `test_include_encrypted`. Not a plugin concern. **Deferred to M7** (loader feature flag).
6. **`tag_pending` / `pythonpath` Python-only plugins (in older Beancount versions).** v3.2.2 does NOT ship `tag_pending.py` or `pythonpath.py` as plugin modules (verified by `ls beancount/plugins/`). These shouldn't be in scope for v3.2.2 M5.
7. **External user plugins.** Plugins users author OUTSIDE `beancount.plugins.*` continue to route through the PyO3 bridge (with the Group 6.3 fixes). Pure-Rust support for arbitrary user plugins would require a dynamic-loading model (`libloading` was rejected in the roadmap design). **Deferred indefinitely** — the PyO3 bridge IS the supported extension surface.
8. **Performance.** No micro-benchmark required for M5. The roadmap design's perf bar is set in M3 (inventory) and M8 (the 1M-posting publish bar); M5 is breadth-not-depth. If `check_commodity` or `noduplicates` become hot in real ledgers, revisit in M8.
