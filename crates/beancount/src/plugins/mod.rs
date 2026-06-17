//! Port of `beancount/plugins/*.py` — the user-pluggable plugin set.
//!
//! Each leaf plugin exposes one or more functions matching upstream's
//! `__plugins__` protocol: `fn(entries, options_map, config) -> (entries, errors)`.
//! Meta-plugins (`auto`, `pedantic`) export a `pub fn expand() -> &'static [&'static str]`
//! returning the ordered list of leaf plugin names that compose them.

use crate::core::data::{Directive, Meta};

pub mod auto;
pub mod auto_accounts;
pub mod check_average_cost;
pub mod check_closing;
pub mod check_commodity;
pub mod check_drained;
pub mod close_tree;
pub mod coherent_cost;
pub mod commodity_attr;
pub mod currency_accounts;
pub mod implicit_prices;
pub mod leafonly;
pub mod noduplicates;
pub mod nounused;
pub mod onecommodity;
pub mod pedantic;
pub mod sellgains;
pub mod unique_prices;

/// Common error shape for all plugin modules.
///
/// `kind` is the upstream-Python FQN of the error class (e.g.
/// `"beancount.plugins.nounused.UnusedAccountError"`); `run_transformations`
/// passes it through to `LoadError.error_kind` for upstream-name parity.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginError {
    pub source: Meta,
    pub message: String,
    pub entry: Option<Directive>,
    pub kind: &'static str,
}
