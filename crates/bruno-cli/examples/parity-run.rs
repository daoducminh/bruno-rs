//! Runs a command line of `bru`, the original's or this one's, and prints its output without what
//! differs from run to run or belongs to Node.js: `parity-run <program> [arguments]`. The program
//! can also come from the variable `PARITY_PROGRAM`.

#[path = "../tests/support/steady.rs"]
mod steady;

use std::io::Write;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let program = std::env::var("PARITY_PROGRAM").unwrap_or_else(|_| args.remove(0));
    let output = match Command::new(&program).args(&args).env_remove("PARITY_PROGRAM").output() {
        Ok(output) => output,
        Err(e) => {
            eprintln!("{program}: {e}");
            return ExitCode::from(127);
        }
    };
    let filter = |bytes: &[u8]| steady::text(&String::from_utf8_lossy(bytes));
    print!("{}", filter(&output.stdout));
    eprint!("{}", filter(&output.stderr));
    let _ = std::io::stdout().flush();
    let written = args.windows(2).filter(|w| w[0].starts_with("--reporter-j") || w[0] == "--output" || w[0] == "-o").map(|w| &w[1]);
    for path in written {
        if let Ok(content) = std::fs::read_to_string(path) {
            let _ = std::fs::write(path, steady::report(&content));
        }
    }
    ExitCode::from(output.status.code().unwrap_or(255) as u8)
}
