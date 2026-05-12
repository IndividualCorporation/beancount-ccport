//! Spike (Task 2.1): prove a Rust function can call
//! `beancount.parser.grammar.Builder().posting(...)` and receive a Python
//! `Posting` `NamedTuple`. This de-risks the PyO3 ↔ upstream Builder boundary
//! before the real `PyBuilder` wraps every grammar callback in Group 7.

use pyo3::prelude::*;

/// Calls `Builder().posting(filename, lineno, account, None, None, None, False, 0)`
/// and asserts the return type is named `Posting`.
pub fn run() -> PyResult<()> {
    Python::with_gil(|py| {
        let grammar = py.import_bound("beancount.parser.grammar")?;
        let builder = grammar.getattr("Builder")?.call0()?;
        let none = py.None();
        let posting = builder.call_method1(
            "posting",
            (
                "test.beancount",
                1i64,
                "Assets:Cash",
                none.clone_ref(py),
                none.clone_ref(py),
                none.clone_ref(py),
                false,
                0u8,
            ),
        )?;
        let type_name: String = posting.get_type().getattr("__name__")?.extract()?;
        assert_eq!(type_name, "Posting", "expected NamedTuple Posting, got {type_name}");
        // Cross-check the account field round-trips.
        let account: String = posting.getattr("account")?.extract()?;
        assert_eq!(account, "Assets:Cash");
        Ok(())
    })
}
