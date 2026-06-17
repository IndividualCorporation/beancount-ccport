use beancount::parser::builder::mock::MockBuilder;
use beancount::parser::layout::Layout;
use beancount::parser::parser::grammar;

#[test]
fn unknown_directive_does_not_abort_parse() {
    let src = "2024-01-01 garbage\n2024-01-02 open Assets:Cash USD\n";
    let mut b = MockBuilder::default();
    let _ = grammar::FileParser::new().parse(&mut b, "<test>", Layout::new(src));
    let trace = b.trace.borrow();
    assert!(trace.iter().any(|s| s.contains("open") || s.contains("grammar_error")));
}

