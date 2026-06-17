# Known limitations (post-M8)

These are documented divergences from upstream Beancount v3.2.2 that are
intentional in the Rust port. Each entry lists: (a) what diverges, (b) why
M8 chose not to fix it, (c) the reproduction recipe so a future
contributor can pick it up.

The port's headline parity number is **upstream `pytest beancount/` =
1096 passed / 0 failed** with the Rust `_parser.abi3.so` + bootstrap shim
installed. The limitations below are the divergences M8 explicitly chose
to ship rather than block release on.

---

## 1. AVERAGE booking method

**Diverges:** Upstream `booking_method_AVERAGE` is itself a stub that returns
`AmbiguousMatchError("AVERAGE method is not supported")`. The Rust port mirrors
this exactly.

**Why no fix:** Upstream hasn't implemented it; v3.2.2 is the port's freeze
point.

**Reproduction:** `2014-01-01 open Assets:Foo HOOL "AVERAGE"` followed by any
reducing transaction; both upstream and Rust raise the same error.

**Pick-up path:** When upstream lands a real AVERAGE implementation
(post-v3.2.2), port it into `crates/beancount/src/parser/booking_method.rs`.

---

## 2. Pickle cache

**Diverges:** Upstream's `load_file` writes a pickle cache of `(entries, errors,
options_map)`. The Rust loader does not.

**Why no fix:** Cache is a perf optimization, not correctness; cold-load
performance is acceptable (the Rust parser is 8.0× faster than upstream C, so
the cache's main value — skipping the parse — matters less).

**Reproduction:** `load_file("ledger.beancount", _, _)` does not create a
`ledger.beancount.pickle` file.

**Pick-up path:** Implement a Rust-native binary cache (e.g., `bincode` or
`postcard` on M3's `core::data::Directive`) in `crates/beancount/src/loader.rs`.

---

## 3. GPG-encrypted ledger files

**Diverges:** Upstream's `load_file` calls `is_encrypted_file` and shells out
to GPG for `.gpg` ledgers. The Rust loader does NOT call GPG.

**Why no fix:** Pulling in a GPG dependency (or vendoring a Rust OpenPGP impl)
is significant scope outside M8.

**Reproduction:** `load_file("ledger.beancount.gpg", _, _)` returns a load error
in pure-Rust mode. The PyO3 facade continues to support encryption via the
unchanged upstream wrapper.

**Pick-up path:** Add an `encryption` feature flag with a `gpgme` or `rpgp`
backend.

---

## 4. `bean-example` text byte parity

**Diverges:** Upstream `bean-example` uses Python `random.shuffle` and
`dateutil.rrule` to generate transactions. The Rust port uses `rand_chacha` and
`chrono` arithmetic; the output is a *valid, loader-clean* ledger but not
byte-identical to upstream's output.

**Why no fix:** Achieving byte parity would require a Rust port of
`dateutil.rrule` plus a `random.shuffle`-clone with Python's exact PRNG, both
beyond M8's scope.

**Reproduction:** `bean-example --seed 0` produces different text from
`uv run bean-example --seed 0` upstream.

**Pick-up path:** Vendor `random.shuffle` semantics or wait for upstream to
adopt a deterministic generator.

---

## 5. External user plugins in pure-Rust mode

**Diverges:** Only the 16 built-in plugins from `beancount/plugins/` run pure-
Rust. User-authored Python plugins continue to route through the PyO3 bridge
(installed via `scripts/install_into_upstream.sh`).

**Why no fix:** Roadmap design rejected `libloading`-based dynamic loading.
PyO3 is the supported extension surface for non-built-in plugins.

**Pick-up path:** None planned. If a use case appears, design a WASM-based
plugin host as a follow-up.

---

## 6. UTF-8 in account-name components (parity but no extra normalization)

**Diverges:** The Rust lexer accepts UTF-8 codepoints in account names via the
`[^\x00-\x7f]` byte class (matching upstream flex's `[\x80-\xff]+` UTF-8
fallthrough). The port does NOT apply additional Unicode normalization (NFC /
NFD): `Chèques` and the NFD-decomposed `Cheques + combining-grave` are treated
as distinct account names — same as upstream.

**Why no fix:** Upstream v3.2.2 does no normalization; matching its behavior is
the contract.

**Reproduction:** Open two accounts whose names differ only by NFC vs NFD
encoding; both upstream and Rust treat them as two separate accounts.

**Pick-up path:** If a future upstream introduces normalization, port the same
to `crates/beancount/src/parser/lexer.rs`'s account-token validator and to
`crates/beancount/src/core/account.rs`.

---

## 7. `RENAMED_MODULES` is empty in v3.2.2

**Diverges:** Upstream's `loader.py` consults `RENAMED_MODULES` for plugin-rename
deprecation warnings. Both upstream and Rust treat it as empty in v3.2.2; if
upstream populates it post-v3.2.2, only upstream emits the warning.

**Why no fix:** v3.2.2 freeze.

**Pick-up path:** On v3.3.0 catch-up, port `RENAMED_MODULES` entries into
`crates/beancount/src/loader.rs`.

---

## 8. `cargo publish` requires parser-source vendoring

**Diverges:** `cargo publish --dry-run -p beancount` fails because
`crates/beancount/build.rs` reads the eight upstream C parser source files
from `../../../beancount/beancount/parser/{lexer.l,grammar.y,decimal.h,
decimal.c,macros.h,parser.h,parser.c,tokens.h}` to compute
`BEANCOUNT_RS_SOURCE_HASH`. These files live *outside* the cargo package
root, so `cargo publish`'s package-verify step cannot find them. The hash is
needed at runtime for parity with upstream's `hashsrc.check_parser_source_files`
(suppresses the "parser is out-of-date" `UserWarning`).

**Why no fix:** Vendoring the eight C files into
`crates/beancount/src/parser/upstream/` is a one-iteration change but it
duplicates ~3 KLOC of upstream sources into our tree and creates a sync
burden every time upstream regenerates the C parser. The trade-off (vendor
vs. omit-hash vs. publish workflow) deserves a focused decision rather than
a last-iteration grab.

**Reproduction:** `cd crates/beancount && cargo publish --dry-run --allow-dirty`
fails during `cargo package`'s verify step with `failed to read … ../../../
beancount/beancount/parser/lexer.l`.

**Pick-up path:** Three options, in order of preference:
1. Vendor the eight C files into `crates/beancount/src/parser/upstream/`
   and update `build.rs` to read from `CARGO_MANIFEST_DIR`. Add a CI gate
   that diffs against the upstream submodule to catch drift.
2. Make the hash optional behind a `parser-source-hash` feature flag; ship
   without it on crates.io and reconstruct via `OUT_DIR` from a published
   pinned-version tarball.
3. Skip crates.io entirely; ship `beancount` as a git dependency only.

---

## 9. `cargo publish` for `beancount-bin` requires the Python loader to be optional

**Diverges:** The published `beancount-bin` binaries `bean-check` and
`bean-doctor` shell out to an embedded Python driver (`PY_DRIVER` constants in
`crates/beancount-bin/src/bin/bean-check.rs` and `bean-doctor.rs`) via
`BEANCOUNT_RS_PY` or `python3` on `PATH`. A user who `cargo install`s these
binaries onto a system without the upstream `beancount` Python package
importable from the chosen interpreter will see `ModuleNotFoundError:
beancount`.

**Why no fix:** Wiring the M4 pure-Rust loader and the M5/M6 plugin +
realization stacks into these two binaries (so they don't need Python at all)
is in-scope for a post-1.0 release but not for M8. `bean-format` and
`bean-example` are already pure-Rust and have no Python dependency.

**Reproduction:** `cargo install --locked --path crates/beancount-bin` succeeds,
but `bean-check examples/example.beancount` on a Python-free host emits
`ModuleNotFoundError: beancount`. With the upstream venv selected via
`BEANCOUNT_RS_PY=…/.venv/bin/python`, the binary exits 0 as documented.

**Pick-up path:** Replace `PY_DRIVER` in both binaries with a direct call to
`beancount::loader::load_file` + `beancount::ops::validation::validate`. The
Rust seam (`scripts::check::run` / `scripts::doctor::run`) already takes a
`LoaderFn` callback designed for this swap.

---

## 10. `beancount-py` is PyPI-only (not crates.io)

**Diverges:** `crates/beancount-py/` is a `cdylib` with `pyo3/extension-module`.
`cargo publish` for this crate is not attempted — the distribution channel is
PyPI via `maturin build --release` and the published artifact is the
`.whl`, not a `.crate`.

**Why no fix:** This is the standard PyO3 publishing pattern. Splitting into a
crates.io-publishable abi-free variant doubles the surface area for no
downstream consumer.

**Pick-up path:** None. Document the split in `CHANGELOG.md` and direct
crates.io users to `beancount` (lib) + `beancount-bin` (CLI).

---

## Summary

| §  | Limitation                                           | Severity     |
|----|------------------------------------------------------|--------------|
| 1  | AVERAGE booking method (stub)                        | parity       |
| 2  | Pickle cache absent                                  | perf         |
| 3  | GPG encryption absent (pure-Rust)                    | feature      |
| 4  | `bean-example` text byte parity                      | cosmetic     |
| 5  | External user plugins via PyO3 only                  | architecture |
| 6  | No Unicode normalization on account names            | parity       |
| 7  | `RENAMED_MODULES` empty (v3.2.2 freeze)              | parity       |
| 8  | `cargo publish -p beancount` needs vendoring         | release      |
| 9  | `bean-check`/`bean-doctor` need a Python interpreter | release      |
| 10 | `beancount-py` PyPI-only, not crates.io              | release      |

Items 1, 4, 6, 7 are upstream-parity-by-design. Items 2, 3, 5 are scope
decisions. Items 8, 9, 10 are the publish-time blockers documented in
iter 77's `publish_dryrun.sh` run and deferred from M8 Group 8 to post-1.0.
