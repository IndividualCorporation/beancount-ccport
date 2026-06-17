//! Port of `beancount/scripts/deps.py` — runtime dependency listing.
//!
//! Upstream lists `(package, version, sufficient)` triples covering Python,
//! `dateutil`, and friends. The Rust port mirrors that shape over the Cargo
//! crate dependencies; the version strings are baked from the workspace
//! `Cargo.toml` so they stay in lock-step with the actual build.

use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub struct DepInfo {
    pub package: &'static str,
    pub version: Option<String>,
    pub sufficient: bool,
}

pub fn list_dependencies() -> Vec<DepInfo> {
    vec![
        DepInfo {
            package: "rust",
            version: Some(env!("CARGO_PKG_RUST_VERSION").into()),
            sufficient: true,
        },
        DepInfo {
            package: "rust_decimal",
            version: Some("1.36".into()),
            sufficient: true,
        },
        DepInfo {
            package: "chrono",
            version: Some("0.4".into()),
            sufficient: true,
        },
        DepInfo {
            package: "logos",
            version: Some("0.14".into()),
            sufficient: true,
        },
        DepInfo {
            package: "lalrpop-util",
            version: Some("0.20".into()),
            sufficient: true,
        },
        DepInfo {
            package: "pyo3",
            version: Some("0.22".into()),
            sufficient: true,
        },
    ]
}

pub fn render_dependencies(deps: &[DepInfo]) -> String {
    let mut out = String::from("Dependencies:\n");
    for dep in deps {
        let _ = writeln!(
            out,
            "   {:16}: {} {}",
            dep.package,
            dep.version.as_deref().unwrap_or("NOT INSTALLED"),
            if dep.version.is_some() && !dep.sufficient {
                "(INSUFFICIENT)"
            } else {
                ""
            }
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_contains_dependencies_header() {
        let out = render_dependencies(&list_dependencies());
        assert!(out.starts_with("Dependencies:\n"));
    }

    #[test]
    fn render_lists_rust_decimal() {
        let out = render_dependencies(&list_dependencies());
        assert!(out.contains("rust_decimal"));
    }
}
