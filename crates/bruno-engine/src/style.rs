//! Terminal colours, only when someone is watching.

use std::io::IsTerminal;
use std::sync::OnceLock;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match std::env::var("FORCE_COLOR") {
        Ok(v) => !matches!(v.as_str(), "0" | "false"),
        Err(_) => std::io::stdout().is_terminal() && std::env::var("TERM").is_ok_and(|t| t != "dumb"),
    })
}

fn paint(open: &str, close: &str, text: &str) -> String {
    if !enabled() || text.is_empty() {
        return text.into();
    }
    // Each line is coloured on its own, so wrapped output stays tidy.
    text.split('\n').map(|l| format!("\x1b[{open}m{l}\x1b[{close}m")).collect::<Vec<_>>().join("\n")
}

macro_rules! styles {
    ($($name:ident $open:literal $close:literal),*) => {
        $(pub fn $name(text: impl AsRef<str>) -> String { paint($open, $close, text.as_ref()) })*
    };
}
styles!(red "31" "39", green "32" "39", yellow "33" "39", magenta "35" "39", grey "90" "39", orange "38;2;255;165;0" "39",
        bold "1" "22", dim "2" "22");
