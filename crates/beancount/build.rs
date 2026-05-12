fn main() {
    // Re-runs on grammar changes. The actual grammar file lands in Task 6.1;
    // until then this is a no-op that compiles cleanly.
    println!("cargo:rerun-if-changed=src/parser/grammar.lalrpop");
    if std::path::Path::new("src/parser/grammar.lalrpop").exists() {
        lalrpop::process_root().expect("lalrpop generation failed");
    }
}
