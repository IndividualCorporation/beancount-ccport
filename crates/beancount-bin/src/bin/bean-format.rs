use beancount::scripts::format::align_beancount;
use clap::Parser;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

/// Automatically format a Beancount ledger.
#[derive(Parser, Debug)]
#[command(name = "bean-format", version = beancount::parser::version::VERSION)]
struct Cli {
    /// Input file(s). If multiple, --in-place is required.
    filenames: Vec<PathBuf>,

    /// Output file. Default: stdout.
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Force fixed prefix width.
    #[arg(short = 'w', long = "prefix-width")]
    prefix_width: Option<usize>,

    /// Force fixed numbers width.
    #[arg(short = 'W', long = "num-width")]
    num_width: Option<usize>,

    /// Align currencies to this column.
    #[arg(short = 'c', long = "currency-column")]
    currency_column: Option<usize>,

    /// Edit files in place.
    #[arg(short, long = "in-place")]
    in_place: bool,
}

fn main() -> io::Result<()> {
    let cli = Cli::parse();

    if cli.filenames.is_empty() {
        eprintln!("Error: At least one FILENAME is required.");
        std::process::exit(2);
    }
    if cli.filenames.len() > 1 && !cli.in_place {
        eprintln!("Error: Output option can only be used with a single FILENAME. Try in-place option instead.");
        std::process::exit(2);
    }

    for filename in &cli.filenames {
        let contents = if filename.as_os_str() == "-" {
            let mut s = String::new();
            io::stdin().read_to_string(&mut s)?;
            s
        } else {
            fs::read_to_string(filename)?
        };
        let formatted =
            align_beancount(&contents, cli.prefix_width, cli.num_width, cli.currency_column);
        if cli.in_place {
            fs::write(filename, &formatted)?;
        } else if let Some(out) = &cli.output {
            fs::write(out, &formatted)?;
        } else {
            io::stdout().write_all(formatted.as_bytes())?;
        }
    }
    Ok(())
}
