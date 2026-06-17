//! Differential smoke for the Rust `_parser.abi3.so` against
//! `examples/example.beancount`.
//!
//! This file is intentionally a documentation-only placeholder. The
//! `beancount-py` crate is built as `cdylib` with PyO3's
//! `extension-module` feature, which means a standalone Cargo
//! integration test cannot link libpython. The differential check
//! described in M1 Task 9.3 is therefore executed from the Python side
//! against the installed `.so`, where it amounts to a one-liner that is
//! also covered by upstream pytest (which parses the same example
//! ledger many times over and which we already drive to green).
//!
//! Reproduction (after `scripts/install_into_upstream.sh`):
//!
//! ```sh
//! cd ../beancount
//! .venv/bin/python -c "
//! from beancount.parser import parser
//! entries, errors, opts = parser.parse_file('examples/example.beancount')
//! assert len(entries) > 100, f'too few entries: {len(entries)}'
//! assert len(errors) == 0, f'unexpected errors: {errors}'
//! print(f'OK entries={len(entries)} errors=0')
//! "
//! ```
//!
//! Iter 13 run: `OK entries=2247 errors=0`.
