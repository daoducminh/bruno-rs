//! The desktop app.

// A window needs no console next to it on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;

use bruno_app::model::preferences::Store;

const HELP: &str = "\
Send requests, check the answers, and keep them all as files.

Usage: bruno-rs [OPTIONS] [COLLECTION]...

Arguments:
  [COLLECTION]...  Folders of collections to open

Options:
      --settings <FOLDER>  Keep the settings in this folder
  -h, --help               Print help
  -V, --version            Print version
";

fn main() -> ExitCode {
    let mut store = Store::standard();
    let mut open = Vec::new();
    let mut arguments = std::env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("-h" | "--help") => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            Some("-V" | "--version") => {
                println!("bruno-rs {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            Some("--settings") => match arguments.next() {
                Some(folder) => store = Some(Store { folder: folder.into() }),
                None => return wrong("--settings needs a folder"),
            },
            Some(option) if option.starts_with('-') && option.len() > 1 => {
                return wrong(&format!("unknown option {option}"));
            }
            _ => open.push(PathBuf::from(argument)),
        }
    }
    match bruno_app::run(store, open) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("The window cannot be opened: {e}");
            ExitCode::FAILURE
        }
    }
}

fn wrong(text: &str) -> ExitCode {
    eprintln!("error: {text}\n\n{HELP}");
    ExitCode::from(2)
}
