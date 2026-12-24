//! Colours on the terminal. The original decides twice about them: `chalk` for its own words, and
//! Node.js for the values that it prints.

use std::io::IsTerminal;
use std::sync::LazyLock;

use bruno_core::inspect::{self, Look};
use bruno_core::regex;
use bruno_lang::js;
use serde_json::Value;

/// Looks up a variable of the environment.
type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn variable(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

fn has_colors_in_teamcity(version: &str) -> bool {
    regex!(r"^(9\.(0*[1-9][0-9]*)\.|[0-9]{2,}\.)").is_match(version)
}

/// How many colours `chalk` uses: 0 for none, 1 for 16, 2 for 256, 3 for all.
pub fn level(env: Env, is_terminal: bool) -> u8 {
    let forced = env("FORCE_COLOR").map(|value| match value.as_str() {
        "" | "true" => 1.0,
        "false" => 0.0,
        text => js::parse_int(text).map_or(f64::NAN, |n| n.min(3.0)),
    });
    if forced == Some(0.0) || (forced.is_none() && !is_terminal) {
        return 0;
    }
    let least = forced.map_or(0, |n| n as u8);
    let has = |name: &str| env(name).is_some();
    let term = env("TERM").unwrap_or_default();
    if term == "dumb" {
        return least;
    }
    if cfg!(windows) {
        return 3;
    }
    if has("CI") {
        const KNOWN: [&str; 6] = ["TRAVIS", "CIRCLECI", "APPVEYOR", "GITLAB_CI", "GITHUB_ACTIONS", "BUILDKITE"];
        let is_known = KNOWN.into_iter().any(has) || env("CI_NAME").is_some_and(|name| name == "codeship");
        return if is_known { 1 } else { least };
    }
    if let Some(version) = env("TEAMCITY_VERSION") {
        return has_colors_in_teamcity(&version).into();
    }
    if env("COLORTERM").is_some_and(|name| name == "truecolor") {
        return 3;
    }
    match env("TERM_PROGRAM").as_deref() {
        Some("iTerm.app") => {
            let version = env("TERM_PROGRAM_VERSION").and_then(|v| js::parse_int(&v));
            return if version.is_some_and(|v| v >= 3.0) { 3 } else { 2 };
        }
        Some("Apple_Terminal") => return 2,
        _ => {}
    }
    if regex!("(?i)-256(color)?$").is_match(&term) {
        return 2;
    }
    let known = regex!("(?i)^screen|^xterm|^vt100|^vt220|^rxvt|color|ansi|cygwin|linux");
    if known.is_match(&term) || has("COLORTERM") {
        1
    } else {
        least
    }
}

/// Whether Node.js prints values in colour.
pub fn has_colors(env: Env, is_terminal: bool) -> bool {
    if let Some(forced) = env("FORCE_COLOR") {
        return matches!(forced.as_str(), "" | "true" | "1" | "2" | "3");
    }
    let has = |name: &str| env(name).is_some();
    let get = |name: &str| env(name).unwrap_or_default();
    let term = get("TERM").to_lowercase();
    if !is_terminal || has("NODE_DISABLE_COLORS") || has("NO_COLOR") || get("TERM") == "dumb" {
        return false;
    }
    if cfg!(windows) || !get("TMUX").is_empty() || (has("TF_BUILD") && has("AGENT_NAME")) {
        return true;
    }
    if has("CI") {
        const KNOWN: [&str; 8] =
            ["APPVEYOR", "BUILDKITE", "CIRCLECI", "DRONE", "GITEA_ACTIONS", "GITHUB_ACTIONS", "GITLAB_CI", "TRAVIS"];
        return KNOWN.into_iter().any(has) || get("CI_NAME") == "codeship";
    }
    if let Some(version) = env("TEAMCITY_VERSION") {
        return has_colors_in_teamcity(&version);
    }
    const TERMS: [&str; 15] = [
        "eterm",
        "cons25",
        "console",
        "cygwin",
        "dtterm",
        "gnome",
        "hurd",
        "jfbterm",
        "konsole",
        "kterm",
        "mlterm",
        "mosh",
        "putty",
        "st",
        "terminator",
    ];
    matches!(get("TERM_PROGRAM").as_str(), "iTerm.app" | "HyperTerm" | "MacTerm" | "Apple_Terminal")
        || !get("COLORTERM").is_empty()
        || TERMS.contains(&term.as_str())
        || regex!("ansi|color|linux|direct|^con[0-9]*x[0-9]|^rxvt|^screen|^xterm|^vt100|^vt220").is_match(&term)
}

static LEVEL: LazyLock<u8> = LazyLock::new(|| level(&variable, std::io::stdout().is_terminal()));

/// How values look on standard output.
pub fn output() -> Look {
    static COLORS: LazyLock<bool> = LazyLock::new(|| has_colors(&variable, std::io::stdout().is_terminal()));
    Look { colors: *COLORS, raw: false }
}

/// How values look on standard error.
pub fn errors() -> Look {
    static COLORS: LazyLock<bool> = LazyLock::new(|| has_colors(&variable, std::io::stderr().is_terminal()));
    Look { colors: *COLORS, raw: false }
}

/// `console.log` for values that JSON can hold.
pub fn log(values: &[Value]) {
    println!("{}", inspect::format(values, output()).unwrap_or_default());
}

fn paint(open: &str, close: &str, text: &str) -> String {
    if *LEVEL == 0 || text.is_empty() {
        return text.into();
    }
    let (open, close) = (format!("\x1b[{open}m"), format!("\x1b[{close}m"));
    // Where a style inside ends this one with it, it begins again. Line breaks are not styled.
    let text = text.replace(&close, &format!("{close}{open}"));
    let text = regex!("\r?\n").replace_all(&text, |found: &regex::Captures| format!("{close}{}{open}", &found[0]));
    format!("{open}{text}{close}")
}

macro_rules! styles {
    ($($name:ident $open:literal $close:literal),*) => {
        $(pub fn $name(text: impl AsRef<str>) -> String { paint($open, $close, text.as_ref()) })*
    };
}
styles!(red "31" "39", green "32" "39", yellow "33" "39", magenta "35" "39", grey "90" "39", bold "1" "22", dim "2" "22");

pub fn orange(text: impl AsRef<str>) -> String {
    let open = match *LEVEL {
        1 => "93",
        2 => "38;5;214",
        _ => "38;2;255;165;0",
    };
    paint(open, "39", text.as_ref())
}
