use md5::{Digest, Md5};
use std::io::Read;

// Mirror upstream `beancount/parser/hashsrc.py::PARSER_SOURCE_FILES`. The
// combined MD5 of these files (in this order) is exposed at compile time as
// `BEANCOUNT_RS_SOURCE_HASH`, consumed by `parser::hashsrc::SOURCE_HASH`. The
// hash matches what upstream's runtime `hashsrc.hash_parser_source_files`
// recomputes, suppressing the "parser is out-of-date" `UserWarning`.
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
    println!("cargo:rerun-if-changed=src/parser/grammar.lalrpop");
    if std::path::Path::new("src/parser/grammar.lalrpop").exists() {
        lalrpop::Configuration::new()
            .process_dir("src/parser")
            .expect("lalrpop generation failed");
    }

    let mut h = Md5::new();
    for name in PARSER_SOURCE_FILES {
        let path = format!("../../../beancount/beancount/parser/{}", name);
        let mut f = std::fs::File::open(&path).unwrap_or_else(|_| panic!("{}", &path));
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        h.update(&buf);
        println!("cargo:rerun-if-changed={}", path);
    }
    let digest = h.finalize();
    println!("cargo:rustc-env=BEANCOUNT_RS_SOURCE_HASH={:x}", digest);
}
