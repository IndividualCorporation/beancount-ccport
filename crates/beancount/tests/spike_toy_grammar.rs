#![cfg(feature = "spikes")]

use beancount::parser::spikes::toy;

#[test]
fn toy_grammar_evaluates_sum() {
    assert_eq!(toy::parse("1 + 2 + 3").unwrap(), 6);
    assert_eq!(toy::parse("42").unwrap(), 42);
}
