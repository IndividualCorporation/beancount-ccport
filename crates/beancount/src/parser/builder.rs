use chrono::NaiveDate;
use rust_decimal::Decimal;

/// Mirror of upstream `beancount.parser.grammar.Builder`. The C parser invokes
/// these via `PyObject_CallMethod(builder, "<name>", ...)`. In Rust we keep
/// the same method names so the PyO3 impl can mechanically dispatch.
///
/// `Self::Value` stands in for `PyObject*` — opaque to the grammar; produced
/// by the builder, consumed by the builder.
pub trait BuilderTrait {
    type Value: Clone;

    // Tokens-as-values produced directly by the lexer also flow through here
    // so the grammar can treat everything uniformly.
    fn value_from_date(&mut self, d: NaiveDate) -> Self::Value;
    fn value_from_number(&mut self, n: Decimal) -> Self::Value;
    fn value_from_string(&mut self, s: &str) -> Self::Value;
    fn value_from_currency(&mut self, c: &str) -> Self::Value;
    fn value_from_account_str(&mut self, a: &str) -> Self::Value;
    fn value_from_tag(&mut self, t: &str) -> Self::Value;
    fn value_from_link(&mut self, l: &str) -> Self::Value;
    fn value_from_key(&mut self, k: &str) -> Self::Value;
    fn value_from_bool(&mut self, b: bool) -> Self::Value;
    fn value_none(&mut self) -> Self::Value;
    fn value_missing(&mut self) -> Self::Value;

    // Arithmetic on number values (grammar's number_expr productions).
    fn num_add(&mut self, a: Self::Value, b: Self::Value) -> Self::Value;
    fn num_sub(&mut self, a: Self::Value, b: Self::Value) -> Self::Value;
    fn num_mul(&mut self, a: Self::Value, b: Self::Value) -> Self::Value;
    fn num_div(&mut self, a: Self::Value, b: Self::Value) -> Self::Value;
    fn num_neg(&mut self, a: Self::Value) -> Self::Value;

    // List handling.
    fn handle_list(&mut self, filename: &str, lineno: i32, list: Self::Value, item: Self::Value) -> Self::Value;

    // Directive builders.
    fn account(&mut self, filename: &str, lineno: i32, name: Self::Value) -> Self::Value;
    fn amount(&mut self, filename: &str, lineno: i32, number: Self::Value, currency: Self::Value) -> Self::Value;
    fn compound_amount(&mut self, filename: &str, lineno: i32, per: Self::Value, total: Self::Value, currency: Self::Value) -> Self::Value;
    fn cost_merge(&mut self, filename: &str, lineno: i32, marker: Self::Value) -> Self::Value;
    fn cost_spec(&mut self, filename: &str, lineno: i32, comps: Self::Value, is_total: bool) -> Self::Value;
    fn key_value(&mut self, filename: &str, lineno: i32, key: Self::Value, value: Self::Value) -> Self::Value;
    fn custom_value(&mut self, filename: &str, lineno: i32, value: Self::Value, dtype: Self::Value) -> Self::Value;
    fn tag_link_new(&mut self, filename: &str, lineno: i32) -> Self::Value;
    #[allow(non_snake_case)]
    fn tag_link_TAG(&mut self, filename: &str, lineno: i32, tl: Self::Value, tag: Self::Value) -> Self::Value;
    #[allow(non_snake_case)]
    fn tag_link_LINK(&mut self, filename: &str, lineno: i32, tl: Self::Value, link: Self::Value) -> Self::Value;
    fn posting(&mut self, filename: &str, lineno: i32, account: Self::Value, units: Self::Value, cost: Self::Value, price: Self::Value, istotal: bool, flag: u8) -> Self::Value;
    fn transaction(&mut self, filename: &str, lineno: i32, date: Self::Value, flag: u8, txn_strings: Self::Value, tags_links: Self::Value, postings: Self::Value) -> Self::Value;
    fn open(&mut self, filename: &str, lineno: i32, date: Self::Value, account: Self::Value, currencies: Self::Value, booking: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn close(&mut self, filename: &str, lineno: i32, date: Self::Value, account: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn commodity(&mut self, filename: &str, lineno: i32, date: Self::Value, currency: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn pad(&mut self, filename: &str, lineno: i32, date: Self::Value, account: Self::Value, source: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn balance(&mut self, filename: &str, lineno: i32, date: Self::Value, account: Self::Value, amount: Self::Value, tolerance: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn price(&mut self, filename: &str, lineno: i32, date: Self::Value, currency: Self::Value, amount: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn event(&mut self, filename: &str, lineno: i32, date: Self::Value, etype: Self::Value, descr: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn query(&mut self, filename: &str, lineno: i32, date: Self::Value, name: Self::Value, q: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn note(&mut self, filename: &str, lineno: i32, date: Self::Value, account: Self::Value, comment: Self::Value, tl: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn document(&mut self, filename: &str, lineno: i32, date: Self::Value, account: Self::Value, fname: Self::Value, tl: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn custom(&mut self, filename: &str, lineno: i32, date: Self::Value, dtype: Self::Value, values: Self::Value, kvlist: Self::Value) -> Self::Value;
    fn option(&mut self, filename: &str, lineno: i32, key: Self::Value, value: Self::Value) -> Self::Value;
    fn include(&mut self, filename: &str, lineno: i32, name: Self::Value) -> Self::Value;
    fn plugin(&mut self, filename: &str, lineno: i32, name: Self::Value, config: Self::Value) -> Self::Value;
    fn pushtag(&mut self, filename: &str, lineno: i32, tag: Self::Value) -> Self::Value;
    fn poptag(&mut self, filename: &str, lineno: i32, tag: Self::Value) -> Self::Value;
    fn pushmeta(&mut self, filename: &str, lineno: i32, kv: Self::Value) -> Self::Value;
    fn popmeta(&mut self, filename: &str, lineno: i32, key: Self::Value) -> Self::Value;
    fn pipe_deprecated_error(&mut self, filename: &str, lineno: i32) -> Self::Value;

    fn store_result(&mut self, filename: &str, lineno: i32, entries: Self::Value) -> Self::Value;
    fn build_grammar_error(&mut self, filename: &str, lineno: i32, message: &str);
    fn build_lexer_error(&mut self, filename: &str, lineno: i32, message: &str);
}

// Deviation: keep `mock` available outside `cfg(test)` so integration tests
// (e.g. `tests/grammar_corpus.rs`) can construct a `MockBuilder` to drive the
// grammar end-to-end. The mock is still test-only in spirit (it does no real
// directive construction) but lives in the public API so external test crates
// can link to it.
pub mod mock {
    use super::*;
    use std::cell::RefCell;

    #[derive(Debug, Clone, PartialEq)]
    pub enum V {
        None,
        Missing,
        Bool(bool),
        Num(Decimal),
        Date(NaiveDate),
        Str(String),
        List(Vec<V>),
        Tagged(String, Vec<V>),
    }

    #[derive(Default)]
    pub struct MockBuilder {
        pub trace: RefCell<Vec<String>>,
    }

    impl MockBuilder {
        fn rec(&self, s: String) { self.trace.borrow_mut().push(s); }
        fn tag(&self, name: &str, args: Vec<V>) -> V { V::Tagged(name.into(), args) }
    }

    impl BuilderTrait for MockBuilder {
        type Value = V;
        fn value_from_date(&mut self, d: NaiveDate) -> V { V::Date(d) }
        fn value_from_number(&mut self, n: Decimal) -> V { V::Num(n) }
        fn value_from_string(&mut self, s: &str) -> V { V::Str(s.into()) }
        fn value_from_currency(&mut self, c: &str) -> V { V::Str(c.into()) }
        fn value_from_account_str(&mut self, a: &str) -> V { V::Str(a.into()) }
        fn value_from_tag(&mut self, t: &str) -> V { V::Str(t.into()) }
        fn value_from_link(&mut self, l: &str) -> V { V::Str(l.into()) }
        fn value_from_key(&mut self, k: &str) -> V { V::Str(k.into()) }
        fn value_from_bool(&mut self, b: bool) -> V { V::Bool(b) }
        fn value_none(&mut self) -> V { V::None }
        fn value_missing(&mut self) -> V { V::Missing }

        fn num_add(&mut self, a: V, b: V) -> V {
            if let (V::Num(x), V::Num(y)) = (&a, &b) { V::Num(x + y) } else { V::None }
        }
        fn num_sub(&mut self, a: V, b: V) -> V {
            if let (V::Num(x), V::Num(y)) = (&a, &b) { V::Num(x - y) } else { V::None }
        }
        fn num_mul(&mut self, a: V, b: V) -> V {
            if let (V::Num(x), V::Num(y)) = (&a, &b) { V::Num(x * y) } else { V::None }
        }
        fn num_div(&mut self, a: V, b: V) -> V {
            if let (V::Num(x), V::Num(y)) = (&a, &b) { V::Num(x / y) } else { V::None }
        }
        fn num_neg(&mut self, a: V) -> V {
            if let V::Num(x) = a { V::Num(-x) } else { V::None }
        }

        fn handle_list(&mut self, _f: &str, _l: i32, list: V, item: V) -> V {
            let mut items = match list { V::List(v) => v, V::None => Vec::new(), other => vec![other] };
            if !matches!(item, V::None) { items.push(item); }
            V::List(items)
        }

        fn account(&mut self, _f: &str, _l: i32, n: V) -> V { self.tag("account", vec![n]) }
        fn amount(&mut self, _f: &str, _l: i32, n: V, c: V) -> V { self.tag("amount", vec![n, c]) }
        fn compound_amount(&mut self, _f: &str, _l: i32, p: V, t: V, c: V) -> V { self.tag("compound_amount", vec![p, t, c]) }
        fn cost_merge(&mut self, _f: &str, _l: i32, _: V) -> V { self.tag("cost_merge", vec![]) }
        fn cost_spec(&mut self, _f: &str, _l: i32, c: V, total: bool) -> V { self.tag("cost_spec", vec![c, V::Bool(total)]) }
        fn key_value(&mut self, _f: &str, _l: i32, k: V, v: V) -> V { self.tag("key_value", vec![k, v]) }
        fn custom_value(&mut self, _f: &str, _l: i32, v: V, d: V) -> V { self.tag("custom_value", vec![v, d]) }
        fn tag_link_new(&mut self, _f: &str, _l: i32) -> V { self.tag("tag_link_new", vec![]) }
        #[allow(non_snake_case)]
        fn tag_link_TAG(&mut self, _f: &str, _l: i32, tl: V, t: V) -> V { self.tag("tag_link_TAG", vec![tl, t]) }
        #[allow(non_snake_case)]
        fn tag_link_LINK(&mut self, _f: &str, _l: i32, tl: V, l: V) -> V { self.tag("tag_link_LINK", vec![tl, l]) }
        fn posting(&mut self, _f: &str, _l: i32, a: V, u: V, c: V, p: V, t: bool, fl: u8) -> V {
            self.tag("posting", vec![a, u, c, p, V::Bool(t), V::Num(Decimal::from(fl))])
        }
        fn transaction(&mut self, _f: &str, _l: i32, d: V, fl: u8, s: V, tl: V, pst: V) -> V {
            self.tag("transaction", vec![d, V::Num(Decimal::from(fl)), s, tl, pst])
        }
        fn open(&mut self, _f: &str, _l: i32, d: V, a: V, c: V, b: V, kv: V) -> V { self.tag("open", vec![d, a, c, b, kv]) }
        fn close(&mut self, _f: &str, _l: i32, d: V, a: V, kv: V) -> V { self.tag("close", vec![d, a, kv]) }
        fn commodity(&mut self, _f: &str, _l: i32, d: V, c: V, kv: V) -> V { self.tag("commodity", vec![d, c, kv]) }
        fn pad(&mut self, _f: &str, _l: i32, d: V, a: V, s: V, kv: V) -> V { self.tag("pad", vec![d, a, s, kv]) }
        fn balance(&mut self, _f: &str, _l: i32, d: V, a: V, am: V, tol: V, kv: V) -> V { self.tag("balance", vec![d, a, am, tol, kv]) }
        fn price(&mut self, _f: &str, _l: i32, d: V, c: V, a: V, kv: V) -> V { self.tag("price", vec![d, c, a, kv]) }
        fn event(&mut self, _f: &str, _l: i32, d: V, t: V, dsc: V, kv: V) -> V { self.tag("event", vec![d, t, dsc, kv]) }
        fn query(&mut self, _f: &str, _l: i32, d: V, n: V, q: V, kv: V) -> V { self.tag("query", vec![d, n, q, kv]) }
        fn note(&mut self, _f: &str, _l: i32, d: V, a: V, c: V, tl: V, kv: V) -> V { self.tag("note", vec![d, a, c, tl, kv]) }
        fn document(&mut self, _f: &str, _l: i32, d: V, a: V, fn_: V, tl: V, kv: V) -> V { self.tag("document", vec![d, a, fn_, tl, kv]) }
        fn custom(&mut self, _f: &str, _l: i32, d: V, dt: V, vs: V, kv: V) -> V { self.tag("custom", vec![d, dt, vs, kv]) }
        fn option(&mut self, _f: &str, _l: i32, k: V, v: V) -> V { self.tag("option", vec![k, v]) }
        fn include(&mut self, _f: &str, _l: i32, n: V) -> V { self.tag("include", vec![n]) }
        fn plugin(&mut self, _f: &str, _l: i32, n: V, c: V) -> V { self.tag("plugin", vec![n, c]) }
        fn pushtag(&mut self, _f: &str, _l: i32, t: V) -> V { self.tag("pushtag", vec![t]) }
        fn poptag(&mut self, _f: &str, _l: i32, t: V) -> V { self.tag("poptag", vec![t]) }
        fn pushmeta(&mut self, _f: &str, _l: i32, k: V) -> V { self.tag("pushmeta", vec![k]) }
        fn popmeta(&mut self, _f: &str, _l: i32, k: V) -> V { self.tag("popmeta", vec![k]) }
        fn pipe_deprecated_error(&mut self, _f: &str, _l: i32) -> V { self.tag("pipe_deprecated_error", vec![]) }
        fn store_result(&mut self, _f: &str, _l: i32, e: V) -> V { self.rec("store_result".into()); e }
        fn build_grammar_error(&mut self, _f: &str, _l: i32, m: &str) { self.rec(format!("grammar_error: {m}")); }
        fn build_lexer_error(&mut self, _f: &str, _l: i32, m: &str) { self.rec(format!("lexer_error: {m}")); }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn mk() -> MockBuilder { MockBuilder::default() }

        #[test]
        fn value_constructors_produce_expected_variants() {
            let mut b = mk();
            assert_eq!(b.value_from_number(Decimal::from(42)), V::Num(Decimal::from(42)));
            assert_eq!(b.value_from_string("hello"), V::Str("hello".into()));
            assert_eq!(b.value_from_currency("USD"), V::Str("USD".into()));
            assert_eq!(b.value_from_account_str("Assets:Cash"), V::Str("Assets:Cash".into()));
            assert_eq!(b.value_from_tag("trip"), V::Str("trip".into()));
            assert_eq!(b.value_from_link("doc-1"), V::Str("doc-1".into()));
            assert_eq!(b.value_from_key("payee"), V::Str("payee".into()));
            assert_eq!(b.value_from_bool(true), V::Bool(true));
            assert_eq!(b.value_none(), V::None);
            assert_eq!(b.value_missing(), V::Missing);
            let d = NaiveDate::from_ymd_opt(2026, 5, 13).unwrap();
            assert_eq!(b.value_from_date(d), V::Date(d));
        }

        #[test]
        fn num_arithmetic_operates_on_decimals() {
            let mut b = mk();
            let a = b.value_from_number(Decimal::from(10));
            let c = b.value_from_number(Decimal::from(4));
            assert_eq!(b.num_add(a.clone(), c.clone()), V::Num(Decimal::from(14)));
            assert_eq!(b.num_sub(a.clone(), c.clone()), V::Num(Decimal::from(6)));
            assert_eq!(b.num_mul(a.clone(), c.clone()), V::Num(Decimal::from(40)));
            assert_eq!(b.num_div(a.clone(), c.clone()), V::Num(Decimal::new(25, 1)));
            assert_eq!(b.num_neg(a), V::Num(Decimal::from(-10)));
            // non-numeric operands fall through to None.
            assert_eq!(b.num_add(V::None, V::None), V::None);
        }

        #[test]
        fn handle_list_appends_items_and_skips_none() {
            let mut b = mk();
            let list = b.handle_list("f", 1, V::None, V::Str("a".into()));
            let list = b.handle_list("f", 2, list, V::Str("b".into()));
            let list = b.handle_list("f", 3, list, V::None);
            assert_eq!(list, V::List(vec![V::Str("a".into()), V::Str("b".into())]));
        }

        #[test]
        fn directive_builders_record_tagged_tuples() {
            let mut b = mk();
            let acct = b.account("f", 1, V::Str("Assets:Cash".into()));
            assert_eq!(acct, V::Tagged("account".into(), vec![V::Str("Assets:Cash".into())]));

            let amt = b.amount("f", 1, V::Num(Decimal::from(5)), V::Str("USD".into()));
            assert_eq!(
                amt,
                V::Tagged("amount".into(), vec![V::Num(Decimal::from(5)), V::Str("USD".into())])
            );

            let p = b.posting(
                "f", 1,
                V::Str("Assets:Cash".into()),
                V::None, V::None, V::None,
                false, b'*',
            );
            assert_eq!(
                p,
                V::Tagged(
                    "posting".into(),
                    vec![
                        V::Str("Assets:Cash".into()),
                        V::None, V::None, V::None,
                        V::Bool(false),
                        V::Num(Decimal::from(b'*')),
                    ]
                )
            );
        }

        #[test]
        fn store_result_records_trace_and_returns_input() {
            let mut b = mk();
            let entries = V::List(vec![V::Str("e".into())]);
            let out = b.store_result("f", 1, entries.clone());
            assert_eq!(out, entries);
            assert_eq!(*b.trace.borrow(), vec!["store_result".to_string()]);
        }

        #[test]
        fn error_builders_record_messages() {
            let mut b = mk();
            b.build_grammar_error("f", 1, "boom");
            b.build_lexer_error("f", 2, "bad token");
            assert_eq!(
                *b.trace.borrow(),
                vec!["grammar_error: boom".to_string(), "lexer_error: bad token".to_string()]
            );
        }
    }
}
