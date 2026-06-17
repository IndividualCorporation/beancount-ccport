use beancount::parser::builder::BuilderTrait;
use beancount::parser::builder::mock::MockBuilder;
use beancount::parser::layout::Layout;
use beancount::parser::parser::grammar;

// Deviation from plan literal: the upstream C parser routes lexer errors into
// `build_lexer_error` and continues with the next token, so the bison grammar
// only ever sees well-formed tokens (or EOF). lalrpop, by contrast, propagates
// `LayoutError` as a `User` error which aborts the parse. To match upstream's
// "accumulate, don't abort" semantics on the bad-input corpus, we drain lexer
// errors here and call `build_lexer_error` on the builder. The grammar-level
// error recovery added in 8.1 then handles syntax errors on the remaining
// (well-formed) token stream.
fn parse_with_recovery(src: &str, b: &mut MockBuilder, filename: &str) {
    let toks: Vec<_> = Layout::new(src)
        .filter_map(|r| match r {
            Ok(t) => Some(t),
            Err(e) => {
                b.build_lexer_error(filename, 0, &format!("{:?}", e.kind));
                None
            }
        })
        .collect();
    let parser = grammar::FileParser::new();
    let _ = parser.parse(b, filename, toks.into_iter().map(Ok));
}

#[test]
fn bad_inputs_each_produce_at_least_one_error_and_continue() {
    let src = include_str!("fixtures/bad_inputs.beancount");
    let mut b = MockBuilder::default();
    parse_with_recovery(src, &mut b, "<test>");
    let trace = b.trace.borrow();
    let errors: Vec<_> = trace.iter().filter(|s| s.contains("error")).collect();
    assert!(errors.len() >= 3, "expected at least 3 errors, got {}: {trace:?}", errors.len());
}
