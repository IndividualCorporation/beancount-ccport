//! PyO3-backed `BuilderTrait` implementation. Calls the Python
//! `beancount.parser.grammar.Builder` instance method-for-method, exactly the
//! way the C parser does via `PyObject_CallMethod(builder, "<name>", ...)`.
//!
//! Used only by the `crates/beancount-py` cdylib; lives here so the trait impl
//! sits next to `BuilderTrait`.

use crate::core::display_context::DisplayContext;
use crate::parser::booking_convert::py_decimal_to_decimal;
use crate::parser::builder::BuilderTrait;
use chrono::{Datelike, NaiveDate};
use pyo3::prelude::*;
use pyo3::types::PyString;
use pyo3::IntoPyObject;
use rust_decimal::Decimal;

pub struct PyBuilder<'py> {
    py: Python<'py>,
    builder: Bound<'py, PyAny>,
    decimal_type: Bound<'py, PyAny>,
    date_type: Bound<'py, PyAny>,
    missing_obj: Bound<'py, PyAny>,
    /// Tracks the lineno of the most-recent grammar error so that lalrpop's
    /// per-token recovery passes don't produce duplicate errors at the same
    /// source line. Upstream bison emits a single `yyerror` per syntax
    /// point; we approximate by deduping on lineno.
    last_grammar_error_lineno: Option<i32>,
    /// Tracks linenos at which a lexer error was reported. Used to suppress
    /// follow-on grammar errors on the same line — upstream's bison sees
    /// only well-formed tokens (lexer errors are reported separately and
    /// the broken token is dropped before reaching the parser), so a single
    /// `2000-13-32` produces exactly one error (the lexer-side one).
    lexer_error_linenos: std::collections::HashSet<i32>,
    /// True while a previous call within the current directive raised a
    /// Python exception. Set by `call()`, reset by directive-completing
    /// methods like `transaction`/`balance`/etc. via `reset_failure()`.
    directive_failed: bool,
    /// True after any grammar/lexer error fired since the last successful
    /// directive completion. Used to suppress cascading `unexpected INDENT`
    /// errors that lalrpop emits for each posting line after a single real
    /// syntax point — upstream's bison silently absorbs those via panic-mode
    /// recovery (M6 Group 9 Cluster 2).
    in_error_recovery: bool,
    /// Set when a `posting()` builder call observes that a lexer error was
    /// recorded on the posting's source line — i.e. a stray token like a
    /// backtick or `)` corrupted that posting. The pending transaction is
    /// then dropped at `transaction()` time, mirroring upstream's bison
    /// `declarations error` discarding the partially-broken entry (M6
    /// Group 9 Cluster 2, `test_lexer_errors_in_postings`).
    pending_posting_corrupt: bool,
    /// Live Rust-side `DisplayContext` accumulator. Mirrors the Python
    /// builder's `dcontext` and is updated in `amount()` alongside the
    /// Python call (M6 Group 8 — retires M3 deferred item #2).
    dcontext: DisplayContext,
}

impl<'py> PyBuilder<'py> {
    pub fn new(py: Python<'py>, builder: Bound<'py, PyAny>) -> PyResult<Self> {
        let decimal_mod = py.import("decimal")?;
        let decimal_type = decimal_mod.getattr("Decimal")?;
        let datetime_mod = py.import("datetime")?;
        let date_type = datetime_mod.getattr("date")?;
        let number_mod = py.import("beancount.core.number")?;
        let missing_obj = number_mod.getattr("MISSING")?;
        Ok(Self {
            py,
            builder,
            decimal_type,
            date_type,
            missing_obj,
            last_grammar_error_lineno: None,
            lexer_error_linenos: std::collections::HashSet::new(),
            directive_failed: false,
            in_error_recovery: false,
            pending_posting_corrupt: false,
            dcontext: DisplayContext::new(),
        })
    }

    /// Borrow the parse-time Rust `DisplayContext` accumulator.
    pub fn dcontext(&self) -> &DisplayContext {
        &self.dcontext
    }

    /// Call `builder.<name>(*args)`. On exception, record a grammar error
    /// via the builder's `build_grammar_error` and return Py None — matches
    /// the C parser's `build_grammar_error_from_exception` shim.
    fn call(&mut self, name: &str, lineno: i32, args: impl pyo3::call::PyCallArgs<'py>) -> Py<PyAny> {
        // If a builder call earlier in this directive already failed, don't
        // re-call upstream — return None straight away. This mirrors
        // bison's `YYERROR` behavior on action-raised exceptions: subsequent
        // reductions in the same rule are skipped.
        if self.directive_failed {
            return self.py.None();
        }
        match self.builder.call_method1(name, args) {
            Ok(v) => v.unbind(),
            Err(e) => {
                let estr = e
                    .value(self.py)
                    .str()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let cls = e
                    .get_type(self.py)
                    .name()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let msg = if estr.is_empty() {
                    cls.clone()
                } else {
                    format!("{cls}: {estr}")
                };
                let _ = self
                    .builder
                    .call_method1("build_grammar_error", ("<rust>", lineno, msg));
                self.directive_failed = true;
                self.py.None()
            }
        }
    }


    fn decimal_from(&self, d: Decimal) -> Py<PyAny> {
        match self.decimal_type.call1((d.to_string(),)) {
            Ok(v) => v.unbind(),
            Err(_) => self.py.None(),
        }
    }
}

impl<'py> BuilderTrait for PyBuilder<'py> {
    type Value = Py<PyAny>;

    fn value_from_date(&mut self, d: NaiveDate) -> Py<PyAny> {
        // Use Python's datetime.date(y, m, d) instead of pyo3::types::PyDate,
        // which is gated on not(Py_LIMITED_API) and unavailable with abi3.
        match self
            .date_type
            .call1((d.year(), d.month() as u8, d.day() as u8))
        {
            Ok(date) => date.unbind(),
            Err(_) => self.py.None(),
        }
    }
    fn value_from_number(&mut self, n: Decimal) -> Py<PyAny> {
        self.decimal_from(n)
    }
    fn value_from_string(&mut self, s: &str) -> Py<PyAny> {
        PyString::new(self.py, s).into_any().unbind()
    }
    fn value_from_currency(&mut self, c: &str) -> Py<PyAny> {
        PyString::new(self.py, c).into_any().unbind()
    }
    fn value_from_account_str(&mut self, a: &str) -> Py<PyAny> {
        PyString::new(self.py, a).into_any().unbind()
    }
    fn value_from_tag(&mut self, t: &str) -> Py<PyAny> {
        PyString::new(self.py, t).into_any().unbind()
    }
    fn value_from_link(&mut self, l: &str) -> Py<PyAny> {
        PyString::new(self.py, l).into_any().unbind()
    }
    fn value_from_key(&mut self, k: &str) -> Py<PyAny> {
        PyString::new(self.py, k).into_any().unbind()
    }
    fn value_from_bool(&mut self, b: bool) -> Py<PyAny> {
        // Infallible for bool; Output is Borrowed<PyBool> (interned singleton),
        // so take ownership before normalizing to Py<PyAny>.
        b.into_pyobject(self.py)
            .unwrap()
            .to_owned()
            .into_any()
            .unbind()
    }
    fn value_none(&mut self) -> Py<PyAny> {
        self.py.None()
    }
    fn value_missing(&mut self) -> Py<PyAny> {
        self.missing_obj.clone().unbind()
    }

    fn num_add(&mut self, a: Py<PyAny>, b: Py<PyAny>) -> Py<PyAny> {
        match a.bind(self.py).add(b.bind(self.py)) {
            Ok(v) => v.unbind(),
            Err(_) => self.py.None(),
        }
    }
    fn num_sub(&mut self, a: Py<PyAny>, b: Py<PyAny>) -> Py<PyAny> {
        match a.bind(self.py).sub(b.bind(self.py)) {
            Ok(v) => v.unbind(),
            Err(_) => self.py.None(),
        }
    }
    fn num_mul(&mut self, a: Py<PyAny>, b: Py<PyAny>) -> Py<PyAny> {
        match a.bind(self.py).mul(b.bind(self.py)) {
            Ok(v) => v.unbind(),
            Err(_) => self.py.None(),
        }
    }
    fn num_div(&mut self, a: Py<PyAny>, b: Py<PyAny>) -> Py<PyAny> {
        match a.bind(self.py).div(b.bind(self.py)) {
            Ok(v) => v.unbind(),
            Err(_) => self.py.None(),
        }
    }
    fn num_neg(&mut self, a: Py<PyAny>) -> Py<PyAny> {
        match a.bind(self.py).neg() {
            Ok(v) => v.unbind(),
            Err(_) => self.py.None(),
        }
    }

    fn handle_list(&mut self, f: &str, l: i32, list: Py<PyAny>, item: Py<PyAny>) -> Py<PyAny> {
        self.call("handle_list", l, (f, l, list, item))
    }

    fn account(&mut self, f: &str, l: i32, n: Py<PyAny>) -> Py<PyAny> {
        self.call("account", l, (f, l, n))
    }
    fn amount(&mut self, f: &str, l: i32, n: Py<PyAny>, c: Py<PyAny>) -> Py<PyAny> {
        if !n.is_none(self.py) && !c.is_none(self.py) {
            let n_bound = n.bind(self.py);
            let is_missing = n_bound.is(&self.missing_obj);
            if !is_missing {
                if let Ok(num) = py_decimal_to_decimal(self.py, &n) {
                    if let Ok(cur) = c.extract::<String>(self.py) {
                        self.dcontext.update(num, &cur);
                    }
                }
            }
        }
        self.call("amount", l, (f, l, n, c))
    }
    fn compound_amount(
        &mut self,
        f: &str,
        l: i32,
        p: Py<PyAny>,
        t: Py<PyAny>,
        c: Py<PyAny>,
    ) -> Py<PyAny> {
        self.call("compound_amount", l, (f, l, p, t, c))
    }
    fn cost_merge(&mut self, f: &str, l: i32, m: Py<PyAny>) -> Py<PyAny> {
        self.call("cost_merge", l, (f, l, m))
    }
    fn cost_spec(&mut self, f: &str, l: i32, c: Py<PyAny>, total: bool) -> Py<PyAny> {
        self.call("cost_spec", l, (f, l, c, total))
    }
    fn key_value(&mut self, f: &str, l: i32, k: Py<PyAny>, v: Py<PyAny>) -> Py<PyAny> {
        self.call("key_value", l, (f, l, k, v))
    }
    fn custom_value(&mut self, f: &str, l: i32, v: Py<PyAny>, d: Py<PyAny>) -> Py<PyAny> {
        self.call("custom_value", l, (f, l, v, d))
    }
    fn tag_link_new(&mut self, f: &str, l: i32) -> Py<PyAny> {
        self.call("tag_link_new", l, (f, l))
    }
    #[allow(non_snake_case)]
    fn tag_link_TAG(&mut self, f: &str, l: i32, tl: Py<PyAny>, t: Py<PyAny>) -> Py<PyAny> {
        self.call("tag_link_TAG", l, (f, l, tl, t))
    }
    #[allow(non_snake_case)]
    fn tag_link_LINK(&mut self, f: &str, l: i32, tl: Py<PyAny>, lk: Py<PyAny>) -> Py<PyAny> {
        self.call("tag_link_LINK", l, (f, l, tl, lk))
    }
    fn posting(
        &mut self,
        f: &str,
        l: i32,
        account: Py<PyAny>,
        units: Py<PyAny>,
        cost: Py<PyAny>,
        price: Py<PyAny>,
        istotal: bool,
        flag: u8,
    ) -> Py<PyAny> {
        if self.lexer_error_linenos.contains(&l) {
            self.pending_posting_corrupt = true;
        }
        self.call(
            "posting",
            l,
            (f, l, account, units, cost, price, istotal, flag),
        )
    }
    fn transaction(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        fl: u8,
        s: Py<PyAny>,
        tl: Py<PyAny>,
        p: Py<PyAny>,
    ) -> Py<PyAny> {
        // Mirror bison's `declarations error` rule: if one of this
        // transaction's postings was corrupted by a lexer error (stray
        // token / invalid character on the posting line), drop the entire
        // transaction rather than emit it with only the surviving postings.
        if self.pending_posting_corrupt {
            self.pending_posting_corrupt = false;
            self.directive_failed = false;
            self.in_error_recovery = false;
            return self.py.None();
        }
        let r = self.call("transaction", l, (f, l, d, fl, s, tl, p));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn open(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        a: Py<PyAny>,
        c: Py<PyAny>,
        b: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("open", l, (f, l, d, a, c, b, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn close(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        a: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("close", l, (f, l, d, a, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn commodity(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        c: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("commodity", l, (f, l, d, c, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn pad(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        a: Py<PyAny>,
        s: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("pad", l, (f, l, d, a, s, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn balance(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        a: Py<PyAny>,
        am: Py<PyAny>,
        t: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("balance", l, (f, l, d, a, am, t, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn price(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        c: Py<PyAny>,
        a: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("price", l, (f, l, d, c, a, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn event(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        t: Py<PyAny>,
        ds: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("event", l, (f, l, d, t, ds, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn query(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        n: Py<PyAny>,
        q: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("query", l, (f, l, d, n, q, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn note(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        a: Py<PyAny>,
        c: Py<PyAny>,
        tl: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("note", l, (f, l, d, a, c, tl, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn document(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        a: Py<PyAny>,
        fn_: Py<PyAny>,
        tl: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("document", l, (f, l, d, a, fn_, tl, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn custom(
        &mut self,
        f: &str,
        l: i32,
        d: Py<PyAny>,
        dt: Py<PyAny>,
        vs: Py<PyAny>,
        kv: Py<PyAny>,
    ) -> Py<PyAny> {
        let r = self.call("custom", l, (f, l, d, dt, vs, kv));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn option(&mut self, f: &str, l: i32, k: Py<PyAny>, v: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("option", l, (f, l, k, v));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn include(&mut self, f: &str, l: i32, n: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("include", l, (f, l, n));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn plugin(&mut self, f: &str, l: i32, n: Py<PyAny>, c: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("plugin", l, (f, l, n, c));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn pushtag(&mut self, f: &str, l: i32, t: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("pushtag", l, (f, l, t));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn poptag(&mut self, f: &str, l: i32, t: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("poptag", l, (f, l, t));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn pushmeta(&mut self, f: &str, l: i32, k: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("pushmeta", l, (f, l, k));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn popmeta(&mut self, f: &str, l: i32, k: Py<PyAny>) -> Py<PyAny> {
        let r = self.call("popmeta", l, (f, l, k));
        self.directive_failed = false;
        self.in_error_recovery = false;
        r
    }
    fn pipe_deprecated_error(&mut self, f: &str, l: i32) -> Py<PyAny> {
        self.call("pipe_deprecated_error", l, (f, l))
    }
    fn store_result(&mut self, f: &str, l: i32, e: Py<PyAny>) -> Py<PyAny> {
        self.call("store_result", l, (f, l, e))
    }
    fn build_grammar_error(&mut self, f: &str, l: i32, m: &str) {
        if self.last_grammar_error_lineno == Some(l) {
            return;
        }
        if self.lexer_error_linenos.contains(&l) {
            return;
        }
        // Mirror bison's panic-mode error recovery: after a real syntax
        // point, subsequent `syntax error, unexpected …` errors raised by
        // lalrpop recovering past each remaining token of the broken
        // directive are suppressed until the parser successfully completes
        // another directive. This drops the cascade of `unexpected INDENT` /
        // `unexpected SLASH` / `unexpected AT` follow-ons that upstream's
        // bison silently absorbs via `yyerrok`.
        if self.in_error_recovery && m.starts_with("syntax error") {
            self.last_grammar_error_lineno = Some(l);
            return;
        }
        self.in_error_recovery = true;
        self.last_grammar_error_lineno = Some(l);
        let _ = self
            .builder
            .call_method1("build_grammar_error", (f, l, m));
    }
    fn build_lexer_error(&mut self, f: &str, l: i32, m: &str) {
        self.lexer_error_linenos.insert(l);
        self.in_error_recovery = true;
        let _ = self.builder.call_method1("build_lexer_error", (f, l, m));
    }
}
