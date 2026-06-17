//! Port of `beancount/plugins/pedantic.py`.
//! Meta-plugin: combines the 8 pedantic plugins (sourced from upstream
//! `pedantic.py:17-27` literal order).

pub fn expand() -> &'static [&'static str] {
    &[
        "beancount.plugins.check_commodity",
        "beancount.plugins.coherent_cost",
        "beancount.plugins.leafonly",
        "beancount.plugins.noduplicates",
        "beancount.plugins.nounused",
        "beancount.plugins.onecommodity",
        "beancount.plugins.sellgains",
        "beancount.plugins.unique_prices",
        "beancount.plugins.check_drained",
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn expand_returns_nine_entries_in_upstream_order() {
        let names = super::expand();
        assert_eq!(names.len(), 9);
        assert_eq!(names[0], "beancount.plugins.check_commodity");
        assert_eq!(names[8], "beancount.plugins.check_drained");
    }
}
