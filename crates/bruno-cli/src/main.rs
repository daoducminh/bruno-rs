//! `bru`: runs Bruno collections from the command line.

mod args;
mod run;

use args::Args;
use bruno_engine::style;

/// The Bruno CLI version whose behaviour this program follows.
const BRUNO_VERSION: &str = "1.16.0";

fn main() {
    let input: Vec<String> = std::env::args().skip(1).collect();
    let version = format!("bruno-rs {} (compatible with Bru CLI {BRUNO_VERSION})", env!("CARGO_PKG_VERSION"));
    let command = input.iter().position(|a| !a.starts_with('-'));
    let name = command.map(|i| input[i].as_str());
    let has = |flags: &[&str]| input.iter().any(|a| flags.contains(&a.as_str()));
    let code = match name {
        _ if name != Some("run") && has(&["--version"]) => {
            println!("{version}");
            0
        }
        Some("run") => {
            let rest = input.iter().enumerate().filter(|(i, _)| Some(*i) != command).map(|(_, a)| a.clone());
            match Args::parse(rest) {
                Ok(a) if a.version => {
                    println!("{version}");
                    0
                }
                Ok(a) if a.help => {
                    println!("{}\n{}", style::yellow(&version), args::run_help());
                    0
                }
                Ok(a) => run::run(&a).unwrap_or_else(|e| e.show()),
                Err(message) => {
                    eprintln!("{}\n{message}", args::run_help());
                    1
                }
            }
        }
        Some(other @ ("import" | "docs")) => {
            eprintln!("`bru {other}` is not part of bruno-rs. Use Bruno's own CLI for it.");
            1
        }
        Some(other) => {
            eprintln!("{}\nUnknown argument: {other}", args::MAIN_HELP);
            1
        }
        None if has(&["-h", "--help"]) => {
            println!("{}\n{}", style::yellow(&version), args::MAIN_HELP);
            0
        }
        None => {
            println!("{}", style::yellow(&version));
            eprintln!("{}\nNo command given. Try `bru run`.", args::MAIN_HELP);
            1
        }
    };
    std::process::exit(code);
}
