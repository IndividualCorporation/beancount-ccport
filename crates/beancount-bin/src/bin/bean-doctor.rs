//! `bean-doctor` — port of `beancount/scripts/doctor.py`. The pure-Rust
//! subcommands (`lex`, `parse`, `list-options`) run directly off the M1–M6
//! surface; the rest plug in a Python-shell-out `LoaderFn` so the output
//! tracks upstream byte-for-byte. The Python interpreter is located via the
//! `BEANCOUNT_RS_PY` env var when set; otherwise `python3` is searched on
//! `PATH`.

use beancount::scripts::doctor::{self, DoctorRequest, LoadedLedger};
use clap::{Parser, Subcommand};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Parser, Debug)]
#[command(name = "bean-doctor", version = beancount::parser::version::VERSION)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Dump the lexer output for a Beancount syntax file.
    #[command(alias = "dump-lexer")]
    Lex { filename: PathBuf },
    /// Parse a ledger in debug mode.
    Parse { filename: PathBuf },
    /// Round-trip test on arbitrary ledger.
    Roundtrip { filename: PathBuf },
    /// Validate a directory hierarchy against the ledger's account names.
    Directories {
        filename: PathBuf,
        dirs: Vec<PathBuf>,
    },
    /// List available options.
    ListOptions,
    /// List options parsed from a ledger.
    PrintOptions { filename: PathBuf },
    /// Describe transaction context.
    Context {
        filename: PathBuf,
        location: String,
    },
    /// List related transactions.
    Linked {
        filename: PathBuf,
        location_spec: String,
    },
    /// Print out a list of transactions within REGION and compute balances.
    Region {
        filename: PathBuf,
        region: String,
        #[arg(long, value_parser = ["value", "cost"])]
        conversion: Option<String>,
    },
    /// Print Open directives missing in FILENAME.
    MissingOpen { filename: PathBuf },
    /// Print the precision inferred from the parsed numbers in the input file.
    DisplayContext { filename: PathBuf },
}

fn python_executable() -> String {
    std::env::var("BEANCOUNT_RS_PY").unwrap_or_else(|_| "python3".to_string())
}

const PY_DRIVER: &str = r#"import io, sys, os, json
from beancount import loader
from beancount.core import getters

mode = sys.argv[1]
filename = os.path.abspath(sys.argv[2])

entries, errors, options_map = loader.load_file(filename)

def emit(text):
    sys.stdout.write("__BEANCOUNT_RS_TEXT__\n")
    sys.stdout.write(text)

if mode == "print_options":
    # One pre-rendered `key: value` blob per sorted option, joined into a
    # single text stream — values may themselves contain newlines (notably
    # `dcontext`) so we preserve their embedded layout verbatim.
    parts = []
    for k, v in sorted(options_map.items()):
        parts.append("%s: %s\n" % (k, v))
    emit("".join(parts))

elif mode == "display_context":
    emit(str(options_map["dcontext"]))

elif mode == "missing_open":
    from beancount.core import data
    from beancount.parser import printer
    first_use_map, _ = getters.get_accounts_use_map(entries)
    open_close_map = getters.get_account_open_close(entries)
    new_entries = []
    for account_, first_use_date in first_use_map.items():
        if account_ not in open_close_map:
            new_entries.append(data.Open(
                data.new_metadata(filename, 0), first_use_date, account_, None, None))
    dcontext = options_map["dcontext"]
    buf = io.StringIO()
    printer.print_entries(data.sorted(new_entries), dcontext, file=buf)
    emit(buf.getvalue())

elif mode == "context":
    from beancount.parser.context import render_file_context
    import re
    location = sys.argv[3]
    m = re.match(r"(?:(.+):)?(\d+)$", location)
    if not m:
        sys.stderr.write("bean-doctor: invalid location %r\n" % location)
        sys.exit(1)
    f, lineno = m.groups()
    search_filename = os.path.abspath(f) if f else filename
    out = render_file_context(entries, options_map, search_filename, int(lineno))
    emit(out)

elif mode == "linked":
    # Reuse upstream's linked impl by invoking via click.
    import subprocess
    from beancount.scripts import doctor as updoctor
    # Capture via click's CliRunner.
    from click.testing import CliRunner
    spec = sys.argv[3]
    runner = CliRunner()
    result = runner.invoke(updoctor.linked, [filename, spec], catch_exceptions=False)
    emit(result.output)

elif mode == "region":
    from beancount.scripts import doctor as updoctor
    from click.testing import CliRunner
    region_spec = sys.argv[3]
    conversion = sys.argv[4] if len(sys.argv) > 4 and sys.argv[4] else None
    runner = CliRunner()
    args = [filename, region_spec]
    if conversion:
        args.extend(["--conversion", conversion])
    result = runner.invoke(updoctor.region, args, catch_exceptions=False)
    emit(result.output)

elif mode == "roundtrip":
    from beancount.scripts import doctor as updoctor
    from click.testing import CliRunner
    runner = CliRunner()
    result = runner.invoke(updoctor.roundtrip, [filename], catch_exceptions=False)
    emit(result.output)

elif mode == "directories":
    # Just send the account set; the Rust side does the walk.
    accounts = sorted(getters.get_accounts(entries))
    sys.stdout.write("__BEANCOUNT_RS_ACCOUNTS__\n")
    sys.stdout.write(str(len(accounts)))
    sys.stdout.write("\n")
    for a in accounts:
        sys.stdout.write(a)
        sys.stdout.write("\n")

else:
    sys.stderr.write("bean-doctor: unknown mode %r\n" % mode)
    sys.exit(1)

sys.exit(0)
"#;

fn shell_out_loader(filename: &Path, request: DoctorRequest) -> std::io::Result<LoadedLedger> {
    let py = python_executable();
    let mut cmd = Command::new(&py);
    cmd.arg("-c").arg(PY_DRIVER);
    match &request {
        DoctorRequest::PrintOptions => {
            cmd.arg("print_options").arg(filename.as_os_str());
        }
        DoctorRequest::DisplayContext => {
            cmd.arg("display_context").arg(filename.as_os_str());
        }
        DoctorRequest::MissingOpen => {
            cmd.arg("missing_open").arg(filename.as_os_str());
        }
        DoctorRequest::Context { location } => {
            cmd.arg("context").arg(filename.as_os_str()).arg(location);
        }
        DoctorRequest::Linked { spec } => {
            cmd.arg("linked").arg(filename.as_os_str()).arg(spec);
        }
        DoctorRequest::Region { region, conversion } => {
            cmd.arg("region")
                .arg(filename.as_os_str())
                .arg(region)
                .arg(conversion.as_deref().unwrap_or(""));
        }
        DoctorRequest::Roundtrip => {
            cmd.arg("roundtrip").arg(filename.as_os_str());
        }
        DoctorRequest::Directories { .. } => {
            cmd.arg("directories").arg(filename.as_os_str());
        }
    }
    let output = cmd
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
    let mut ledger = LoadedLedger::default();
    match header {
        "__BEANCOUNT_RS_TEXT__" => {
            let remainder: String = lines.collect();
            match request {
                DoctorRequest::PrintOptions => ledger.print_options_str = remainder,
                DoctorRequest::DisplayContext => ledger.display_context_str = remainder,
                DoctorRequest::MissingOpen => ledger.missing_open_str = remainder,
                DoctorRequest::Context { .. } => ledger.context_str = remainder,
                DoctorRequest::Linked { .. } => ledger.linked_str = remainder,
                DoctorRequest::Region { .. } => ledger.region_str = remainder,
                DoctorRequest::Roundtrip => ledger.roundtrip_str = remainder,
                _ => {}
            }
        }
        "__BEANCOUNT_RS_ACCOUNTS__" => {
            let count_line = lines.next().unwrap_or("").trim_end_matches('\n');
            let count: usize = count_line.parse().unwrap_or(0);
            let mut accounts: HashSet<String> = HashSet::with_capacity(count);
            for _ in 0..count {
                if let Some(line) = lines.next() {
                    accounts.insert(line.trim_end_matches('\n').to_string());
                }
            }
            ledger.accounts = accounts;
        }
        other => {
            return Err(std::io::Error::other(format!(
                "unrecognized driver header: {other:?}"
            )));
        }
    }
    Ok(ledger)
}

fn main() {
    let cli = Cli::parse();
    let result: std::io::Result<String> = match &cli.cmd {
        Cmd::Lex { filename } => doctor::dump_lexer(filename),
        Cmd::Parse { filename } => doctor::parse_debug(filename),
        Cmd::Roundtrip { filename } => doctor::roundtrip(filename, &shell_out_loader),
        Cmd::Directories { filename, dirs } => {
            doctor::directories(filename, dirs, &shell_out_loader)
        }
        Cmd::ListOptions => Ok(doctor::list_options()),
        Cmd::PrintOptions { filename } => doctor::print_options(filename, &shell_out_loader),
        Cmd::Context { filename, location } => {
            doctor::context(filename, location, &shell_out_loader)
        }
        Cmd::Linked {
            filename,
            location_spec,
        } => doctor::linked(filename, location_spec, &shell_out_loader),
        Cmd::Region {
            filename,
            region,
            conversion,
        } => doctor::region(filename, region, conversion.as_deref(), &shell_out_loader),
        Cmd::MissingOpen { filename } => doctor::missing_open(filename, &shell_out_loader),
        Cmd::DisplayContext { filename } => {
            doctor::display_context(filename, &shell_out_loader)
        }
    };
    match result {
        Ok(s) => {
            let _ = std::io::stdout().write_all(s.as_bytes());
        }
        Err(e) => {
            eprintln!("bean-doctor: {e}");
            std::process::exit(1);
        }
    }
}
