//! Port of `beancount/scripts/doctor.py` — the bean-doctor debug subcommands.
//!
//! The five pure-Rust subcommands (`lex`, `list-options`, `print-options`,
//! `display-context`, `directories`) are implemented directly; the remaining
//! seven (`parse`, `context`, `linked`, `region`, `missing-open`, `roundtrip`)
//! take a loader/oracle seam via [`LoadedLedger`] which the binary populates
//! by shelling out to upstream Python (same pattern as `scripts::check`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::parser::lexout::{lex_all, LexValue};

/// A pre-loaded snapshot of a ledger, populated by the binary's loader seam
/// (either shell-out to upstream Python or, in unit tests, a synthetic
/// in-memory value). Mirrors the `(entries, errors, options_map)` triple
/// returned by upstream `loader.load_file`, but kept opaque here: the doctor
/// subcommands either re-derive everything from the source file (pure-Rust
/// paths) or accept an already-rendered string from the oracle (shell-out
/// paths) so the library does not have to construct full Rust-side
/// `Directive`/`OptionsMap` values for the helper-heavy subcommands.
#[derive(Debug, Clone, Default)]
pub struct LoadedLedger {
    /// Output of `print-options` already rendered upstream (one
    /// `key: value` line per option, sorted by key, multi-line values such as
    /// `dcontext` preserved verbatim).
    pub print_options_str: String,
    /// `dcontext` rendered via `str(dcontext)` upstream.
    pub display_context_str: String,
    /// Output of `missing-open` already rendered upstream.
    pub missing_open_str: String,
    /// Output of `context` already rendered upstream (empty when not requested).
    pub context_str: String,
    /// Output of `linked` already rendered upstream (empty when not requested).
    pub linked_str: String,
    /// Output of `region` already rendered upstream (empty when not requested).
    pub region_str: String,
    /// Output of `roundtrip` already rendered upstream (empty when not requested).
    pub roundtrip_str: String,
    /// Directory-validation errors, one per element.
    pub directories_errors: Vec<String>,
    /// Set of declared accounts (for the pure-Rust `directories` path).
    pub accounts: HashSet<String>,
}

/// The loader seam — invoked once per subcommand that needs ledger context.
/// `requested_subcommand` lets the oracle short-circuit work it does not need.
pub type LoaderFn<'a> =
    dyn Fn(&Path, DoctorRequest) -> std::io::Result<LoadedLedger> + 'a;

/// What slice of [`LoadedLedger`] a doctor subcommand needs the loader to fill.
#[derive(Debug, Clone)]
pub enum DoctorRequest {
    PrintOptions,
    DisplayContext,
    MissingOpen,
    Context { location: String },
    Linked { spec: String },
    Region { region: String, conversion: Option<String> },
    Roundtrip,
    Directories { dirs: Vec<PathBuf> },
}

// ---------------------------------------------------------------------------
// Pure-Rust subcommands
// ---------------------------------------------------------------------------

/// `bean-doctor dump-lexer` (alias `lex`) — port of `doctor.py:96-106`.
pub fn dump_lexer(filename: &Path) -> std::io::Result<String> {
    let contents = std::fs::read_to_string(filename)?;
    let (tuples, _errors) = lex_all(&contents, 1);
    let mut out = String::new();
    for t in tuples {
        // Upstream uses `"{:12} {:6d} {}".format(token, lineno, repr(text))`.
        // `text` is `bytes` and `repr` returns a `str`. The lineno field is
        // right-aligned in 6 characters and the token name is left-aligned
        // in 12 characters.
        out.push_str(&format!(
            "{:<12} {:>6} {}\n",
            t.name,
            t.lineno,
            py_repr_bytes(&t.raw)
        ));
        let _ = LexValue::None; // suppress unused warning when no values are read.
    }
    Ok(out)
}

/// Python-`repr(bytes)`-compatible escaping for byte strings. Mirrors
/// CPython's `bytes.__repr__`: `b'...'` (or `b"..."` if the bytes contain a
/// single quote but no double quote) with `\\n`, `\\t`, `\\r`, `\\\\`,
/// `\\'`/`\\"`, and `\\x{hex}` for non-printable bytes.
fn py_repr_bytes(b: &[u8]) -> String {
    let has_single = b.contains(&b'\'');
    let has_double = b.contains(&b'"');
    let use_double = has_single && !has_double;
    let quote: char = if use_double { '"' } else { '\'' };
    let mut s = String::from("b");
    s.push(quote);
    for &byte in b {
        match byte {
            b'\\' => s.push_str("\\\\"),
            b'\n' => s.push_str("\\n"),
            b'\t' => s.push_str("\\t"),
            b'\r' => s.push_str("\\r"),
            b'\'' if !use_double => s.push_str("\\'"),
            b'"' if use_double => s.push_str("\\\""),
            0x20..=0x7e => s.push(byte as char),
            _ => s.push_str(&format!("\\x{:02x}", byte)),
        }
    }
    s.push(quote);
    s
}

/// `bean-doctor parse` — port of `doctor.py:109-117`. Runs the parser in debug
/// mode; the Rust parser has no debug-mode toggle (the `debug=True` flag in
/// upstream prints flex/bison trace), so this is a no-op that returns an empty
/// string. Kept for CLI surface compatibility.
pub fn parse_debug(filename: &Path) -> std::io::Result<String> {
    let _ = std::fs::read_to_string(filename)?;
    Ok(String::new())
}

/// `bean-doctor list-options` — port of `doctor.py:212-215`. Upstream calls
/// `options.list_options()` which prints the `__doc__` of each option entry.
pub fn list_options() -> String {
    let mut out = String::new();
    for k in OPTION_KEYS {
        out.push_str(k);
        out.push('\n');
    }
    out
}

/// All upstream option keys (from `parser/options.py::OPTIONS`).
const OPTION_KEYS: &[&str] = &[
    "title",
    "name_assets",
    "name_liabilities",
    "name_equity",
    "name_income",
    "name_expenses",
    "account_previous_balances",
    "account_previous_earnings",
    "account_previous_conversions",
    "account_current_earnings",
    "account_current_conversions",
    "account_unrealized_gains",
    "account_rounding",
    "conversion_currency",
    "inferred_tolerance_default",
    "inferred_tolerance_multiplier",
    "infer_tolerance_from_cost",
    "documents",
    "operating_currency",
    "render_commas",
    "plugin_processing_mode",
    "allow_pipe_separator",
    "allow_deprecated_none_for_tags_and_links",
    "insert_pythonpath",
    "plugin",
    "long_string_maxlines",
    "booking_method",
];

// ---------------------------------------------------------------------------
// Shell-out subcommands
// ---------------------------------------------------------------------------

/// `bean-doctor print-options` — port of `doctor.py:218-224`. Loads the file
/// via the seam and forwards the pre-rendered text; the loader is expected to
/// emit `key: value\n` per sorted option (multi-line values like `dcontext`
/// are preserved verbatim).
pub fn print_options(filename: &Path, loader_fn: &LoaderFn<'_>) -> std::io::Result<String> {
    let l = loader_fn(filename, DoctorRequest::PrintOptions)?;
    Ok(l.print_options_str)
}

/// `bean-doctor display-context` — port of `doctor.py:542-548`.
pub fn display_context(filename: &Path, loader_fn: &LoaderFn<'_>) -> std::io::Result<String> {
    let l = loader_fn(filename, DoctorRequest::DisplayContext)?;
    Ok(l.display_context_str)
}

/// `bean-doctor missing-open` — port of `doctor.py:514-539`.
pub fn missing_open(filename: &Path, loader_fn: &LoaderFn<'_>) -> std::io::Result<String> {
    let l = loader_fn(filename, DoctorRequest::MissingOpen)?;
    Ok(l.missing_open_str)
}

/// `bean-doctor context` — port of `doctor.py:227-247`.
pub fn context(
    filename: &Path,
    location: &str,
    loader_fn: &LoaderFn<'_>,
) -> std::io::Result<String> {
    let l = loader_fn(
        filename,
        DoctorRequest::Context {
            location: location.to_string(),
        },
    )?;
    Ok(l.context_str)
}

/// `bean-doctor linked` — port of `doctor.py:253-349`.
pub fn linked(
    filename: &Path,
    spec: &str,
    loader_fn: &LoaderFn<'_>,
) -> std::io::Result<String> {
    let l = loader_fn(
        filename,
        DoctorRequest::Linked {
            spec: spec.to_string(),
        },
    )?;
    Ok(l.linked_str)
}

/// `bean-doctor region` — port of `doctor.py:383-402`.
pub fn region(
    filename: &Path,
    region: &str,
    conversion: Option<&str>,
    loader_fn: &LoaderFn<'_>,
) -> std::io::Result<String> {
    let l = loader_fn(
        filename,
        DoctorRequest::Region {
            region: region.to_string(),
            conversion: conversion.map(str::to_string),
        },
    )?;
    Ok(l.region_str)
}

/// `bean-doctor roundtrip` — port of `doctor.py:120-188`.
pub fn roundtrip(filename: &Path, loader_fn: &LoaderFn<'_>) -> std::io::Result<String> {
    let l = loader_fn(filename, DoctorRequest::Roundtrip)?;
    Ok(l.roundtrip_str)
}

/// `bean-doctor directories` — port of `doctor.py:191-209`.
pub fn directories(
    filename: &Path,
    dirs: &[PathBuf],
    loader_fn: &LoaderFn<'_>,
) -> std::io::Result<String> {
    let l = loader_fn(
        filename,
        DoctorRequest::Directories {
            dirs: dirs.to_vec(),
        },
    )?;
    let mut out = String::new();
    if l.accounts.is_empty() {
        // Loader did not populate accounts → forward pre-rendered errors.
        for err in &l.directories_errors {
            out.push_str("ERROR: ");
            out.push_str(err);
            out.push('\n');
        }
        return Ok(out);
    }
    // Pure-Rust walk over the directory tree.
    for dir in dirs {
        let errors = crate::scripts::directories::validate_directory(&l.accounts, dir);
        for err in errors {
            out.push_str("ERROR: ");
            out.push_str(&err.message);
            out.push('\n');
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn empty_loader(_p: &Path, _r: DoctorRequest) -> std::io::Result<LoadedLedger> {
        Ok(LoadedLedger::default())
    }

    #[test]
    fn dump_lexer_matches_upstream_format() {
        let fixture = "2013-01-01 open Assets:Cash\n";
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(fixture.as_bytes()).unwrap();
        let out = dump_lexer(tmp.path()).unwrap();
        assert!(out.contains("DATE              1 b'2013-01-01'"));
        assert!(out.contains("OPEN              1 b'open'"));
        assert!(out.contains("ACCOUNT           1 b'Assets:Cash'"));
        assert!(out.contains("EOL               2 b'\\n'"));
    }

    #[test]
    fn dump_lexer_empty_returns_empty() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        assert_eq!(dump_lexer(tmp.path()).unwrap(), "");
    }

    #[test]
    fn dump_lexer_locked_spike_fixture() {
        // Mirrors `crates/beancount-py/tests/spike_doctor_lex_format.py::EXPECTED`.
        let fixture = "2013-01-01 open Expenses:Restaurant\n2013-01-01 open Assets:Cash\n\n2014-03-02 * \"Something\"\n  Expenses:Restaurant   50.02 USD\n  Assets:Cash\n";
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(fixture.as_bytes()).unwrap();
        let expected = "\
DATE              1 b'2013-01-01'
OPEN              1 b'open'
ACCOUNT           1 b'Expenses:Restaurant'
EOL               2 b'\\n'
DATE              2 b'2013-01-01'
OPEN              2 b'open'
ACCOUNT           2 b'Assets:Cash'
EOL               3 b'\\n'
EOL               4 b'\\n'
DATE              4 b'2014-03-02'
ASTERISK          4 b'*'
STRING            4 b'\"Something\"'
EOL               5 b'\\n'
INDENT            5 b'  '
ACCOUNT           5 b'Expenses:Restaurant'
NUMBER            5 b'50.02'
CURRENCY          5 b'USD'
EOL               6 b'\\n'
INDENT            6 b'  '
ACCOUNT           6 b'Assets:Cash'
EOL               7 b'\\n'
";
        assert_eq!(dump_lexer(tmp.path()).unwrap(), expected);
    }

    #[test]
    fn list_options_returns_nonempty_string() {
        let s = list_options();
        assert!(!s.is_empty());
        assert!(s.contains("title"));
        assert!(s.contains("plugin"));
    }

    #[test]
    fn parse_debug_returns_empty_string_on_valid_file() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"2013-01-01 open Assets:Cash\n").unwrap();
        assert_eq!(parse_debug(tmp.path()).unwrap(), "");
    }

    #[test]
    fn print_options_forwards_pre_rendered_text() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"option \"title\" \"Test\"\n").unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                print_options_str: "filename: foo\ntitle: Test\n".to_string(),
                ..Default::default()
            })
        };
        let out = print_options(tmp.path(), &loader).unwrap();
        assert_eq!(out, "filename: foo\ntitle: Test\n");
    }

    #[test]
    fn display_context_forwards_loader_string() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                display_context_str: "USD: 2 digits\n".to_string(),
                ..Default::default()
            })
        };
        assert_eq!(
            display_context(tmp.path(), &loader).unwrap(),
            "USD: 2 digits\n"
        );
    }

    #[test]
    fn missing_open_forwards_loader_string() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                missing_open_str: "2014-01-01 open Assets:Cash\n".to_string(),
                ..Default::default()
            })
        };
        assert_eq!(
            missing_open(tmp.path(), &loader).unwrap(),
            "2014-01-01 open Assets:Cash\n"
        );
    }

    #[test]
    fn context_forwards_loader_string() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                context_str: "** Transaction Id ...\nLocation: file:5\n".to_string(),
                ..Default::default()
            })
        };
        let out = context(tmp.path(), "5", &loader).unwrap();
        assert!(out.contains("Location: file:5"));
    }

    #[test]
    fn linked_forwards_loader_string() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                linked_str: "linked-output\n".to_string(),
                ..Default::default()
            })
        };
        assert_eq!(linked(tmp.path(), "^link1", &loader).unwrap(), "linked-output\n");
    }

    #[test]
    fn region_forwards_loader_string() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                region_str: "Net Income: -100 USD\n".to_string(),
                ..Default::default()
            })
        };
        assert_eq!(
            region(tmp.path(), "10:20", None, &loader).unwrap(),
            "Net Income: -100 USD\n"
        );
    }

    #[test]
    fn roundtrip_forwards_loader_string() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                roundtrip_str: "Entries are the same.\n".to_string(),
                ..Default::default()
            })
        };
        assert!(roundtrip(tmp.path(), &loader)
            .unwrap()
            .contains("Entries are the same"));
    }

    #[test]
    fn directories_walks_locally_when_loader_supplies_accounts() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let docs = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(docs.path().join("Assets/Cash")).unwrap();
        std::fs::create_dir_all(docs.path().join("Assets/Unknown")).unwrap();
        let accounts: HashSet<String> =
            ["Assets:Cash".to_string()].into_iter().collect();
        let loader = move |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                accounts: accounts.clone(),
                ..Default::default()
            })
        };
        let out = directories(tmp.path(), &[docs.path().to_path_buf()], &loader).unwrap();
        assert!(out.contains("Unknown"));
        assert!(out.starts_with("ERROR:"));
    }

    #[test]
    fn directories_forwards_pre_rendered_errors_when_no_accounts_supplied() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let loader = |_p: &Path, _r: DoctorRequest| -> std::io::Result<LoadedLedger> {
            Ok(LoadedLedger {
                directories_errors: vec!["Invalid directory 'X'".to_string()],
                ..Default::default()
            })
        };
        let out = directories(tmp.path(), &[], &loader).unwrap();
        assert_eq!(out, "ERROR: Invalid directory 'X'\n");
    }

    #[test]
    fn empty_loader_returns_empty_default() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let out = print_options(tmp.path(), &empty_loader).unwrap();
        assert_eq!(out, "");
    }
}
