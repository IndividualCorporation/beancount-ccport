//! Port of `beancount/parser/options.py` — the options-map (loader-relevant subset).
//!
//! M4 ports only the keys the loader and the eight `ops` modules actually read
//! (~13 keys), not the full ~80-key upstream surface (deferred to M6/M7). The
//! struct is the Rust-side typed view; `OptionsMap::default()` reproduces the
//! relevant entries of upstream's `OPTIONS_DEFAULTS`.

use rust_decimal::Decimal;
use std::collections::HashMap;

use crate::core::display_context::DisplayContext;

/// Port of upstream's `plugin_processing_mode` option value (`"default"` /
/// `"raw"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginProcessingMode {
    Default,
    Raw,
}

impl PluginProcessingMode {
    /// Parse the upstream string value.
    pub fn from_str_value(value: &str) -> Option<Self> {
        match value {
            "default" => Some(PluginProcessingMode::Default),
            "raw" => Some(PluginProcessingMode::Raw),
            _ => None,
        }
    }

    /// The upstream string value.
    pub fn as_str_value(self) -> &'static str {
        match self {
            PluginProcessingMode::Default => "default",
            PluginProcessingMode::Raw => "raw",
        }
    }
}

/// Loader/ops-relevant subset of upstream's options-map. Additional keys are
/// added only as `ops`/`loader` code references them.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionsMap {
    pub filename: Option<String>,
    pub include: Vec<String>,
    pub plugin: Vec<(String, Option<String>)>,
    /// The `--auto`-enabled plugins (`loader.PLUGINS_AUTO`). Upstream keeps this
    /// as a module-level mutable list filled by `bean-check --auto`; the Rust
    /// loader receives it via the PyO3 seam since it is set at runtime, not
    /// statically. Empty unless `--auto` is in effect.
    pub plugins_auto: Vec<(String, Option<String>)>,
    pub plugin_processing_mode: PluginProcessingMode,
    pub operating_currency: Vec<String>,
    pub documents: Vec<String>,
    pub tolerance_multiplier: Decimal,
    pub infer_tolerance_from_cost: bool,
    pub inferred_tolerance_default: HashMap<String, Decimal>,
    pub insert_pythonpath: bool,
    pub pythonpath: Vec<String>,
    pub input_hash: Option<String>,
    pub allow_deprecated_none_for_tags_and_links: bool,
    pub dcontext: DisplayContext,
    pub conversion_currency: String,
    pub account_previous_balances: String,
    pub account_previous_earnings: String,
    pub account_previous_conversions: String,
    pub account_current_earnings: String,
    pub account_current_conversions: String,
}

impl Default for OptionsMap {
    /// Mirrors the loader-relevant entries of upstream's `OPTIONS_DEFAULTS`.
    fn default() -> Self {
        Self {
            filename: None,
            include: Vec::new(),
            plugin: Vec::new(),
            plugins_auto: Vec::new(),
            plugin_processing_mode: PluginProcessingMode::Default,
            operating_currency: Vec::new(),
            documents: Vec::new(),
            // Upstream default: D("0.5").
            tolerance_multiplier: Decimal::new(5, 1),
            infer_tolerance_from_cost: false,
            inferred_tolerance_default: HashMap::new(),
            insert_pythonpath: false,
            pythonpath: Vec::new(),
            input_hash: None,
            allow_deprecated_none_for_tags_and_links: false,
            dcontext: DisplayContext::default(),
            conversion_currency: "NOTHING".into(),
            account_previous_balances: "Opening-Balances".into(),
            account_previous_earnings: "Earnings:Previous".into(),
            account_previous_conversions: "Conversions:Previous".into(),
            account_current_earnings: "Earnings:Current".into(),
            account_current_conversions: "Conversions:Current".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_options_defaults_subset() {
        let opts = OptionsMap::default();
        assert_eq!(opts.filename, None);
        assert!(opts.include.is_empty());
        assert!(opts.plugin.is_empty());
        assert_eq!(opts.plugin_processing_mode, PluginProcessingMode::Default);
        assert!(opts.operating_currency.is_empty());
        assert!(opts.documents.is_empty());
        assert_eq!(opts.tolerance_multiplier, Decimal::new(5, 1));
        assert!(!opts.insert_pythonpath);
        assert!(opts.pythonpath.is_empty());
        assert_eq!(opts.input_hash, None);
        assert!(!opts.allow_deprecated_none_for_tags_and_links);
    }

    #[test]
    fn plugin_processing_mode_roundtrips() {
        assert_eq!(
            PluginProcessingMode::from_str_value("default"),
            Some(PluginProcessingMode::Default)
        );
        assert_eq!(
            PluginProcessingMode::from_str_value("raw"),
            Some(PluginProcessingMode::Raw)
        );
        assert_eq!(PluginProcessingMode::from_str_value("bogus"), None);
        assert_eq!(PluginProcessingMode::Default.as_str_value(), "default");
        assert_eq!(PluginProcessingMode::Raw.as_str_value(), "raw");
    }
}
