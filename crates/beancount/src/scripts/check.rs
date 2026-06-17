//! Port of `beancount/scripts/check.py` — the `bean-check` library entry point.
//!
//! Upstream's `check.py` is a thin click wrapper around
//! `loader.load_file(..., extra_validations=validation.HARDCORE_VALIDATIONS)`
//! followed by `print_errors(errors, sys.stderr)` and `sys.exit(1 if errors
//! else 0)`. The Rust port keeps the same shape: `run` returns the formatted
//! error text and the would-be exit code, leaving stdout/stderr routing to the
//! binary wrapper.
//!
//! Plan deviation (M7 Task 4.1): `loader::load` requires concrete `parse_fn` /
//! `book_fn` / `transform_fn` closures and the M1–M6 surface does not yet ship
//! a pure-Rust parser-to-Directive path (the existing parsers either drive
//! `PyBuilder` to emit Python objects or the `MockBuilder` for unit tests).
//! Rather than building a redundant Rust-native builder this group, `run`
//! takes an injected `LoaderFn` so the binary can plug in a Python-shell-out
//! oracle and the library tests can use a synthetic in-memory loader. The
//! binary-side `bean-check` shells out to the upstream venv's Python via the
//! `BEANCOUNT_RS_PY` env var (defaulting to `python3`) so byte-parity vs
//! upstream is intrinsic, not approximated.

use std::path::{Path, PathBuf};

/// Mirrors upstream `scripts/check.py`'s click options.
#[derive(Debug, Clone)]
pub struct CheckOptions {
    pub use_cache: bool,
    pub cache_filename: Option<String>,
    pub auto: bool,
    pub verbose: bool,
    pub json_output: bool,
    /// Whether to enable hardcore validations.
    pub hardcore: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            use_cache: true,
            cache_filename: None,
            auto: false,
            verbose: false,
            json_output: false,
            hardcore: true,
        }
    }
}

/// A single rendered error message + optional file-position metadata. Mirrors
/// what `printer.format_error` would emit as one blob per error, with the
/// `filename` / `lineno` slots already extracted for JSON serialization.
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorRecord {
    pub message: String,
    pub filename: Option<PathBuf>,
    pub lineno: Option<i64>,
    /// The full pre-formatted block as it should appear on stderr — typically
    /// `<filename>:<lineno>: <message>\n\n   <entry>\n\n` from upstream's
    /// `format_error`.
    pub rendered: String,
}

/// The loader seam. Plugged in by `bean-check.rs` (Python shell-out) or by
/// unit tests (synthetic).
pub type LoaderFn<'a> = dyn Fn(&Path, &CheckOptions) -> std::io::Result<Vec<ErrorRecord>> + 'a;

/// Run bean-check on `filename`. Returns `(errors_as_text, exit_code)`.
///
/// `out` is the full text to write — either the rendered block sequence
/// (default) or a single JSON document when `opts.json_output`. Exit code is
/// `1` if any errors were collected, `0` otherwise; mirrors upstream
/// `sys.exit(1 if errors else 0)`.
pub fn run(
    filename: &Path,
    opts: &CheckOptions,
    loader_fn: &LoaderFn<'_>,
) -> std::io::Result<(String, i32)> {
    let errors = loader_fn(filename, opts)?;
    let exit_code = if errors.is_empty() { 0 } else { 1 };
    let out = if opts.json_output {
        format_json(&errors)
    } else {
        format_text(&errors)
    };
    Ok((out, exit_code))
}

/// Render an error list as the default plain-text output: each rendered block
/// concatenated, with a single trailing newline separating successive errors
/// the way upstream's `print_errors` does (`format_error(e) + '\n'` per
/// error).
fn format_text(errors: &[ErrorRecord]) -> String {
    let mut out = String::new();
    for err in errors {
        out.push_str(&err.rendered);
        if !err.rendered.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// Render an error list as `{"errors": [{...}, ...]}` JSON + trailing newline,
/// mirroring `scripts/check.py`'s `json.dump({"errors": [...]} , sys.stdout)`
/// followed by `sys.stdout.write("\n")`.
fn format_json(errors: &[ErrorRecord]) -> String {
    let entries: Vec<serde_json::Value> = errors
        .iter()
        .map(|e| {
            serde_json::json!({
                "message": e.message,
                "filename": e.filename.as_ref().map(|p| p.to_string_lossy().into_owned()),
                "lineno": e.lineno,
            })
        })
        .collect();
    let mut s = serde_json::to_string(&serde_json::json!({"errors": entries}))
        .expect("serde_json should serialize plain values");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_loader_empty(_p: &Path, _o: &CheckOptions) -> std::io::Result<Vec<ErrorRecord>> {
        Ok(Vec::new())
    }

    fn synthetic_loader_balance_fail(
        path: &Path,
        _o: &CheckOptions,
    ) -> std::io::Result<Vec<ErrorRecord>> {
        Ok(vec![ErrorRecord {
            message: "Balance failed for 'Assets:Cash'".to_string(),
            filename: Some(path.to_path_buf()),
            lineno: Some(2),
            rendered: format!(
                "{}:2: Balance failed for 'Assets:Cash': expected 100 USD != accumulated 0 USD\n",
                path.display()
            ),
        }])
    }

    #[test]
    fn test_success_zero_errors() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        writeln!(tmp, "2013-01-01 open Expenses:Restaurant").unwrap();
        writeln!(tmp, "2013-01-01 open Assets:Cash").unwrap();
        writeln!(tmp).unwrap();
        writeln!(tmp, "2014-03-02 * \"Something\"").unwrap();
        writeln!(tmp, "  Expenses:Restaurant   50.02 USD").unwrap();
        writeln!(tmp, "  Assets:Cash").unwrap();
        let (out, code) = run(tmp.path(), &CheckOptions::default(), &synthetic_loader_empty).unwrap();
        assert_eq!(code, 0);
        assert_eq!(out, "");
    }

    #[test]
    fn test_fail_balance_assertion() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        writeln!(tmp, "2013-01-01 open Assets:Cash").unwrap();
        writeln!(tmp, "2014-03-07 balance Assets:Cash  100 USD").unwrap();
        let (out, code) = run(
            tmp.path(),
            &CheckOptions::default(),
            &synthetic_loader_balance_fail,
        )
        .unwrap();
        assert_eq!(code, 1);
        assert!(out.contains("Balance failed"));
    }

    #[test]
    fn test_json_output_emits_well_formed_document() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        writeln!(tmp, "2013-01-01 open Assets:Cash").unwrap();
        let opts = CheckOptions {
            json_output: true,
            ..Default::default()
        };
        let (out, code) = run(tmp.path(), &opts, &synthetic_loader_balance_fail).unwrap();
        assert_eq!(code, 1);
        assert!(out.ends_with('\n'));
        let v: serde_json::Value = serde_json::from_str(out.trim_end()).unwrap();
        let arr = v.get("errors").and_then(|e| e.as_array()).unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["lineno"], 2);
        assert_eq!(arr[0]["message"], "Balance failed for 'Assets:Cash'");
    }

    #[test]
    fn test_json_output_zero_errors_renders_empty_array() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        use std::io::Write;
        writeln!(tmp, "2013-01-01 open Assets:Cash").unwrap();
        let opts = CheckOptions {
            json_output: true,
            ..Default::default()
        };
        let (out, code) = run(tmp.path(), &opts, &synthetic_loader_empty).unwrap();
        assert_eq!(code, 0);
        let v: serde_json::Value = serde_json::from_str(out.trim_end()).unwrap();
        assert_eq!(v.get("errors").and_then(|e| e.as_array()).unwrap().len(), 0);
    }
}
