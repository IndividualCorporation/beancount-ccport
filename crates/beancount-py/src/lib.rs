//! PyO3 facade. Builds the `_parser` Python extension module that drops in
//! at `../beancount/beancount/parser/_parser*.so`.

// `#[pyfunction]` / `#[pymethods]` macro expansion injects `.into()` calls on
// `PyResult`'s already-`PyErr` error type. Clippy flags every wrapped function
// as a useless conversion. We can't fix it without patching pyo3, so we allow
// it crate-wide here. (M8 Group 4.)
#![allow(clippy::useless_conversion)]

use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple};

use beancount::parser::builder::BuilderTrait;
use beancount::parser::layout::Layout;
use beancount::parser::lexout::{lex_all, LexValue};
use beancount::parser::parser::grammar;
use beancount::parser::py_builder::PyBuilder;

#[pyclass]
struct Parser {
    /// Held to satisfy upstream's refcount expectations on `_parser.Parser`.
    builder: Py<PyAny>,
    /// Cached references to the most recent file and filename, mirroring the
    /// C parser's `self->file` and `self->filename` slots. The Python-side
    /// `TestReferenceCounting` tests assert specific refcounts on these.
    last_file: std::sync::Mutex<Option<Py<PyAny>>>,
    last_filename: std::sync::Mutex<Option<Py<PyAny>>>,
    /// Most-recent parse-time Rust `DisplayContext` accumulator. Populated
    /// at end of `parse()` (M6 Group 8 — retires M3 deferred item #2). The
    /// Python builder's own dcontext is unchanged at the seam; this is a
    /// parallel store consumable by the Rust loader.
    last_dcontext: std::sync::Mutex<Option<beancount::core::display_context::DisplayContext>>,
    #[allow(dead_code)]
    debug: bool,
}

#[pymethods]
impl Parser {
    #[new]
    #[pyo3(signature = (builder, debug=false))]
    fn new(builder: Py<PyAny>, debug: bool) -> Self {
        Self {
            builder,
            last_file: std::sync::Mutex::new(None),
            last_filename: std::sync::Mutex::new(None),
            last_dcontext: std::sync::Mutex::new(None),
            debug,
        }
    }

    /// Parse `file` (any object with a `read()` returning bytes or str). Reads
    /// fully into memory, then drives `Layout` + lalrpop.
    ///
    /// Mirrors `_parser.pyi::Parser.parse(file, filename=None, lineno=1)`.
    /// Upstream's C parser streams via `YY_INPUT/pyfile_read_into`; for M1 we
    /// read all-at-once and revisit if real ledgers reveal memory pressure.
    #[pyo3(signature = (file, filename=None, lineno=1))]
    fn parse(
        &self,
        py: Python<'_>,
        file: Py<PyAny>,
        filename: Option<Py<PyAny>>,
        lineno: i32,
    ) -> PyResult<()> {
        let fname = filename_for(py, &file, filename.as_ref());
        let fname_obj = filename_pyobj(py, &file, filename.as_ref());
        // Stash file & filename to satisfy refcount expectations from upstream
        // tests; happens before any potential early-return so the slots are
        // populated even if `file.read()` raises.
        *self.last_file.lock().unwrap() = Some(file.clone_ref(py));
        if let Some(n) = fname_obj.as_ref() {
            *self.last_filename.lock().unwrap() = Some(n.clone_ref(py));
        }
        let s = match read_to_string_or_lexer_error(py, &file, &self.builder, &fname, lineno) {
            Some(s) => s,
            None => return Ok(()),
        };

        let builder_bound = self.builder.bind(py).clone();
        let mut pb = PyBuilder::new(py, builder_bound)?;
        let parser = grammar::FileParser::new();
        // Drain layout (lexer) errors into builder.build_lexer_error before
        // feeding tokens to lalrpop — upstream's flex/bison pipeline
        // accumulates lexer errors and keeps going, so we mirror that. If
        // we let layout errors propagate as lalrpop User errors, the entire
        // parse aborts (the upstream behavior is to recover and continue).
        let mut layout = Layout::with_lineno(&s, lineno);
        let toks: Vec<_> = (&mut layout)
            .filter_map(|r| match r {
                Ok(t) => Some(t),
                Err(e) => {
                    // Extend the error span up to the next whitespace, the
                    // way upstream's INVALID state does, so the diagnostic
                    // shows the full bad token (e.g. `Assets:signals`).
                    let mut end = e.span.end;
                    let bytes = s.as_bytes();
                    while end < bytes.len() {
                        let b = bytes[end];
                        if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                            break;
                        }
                        end += 1;
                    }
                    let raw = &bytes[e.span.start..end];
                    let display = String::from_utf8_lossy(raw);
                    let msg = match e.kind.kind {
                        beancount::parser::lexer::LexErrorKind::BadDate => {
                            bad_date_message(&display)
                        }
                        beancount::parser::lexer::LexErrorKind::BadNumber => {
                            format!("Invalid number: {}", display)
                        }
                        beancount::parser::lexer::LexErrorKind::BadString => {
                            format!("Invalid string: {}", display)
                        }
                        beancount::parser::lexer::LexErrorKind::InvalidToken => {
                            format!("Invalid token: '{}'", display)
                        }
                    };
                    pb.build_lexer_error(&fname, e.lineno, &msg);
                    None
                }
            })
            .collect();
        // Forward the layout's recorded lexer errors (Key-not-followed-by-`:`
        // bare lowercase identifiers, etc.) before driving lalrpop. These
        // are reported as lexer errors rather than User parse errors
        // because lalrpop's `<e:!>` recovery cannot resume past User
        // errors — see `parser/layout.rs` for the rewriting rationale.
        for (ln, msg) in std::mem::take(&mut layout.recorded_errors) {
            pb.build_lexer_error(&fname, ln, &msg);
        }
        if let Err(e) = parser.parse(&mut pb, &fname, toks.into_iter().map(Ok)) {
            let msg = beancount::parser::parser::grammar_error_message(&e);
            let line = match &e {
                lalrpop_util::ParseError::InvalidToken { location } => *location,
                lalrpop_util::ParseError::UnrecognizedEof { location, .. } => *location,
                lalrpop_util::ParseError::UnrecognizedToken { token: (l, _, _), .. } => *l,
                lalrpop_util::ParseError::ExtraToken { token: (l, _, _) } => *l,
                lalrpop_util::ParseError::User { error } => error.lineno,
            };
            pb.build_grammar_error(&fname, line, &msg);
        }
        *self.last_dcontext.lock().unwrap() = Some(pb.dcontext().clone());
        // Mirror upstream: the C parser's `store_result` writes
        // `builder.options["filename"]` using the original Python filename
        // object (not a freshly-allocated str). Our `BuilderTrait::store_result`
        // crosses the FFI with `&str`, which Python wraps in a brand-new
        // PyString — that loses the identity required by
        // `TestReferenceCounting::test_parser_parse`. Re-write the slot here
        // with the actual Python object so `sys.getrefcount(name)` sees the
        // options-dict reference.
        if let Some(n) = fname_obj.as_ref() {
            let _ = set_options_filename(py, &self.builder, n);
        }
        Ok(())
    }

    /// Expose the live Rust-side `DisplayContext` accumulated during the most
    /// recent `parse()` call as a Python `DisplayContext`. Returns `None`
    /// before any parse has run. Used by `test_dcontext_live_parse.py` to
    /// verify the parse-time accumulator (M6 Group 8).
    fn _rust_dcontext(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        match &*self.last_dcontext.lock().unwrap() {
            Some(dc) => beancount::parser::core_convert::display_context_to_py(py, dc),
            None => Ok(py.None()),
        }
    }

    /// Lex-only entry point used by `beancount.parser.lexer.lex_iter`.
    /// Yields tuples of `(token_name_str, lineno, raw_bytes, value_or_None)`.
    ///
    /// Returns a `LexIterator` (not a `list`) so the returned object holds a
    /// strong ref to `self`. `TestReferenceCounting::test_parser_lex` asserts
    /// `sys.getrefcount(parser) == 3` after `iterator = parser.lex(f)`; that
    /// extra ref comes from the iterator's owning `Py<Parser>` slot.
    #[pyo3(signature = (file, filename=None, lineno=1))]
    fn lex<'py>(
        slf: Py<Self>,
        py: Python<'py>,
        file: Py<PyAny>,
        filename: Option<Py<PyAny>>,
        lineno: i32,
    ) -> PyResult<Py<LexIterator>> {
        let this = slf.borrow(py);
        let fname = filename_for(py, &file, filename.as_ref());
        let fname_obj = filename_pyobj(py, &file, filename.as_ref());
        *this.last_file.lock().unwrap() = Some(file.clone_ref(py));
        if let Some(n) = fname_obj.as_ref() {
            *this.last_filename.lock().unwrap() = Some(n.clone_ref(py));
        }
        let builder_pyobj = this.builder.clone_ref(py);
        drop(this);

        let tuples_list = PyList::empty(py);
        let s = match read_to_string_or_lexer_error(py, &file, &builder_pyobj, &fname, lineno) {
            Some(s) => s,
            None => {
                return Py::new(
                    py,
                    LexIterator {
                        _parser: slf,
                        tuples: tuples_list.unbind(),
                        index: std::sync::Mutex::new(0),
                    },
                );
            }
        };

        let (tuples, errors) = lex_all(&s, lineno);

        // Surface lexer errors back to the builder.
        for (ln, msg) in &errors {
            let _ = builder_pyobj
                .bind(py)
                .call_method1("build_lexer_error", (fname.as_str(), *ln, msg.as_str()));
        }

        let decimal_mod = py.import("decimal")?;
        let decimal_type = decimal_mod.getattr("Decimal")?;
        let datetime_mod = py.import("datetime")?;
        let date_type = datetime_mod.getattr("date")?;

        for t in tuples {
            let name = PyString::new(py, t.name).into_any();
            let ln = t.lineno;
            let raw = PyBytes::new(py, &t.raw).into_any();
            let value: Bound<'py, PyAny> = match t.value {
                LexValue::None => py.None().into_bound(py),
                LexValue::String(s) => PyString::new(py, &s).into_any(),
                LexValue::Number(d) => decimal_type.call1((d.to_string(),))?,
                LexValue::Date(d) => {
                    date_type.call1((
                        chrono::Datelike::year(&d),
                        chrono::Datelike::month(&d) as u8,
                        chrono::Datelike::day(&d) as u8,
                    ))?
                }
            };
            let tup = PyTuple::new(py, [name, ln.into_pyobject(py).unwrap().into_any(), raw, value])?;
            tuples_list.append(tup)?;
        }
        Py::new(
            py,
            LexIterator {
                _parser: slf,
                tuples: tuples_list.unbind(),
                index: std::sync::Mutex::new(0),
            },
        )
    }
}

/// Iterator returned by `Parser.lex`. Holds a strong ref to the originating
/// `Parser` so that upstream's `TestReferenceCounting::test_parser_lex`
/// observes the expected `sys.getrefcount(parser) == 3` after
/// `iterator = parser.lex(f)`. Token tuples are pre-built into a `PyList`
/// because our `lex_all` runs eagerly — the iterator just walks it.
#[pyclass]
struct LexIterator {
    _parser: Py<Parser>,
    tuples: Py<PyList>,
    index: std::sync::Mutex<usize>,
}

#[pymethods]
impl LexIterator {
    fn __iter__(slf: Py<Self>) -> Py<Self> {
        slf
    }

    fn __next__(&self, py: Python<'_>) -> Option<Py<PyAny>> {
        let mut i = self.index.lock().unwrap();
        let list = self.tuples.bind(py);
        if *i >= list.len() {
            return None;
        }
        let item = list.get_item(*i).ok()?;
        *i += 1;
        Some(item.unbind())
    }
}

/// Resolve the Python object that should be used as the filename in the
/// `Parser.last_filename` slot. Mirrors upstream's `yylex_initialize`: if the
/// caller passed an explicit non-None `filename=`, use that object directly;
/// otherwise fall back to `file.name` (the actual attribute object, not its
/// string conversion). Returns `None` if neither is available.
fn filename_pyobj(
    py: Python<'_>,
    file: &Py<PyAny>,
    override_name: Option<&Py<PyAny>>,
) -> Option<Py<PyAny>> {
    if let Some(n) = override_name {
        let nb = n.bind(py);
        if !nb.is_none() {
            return Some(n.clone_ref(py));
        }
    }
    file.bind(py).getattr("name").ok().map(|a| a.unbind())
}

/// Write the original Python filename object into `builder.options["filename"]`.
/// Mirrors upstream's `store_result` (`grammar.py:251`), which sets the slot to
/// the Py<PyAny> passed by the C parser rather than a freshly-allocated PyString.
/// `TestReferenceCounting::test_parser_parse` checks that the dict holds the
/// same object as `name`, so identity (not just equality) matters here.
fn set_options_filename(py: Python<'_>, builder: &Py<PyAny>, fname: &Py<PyAny>) -> PyResult<()> {
    let bb = builder.bind(py);
    let options = bb.getattr("options")?;
    let dict = options.cast::<PyDict>()?;
    dict.set_item("filename", fname.bind(py))?;
    Ok(())
}

fn filename_for(py: Python<'_>, file: &Py<PyAny>, override_name: Option<&Py<PyAny>>) -> String {
    if let Some(n) = override_name {
        let nb = n.bind(py);
        if nb.is_none() {
            // None → fall through.
        } else if let Ok(s) = nb.extract::<String>() {
            return s;
        } else if let Ok(s) = nb.str() {
            return s.to_string();
        }
    }
    if let Ok(name) = file.bind(py).getattr("name") {
        if let Ok(s) = name.extract::<String>() {
            return s;
        }
        return name.str().map(|s| s.to_string()).unwrap_or_default();
    }
    "<string>".to_string()
}

/// Read `file.read()`. On UTF-8 failure, record a lexer error via the
/// builder and return `None` so the caller can short-circuit. Matches
/// upstream's "decode errors are reported, not raised" behavior.
fn read_to_string_or_lexer_error(
    py: Python<'_>,
    file: &Py<PyAny>,
    builder: &Py<PyAny>,
    filename: &str,
    lineno: i32,
) -> Option<String> {
    let buf = match file.call_method0(py, "read") {
        Ok(v) => v,
        Err(_) => return None,
    };
    let buf_bound = buf.bind(py);
    if let Ok(b) = buf_bound.cast::<PyBytes>() {
        match std::str::from_utf8(b.as_bytes()) {
            Ok(s) => Some(s.to_owned()),
            Err(e) => {
                let msg = format!(
                    "UnicodeDecodeError: 'utf-8' codec can't decode byte at position {}: {}",
                    e.valid_up_to(),
                    e,
                );
                let _ = builder
                    .bind(py)
                    .call_method1("build_lexer_error", (filename, lineno, msg));
                None
            }
        }
    } else if let Ok(py_s) = buf_bound.cast::<PyString>() {
        Some(py_s.to_cow().ok()?.into_owned())
    } else {
        let _ = builder.bind(py).call_method1(
            "build_lexer_error",
            (filename, lineno, "file.read() must return bytes or str"),
        );
        None
    }
}

fn bad_date_message(raw: &str) -> String {
    let sep_ch = if raw.contains('-') { '-' } else { '/' };
    let parts: Vec<&str> = raw.split(sep_ch).collect();
    if parts.len() == 3 {
        let m: Option<u32> = parts[1].parse().ok();
        let d: Option<u32> = parts[2].parse().ok();
        if let Some(mv) = m {
            if !(1..=12).contains(&mv) {
                return format!("month must be in 1..12: {}", raw);
            }
        }
        if let Some(dv) = d {
            if !(1..=31).contains(&dv) {
                return format!("day is out of range for month: {}", raw);
            }
        }
    }
    format!("Invalid date: {}", raw)
}

// ---------------------------------------------------------------------------
// M2 Group 5: booking_convert round-trip test helpers. Exposed as
// `_test_*` for the pytest in `crates/beancount-py/tests/test_booking_convert.py`.
// Carry no production-path callers; kept on the cdylib so they reach Python.
// ---------------------------------------------------------------------------

use beancount::parser::booking_convert as bc;

#[pyfunction]
fn _test_decimal_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let d = bc::py_decimal_to_decimal(py, &x)?;
    bc::decimal_to_py_decimal(py, d)
}

#[pyfunction]
fn _test_missing_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let n = bc::py_to_number(py, &x)?;
    bc::number_to_py(py, n)
}

#[pyfunction]
fn _test_date_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let nd = bc::py_date_to_naive(py, &x)?;
    bc::naive_to_py_date(py, nd)
}

#[pyfunction]
fn _test_amount_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let a = bc::py_to_amount(py, &x)?;
    bc::amount_to_py(py, &a)
}

#[pyfunction]
fn _test_cost_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let c = bc::py_to_cost(py, &x)?;
    bc::cost_to_py(py, &c)
}

#[pyfunction]
fn _test_costspec_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let cs = bc::py_to_costspec(py, &x)?;
    bc::costspec_to_py(py, &cs)
}

#[pyfunction]
fn _test_position_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let p = bc::py_to_position(py, &x)?;
    bc::position_to_py(py, &p)
}

#[pyfunction]
fn _test_posting_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let p = bc::py_to_posting(py, &x)?;
    bc::posting_to_py(py, &p)
}

#[pyfunction]
fn _test_inventory_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let inv = bc::py_to_inventory(py, &x)?;
    bc::inventory_to_py(py, &inv)
}

#[pyfunction]
fn _test_booking_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let b = bc::py_to_booking(py, &x)?;
    bc::booking_to_py(py, b)
}

// ---------------------------------------------------------------------------
// M3 Group 8: core_convert round-trip test helpers. Exposed as `_test_*` for
// the pytest in `crates/beancount-py/tests/test_core_convert.py`.
// ---------------------------------------------------------------------------

use beancount::parser::core_convert as cc;

#[pyfunction]
fn _test_meta_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let m = cc::py_to_meta(py, x.bind(py))?;
    cc::meta_to_py(py, &m)
}

#[pyfunction]
fn _test_open_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let o = cc::py_to_open(py, x.bind(py))?;
    cc::open_to_py(py, &o)
}

#[pyfunction]
fn _test_close_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let c = cc::py_to_close(py, x.bind(py))?;
    cc::close_to_py(py, &c)
}

#[pyfunction]
fn _test_commodity_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let c = cc::py_to_commodity(py, x.bind(py))?;
    cc::commodity_to_py(py, &c)
}

#[pyfunction]
fn _test_pad_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let p = cc::py_to_pad(py, x.bind(py))?;
    cc::pad_to_py(py, &p)
}

#[pyfunction]
fn _test_balance_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let b = cc::py_to_balance(py, x.bind(py))?;
    cc::balance_to_py(py, &b)
}

#[pyfunction]
fn _test_note_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let n = cc::py_to_note(py, x.bind(py))?;
    cc::note_to_py(py, &n)
}

#[pyfunction]
fn _test_event_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let e = cc::py_to_event(py, x.bind(py))?;
    cc::event_to_py(py, &e)
}

#[pyfunction]
fn _test_query_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let q = cc::py_to_query(py, x.bind(py))?;
    cc::query_to_py(py, &q)
}

#[pyfunction]
fn _test_price_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let p = cc::py_to_price(py, x.bind(py))?;
    cc::price_to_py(py, &p)
}

#[pyfunction]
fn _test_document_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let d = cc::py_to_document(py, x.bind(py))?;
    cc::document_to_py(py, &d)
}

#[pyfunction]
fn _test_custom_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let c = cc::py_to_custom(py, x.bind(py))?;
    cc::custom_to_py(py, &c)
}

#[pyfunction]
fn _test_posting_data_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let p = cc::py_to_posting_data(py, x.bind(py))?;
    cc::posting_data_to_py(py, &p)
}

#[pyfunction]
fn _test_transaction_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let t = cc::py_to_transaction(py, x.bind(py))?;
    cc::transaction_to_py(py, &t)
}

#[pyfunction]
fn _test_directive_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let d = cc::py_to_directive(py, x.bind(py))?;
    cc::directive_to_py(py, &d)
}

#[pyfunction]
fn _test_directive_list_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let list: &Bound<'_, pyo3::types::PyList> = x.bind(py).cast()?;
    let ds = cc::py_to_directive_list(py, list)?;
    cc::directive_list_to_py(py, &ds)
}

#[pyfunction]
fn _test_account_types_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let a = cc::py_to_account_types(py, x.bind(py))?;
    cc::account_types_to_py(py, &a)
}

#[pyfunction]
fn _test_price_map_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let pm = cc::py_to_price_map(py, x.bind(py))?;
    cc::price_map_to_py(py, &pm)
}

#[pyfunction]
fn _test_display_context_roundtrip(py: Python<'_>, x: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let dc = cc::py_to_display_context(py, x.bind(py))?;
    cc::display_context_to_py(py, &dc)
}

#[pyfunction]
#[pyo3(signature = (x, exclude_meta=false))]
fn _test_hash_entry(py: Python<'_>, x: Py<PyAny>, exclude_meta: bool) -> PyResult<String> {
    let d = cc::py_to_directive(py, x.bind(py))?;
    Ok(beancount::core::compare::hash_entry(&d, exclude_meta))
}

// ---------------------------------------------------------------------------
// M2 Group 8: `_parser.book(entries, options_map, initial_balances=None)`.
// Mirror of upstream `beancount.parser.booking.book`. The Python-side
// `_parser_bootstrap` shim monkey-patches `beancount.parser.booking.book` to
// this function so the loader routes through the Rust pipeline.
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (entries, options_map, initial_balances=None))]
fn book(
    py: Python<'_>,
    entries: Py<PyAny>,
    options_map: Py<PyAny>,
    initial_balances: Option<Py<PyAny>>,
) -> PyResult<(Py<PyAny>, Py<PyAny>)> {
    use beancount::parser::booking as rs_booking;
    use beancount::parser::booking_convert as bc;
    use beancount::parser::booking_full::BookingTransaction;

    let rs_entries = bc::py_list_to_entries(py, &entries, &options_map)?;
    let methods = bc::collect_methods_from_open(py, &entries)?;
    let opts = bc::py_options_map(py, &options_map)?;
    let initial = match initial_balances {
        Some(b) if !b.is_none(py) => Some(bc::py_initial_balances(py, &b)?),
        _ => None,
    };

    let mut txns: Vec<BookingTransaction> = Vec::new();
    for e in &rs_entries {
        if let bc::RsEntry::Transaction(rs_txn) = e {
            txns.push(rs_txn.txn.clone());
        }
    }
    let (booked, errors) = rs_booking::book(
        txns,
        &methods,
        opts.default_method,
        initial,
        &opts.tolerances,
    );

    let py_entries = bc::entries_to_py_list(py, &rs_entries, &booked)?;
    let py_errors = bc::errors_to_py(py, &errors, &rs_entries)?;
    Ok((py_entries, py_errors))
}

// ---------------------------------------------------------------------------
// M4 Group 6: `_parser._load(sources, log_timings, extra_validations, encoding)`.
// Mirror of upstream `beancount.loader._load`. `_parser_bootstrap` monkey-patches
// `beancount.loader._load` to this so the loader pipeline runs in Rust:
// the parser is still Python (called *up* via PyO3), user plugins are still
// Python (via an `importlib` callback), and every downstream stage — include
// resolution, options aggregation, booking dispatch, the built-in `ops` passes,
// and validation — runs natively in Rust.
// ---------------------------------------------------------------------------

use beancount::core::data::{new_metadata, Directive, MetaValue};
use beancount::loader::{self, LoadError};
use beancount::parser::options::OptionsMap;

/// Resolve the Python error class named by `error_kind`, or fall back to
/// `beancount.loader.LoadError`. The class name is fully qualified
/// (`module.ClassName`).
fn resolve_error_class<'py>(
    py: Python<'py>,
    error_kind: &Option<String>,
) -> PyResult<Bound<'py, PyAny>> {
    match error_kind {
        Some(qualified) => match qualified.rsplit_once('.') {
            Some((module, class)) => Ok(py.import(module)?.getattr(class)?),
            None => Ok(py.import("beancount.loader")?.getattr("LoadError")?),
        },
        None => Ok(py.import("beancount.loader")?.getattr("LoadError")?),
    }
}

/// Build a Python error NamedTuple for a Rust `LoadError`. Uses `error_kind`
/// to re-materialize the original per-op error class (`PadError`,
/// `BalanceError`, …) so upstream `type(error)` assertions hold; falls back to
/// `loader.LoadError`. All these classes share the `(source, message, entry)`
/// NamedTuple shape. `entry_obj`, when supplied, is the already-converted
/// Python directive from the final stream — used so `error.entry is entry`
/// identity holds (upstream relies on this).
fn load_error_to_py(
    py: Python<'_>,
    err: &LoadError,
    entry_obj: Option<Py<PyAny>>,
) -> PyResult<Py<PyAny>> {
    let ctor = resolve_error_class(py, &err.error_kind)?;
    let source = cc::meta_to_py(py, &err.source)?;
    let entry: Py<PyAny> = match entry_obj {
        Some(o) => o,
        None => match &err.entry {
            Some(d) => cc::directive_to_py(py, d)?,
            None => py.None(),
        },
    };
    Ok(ctor.call1((source, err.message.clone(), entry))?.into())
}

/// Extract a Python error NamedTuple's `(source, message, entry)` into a Rust
/// `LoadError`. Used to absorb user-plugin errors back into the Rust stream.
/// The error's Python class (`type(obj)`) is recorded as `error_kind` so it
/// round-trips back to the same class.
fn py_to_load_error(py: Python<'_>, obj: &Bound<'_, PyAny>) -> PyResult<LoadError> {
    let source = match obj.getattr("source") {
        Ok(s) if !s.is_none() => cc::py_to_meta(py, &s)?,
        _ => new_metadata("<load>", 0, None),
    };
    let message: String = obj.getattr("message")?.extract()?;
    let entry = match obj.getattr("entry") {
        Ok(e) if !e.is_none() => {
            // Some upstream plugins (e.g. `unique_prices.UniquePricesError`)
            // legitimately set `error.entry` to a list of directives. The
            // Rust-side `LoadError.entry` is `Option<Directive>`, so collapse
            // a list to its first element.
            if let Ok(list) = e.cast::<pyo3::types::PyList>() {
                if list.is_empty() {
                    None
                } else {
                    Some(cc::py_to_directive(py, &list.get_item(0)?)?)
                }
            } else {
                Some(cc::py_to_directive(py, &e)?)
            }
        }
        _ => None,
    };
    let error_kind = {
        let ty = obj.get_type();
        let module: String = ty.getattr("__module__")?.extract()?;
        let name: String = ty.getattr("__name__")?.extract()?;
        if module == "beancount.loader" && name == "LoadError" {
            None
        } else {
            Some(format!("{}.{}", module, name))
        }
    };
    Ok(LoadError {
        source,
        message,
        entry,
        error_kind,
    })
}

/// Flip a plugin name out of (or back into) the built-in Rust registry at
/// runtime. When disabled, the registry arm falls through to the user-plugin
/// Python bridge — gives `test_plugins_diff.py` the substrate to exercise
/// both paths against the same fixture ledger in one process. Test-only API
/// (kept as a permanent debug surface per M5 Task 8.5).
#[pyfunction]
fn _set_plugin_registry_disabled(name: &str, disabled: bool) {
    beancount::loader::_spike_disable::set(name, disabled);
}

#[pyfunction]
#[pyo3(signature = (sources, log_timings=None, extra_validations=None, encoding=None))]
fn _load(
    py: Python<'_>,
    sources: Py<PyAny>,
    log_timings: Option<Py<PyAny>>,
    extra_validations: Option<Py<PyAny>>,
    encoding: Option<Py<PyAny>>,
) -> PyResult<(Py<PyAny>, Py<PyAny>, Py<PyAny>)> {
    let _ = (log_timings, extra_validations);

    // Convert the Python `sources` list of `(str, bool)` tuples to Rust.
    let sources_list = sources.bind(py).cast::<PyList>()?;
    let mut rs_sources: Vec<(String, bool)> = Vec::new();
    for item in sources_list.iter() {
        let source: String = item.get_item(0)?.extract()?;
        let is_file: bool = item.get_item(1)?.extract()?;
        rs_sources.push((source, is_file));
    }
    let encoding_str: Option<String> = match &encoding {
        Some(e) if !e.is_none(py) => Some(e.extract(py)?),
        _ => None,
    };

    // The top-level Python options dict — captured during the parse step so the
    // loader's mutated keys can be written back into it (preserving the ~70
    // option keys the Rust `OptionsMap` does not model).
    let top_options: std::cell::RefCell<Option<Py<PyAny>>> = std::cell::RefCell::new(None);

    // `parse_fn`: call *up* into the Python parser, convert the result.
    // Mirrors upstream `_parse_recursive`: an encrypted include (`.asc`/`.gpg`)
    // is decrypted via `encryption.read_encrypted_file` and parsed as a string.
    let parser_mod = py.import("beancount.parser.parser")?;
    let encryption_mod = py.import("beancount.utils.encryption")?;
    let parse_fn = |source: &str, is_file: bool| -> loader::ParseResult {
        // If the file is encrypted, read+decrypt it and parse as a string,
        // passing the original filename so directive `meta["filename"]` still
        // points at the `.asc` file (matching upstream `_parse_recursive`).
        let (source_owned, is_file, source_filename) = if is_file {
            match encryption_mod
                .call_method1("is_encrypted_file", (source,))
                .and_then(|b| b.extract::<bool>())
            {
                Ok(true) => match encryption_mod
                    .call_method1("read_encrypted_file", (source,))
                    .and_then(|s| s.extract::<String>())
                {
                    Ok(decrypted) => (decrypted, false, Some(source.to_string())),
                    Err(_) => (source.to_string(), true, None),
                },
                _ => (source.to_string(), true, None),
            }
        } else {
            (source.to_string(), false, None)
        };
        let source = source_owned.as_str();
        let result = if is_file {
            let kwargs = pyo3::types::PyDict::new(py);
            if let Some(enc) = &encoding_str {
                let _ = kwargs.set_item("encoding", enc);
            }
            parser_mod.call_method("parse_file", (source,), Some(&kwargs))
        } else if let Some(fname) = &source_filename {
            parser_mod.call_method1("parse_string", (source, fname.as_str()))
        } else {
            parser_mod.call_method1("parse_string", (source,))
        };
        match result {
            Ok(triple) => {
                let parse_one = || -> PyResult<loader::ParseResult> {
                    let entries_obj = triple.get_item(0)?;
                    let entries_list = entries_obj.cast::<PyList>()?;
                    let entries = cc::py_to_directive_list(py, entries_list)?;
                    let errors_obj = triple.get_item(1)?;
                    let mut errors: Vec<LoadError> = Vec::new();
                    for e in errors_obj.cast::<PyList>()?.iter() {
                        errors.push(py_to_load_error(py, &e)?);
                    }
                    let options_obj = triple.get_item(2)?;
                    let options_map = cc::py_to_options_map(py, &options_obj)?;
                    if top_options.borrow().is_none() {
                        *top_options.borrow_mut() = Some(options_obj.unbind());
                    }
                    Ok(loader::ParseResult {
                        entries,
                        errors,
                        options_map,
                    })
                };
                match parse_one() {
                    Ok(pr) => pr,
                    Err(e) => loader::ParseResult {
                        entries: Vec::new(),
                        errors: vec![LoadError {
                            source: new_metadata("<load>", 0, None),
                            message: format!("Parse conversion error: {}", e),
                            entry: None,
                            error_kind: None,
                        }],
                        options_map: OptionsMap::default(),
                    },
                }
            }
            Err(e) => loader::ParseResult {
                entries: Vec::new(),
                errors: vec![LoadError {
                    source: new_metadata("<load>", 0, None),
                    message: format!("Parse error: {}", e),
                    entry: None,
                    error_kind: None,
                }],
                options_map: OptionsMap::default(),
            },
        }
    };

    // `book_fn`: round-trip the directive stream to Python, call
    // `beancount.parser.booking.book` (monkey-patched to Rust's booker by the
    // M2 bootstrap), convert the result back.
    let booking_mod = py.import("beancount.parser.booking")?;
    let book_fn = |entries: Vec<Directive>,
                   options: &OptionsMap|
     -> (Vec<Directive>, Vec<LoadError>) {
        let do_book = || -> PyResult<(Vec<Directive>, Vec<LoadError>)> {
            let py_entries = cc::directive_list_to_py(py, &entries)?;
            let py_options = match &*top_options.borrow() {
                Some(o) => o.clone_ref(py),
                None => cc::display_context_to_py(py, &options.dcontext)?,
            };
            let result = booking_mod.call_method1("book", (py_entries, py_options))?;
            let booked_obj = result.get_item(0)?;
            let booked = cc::py_to_directive_list(py, booked_obj.cast::<PyList>()?)?;
            let mut errors: Vec<LoadError> = Vec::new();
            for e in result.get_item(1)?.cast::<PyList>()?.iter() {
                errors.push(py_to_load_error(py, &e)?);
            }
            Ok((booked, errors))
        };
        match do_book() {
            Ok(r) => r,
            Err(e) => (
                entries,
                vec![LoadError {
                    source: new_metadata("<load>", 0, None),
                    message: format!("Booking error: {}", e),
                    entry: None,
                    error_kind: None,
                }],
            ),
        }
    };

    // `user_plugin_fn`: import the plugin module and run its `__plugins__`
    // functions in Python, round-tripping the directive stream.
    let importlib = py.import("importlib")?;
    let user_plugin_fn = |plugin_name: &str,
                          plugin_config: Option<&str>,
                          entries: Vec<Directive>,
                          _options: &OptionsMap|
     -> (Vec<Directive>, Vec<LoadError>) {
        let run = || -> PyResult<(Vec<Directive>, Vec<LoadError>)> {
            let py_options = match &*top_options.borrow() {
                Some(o) => o.clone_ref(py),
                None => return Ok((entries.clone(), Vec::new())),
            };
            // Mirror upstream `run_transformations`: warn on a renamed module
            // and dispatch to the new name. `loader.RENAMED_MODULES` is read at
            // runtime (the Python dict, which tests patch).
            let renamed: Option<String> = {
                let loader_mod = py.import("beancount.loader")?;
                let map = loader_mod.getattr("RENAMED_MODULES")?;
                map.get_item(plugin_name)
                    .ok()
                    .map(|v| v.extract::<String>())
                    .transpose()?
            };
            let plugin_name: &str = match &renamed {
                Some(new_name) => {
                    let warnings = py.import("warnings")?;
                    warnings.call_method1(
                        "warn",
                        (format!(
                            "Deprecation notice: Module '{}' has been renamed to \
                             '{}'; please adjust your plugin directive.",
                            plugin_name, new_name
                        ),),
                    )?;
                    new_name.as_str()
                }
                None => plugin_name,
            };
            let module = match importlib.call_method1("import_module", (plugin_name,)) {
                Ok(m) => m,
                Err(e) => {
                    return Ok((
                        entries,
                        vec![LoadError {
                            source: new_metadata("<load>", 0, None),
                            message: format!("Error importing \"{}\": {}", plugin_name, e),
                            entry: None,
                            error_kind: None,
                        }],
                    ));
                }
            };
            if !module.hasattr("__plugins__")? {
                return Ok((entries, Vec::new()));
            }
            let mut py_entries: Py<PyAny> = cc::directive_list_to_py(py, &entries)?;
            let mut errors: Vec<LoadError> = Vec::new();
            let plugins_attr = module.getattr("__plugins__")?;
            for fname in plugins_attr.try_iter()? {
                let fname = fname?;
                let callback = if let Ok(name) = fname.extract::<String>() {
                    module.getattr(name.as_str())?
                } else {
                    fname.clone()
                };
                let res = match plugin_config {
                    Some(cfg) => callback.call1((py_entries, py_options.clone_ref(py), cfg))?,
                    None => callback.call1((py_entries, py_options.clone_ref(py)))?,
                };
                // Cat-A fix: upstream plugins legitimately return `tuple(entries)`
                // or other sequences, not always a `PyList`. Normalize to a list
                // via PySequence so the next callback and the final
                // `py_to_directive_list` always see a list.
                let ret0 = res.get_item(0)?;
                let as_seq = ret0.cast::<pyo3::types::PySequence>()?;
                py_entries = as_seq.to_list()?.into_any().unbind();
                for e in res.get_item(1)?.try_iter()? {
                    errors.push(py_to_load_error(py, &e?)?);
                }
            }
            let entries_bound = py_entries.bind(py);
            let out = cc::py_to_directive_list(py, entries_bound.cast::<PyList>()?)?;
            Ok((out, errors))
        };
        match run() {
            Ok(r) => r,
            Err(e) => (
                Vec::new(),
                vec![LoadError {
                    source: new_metadata("<load>", 0, None),
                    message: format!("Error applying plugin \"{}\": {}", plugin_name, e),
                    entry: None,
                    error_kind: None,
                }],
            ),
        }
    };

    // `transform_fn`: the real `run_transformations` — built-in registry
    // dispatch plus the user-plugin callback bridge. Mirrors upstream
    // `_load`: the user `pythonpath` entries are spliced into `sys.path[0:0]`
    // for the duration of plugin processing, then restored.
    let transform_fn = |entries: Vec<Directive>,
                        parse_errors: Vec<LoadError>,
                        options: &OptionsMap|
     -> (Vec<Directive>, Vec<LoadError>) {
        let saved_path: Option<Py<PyAny>> = (|| -> PyResult<Option<Py<PyAny>>> {
            if options.pythonpath.is_empty() {
                return Ok(None);
            }
            let sys = py.import("sys")?;
            let path = sys.getattr("path")?;
            let path_list = path.cast::<PyList>()?;
            let saved = path_list.call_method0("copy")?;
            for (i, entry) in options.pythonpath.iter().enumerate() {
                path_list.call_method1("insert", (i, entry.clone()))?;
            }
            Ok(Some(saved.unbind()))
        })()
        .unwrap_or(None);
        let result =
            loader::run_transformations(entries, parse_errors, options, &user_plugin_fn);
        if let Some(saved) = saved_path {
            let _ = (|| -> PyResult<()> {
                let sys = py.import("sys")?;
                sys.setattr("path", saved.bind(py))?;
                Ok(())
            })();
        }
        result
    };

    // Drive the Rust loader pipeline.
    let (entries, errors, options_map) =
        loader::load(&rs_sources, &[], &parse_fn, &book_fn, &transform_fn);

    // Convert the results back to Python.
    let py_entries = cc::directive_list_to_py(py, &entries)?;
    // Upstream keeps `error.entry` *identical* to the entry object in the final
    // stream (the Python directives flow through unchanged). The Rust loader
    // re-materializes a fresh directive list, so re-link each error's `entry`
    // to the structurally-equal object already in `py_entries` by index.
    let py_errors = PyList::empty(py);
    let py_entries_bound = py_entries.bind(py).cast::<PyList>()?;
    for err in &errors {
        let entry_obj: Option<Py<PyAny>> = match &err.entry {
            Some(d) => entries
                .iter()
                .position(|e| e == d)
                .map(|i| py_entries_bound.get_item(i).map(|o| o.unbind()))
                .transpose()?,
            None => None,
        };
        py_errors.append(load_error_to_py(py, err, entry_obj)?)?;
    }

    // Write the loader-mutated keys back into the top-level Python options dict
    // (preserving the keys the Rust `OptionsMap` does not model). If no source
    // produced an options dict (empty input), build a minimal one.
    let py_options: Py<PyAny> = match &*top_options.borrow() {
        Some(o) => {
            let dict = o.bind(py).cast::<pyo3::types::PyDict>()?.clone();
            cc::write_options_map_to_py(py, &dict, &options_map)?;
            dict.unbind().into()
        }
        None => {
            let dict = pyo3::types::PyDict::new(py);
            cc::write_options_map_to_py(py, &dict, &options_map)?;
            dict.unbind().into()
        }
    };

    let _ = MetaValue::Int(0);
    Ok((py_entries, py_errors.unbind().into(), py_options))
}

// ---------------------------------------------------------------------------
// M6 Group 6: Rust printer differential. Print a Python list of directives via
// `beancount::parser::printer::print_entries` and return the resulting string,
// so `tests/test_printer_diff.py` can byte-compare against
// `beancount.parser.printer.print_entries`.
// ---------------------------------------------------------------------------

#[pyfunction]
#[pyo3(signature = (entries, dcontext=None))]
fn _print_entries(
    py: Python<'_>,
    entries: Py<PyAny>,
    dcontext: Option<Py<PyAny>>,
) -> PyResult<String> {
    let entries_bound = entries.bind(py);
    let entries_list = entries_bound.cast::<PyList>()?;
    let directives = cc::py_to_directive_list(py, entries_list)?;
    let dctx = match dcontext {
        Some(obj) if !obj.is_none(py) => Some(cc::py_to_display_context(py, obj.bind(py))?),
        _ => None,
    };
    let mut buf: Vec<u8> = Vec::new();
    beancount::parser::printer::print_entries(
        &directives,
        dctx.as_ref(),
        false,
        None,
        false,
        &mut buf,
    )
    .map_err(|e| pyo3::exceptions::PyIOError::new_err(format!("{e:?}")))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

// ---------------------------------------------------------------------------
// M6 Group 10: Rust realize differential. Convert a Python list of directives
// to Rust, run `core::realization::realize`, and return the upstream-shaped
// `RealAccount` dict subclass so `tests/test_realization_diff.py` can compare
// against `beancount.core.realization.realize`. `_realize_dump` lowers a
// round-tripped tree to the `(first, cont, account)` triples produced by
// `realization::dump` for byte-parity assertions.
// ---------------------------------------------------------------------------

#[pyfunction]
fn _realize(py: Python<'_>, entries: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let entries_bound = entries.bind(py);
    let entries_list = entries_bound.cast::<PyList>()?;
    let directives = cc::py_to_directive_list(py, entries_list)?;
    let root = beancount::core::realization::realize(&directives, &[], true);
    cc::realaccount_to_py(py, &root, &directives)
}

#[pyfunction]
fn _realize_dump(py: Python<'_>, root: Py<PyAny>) -> PyResult<Py<PyAny>> {
    let root_bound = root.bind(py);
    let (ra, _entries) = cc::py_to_realaccount(py, root_bound)?;
    let lines = beancount::core::realization::dump(&ra);
    cc::dump_lines_to_py(py, &lines)
}

// ---------------------------------------------------------------------------
// M8 Group 5 Task 5.3: `_parser.check_parser_source_files()` mirrors the shape
// of upstream `beancount.parser.hashsrc.check_parser_source_files` —
// `(combined_md5_hex, {source_filename: source_bytes})`. The combined hash
// matches the build-time `SOURCE_HASH` attribute, suppressing upstream's
// "parser is out-of-date" `UserWarning` when our extension is dropped in.
// ---------------------------------------------------------------------------

#[pyfunction]
fn check_parser_source_files(py: Python<'_>) -> PyResult<(String, Py<PyAny>)> {
    let info = beancount::parser::hashsrc::check_parser_source_files();
    let dict = PyDict::new(py);
    for (name, bytes) in info.sources {
        dict.set_item(name, PyBytes::new(py, &bytes))?;
    }
    Ok((info.combined_md5_hex, dict.unbind().into()))
}

// Declare the GIL dependency explicitly. pyo3 0.29's default is
// `gil_used = false` (the module claims free-thread safety); this drop-in
// relies on the GIL for its Python-object interactions, so we opt in to
// `true` — under a free-threaded interpreter Python will keep the GIL enabled
// when this module is imported. No effect on standard GIL builds.
#[pymodule]
#[pyo3(gil_used = true)]
fn _parser(_py: Python<'_>, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Parser>()?;
    // M1 Task 7.3 + M8 Group 5 Task 5.3: surface the upstream-C-source MD5
    // computed at build time so `hashsrc.check_parser_source_files(_parser)`
    // finds equality with its own runtime-recomputed hash (no out-of-date
    // `UserWarning`). The hash matches what
    // `beancount::parser::hashsrc::check_parser_source_files` recomputes.
    m.add("SOURCE_HASH", beancount::parser::hashsrc::SOURCE_HASH)?;
    // M2 Group 5 round-trip helpers.
    m.add_function(wrap_pyfunction!(_test_decimal_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_missing_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_date_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_amount_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_cost_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_costspec_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_position_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_posting_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_inventory_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_booking_roundtrip, m)?)?;
    // M3 Group 8 core_convert round-trip helpers.
    m.add_function(wrap_pyfunction!(_test_meta_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_open_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_close_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_commodity_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_pad_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_balance_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_note_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_event_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_query_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_price_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_document_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_custom_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_posting_data_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_transaction_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_directive_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_directive_list_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_account_types_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_price_map_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_display_context_roundtrip, m)?)?;
    m.add_function(wrap_pyfunction!(_test_hash_entry, m)?)?;
    // M2 Group 8: top-level book entry point.
    m.add_function(wrap_pyfunction!(book, m)?)?;
    // M4 Group 6: top-level loader entry point.
    m.add_function(wrap_pyfunction!(_load, m)?)?;
    // M5: per-plugin registry-disable toggle (substrate for differential
    // pytest; promoted from the iter-42 spike to a permanent debug API).
    m.add_function(wrap_pyfunction!(_set_plugin_registry_disabled, m)?)?;
    // M6 Group 6: Rust printer entry point for the byte-parity differential.
    m.add_function(wrap_pyfunction!(_print_entries, m)?)?;
    // M6 Group 10: Rust realize entry points for the byte-parity differential.
    m.add_function(wrap_pyfunction!(_realize, m)?)?;
    m.add_function(wrap_pyfunction!(_realize_dump, m)?)?;
    // M8 Group 5 Task 5.3: hashsrc interface mirror for upstream's
    // `check_parser_source_files`. Returns `(combined_md5_hex, dict)`.
    m.add_function(wrap_pyfunction!(check_parser_source_files, m)?)?;
    Ok(())
}
