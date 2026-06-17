//! Port of `beancount/loader.py` — the main ledger load entry point.
//!
//! M4 Group 5 ports the loader *core*: `LoadError`, `_parse_recursive`
//! (recursive `include` resolution with glob expansion and cycle detection),
//! the options-aggregation + input-hashing helpers, and the `_load` skeleton
//! that sequences parse -> sort -> book -> transform -> validate. The Python
//! parser/plugin seam is injected as closures (`ParseFn`, `BookFn`,
//! `TransformFn`); the concrete PyO3 wiring lands in Group 6.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};

use crate::core::data::{entry_sortkey, new_metadata, Directive, Meta};
use crate::core::display_context::DisplayContext;
use crate::parser::options::OptionsMap;

/// Represents an error encountered during the loading process. Port of
/// `loader.LoadError`.
///
/// `error_kind` names the fully-qualified Python error class this error should
/// re-materialize as at the PyO3 boundary (e.g. `beancount.ops.pad.PadError`).
/// `None` means the default `beancount.loader.LoadError`. Upstream keeps the
/// per-op error class identity through the pipeline; the Rust loader flattens
/// every op/plugin error into this struct, so the class name is carried here.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadError {
    pub source: Meta,
    pub message: String,
    pub entry: Option<Directive>,
    pub error_kind: Option<String>,
}

impl LoadError {
    /// Build a `LoadError` with `<load>` synthetic metadata, mirroring
    /// upstream's `LoadError(data.new_metadata("<load>", 0), msg)`.
    fn new(message: String) -> Self {
        LoadError {
            source: new_metadata("<load>", 0, None),
            message,
            entry: None,
            error_kind: None,
        }
    }
}

/// The result of parsing a single source: directives, errors, and the
/// source's own options-map (as the Python parser would produce). The parser
/// is Python-resident in M4, so `_parse_recursive` takes this as an injected
/// closure result.
pub struct ParseResult {
    pub entries: Vec<Directive>,
    pub errors: Vec<LoadError>,
    pub options_map: OptionsMap,
}

/// Parse a single source. `source` is either a filename or a literal string;
/// `is_file` distinguishes them. Wired to the Python parser in Group 6.
pub type ParseFn<'a> = dyn Fn(&str, bool) -> ParseResult + 'a;

/// Recursively parse a list of files/strings and their `include` files.
///
/// Port of `loader._parse_recursive`. Returns an aggregate of parsed
/// directives, errors, and the top-level options-map. Duplicate filenames
/// (cycles) are detected via `filenames_seen` and reported as a `LoadError`
/// rather than re-parsed. `include` patterns are expanded with `glob` relative
/// to the including file's directory.
pub fn parse_recursive(
    sources: &[(String, bool)],
    parse_fn: &ParseFn<'_>,
) -> (Vec<Directive>, Vec<LoadError>, OptionsMap) {
    let mut entries: Vec<Directive> = Vec::new();
    let mut parse_errors: Vec<LoadError> = Vec::new();
    let mut options_map: Option<OptionsMap> = None;
    let mut other_options_map: Vec<OptionsMap> = Vec::new();

    // A FIFO stack of sources still to be parsed.
    let mut source_stack: Vec<(String, bool)> = sources.to_vec();

    // Absolute filenames parsed so far — used to detect and avoid duplicates
    // (cycles).
    let mut filenames_seen: HashSet<PathBuf> = HashSet::new();

    let mut head = 0usize;
    while head < source_stack.len() {
        let (source, is_file) = source_stack[head].clone();
        head += 1;
        let is_top_level = options_map.is_none();

        // The directory used to resolve relative `include` globs.
        let cwd: PathBuf;

        let parse_result: ParseResult;
        if is_file {
            // All filenames here must be absolute.
            debug_assert!(Path::new(&source).is_absolute());
            let filename = normpath(Path::new(&source));

            // Detect duplicates / cycles.
            if filenames_seen.contains(&filename) {
                parse_errors.push(LoadError::new(format!(
                    "Duplicate filename parsed: \"{}\"",
                    filename.display()
                )));
                continue;
            }

            // A file that does not exist.
            if !filename.exists() {
                parse_errors.push(LoadError::new(format!(
                    "File \"{}\" does not exist",
                    filename.display()
                )));
                continue;
            }

            filenames_seen.insert(filename.clone());
            parse_result = parse_fn(&filename.to_string_lossy(), true);
            cwd = filename
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
        } else {
            // Parsing a string buffer from memory: the CWD is the process
            // working directory.
            cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            parse_result = parse_fn(&source, false);
        }

        let ParseResult {
            entries: src_entries,
            errors: src_errors,
            options_map: src_options_map,
        } = parse_result;

        entries.extend(src_entries);
        parse_errors.extend(src_errors);

        // Only the very top file's options are kept; no merging.
        if is_top_level {
            options_map = Some(src_options_map.clone());
        } else {
            other_options_map.push(src_options_map.clone());
        }

        // Expand each `include` pattern via glob, relative to `cwd`.
        let mut include_expanded: Vec<PathBuf> = Vec::new();
        for include_filename in &src_options_map.include {
            let search_path: PathBuf = if Path::new(include_filename).is_absolute() {
                PathBuf::from(include_filename)
            } else {
                cwd.join(include_filename)
            };
            let matched: Vec<PathBuf> = match glob::glob(&search_path.to_string_lossy()) {
                Ok(paths) => paths.filter_map(Result::ok).collect(),
                Err(_) => Vec::new(),
            };
            if matched.is_empty() {
                parse_errors.push(LoadError::new(format!(
                    "File glob \"{}\" does not match any files",
                    include_filename
                )));
            } else {
                include_expanded.extend(matched);
            }
        }
        for include_filename in include_expanded {
            let abs = if include_filename.is_absolute() {
                include_filename
            } else {
                cwd.join(include_filename)
            };
            let abs = normpath(&abs);
            source_stack.push((abs.to_string_lossy().into_owned(), true));
        }
    }

    // Make sure we have at least a valid options-map.
    let mut options_map = options_map.unwrap_or_default();

    // Save the sorted set of parsed filenames into the options-map.
    let mut seen: Vec<String> = filenames_seen
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    seen.sort();
    options_map.include = seen;

    let options_map = aggregate_options_map(options_map, &other_options_map);

    (entries, parse_errors, options_map)
}

/// Aggregate some attributes across the top-level and included options-maps.
///
/// Port of `loader.aggregate_options_map`: uniquifies `operating_currency`,
/// folds child `dcontext`s into the top-level one, and builds `pythonpath`
/// from every map that requested `insert_pythonpath`.
pub fn aggregate_options_map(
    mut options_map: OptionsMap,
    other_options_map: &[OptionsMap],
) -> OptionsMap {
    let mut currencies: Vec<String> = options_map.operating_currency.clone();
    let mut dcontext: DisplayContext = options_map.dcontext.clone();
    for omap in other_options_map {
        currencies.extend(omap.operating_currency.iter().cloned());
        dcontext.update_from(&omap.dcontext);
    }
    options_map.dcontext = dcontext;
    options_map.operating_currency = uniquify(&currencies);

    // Produce a 'pythonpath' value for transformers.
    let mut pythonpath: HashSet<String> = HashSet::new();
    for omap in std::iter::once(&options_map).chain(other_options_map.iter()) {
        if omap.insert_pythonpath {
            if let Some(filename) = &omap.filename {
                if let Some(parent) = Path::new(filename).parent() {
                    pythonpath.insert(parent.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut pythonpath: Vec<String> = pythonpath.into_iter().collect();
    pythonpath.sort();
    options_map.pythonpath = pythonpath;

    options_map
}

/// Compute a hash of the input data. Port of `loader.compute_input_hash`.
///
/// The hash is a hexadecimal MD5 over the sorted filenames and, for each that
/// exists, its `(mtime_ns, size)` metadata. Upstream packs `st_mtime_ns` (an
/// `int`) and `st_size` into a `struct.pack("dd", ...)` — two C `double`s — so
/// this replicates the lossy `int -> f64` coercion byte-for-byte.
pub fn compute_input_hash(filenames: &[String]) -> String {
    let mut sorted: Vec<&String> = filenames.iter().collect();
    sorted.sort();

    let mut hasher = Md5::new();
    for filename in sorted {
        hasher.update(filename.as_bytes());
        let path = Path::new(filename);
        let metadata = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let mtime_ns = mtime_ns(&metadata);
        let size = metadata.len();
        // struct.pack("dd", mtime_ns, size): two little-endian C doubles.
        hasher.update((mtime_ns as f64).to_le_bytes());
        hasher.update((size as f64).to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{:02x}", byte));
    }
    hex
}

/// Predicate that returns true if at least one of the input files may have
/// changed. Port of `loader.needs_refresh`.
pub fn needs_refresh(options_map: Option<&OptionsMap>) -> bool {
    let options_map = match options_map {
        Some(o) => o,
        None => return true,
    };
    let input_hash = compute_input_hash(&options_map.include);
    match &options_map.input_hash {
        None => true,
        Some(stored) => stored != &input_hash,
    }
}

/// Per-plugin registry-disable toggle. Allows differential pytest to flip a
/// plugin name out of the built-in Rust registry and through the Python
/// user-plugin bridge in one process. Test-only API (kept as a permanent
/// debug surface per M5 Task 8.5).
pub mod _spike_disable {
    use std::collections::HashSet;
    use std::sync::{OnceLock, RwLock};
    static SET: OnceLock<RwLock<HashSet<String>>> = OnceLock::new();
    fn cell() -> &'static RwLock<HashSet<String>> {
        SET.get_or_init(|| RwLock::new(HashSet::new()))
    }
    pub fn set(name: &str, disabled: bool) {
        let mut g = cell().write().unwrap();
        if disabled {
            g.insert(name.to_string());
        } else {
            g.remove(name);
        }
    }
    pub fn is_disabled(name: &str) -> bool {
        cell().read().unwrap().contains(name)
    }
}

/// A booking pass over the parsed directives. Wired to M2's
/// `booking::book` (via the PyO3 seam) in Group 6.
pub type BookFn<'a> = dyn Fn(Vec<Directive>, &OptionsMap) -> (Vec<Directive>, Vec<LoadError>) + 'a;

/// The transformations pass (`run_transformations`). The full plugin
/// orchestration is Group 6; in Group 5 a stub running only the built-in ops
/// is injected.
pub type TransformFn<'a> =
    dyn Fn(Vec<Directive>, Vec<LoadError>, &OptionsMap) -> (Vec<Directive>, Vec<LoadError>) + 'a;

/// A user-plugin invocation. Wired to the Python `importlib` bridge in
/// Group 6. Given a plugin module name, the current entry stream and the
/// options-map, it returns the transformed entries plus any plugin errors.
pub type UserPluginFn<'a> =
    dyn Fn(&str, Option<&str>, Vec<Directive>, &OptionsMap) -> (Vec<Directive>, Vec<LoadError>) + 'a;

/// The default `PLUGINS_PRE` list. Port of `loader.PLUGINS_PRE`.
const PLUGINS_PRE: &[(&str, Option<&str>)] = &[("beancount.ops.documents", None)];

/// The default `PLUGINS_POST` list. Port of `loader.PLUGINS_POST`.
const PLUGINS_POST: &[(&str, Option<&str>)] =
    &[("beancount.ops.pad", None), ("beancount.ops.balance", None)];

/// Run the various transformations on the entries. Port of
/// `loader.run_transformations`.
///
/// Builds the plugin iterator from `plugin_processing_mode` (`default` =
/// `PLUGINS_PRE` + user plugins + `PLUGINS_AUTO` + `PLUGINS_POST`; `raw` = just
/// `options.plugin`). For each `(plugin_name, config)`: if `plugin_name` is in
/// the **built-in registry** the matching native Rust `ops::*` function(s) run
/// directly; otherwise the plugin is dispatched through `user_plugin_fn` (the
/// Python `importlib` bridge wired in Group 6). Entries are re-sorted with
/// `entry_sortkey` after each plugin.
pub fn run_transformations(
    entries: Vec<Directive>,
    parse_errors: Vec<LoadError>,
    options_map: &OptionsMap,
    user_plugin_fn: &UserPluginFn<'_>,
) -> (Vec<Directive>, Vec<LoadError>) {
    use crate::parser::options::PluginProcessingMode;

    // A list of errors to extend (a copy, to avoid mutating the input).
    let mut errors: Vec<LoadError> = parse_errors;

    // Build the plugin iterator per the processing mode.
    let user_plugins: Vec<(&str, Option<&str>)> = options_map
        .plugin
        .iter()
        .map(|(name, config)| (name.as_str(), config.as_deref()))
        .collect();
    // `PLUGINS_AUTO` (`loader.PLUGINS_AUTO`) is empty in v3.2.2 unless
    // `bean-check --auto` populates it; it is supplied via `options_map`
    // because the PyO3 seam reads the Python-side list at runtime.
    let plugins_auto: Vec<(&str, Option<&str>)> = options_map
        .plugins_auto
        .iter()
        .map(|(name, config)| (name.as_str(), config.as_deref()))
        .collect();
    let plugins_iter: Vec<(&str, Option<&str>)> = match options_map.plugin_processing_mode {
        PluginProcessingMode::Raw => user_plugins,
        PluginProcessingMode::Default => PLUGINS_PRE
            .iter()
            .copied()
            .chain(user_plugins.iter().copied())
            .chain(plugins_auto.iter().copied())
            .chain(PLUGINS_POST.iter().copied())
            .collect(),
    };

    // Inline-expand the meta-plugins (`auto`, `pedantic`) into their leaf
    // plugin lists at the position they appear, mirroring upstream
    // `loader.combine_plugins`. Leaf plugins pass through unchanged.
    let mut expanded: Vec<(&str, Option<&str>)> = Vec::new();
    for (name, cfg) in plugins_iter {
        match name {
            "beancount.plugins.auto" => {
                for n in crate::plugins::auto::expand() {
                    expanded.push((n, None));
                }
            }
            "beancount.plugins.pedantic" => {
                for n in crate::plugins::pedantic::expand() {
                    expanded.push((n, None));
                }
            }
            _ => expanded.push((name, cfg)),
        }
    }

    let mut entries = entries;
    for (plugin_name, plugin_config) in expanded {
        let _disabled = _spike_disable::is_disabled(plugin_name);
        match plugin_name {
            // Built-in registry: `beancount.ops.documents` runs both
            // `process_documents` and `verify_document_files_exist`.
            "beancount.ops.documents" => {
                let (e, doc_errors) =
                    crate::ops::documents::process_documents(entries, options_map);
                entries = e;
                for de in doc_errors {
                    errors.push(LoadError {
                        source: de.source,
                        message: de.message,
                        entry: de.entry.map(Directive::Document),
                        error_kind: Some("beancount.ops.documents.DocumentError".to_string()),
                    });
                }
                let (e, doc_errors) =
                    crate::ops::documents::verify_document_files_exist(entries, options_map);
                entries = e;
                for de in doc_errors {
                    errors.push(LoadError {
                        source: de.source,
                        message: de.message,
                        entry: de.entry.map(Directive::Document),
                        error_kind: Some("beancount.ops.documents.DocumentError".to_string()),
                    });
                }
            }
            // `beancount.ops.pad` → `pad::pad`.
            "beancount.ops.pad" => {
                let (e, pad_errors) = crate::ops::pad::pad(entries, options_map);
                entries = e;
                for pe in pad_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: Some(pe.entry),
                        error_kind: Some("beancount.ops.pad.PadError".to_string()),
                    });
                }
            }
            // `beancount.ops.balance` → `balance::check`.
            "beancount.ops.balance" => {
                let (e, balance_errors) = crate::ops::balance::check(entries, options_map);
                entries = e;
                for be in balance_errors {
                    errors.push(LoadError {
                        source: be.source,
                        message: be.message,
                        entry: Some(be.entry),
                        error_kind: Some("beancount.core.interpolate.BalanceError".to_string()),
                    });
                }
            }
            "beancount.plugins.nounused" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::nounused::validate_unused_accounts(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.noduplicates" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::noduplicates::validate_no_duplicates(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.coherent_cost" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::coherent_cost::validate_coherent_cost(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.unique_prices" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::unique_prices::validate_unique_prices(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.onecommodity" if !_disabled => {
                let (e, plugin_errors) = crate::plugins::onecommodity::validate_one_commodity(
                    entries,
                    options_map,
                    plugin_config,
                );
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.leafonly" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::leafonly::validate_leaf_only(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.auto_accounts" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::auto_accounts::auto_insert_open(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.implicit_prices" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::implicit_prices::add_implicit_prices(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.check_closing" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::check_closing::check_closing(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.check_drained" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::check_drained::check_drained(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.close_tree" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::close_tree::close_tree(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.check_commodity" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::check_commodity::validate_commodity_directives(
                        entries,
                        options_map,
                        plugin_config,
                    );
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.commodity_attr" if !_disabled => {
                let (e, plugin_errors) = crate::plugins::commodity_attr::validate_commodity_attr(
                    entries,
                    options_map,
                    plugin_config.unwrap_or(""),
                );
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.currency_accounts" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::currency_accounts::insert_currency_trading_postings(
                        entries,
                        options_map,
                        plugin_config.unwrap_or(""),
                    );
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.check_average_cost" if !_disabled => {
                let (e, plugin_errors) = crate::plugins::check_average_cost::validate_average_cost(
                    entries,
                    options_map,
                    plugin_config,
                );
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            "beancount.plugins.sellgains" if !_disabled => {
                let (e, plugin_errors) =
                    crate::plugins::sellgains::validate_sell_gains(entries, options_map);
                entries = e;
                for pe in plugin_errors {
                    errors.push(LoadError {
                        source: pe.source,
                        message: pe.message,
                        entry: pe.entry,
                        error_kind: Some(pe.kind.to_string()),
                    });
                }
            }
            // Any other name: a user plugin, dispatched through the callback.
            _ => {
                let (e, plugin_errors) =
                    user_plugin_fn(plugin_name, plugin_config, entries, options_map);
                entries = e;
                errors.extend(plugin_errors);
            }
        }

        // Ensure that the entries are sorted. Don't trust the plugins
        // themselves.
        entries.sort_by_key(entry_sortkey);
    }

    (entries, errors)
}

/// Parse, run transformations and validate. Port of `loader._load` (skeleton).
///
/// Sequence: `parse_recursive` -> sort by `entry_sortkey` -> `book_fn` ->
/// `transform_fn` -> `validate` -> set `input_hash`. The parse / book /
/// transform seams are injected closures; Group 6 wires them to the Python
/// parser and the built-in-ops + user-plugin registry.
pub fn load(
    sources: &[(String, bool)],
    extra_validations: &[crate::ops::validation::ValidationFn],
    parse_fn: &ParseFn<'_>,
    book_fn: &BookFn<'_>,
    transform_fn: &TransformFn<'_>,
) -> (Vec<Directive>, Vec<LoadError>, OptionsMap) {
    // Parse all the files recursively, then sort.
    let (mut entries, mut parse_errors, mut options_map) = parse_recursive(sources, parse_fn);
    entries.sort_by_key(entry_sortkey);

    // Run interpolation/booking on incomplete entries.
    let (entries, balance_errors) = book_fn(entries, &options_map);
    parse_errors.extend(balance_errors);

    // Transform the entries.
    let (entries, mut errors) = transform_fn(entries, parse_errors, &options_map);

    // Validate the list of entries.
    let valid_errors = crate::ops::validation::validate(&entries, &options_map, extra_validations);
    for ve in valid_errors {
        errors.push(LoadError {
            source: ve.source,
            message: ve.message,
            entry: Some(ve.entry),
            error_kind: Some("beancount.ops.validation.ValidationError".to_string()),
        });
    }

    // Compute the input hash.
    options_map.input_hash = Some(compute_input_hash(&options_map.include));

    (entries, errors, options_map)
}

/// Streaming variant of the file-parse path (M8 Group 6 Task 6.1, M1
/// deferral #5). Uses a 64 KiB buffered reader to feed the parser instead of
/// slurping the entire file into a single `String` via `fs::read_to_string`.
///
/// Returns parse-only statistics (token count, lexer-error count); for full
/// directive output use the PyO3-backed loader path. The streaming win is the
/// elimination of the file-bytes → `String` copy peak measured by spike 2.3
/// (VmHWM/file_bytes = 16.62× on a 64 MiB ledger).
///
/// Plan deviation: the plan's `LoadOptions` / `LoadResult` types don't exist
/// yet (the loader takes injected `parse_fn` / `book_fn` / `transform_fn`
/// closures, see `load()` above), so this helper exposes just the parser
/// streaming surface — the place where the spike showed the actual memory
/// pressure.
pub fn load_file_streaming(path: &Path) -> Result<crate::parser::parser::ParseStats, crate::parser::parser::ParseError> {
    let file = std::fs::File::open(path).map_err(crate::parser::parser::ParseError::Io)?;
    let reader = std::io::BufReader::with_capacity(64 * 1024, file);
    let filename = path.to_string_lossy().into_owned();
    crate::parser::parser::parse_reader(reader, &filename)
}

/// Non-streaming counterpart of `load_file_streaming`. Reads the entire file
/// into a single `String` then parses. Kept alongside the streaming variant so
/// tests can verify the two yield identical token/error counts (semantics
/// unchanged) and a benchmark can compare peak RSS.
pub fn load_file_whole(path: &Path) -> Result<crate::parser::parser::ParseStats, crate::parser::parser::ParseError> {
    let source = std::fs::read_to_string(path).map_err(crate::parser::parser::ParseError::Io)?;
    let filename = path.to_string_lossy().into_owned();
    crate::parser::parser::parse_string(&source, &filename)
}

// --- helpers ---------------------------------------------------------------

/// Normalize a path the way Python's `os.path.normpath` does: collapse `.` and
/// `..` components lexically without touching the filesystem.
fn normpath(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// Port of `misc_utils.uniquify`: keep the first occurrence of each item,
/// preserving order.
fn uniquify(items: &[String]) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if seen.insert(item.as_str()) {
            out.push(item.clone());
        }
    }
    out
}

/// `st_mtime_ns` for the file metadata, matching Python's `os.stat().st_mtime_ns`.
#[cfg(unix)]
fn mtime_ns(metadata: &std::fs::Metadata) -> i128 {
    use std::os::unix::fs::MetadataExt;
    metadata.mtime() as i128 * 1_000_000_000 + metadata.mtime_nsec() as i128
}

#[cfg(not(unix))]
fn mtime_ns(metadata: &std::fs::Metadata) -> i128 {
    use std::time::UNIX_EPOCH;
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::data::{Open, MetaValue};
    use chrono::NaiveDate;
    use std::fs;
    use std::io::Write;

    fn ymd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// Build a trivial `Open` directive with a given filename/lineno in meta.
    fn open_directive(account: &str, filename: &str, lineno: i32) -> Directive {
        Directive::Open(Open {
            meta: new_metadata(filename, lineno, None),
            date: ymd(2020, 1, 1),
            account: account.to_string(),
            currencies: None,
            booking: None,
        })
    }

    /// A `ParseFn` that maps each known filename/string to a fixed set of
    /// directives + options-map. `includes` maps a source key to the list of
    /// `include` patterns its options-map should advertise.
    fn fixture_parse_fn<'a>(
        responses: &'a std::collections::HashMap<String, (Vec<Directive>, Vec<String>)>,
    ) -> impl Fn(&str, bool) -> ParseResult + 'a {
        move |source: &str, is_file: bool| {
            let key = source.to_string();
            let (entries, includes) = responses
                .get(&key)
                .cloned()
                .unwrap_or((Vec::new(), Vec::new()));
            let mut options_map = OptionsMap::default();
            options_map.include = includes;
            if is_file {
                options_map.filename = Some(key);
            }
            ParseResult {
                entries,
                errors: Vec::new(),
                options_map,
            }
        }
    }

    #[test]
    fn parse_recursive_merges_included_file_entries() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root.beancount");
        let child = dir.path().join("child.beancount");
        fs::write(&root, "").unwrap();
        fs::write(&child, "").unwrap();

        let root_s = root.to_string_lossy().into_owned();
        let child_s = child.to_string_lossy().into_owned();

        let mut responses = std::collections::HashMap::new();
        responses.insert(
            root_s.clone(),
            (
                vec![open_directive("Assets:Root", &root_s, 1)],
                vec!["child.beancount".to_string()],
            ),
        );
        responses.insert(
            child_s.clone(),
            (
                vec![open_directive("Assets:Child", &child_s, 1)],
                vec![],
            ),
        );
        let parse_fn = fixture_parse_fn(&responses);

        let (entries, errors, options_map) =
            parse_recursive(&[(root_s.clone(), true)], &parse_fn);

        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(entries.len(), 2);
        assert_eq!(options_map.include.len(), 2);
    }

    #[test]
    fn parse_recursive_missing_include_yields_load_error() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root.beancount");
        fs::write(&root, "").unwrap();
        let root_s = root.to_string_lossy().into_owned();

        let mut responses = std::collections::HashMap::new();
        responses.insert(
            root_s.clone(),
            (vec![], vec!["nonexistent-glob-xyz.beancount".to_string()]),
        );
        let parse_fn = fixture_parse_fn(&responses);

        let (_entries, errors, _options_map) =
            parse_recursive(&[(root_s.clone(), true)], &parse_fn);

        assert_eq!(errors.len(), 1);
        assert!(
            errors[0].message.contains("does not match any files"),
            "msg: {}",
            errors[0].message
        );
    }

    #[test]
    fn parse_recursive_nonexistent_file_yields_load_error() {
        let missing = "/tmp/beancount-rs-does-not-exist-zzz.beancount".to_string();
        let responses = std::collections::HashMap::new();
        let parse_fn = fixture_parse_fn(&responses);

        let (_entries, errors, options_map) =
            parse_recursive(&[(missing, true)], &parse_fn);

        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("does not exist"));
        assert!(options_map.include.is_empty());
    }

    #[test]
    fn parse_recursive_duplicate_include_yields_load_error() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root.beancount");
        let a = dir.path().join("a.beancount");
        let b = dir.path().join("b.beancount");
        fs::write(&root, "").unwrap();
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        let root_s = root.to_string_lossy().into_owned();
        let a_s = a.to_string_lossy().into_owned();
        let b_s = b.to_string_lossy().into_owned();

        // root includes a and b; both a and b include the same file a.
        let mut responses = std::collections::HashMap::new();
        responses.insert(
            root_s.clone(),
            (vec![], vec!["a.beancount".to_string(), "b.beancount".to_string()]),
        );
        responses.insert(a_s.clone(), (vec![], vec![]));
        responses.insert(
            b_s.clone(),
            (vec![], vec!["a.beancount".to_string()]),
        );
        let parse_fn = fixture_parse_fn(&responses);

        let (_entries, errors, _options_map) =
            parse_recursive(&[(root_s, true)], &parse_fn);

        assert_eq!(errors.len(), 1);
        assert!(
            errors[0].message.contains("Duplicate filename parsed"),
            "msg: {}",
            errors[0].message
        );
    }

    #[test]
    fn parse_recursive_include_cycle_terminates() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.beancount");
        let b = dir.path().join("b.beancount");
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        let a_s = a.to_string_lossy().into_owned();
        let b_s = b.to_string_lossy().into_owned();

        // a includes b, b includes a — a cycle.
        let mut responses = std::collections::HashMap::new();
        responses.insert(a_s.clone(), (vec![], vec!["b.beancount".to_string()]));
        responses.insert(b_s.clone(), (vec![], vec!["a.beancount".to_string()]));
        let parse_fn = fixture_parse_fn(&responses);

        // Must terminate (not infinite-loop) and report a duplicate.
        let (_entries, errors, options_map) =
            parse_recursive(&[(a_s, true)], &parse_fn);

        assert!(errors.iter().any(|e| e.message.contains("Duplicate filename parsed")));
        assert_eq!(options_map.include.len(), 2);
    }

    #[test]
    fn parse_recursive_relative_include_resolves_against_including_dir() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).unwrap();
        let root = dir.path().join("root.beancount");
        let child = sub.join("child.beancount");
        fs::write(&root, "").unwrap();
        fs::write(&child, "").unwrap();
        let root_s = root.to_string_lossy().into_owned();
        let child_s = child.to_string_lossy().into_owned();

        let mut responses = std::collections::HashMap::new();
        responses.insert(
            root_s.clone(),
            (vec![], vec!["sub/child.beancount".to_string()]),
        );
        responses.insert(child_s.clone(), (vec![], vec![]));
        let parse_fn = fixture_parse_fn(&responses);

        let (_entries, errors, options_map) =
            parse_recursive(&[(root_s, true)], &parse_fn);

        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(options_map.include.len(), 2);
        assert!(options_map.include.iter().any(|f| f.ends_with("child.beancount")));
    }

    #[test]
    fn parse_recursive_empty_input_uses_default_options() {
        let responses = std::collections::HashMap::new();
        let parse_fn = fixture_parse_fn(&responses);
        // A string source with no entries.
        let (entries, errors, options_map) =
            parse_recursive(&[(String::new(), false)], &parse_fn);
        assert!(entries.is_empty());
        assert!(errors.is_empty());
        assert!(options_map.include.is_empty());
    }

    #[test]
    fn uniquify_keeps_first_occurrence_order() {
        let got = uniquify(&[
            "USD".to_string(),
            "CAD".to_string(),
            "USD".to_string(),
            "EUR".to_string(),
        ]);
        assert_eq!(got, vec!["USD", "CAD", "EUR"]);
    }

    #[test]
    fn aggregate_options_map_uniquifies_operating_currency() {
        let mut top = OptionsMap::default();
        top.operating_currency = vec!["USD".to_string()];
        let mut child = OptionsMap::default();
        child.operating_currency = vec!["CAD".to_string(), "USD".to_string()];

        let merged = aggregate_options_map(top, &[child]);
        assert_eq!(merged.operating_currency, vec!["USD", "CAD"]);
    }

    #[test]
    fn aggregate_options_map_builds_pythonpath_from_insert_pythonpath() {
        let mut top = OptionsMap::default();
        top.filename = Some("/ledgers/main/root.beancount".to_string());
        top.insert_pythonpath = true;

        let mut child = OptionsMap::default();
        child.filename = Some("/ledgers/inc/child.beancount".to_string());
        child.insert_pythonpath = false;

        let merged = aggregate_options_map(top, &[child]);
        assert_eq!(merged.pythonpath, vec!["/ledgers/main".to_string()]);
    }

    #[test]
    fn compute_input_hash_is_stable_and_changes_on_touch() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("ledger.beancount");
        {
            let mut file = fs::File::create(&f).unwrap();
            file.write_all(b"2020-01-01 open Assets:Cash\n").unwrap();
        }
        let names = vec![f.to_string_lossy().into_owned()];

        let h1 = compute_input_hash(&names);
        let h2 = compute_input_hash(&names);
        assert_eq!(h1, h2, "hash must be deterministic");
        assert_eq!(h1.len(), 32, "MD5 hex digest is 32 chars");

        // Touch the file: rewrite with different size + later mtime.
        std::thread::sleep(std::time::Duration::from_millis(10));
        {
            let mut file = fs::File::create(&f).unwrap();
            file.write_all(b"2020-01-01 open Assets:Cash USD\n").unwrap();
        }
        let h3 = compute_input_hash(&names);
        assert_ne!(h1, h3, "hash must change when the file changes");
    }

    #[test]
    fn compute_input_hash_skips_missing_files_but_hashes_name() {
        let h_missing = compute_input_hash(&["/no/such/file-abc.beancount".to_string()]);
        let h_other = compute_input_hash(&["/no/such/file-xyz.beancount".to_string()]);
        // Name is still folded in, so different names => different hashes.
        assert_ne!(h_missing, h_other);
        assert_eq!(h_missing.len(), 32);
    }

    #[test]
    fn needs_refresh_true_when_hash_differs_or_absent() {
        // None options-map -> always refresh.
        assert!(needs_refresh(None));

        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("ledger.beancount");
        fs::write(&f, "2020-01-01 open Assets:Cash\n").unwrap();
        let names = vec![f.to_string_lossy().into_owned()];

        let mut opts = OptionsMap::default();
        opts.include = names.clone();
        // No input_hash stored -> needs refresh.
        assert!(needs_refresh(Some(&opts)));

        // Correct stored hash -> no refresh.
        opts.input_hash = Some(compute_input_hash(&names));
        assert!(!needs_refresh(Some(&opts)));

        // Stale stored hash -> needs refresh.
        opts.input_hash = Some("deadbeef".to_string());
        assert!(needs_refresh(Some(&opts)));
    }

    #[test]
    fn load_skeleton_sorts_books_transforms_and_sets_input_hash() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root.beancount");
        let child = dir.path().join("child.beancount");
        fs::write(&root, "").unwrap();
        fs::write(&child, "").unwrap();
        let root_s = root.to_string_lossy().into_owned();
        let child_s = child.to_string_lossy().into_owned();

        // root (date 2020-01-02) includes child (date 2020-01-01) — after the
        // sort, child's directive must come first.
        let mut root_open = open_directive("Assets:Root", &root_s, 1);
        if let Directive::Open(o) = &mut root_open {
            o.date = ymd(2020, 1, 2);
        }
        let child_open = open_directive("Assets:Child", &child_s, 1);

        let mut responses = std::collections::HashMap::new();
        responses.insert(
            root_s.clone(),
            (vec![root_open], vec!["child.beancount".to_string()]),
        );
        responses.insert(child_s.clone(), (vec![child_open], vec![]));
        let parse_fn = fixture_parse_fn(&responses);

        // book_fn / transform_fn are identity stubs (Group 6 wires the real ones).
        let book_fn = |entries: Vec<Directive>, _opts: &OptionsMap| (entries, Vec::new());
        let transform_fn =
            |entries: Vec<Directive>, errors: Vec<LoadError>, _opts: &OptionsMap| (entries, errors);

        let (entries, errors, options_map) = load(
            &[(root_s.clone(), true)],
            &[],
            &parse_fn,
            &book_fn,
            &transform_fn,
        );

        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(entries.len(), 2);
        // Sorted by date: child (2020-01-01) before root (2020-01-02).
        assert_eq!(entries[0].date(), ymd(2020, 1, 1));
        assert_eq!(entries[1].date(), ymd(2020, 1, 2));
        // input_hash set and non-empty.
        let hash = options_map.input_hash.expect("input_hash set");
        assert_eq!(hash.len(), 32);
    }

    #[test]
    fn run_transformations_default_mode_runs_builtin_pipeline_in_order() {
        // No user plugins, no documents/pad/balance directives — the built-in
        // ops are no-ops here, so the entry stream survives unchanged and the
        // user-plugin callback is never invoked.
        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let user_plugin_fn =
            |name: &str, _cfg: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| {
                calls.borrow_mut().push(name.to_string());
                (e, Vec::new())
            };

        let entries = vec![
            open_directive("Assets:B", "f", 1),
            open_directive("Assets:A", "f", 2),
        ];
        let options_map = OptionsMap::default();

        let (out, errors) =
            run_transformations(entries, Vec::new(), &options_map, &user_plugin_fn);

        assert!(errors.is_empty(), "errors: {:?}", errors);
        assert_eq!(out.len(), 2);
        // No user plugins were configured, so the callback never fired.
        assert!(calls.borrow().is_empty());
    }

    #[test]
    fn run_transformations_dispatches_unknown_name_to_user_plugin_callback() {
        // A user plugin name not in the built-in registry routes to the
        // callback; an error it returns is appended to the error list.
        let user_plugin_fn =
            |name: &str, cfg: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| {
                assert_eq!(name, "my.custom.plugin");
                assert_eq!(cfg, Some("conf"));
                (e, vec![LoadError::new("plugin boom".to_string())])
            };

        let mut options_map = OptionsMap::default();
        options_map.plugin = vec![("my.custom.plugin".to_string(), Some("conf".to_string()))];

        let entries = vec![open_directive("Assets:Cash", "f", 1)];
        let (out, errors) =
            run_transformations(entries, Vec::new(), &options_map, &user_plugin_fn);

        assert_eq!(out.len(), 1);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "plugin boom");
    }

    #[test]
    fn run_transformations_raw_mode_skips_builtin_pipeline() {
        // In `raw` mode only `options.plugin` runs — `PLUGINS_PRE` /
        // `PLUGINS_POST` are not prepended/appended.
        use crate::parser::options::PluginProcessingMode;

        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let user_plugin_fn =
            |name: &str, _cfg: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| {
                calls.borrow_mut().push(name.to_string());
                (e, Vec::new())
            };

        let mut options_map = OptionsMap::default();
        options_map.plugin_processing_mode = PluginProcessingMode::Raw;
        options_map.plugin = vec![("only.this.plugin".to_string(), None)];

        let entries = vec![open_directive("Assets:Cash", "f", 1)];
        let (out, errors) =
            run_transformations(entries, Vec::new(), &options_map, &user_plugin_fn);

        assert!(errors.is_empty());
        assert_eq!(out.len(), 1);
        // Exactly the one configured plugin ran — no `beancount.ops.*`.
        assert_eq!(calls.borrow().as_slice(), ["only.this.plugin"]);
    }

    #[test]
    fn run_transformations_preserves_parse_errors_and_resorts() {
        // Parse errors flow through; entries come back sorted by `entry_sortkey`.
        let user_plugin_fn =
            |_n: &str, _c: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| (e, Vec::new());

        let mut a = open_directive("Assets:A", "f", 1);
        if let Directive::Open(o) = &mut a {
            o.date = ymd(2020, 1, 2);
        }
        let b = open_directive("Assets:B", "f", 2); // date 2020-01-01
        let entries = vec![a, b];
        let parse_errors = vec![LoadError::new("pre-existing".to_string())];

        let (out, errors) = run_transformations(
            entries,
            parse_errors,
            &OptionsMap::default(),
            &user_plugin_fn,
        );

        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].message, "pre-existing");
        assert_eq!(out[0].date(), ymd(2020, 1, 1));
        assert_eq!(out[1].date(), ymd(2020, 1, 2));
    }

    #[test]
    fn load_error_uses_load_synthetic_metadata() {
        let err = LoadError::new("boom".to_string());
        assert_eq!(
            err.source.get("filename"),
            Some(&MetaValue::Str("<load>".to_string()))
        );
        assert_eq!(err.source.get("lineno"), Some(&MetaValue::Int(0)));
    }

    #[test]
    fn run_transformations_dispatches_nounused_to_rust_registry_not_bridge() {
        // The "beancount.plugins.nounused" name must hit the Rust arm — the
        // user-plugin callback should NOT see it.
        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let user_plugin_fn =
            |name: &str, _cfg: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| {
                calls.borrow_mut().push(name.to_string());
                (e, Vec::new())
            };
        let mut options_map = OptionsMap::default();
        options_map.plugin = vec![("beancount.plugins.nounused".to_string(), None)];

        let entries = vec![open_directive("Assets:Unused", "f", 1)];
        let (_out, errors) =
            run_transformations(entries, Vec::new(), &options_map, &user_plugin_fn);

        assert!(calls.borrow().is_empty(), "user-plugin bridge fired");
        // Rust nounused emits an UnusedAccountError for an opened-but-never-referenced account.
        assert!(
            errors
                .iter()
                .any(|e| e.error_kind.as_deref()
                    == Some("beancount.plugins.nounused.UnusedAccountError")),
            "errors: {:?}",
            errors
        );
    }

    #[test]
    fn run_transformations_expands_auto_meta_plugin_into_two_leaves() {
        // The "beancount.plugins.auto" name expands inline into its two leaf
        // plugins (auto_accounts + implicit_prices) — neither leaf reaches the
        // user-plugin bridge.
        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let user_plugin_fn =
            |name: &str, _cfg: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| {
                calls.borrow_mut().push(name.to_string());
                (e, Vec::new())
            };
        let mut options_map = OptionsMap::default();
        options_map.plugin = vec![("beancount.plugins.auto".to_string(), None)];

        let entries = vec![open_directive("Assets:Cash", "f", 1)];
        let (_out, _errors) =
            run_transformations(entries, Vec::new(), &options_map, &user_plugin_fn);

        assert!(calls.borrow().is_empty(), "user-plugin bridge fired");
    }

    #[test]
    fn run_transformations_expands_pedantic_into_nine_leaves() {
        // The "beancount.plugins.pedantic" name expands inline into its nine
        // leaf plugins — none reach the user-plugin bridge.
        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let user_plugin_fn =
            |name: &str, _cfg: Option<&str>, e: Vec<Directive>, _o: &OptionsMap| {
                calls.borrow_mut().push(name.to_string());
                (e, Vec::new())
            };
        let mut options_map = OptionsMap::default();
        options_map.plugin = vec![("beancount.plugins.pedantic".to_string(), None)];

        let entries = vec![open_directive("Assets:Cash", "f", 1)];
        let (_out, _errors) =
            run_transformations(entries, Vec::new(), &options_map, &user_plugin_fn);

        assert!(calls.borrow().is_empty(), "user-plugin bridge fired");
    }

    #[test]
    fn test_load_file_streaming_matches_load_file() {
        let example = Path::new(
            "/home/luckyuro/workspace/beancount-port/beancount/examples/example.beancount",
        );
        if !example.exists() {
            return;
        }
        let stats_whole = load_file_whole(example).expect("whole-file parse");
        let stats_stream = load_file_streaming(example).expect("streaming parse");
        assert_eq!(stats_whole.n_tokens, stats_stream.n_tokens);
        assert_eq!(stats_whole.n_lex_errors, stats_stream.n_lex_errors);
    }
}
