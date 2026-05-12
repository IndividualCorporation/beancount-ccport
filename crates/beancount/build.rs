fn main() {
    // Re-runs on grammar changes. The actual grammar file lands in Task 6.1;
    // until then this is a no-op that compiles cleanly.
    println!("cargo:rerun-if-changed=src/parser/grammar.lalrpop");
    println!("cargo:rerun-if-changed=src/parser/spikes/toy_grammar.lalrpop");

    let has_grammar = std::path::Path::new("src/parser/grammar.lalrpop").exists();
    let has_spike_grammar = std::path::Path::new("src/parser/spikes/toy_grammar.lalrpop").exists();

    if has_grammar || has_spike_grammar {
        // process_dir walks the parser tree and emits one .rs per .lalrpop
        // file into OUT_DIR, preserving the relative path.
        lalrpop::Configuration::new()
            .process_dir("src/parser")
            .expect("lalrpop generation failed");
    }
}
