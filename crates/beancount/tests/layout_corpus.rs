use beancount::parser::layout::{Layout, LayoutToken};
use std::path::PathBuf;

#[test]
fn example_corpus_lays_out_cleanly() {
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
    let mut indent_count = 0usize;
    let mut eol_count = 0usize;
    let mut eof_count = 0usize;
    let mut errors = Vec::new();
    for t in Layout::new(&s) {
        match t {
            Ok((_, LayoutToken::Indent, _)) => indent_count += 1,
            Ok((_, LayoutToken::Eol, _)) => eol_count += 1,
            Ok((_, LayoutToken::Eof, _)) => eof_count += 1,
            Ok(_) => {}
            Err(e) => errors.push(format!("{e:?}")),
        }
    }
    assert!(
        errors.is_empty(),
        "{} layout errors: first = {}",
        errors.len(),
        errors.first().cloned().unwrap_or_default()
    );
    assert!(
        indent_count > 100,
        "expected lots of postings: got {indent_count}"
    );
    assert_eq!(eof_count, 1);
    assert!(
        eol_count > indent_count,
        "every posting line has an EOL: eol={eol_count} indent={indent_count}"
    );
}
