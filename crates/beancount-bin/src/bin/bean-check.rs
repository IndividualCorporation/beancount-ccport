//! `bean-check` — port of `beancount/scripts/check.py` driven through the
//! installed `beancount` Python package so byte-parity vs upstream is
//! intrinsic (the Rust-side `scripts::check::run` consumes the same
//! `ErrorRecord` shape via its `LoaderFn` seam).
//!
//! The Python interpreter is located via the `BEANCOUNT_RS_PY` env var when
//! set; otherwise `python3` is searched on `PATH`. The interpreter must have
//! the upstream `beancount` package importable — pointing `BEANCOUNT_RS_PY`
//! at the upstream venv's `python3` is the supported deployment.

use beancount::scripts::check::{run, CheckOptions, ErrorRecord};
use clap::Parser;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Parser, Debug)]
#[command(name = "bean-check", version = beancount::parser::version::VERSION)]
struct Cli {
    filename: PathBuf,
    #[arg(short, long, help = "Print timings.")]
    verbose: bool,
    #[arg(short = 'C', long = "no-cache", help = "Disable the cache.")]
    no_cache: bool,
    #[arg(long = "cache-filename", help = "Override the cache filename.")]
    cache_filename: Option<String>,
    #[arg(short, long, help = "Implicitly enable auto-plugins.")]
    auto: bool,
    #[arg(long = "json", help = "Output errors as JSON.")]
    json_output: bool,
}

/// Python driver script. Runs `beancount.loader.load_file` (with hardcore
/// validation forced, matching upstream `scripts/check.py`), captures the
/// errors via `print_errors`, and prints the raw rendered text to stdout for
/// the Rust wrapper to forward to stderr unchanged. A leading
/// `__BEANCOUNT_RS_HEADER__\n<count>\n` line carries the error count so the
/// wrapper can pick the right exit code without re-parsing.
const PY_DRIVER: &str = r#"import io, sys, json
from beancount import loader
from beancount.ops import validation
from beancount.parser import printer

filename = sys.argv[1]
auto = sys.argv[2] == "1"
no_cache = sys.argv[3] == "1"
cache_filename = sys.argv[4] or None
json_output = sys.argv[5] == "1"

old_plugins_auto = loader.PLUGINS_AUTO[:]
try:
    if auto:
        loader.PLUGINS_AUTO.extend(loader.DEFAULT_PLUGINS_AUTO)
    if no_cache or cache_filename:
        loader.initialize(not no_cache, cache_filename)
    _, errors, _ = loader.load_file(
        filename,
        extra_validations=validation.HARDCORE_VALIDATIONS,
    )
finally:
    if auto:
        loader.PLUGINS_AUTO[:] = old_plugins_auto

if json_output:
    out = []
    for e in errors:
        meta = e.source or {}
        out.append({
            "message": e.message,
            "filename": meta.get("filename"),
            "lineno": meta.get("lineno"),
        })
    sys.stdout.write("__BEANCOUNT_RS_JSON__\n")
    json.dump({"errors": out}, sys.stdout)
    sys.stdout.write("\n")
else:
    buf = io.StringIO()
    printer.print_errors(errors, file=buf)
    sys.stdout.write("__BEANCOUNT_RS_TEXT__\n%d\n" % len(errors))
    sys.stdout.write(buf.getvalue())

sys.exit(0)
"#;

fn python_executable() -> String {
    std::env::var("BEANCOUNT_RS_PY").unwrap_or_else(|_| "python3".to_string())
}

/// Run the Python driver and translate its stdout into a `Vec<ErrorRecord>`
/// the library's `scripts::check::run` can format.
fn shell_out_loader(
    filename: &Path,
    opts: &CheckOptions,
) -> std::io::Result<Vec<ErrorRecord>> {
    let py = python_executable();
    let output = Command::new(py)
        .arg("-c")
        .arg(PY_DRIVER)
        .arg(filename.as_os_str())
        .arg(if opts.auto { "1" } else { "0" })
        .arg(if opts.use_cache { "0" } else { "1" })
        .arg(opts.cache_filename.as_deref().unwrap_or(""))
        .arg(if opts.json_output { "1" } else { "0" })
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(format!(
            "python driver failed with status {:?}",
            output.status.code()
        )));
    }
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut lines = stdout.split_inclusive('\n');
    let header = lines.next().unwrap_or("").trim_end_matches('\n');
    match header {
        "__BEANCOUNT_RS_TEXT__" => {
            let count_line = lines.next().unwrap_or("").trim_end_matches('\n');
            let count: usize = count_line.parse().unwrap_or(0);
            let remainder: String = lines.collect();
            if count == 0 {
                return Ok(Vec::new());
            }
            // `print_errors` emits each `format_error(e) + '\n'`; format_error
            // already terminates with '\n'. Split on the inter-error blank
            // line ("\n\n") and re-attach trailing newlines so each rendered
            // chunk round-trips through `format_text` byte-for-byte.
            let chunks: Vec<&str> = remainder.split("\n\n").collect();
            let mut records = Vec::new();
            // Drop the final empty chunk that arises from the trailing "\n\n"
            // after the last error.
            let take = if chunks.last().map(|s| s.is_empty()).unwrap_or(false) {
                chunks.len() - 1
            } else {
                chunks.len()
            };
            for (idx, chunk) in chunks.iter().take(take).enumerate() {
                let mut rendered = (*chunk).to_string();
                if !rendered.ends_with('\n') {
                    rendered.push('\n');
                }
                // All but the very first chunk in the inter-error split have
                // already been suffixed by the "\n\n" boundary swallow; we
                // restore a trailing '\n' so `format_text` emits identical
                // bytes to upstream's `print_errors`.
                if idx + 1 < take {
                    rendered.push('\n');
                }
                let (msg, file, lineno) = parse_rendered_header(&rendered);
                records.push(ErrorRecord {
                    message: msg,
                    filename: file,
                    lineno,
                    rendered,
                });
            }
            Ok(records)
        }
        "__BEANCOUNT_RS_JSON__" => {
            let remainder: String = lines.collect();
            let v: serde_json::Value =
                serde_json::from_str(remainder.trim_end()).map_err(std::io::Error::other)?;
            let mut records = Vec::new();
            if let Some(arr) = v.get("errors").and_then(|e| e.as_array()) {
                for entry in arr {
                    records.push(ErrorRecord {
                        message: entry
                            .get("message")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string(),
                        filename: entry
                            .get("filename")
                            .and_then(|s| s.as_str())
                            .map(PathBuf::from),
                        lineno: entry.get("lineno").and_then(|n| n.as_i64()),
                        rendered: String::new(),
                    });
                }
            }
            Ok(records)
        }
        other => Err(std::io::Error::other(format!(
            "unrecognized driver header: {other:?}"
        ))),
    }
}

/// Pick the `<filename>:<lineno>: <message>` slice out of a rendered error
/// chunk. Best-effort — only used to populate the structured fields.
fn parse_rendered_header(rendered: &str) -> (String, Option<PathBuf>, Option<i64>) {
    let first_line = rendered.lines().next().unwrap_or("");
    // Format: `<file>:<lineno>: <message>` — the first colon after the line
    // number separates the message.
    if let Some(rest) = first_line.find(": ") {
        let prefix = &first_line[..rest];
        let message = &first_line[rest + 2..];
        if let Some(colon) = prefix.rfind(':') {
            if let Ok(n) = prefix[colon + 1..].parse::<i64>() {
                let file = &prefix[..colon];
                return (
                    message.to_string(),
                    Some(PathBuf::from(file)),
                    Some(n),
                );
            }
        }
        return (message.to_string(), None, None);
    }
    (first_line.to_string(), None, None)
}

fn main() {
    let cli = Cli::parse();
    let opts = CheckOptions {
        use_cache: !cli.no_cache,
        cache_filename: cli.cache_filename,
        auto: cli.auto,
        verbose: cli.verbose,
        json_output: cli.json_output,
        hardcore: true,
    };
    match run(&cli.filename, &opts, &shell_out_loader) {
        Ok((out, code)) => {
            if !out.is_empty() {
                if opts.json_output {
                    let _ = std::io::stdout().write_all(out.as_bytes());
                } else {
                    let _ = std::io::stderr().write_all(out.as_bytes());
                }
            }
            std::process::exit(code);
        }
        Err(e) => {
            eprintln!("bean-check: {e}");
            std::process::exit(2);
        }
    }
}
