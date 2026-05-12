//! Parser subsystem. Mirrors `beancount/parser/`.

// Modules grow in later tasks; in 1.3 we keep the tree compiling with an
// empty `mod.rs`.

#[cfg(feature = "spikes")]
pub mod spikes;

// Generated LALRPOP modules. The build script emits these into OUT_DIR; the
// spike toy grammar lives under spikes/.
#[cfg(feature = "spikes")]
#[allow(clippy::all)]
#[allow(dead_code)]
#[allow(unused_imports)]
mod toy_grammar {
    include!(concat!(env!("OUT_DIR"), "/src/parser/spikes/toy_grammar.rs"));
}
