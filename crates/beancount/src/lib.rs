//! Beancount core library. Mirrors `beancount/__init__.py`.
//!
//! In M1 only the parser module is populated. Later milestones add `core/`,
//! `loader.rs`, `api.rs`, `ops/`, etc.

pub mod core;
pub mod loader;
pub mod ops;
pub mod parser;
pub mod plugins;
pub mod scripts;
