use beancount::scripts::example::{generate, ExampleOptions};
use chrono::NaiveDate;
use clap::Parser;
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "bean-example", version = beancount::parser::version::VERSION)]
struct Cli {
    #[arg(long = "date-begin", help = "Beginning date.")]
    date_begin: Option<NaiveDate>,
    #[arg(long = "date-end", help = "End date.")]
    date_end: Option<NaiveDate>,
    #[arg(long = "date-birth", help = "Fictional date of birth.")]
    date_birth: Option<NaiveDate>,
    #[arg(short, long, help = "Random seed.")]
    seed: Option<u64>,
    #[arg(long = "no-reformat", help = "Do not reformat the output.")]
    no_reformat: bool,
    #[arg(short, long, help = "Output filename. Default: stdout.")]
    output: Option<PathBuf>,
    #[arg(short, long, help = "Produce logging output.")]
    verbose: bool,
}

fn main() {
    let cli = Cli::parse();
    let mut opts = ExampleOptions::default();
    if let Some(d) = cli.date_begin {
        opts.date_begin = d;
    }
    if let Some(d) = cli.date_end {
        opts.date_end = d;
    }
    if let Some(d) = cli.date_birth {
        opts.date_birth = d;
    }
    if let Some(s) = cli.seed {
        opts.seed = s;
    }
    opts.reformat = !cli.no_reformat;
    let text = generate(&opts);
    match &cli.output {
        Some(path) => {
            std::fs::write(path, &text).unwrap();
        }
        None => {
            std::io::stdout().write_all(text.as_bytes()).unwrap();
        }
    }
}
