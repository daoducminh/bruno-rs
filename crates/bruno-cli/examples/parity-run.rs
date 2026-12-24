//! Runs a command line of `bru`, the original's or this one's, and prints its output without what
//! differs from run to run or belongs to Node.js: `parity-run <program> [arguments]`.

#[path = "../tests/support/steady.rs"]
mod steady;

use std::io::Write;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let program = args.remove(0);
    let output = match Command::new(&program).args(&args).output() {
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
    for path in steady::reports(&args) {
        if let Ok(content) = std::fs::read_to_string(path) {
            let _ = std::fs::write(path, steady::report(&content));
        }
    }
    ExitCode::from(output.status.code().unwrap_or(255) as u8)
}
