use beancount::parser::layout::Layout;
use std::path::PathBuf;

#[test]
fn example_beancount_lexes_without_errors() {
    // Resolve relative to this crate's manifest so the test works regardless
    // of whether the workspace lives at $REPO or $REPO/.claude/worktrees/*.
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../beancount/examples/example.beancount")
        .canonicalize()
        .or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../../beancount/examples/example.beancount")
                .canonicalize()
        })
        .expect("locate example.beancount");
    let s = std::fs::read_to_string(&p).expect("read example");
    // Drive the *Layout* — it consumes org-mode lines that the raw logos
    // lexer cannot. Any leftover errors are real bad-input errors.
    let errs: Vec<_> = Layout::new(&s).filter_map(|r| r.err()).collect();
    assert!(
        errs.is_empty(),
        "{} layout errors: first = {:?}",
        errs.len(),
        errs.first()
    );
}
