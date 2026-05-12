//! PyO3 facade. Builds the `_parser` Python extension module that drops in
//! at `../beancount/beancount/parser/_parser*.so`.

use pyo3::prelude::*;

#[pymodule]
fn _parser(_py: Python<'_>, _m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Parser class added in Task 7.1.
    Ok(())
}
