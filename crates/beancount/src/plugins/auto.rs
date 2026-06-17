//! Port of `beancount/plugins/auto.py`.
//! Meta-plugin: combines auto_accounts + implicit_prices.

pub fn expand() -> &'static [&'static str] {
    &[
        "beancount.plugins.auto_accounts",
        "beancount.plugins.implicit_prices",
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn expand_returns_two_entries_in_order() {
        let names = super::expand();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0], "beancount.plugins.auto_accounts");
        assert_eq!(names[1], "beancount.plugins.implicit_prices");
    }
}
