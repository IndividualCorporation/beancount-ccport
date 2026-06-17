// The upstream-C-source MD5 baked into the Rust extension as `SOURCE_HASH`
// is computed by `crates/beancount/build.rs` (the single source of truth).
// This `build.rs` exists only to declare `rerun-if-changed` triggers on the
// upstream C source files, so editing one of them forces this crate (and
// its `_parser` cdylib) to rebuild alongside the lib.
const PARSER_SOURCE_FILES: &[&str] = &[
    "lexer.l",
    "grammar.y",
    "decimal.h",
    "decimal.c",
    "macros.h",
    "parser.h",
    "parser.c",
    "tokens.h",
];

fn main() {
    for name in PARSER_SOURCE_FILES {
        let path = format!("../../../beancount/beancount/parser/{}", name);
        println!("cargo:rerun-if-changed={}", path);
    }
}
