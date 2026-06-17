use beancount::parser::builder::mock::MockBuilder;
use beancount::parser::layout::Layout;
use beancount::parser::parser::grammar;
use std::path::PathBuf;

fn locate_example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../beancount/examples/example.beancount")
        .canonicalize()
        .or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../../beancount/examples/example.beancount")
                .canonicalize()
        })
        .expect("locate example.beancount")
}

#[test]
fn grammar_accepts_full_example_corpus() {
    let p = locate_example();
    let s = std::fs::read_to_string(&p).expect("read example");
    let mut b = MockBuilder::default();
    let parser = grammar::FileParser::new();
    let r = parser.parse(&mut b, "example.beancount", Layout::new(&s));
    assert!(r.is_ok(), "grammar rejected example corpus: {r:?}");
    // Sanity check the trace recorded the final store_result.
    assert!(b
        .trace
        .borrow()
        .iter()
        .any(|s| s == "store_result"),
        "expected store_result trace entry, got {:?}",
        b.trace.borrow());
}
