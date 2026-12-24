//! `bru`: runs Bruno collections from the command line.

mod args;
mod run;

use std::io::Write;

use args::Request;
use bruno_engine::style;

/// The Bruno CLI version whose behaviour this program follows.
const BRUNO_VERSION: &str = "1.16.0";
/// Enough for deeply nested files and scripts. The main thread has only 1 MB on Windows.
const STACK: usize = 16 << 20;

fn main() {
    stop_when_nobody_reads();
    let program = std::thread::Builder::new().name("main".into()).stack_size(STACK).spawn(start);
    std::process::exit(match program.map(|program| program.join()) {
        Ok(code) => code.unwrap_or(101),
        Err(error) => {
            eprintln!("{error}");
            1
        }
    });
}

/// `println!` panics when it cannot print. Like the original, `bru` stops then, but it has nothing to
/// say when the reader left on purpose, as in `bru run | head`.
fn stop_when_nobody_reads() {
    /// A closed pipe: the numbers of Unix and Windows.
    const CLOSED: [&str; 3] = ["(os error 32)", "(os error 109)", "(os error 232)"];
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let message = panic.payload().downcast_ref::<String>().map_or("", String::as_str);
        if !message.starts_with("failed printing to std") {
            return hook(panic);
        }
        if !CLOSED.iter().any(|closed| message.ends_with(closed)) {
            let _ = writeln!(std::io::stderr(), "{message}");
        }
        std::process::exit(1);
    }));
}

/// Does what the command line says. Gives back the exit code.
fn start() -> i32 {
    let input: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let version = format!("bruno-rs {} (compatible with Bru CLI {BRUNO_VERSION})", env!("CARGO_PKG_VERSION"));
    if input.is_empty() || input.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", style::yellow(&version));
    }
    let help = |run: bool| if run { args::run_help() } else { args::MAIN_HELP.into() };
    match args::read(&input) {
        Request::Run(args) => run::run(&args).unwrap_or_else(|stop| stop.show()),
        Request::Help { run } => {
            println!("{}", help(run));
            0
        }
        Request::Version => {
            println!("{version}");
            0
        }
        Request::Nothing => 0,
        Request::Other(name) => {
            eprintln!("`bru {name}` is not part of bruno-rs. Use Bruno's own CLI for it.");
            1
        }
        Request::Wrong { run, message } => {
            eprintln!("{}\n{message}", help(run));
            1
        }
    }
}
