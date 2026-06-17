//! Source-hash interface mirroring upstream `beancount/parser/hashsrc.py`.
//!
//! Upstream's flex/bison build bakes an MD5 of the C parser sources into the
//! `_parser` extension as `SOURCE_HASH`. At runtime `hashsrc.check_parser_source_files`
//! re-hashes the on-disk C source files and warns if they drift from the
//! baked value. Our Rust extension exposes a `SOURCE_HASH` computed at build
//! time over the *same* upstream C source files (see `crates/beancount-py/build.rs`)
//! so the upstream check finds equality and emits no `UserWarning`.

use indexmap::IndexMap;
use md5::{Digest, Md5};

/// MD5 hex digest of the upstream C parser source files, computed at build
/// time. Surfaced to Python as `_parser.SOURCE_HASH` so upstream's
/// `hashsrc.check_parser_source_files(_parser)` finds equality with its own
/// recomputed hash.
pub const SOURCE_HASH: &str = env!("BEANCOUNT_RS_SOURCE_HASH");

/// Names of the upstream C parser source files, in the order upstream's
/// `hashsrc.PARSER_SOURCE_FILES` walks them. The combined MD5 hashes the
/// concatenation of these files in order.
pub const PARSER_SOURCE_FILES: &[&str] = &[
    "lexer.l",
    "grammar.y",
    "decimal.h",
    "decimal.c",
    "macros.h",
    "parser.h",
    "parser.c",
    "tokens.h",
];

/// Embedded copies of the upstream C parser source files, one byte slice per
/// entry in `PARSER_SOURCE_FILES`. Kept in lock-step with the build-time MD5
/// computed by `crates/beancount-py/build.rs`.
const PARSER_SOURCE_BYTES: &[(&str, &[u8])] = &[
    ("lexer.l", include_bytes!("../../../../../beancount/beancount/parser/lexer.l")),
    ("grammar.y", include_bytes!("../../../../../beancount/beancount/parser/grammar.y")),
    ("decimal.h", include_bytes!("../../../../../beancount/beancount/parser/decimal.h")),
    ("decimal.c", include_bytes!("../../../../../beancount/beancount/parser/decimal.c")),
    ("macros.h", include_bytes!("../../../../../beancount/beancount/parser/macros.h")),
    ("parser.h", include_bytes!("../../../../../beancount/beancount/parser/parser.h")),
    ("parser.c", include_bytes!("../../../../../beancount/beancount/parser/parser.c")),
    ("tokens.h", include_bytes!("../../../../../beancount/beancount/parser/tokens.h")),
];

/// Mirrors the return shape of upstream `hashsrc.check_parser_source_files`:
/// a combined MD5 hex digest plus the per-file source bytes used to produce it.
/// Insertion order matches `PARSER_SOURCE_FILES`.
pub struct SourceHashInfo {
    pub combined_md5_hex: String,
    pub sources: IndexMap<String, Vec<u8>>,
}

/// Recompute the MD5 of the embedded upstream C parser sources and return it
/// alongside the per-file bytes. Matches the upstream
/// `(combined_hex_md5, {source_filename: source_bytes})` tuple shape.
pub fn check_parser_source_files() -> SourceHashInfo {
    let mut hasher = Md5::new();
    let mut sources: IndexMap<String, Vec<u8>> = IndexMap::new();
    for (name, bytes) in PARSER_SOURCE_BYTES {
        hasher.update(bytes);
        sources.insert((*name).to_string(), bytes.to_vec());
    }
    let digest = hasher.finalize();
    SourceHashInfo {
        combined_md5_hex: format!("{:x}", digest),
        sources,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_hash_is_32_char_hex() {
        // Matches upstream's `assertTrue(len(_parser.SOURCE_HASH) >= 32)`.
        assert!(SOURCE_HASH.len() >= 32);
        assert!(SOURCE_HASH.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn check_parser_source_files_matches_constant() {
        // The combined MD5 returned at runtime must equal the build-time
        // constant — that's the invariant that suppresses upstream's
        // `UserWarning: ... is out-of-date`.
        let info = check_parser_source_files();
        assert_eq!(info.combined_md5_hex, SOURCE_HASH);
    }

    #[test]
    fn check_parser_source_files_preserves_order() {
        // Upstream uses a `dict` whose iteration order matches the
        // `PARSER_SOURCE_FILES` list. Our IndexMap mirrors that.
        let info = check_parser_source_files();
        let names: Vec<&str> = info.sources.keys().map(String::as_str).collect();
        assert_eq!(names, PARSER_SOURCE_FILES);
    }
}
