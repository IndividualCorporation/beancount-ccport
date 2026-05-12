#![cfg(feature = "spikes")]

use beancount::parser::spikes::builder_roundtrip;

#[test]
fn pyo3_can_round_trip_through_grammar_builder() {
    pyo3::prepare_freethreaded_python();
    builder_roundtrip::run().unwrap();
}
