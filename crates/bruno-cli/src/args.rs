//! Command-line options, read the way Bruno's own CLI reads them.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Flag,
    Text,
    Number,
    List,
}
use Kind::{Flag, List, Number, Text};

struct Opt {
    name: &'static str,
    short: Option<char>,
    kind: Kind,
    help: &'static str,
}

const fn opt(name: &'static str, short: Option<char>, kind: Kind, help: &'static str) -> Opt {
    Opt { name, short, kind, help }
}

const OPTIONS: &[Opt] = &[
    opt("r", None, Flag, "Include the requests in subfolders"),
    opt("env", None, Text, "Name of an environment in the collection's environments folder"),
    opt("env-file", None, Text, "Path to an environment file (.bru, .yml or .json)"),
    opt("env-var", None, Text, "Set one environment variable, name=value; can be repeated"),
    opt("global-env", None, Text, "Name of a global environment in the workspace"),
    opt("global-env-var", None, Text, "Set one global environment variable, name=value; can be repeated"),
    opt("workspace-path", None, Text, "Path to the workspace; found automatically when left out"),
    opt("tags", None, Text, "Only run requests with one of these tags, separated by commas"),
    opt("exclude-tags", None, Text, "Leave out requests with one of these tags"),
    opt("tests-only", None, Flag, "Only run requests that have a test or an enabled assertion"),
    opt("bail", None, Flag, "Stop after the first failure"),
    opt("delay", None, Number, "Wait this many milliseconds between requests"),
    opt("output", Some('o'), Text, "Write the results to this file"),
    opt("format", Some('f'), Text, "Format of --output: json (default), junit or html"),
    opt("reporter-json", None, Text, "Write a JSON report to this file"),
    opt("reporter-junit", None, Text, "Write a JUnit report to this file"),
    opt("reporter-html", None, Text, "Write an HTML report to this file"),
    opt("reporter-skip-all-headers", None, Flag, "Leave all headers out of the reports"),
    opt("reporter-skip-headers", None, List, "Leave these headers out of the reports"),
    opt("reporter-skip-request-body", None, Flag, "Leave request bodies out of the reports"),
    opt("reporter-skip-response-body", None, Flag, "Leave response bodies out of the reports"),
    opt("reporter-skip-body", None, Flag, "Leave all bodies out of the reports"),
    opt("insecure", None, Flag, "Accept invalid TLS certificates"),
    opt("cacert", None, Text, "Also trust the CA certificates in this file"),
    opt("ignore-truststore", None, Flag, "Trust only the certificates given with --cacert"),
    opt("client-cert-config", None, Text, "JSON file that describes client certificates"),
    opt("noproxy", None, Flag, "Ignore the collection's and the system's proxy settings"),
    opt("disable-cookies", None, Flag, "Do not store or send cookies"),
    opt("http-version", None, Text, "1.1 (default) or auto; HTTP/2 is not supported"),
    opt("sandbox", None, Text, "safe (default) or developer; both run scripts in the safe sandbox"),
    opt("cache-ssl-session", None, Flag, "Accepted for compatibility; has no effect"),
    opt("cache-modules", None, Flag, "Accepted for compatibility; has no effect"),
    opt("experimental-cache-modules", None, Flag, "Old name of --cache-modules"),
    opt("verbose", None, Flag, "Accepted for compatibility; has no effect"),
];

#[derive(Default, Debug)]
pub struct Args {
    values: HashMap<&'static str, Vec<String>>,
    pub paths: Vec<String>,
    pub help: bool,
    pub version: bool,
}

impl Args {
    pub fn all(&self, name: &str) -> &[String] {
        self.values.get(name).map_or(&[], Vec::as_slice)
    }
    /// The last value given. An empty one counts as absent.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.all(name).last().map(String::as_str).filter(|v| !v.is_empty())
    }
    pub fn flag(&self, name: &str) -> bool {
        self.all(name).last().is_some_and(|v| v == "true")
    }

    /// Reads everything after the command name.
    pub fn parse(input: impl IntoIterator<Item = String>) -> Result<Args, String> {
        let mut out = Args::default();
        let mut unknown: Vec<String> = Vec::new();
        let mut input = input.into_iter().peekable();
        while let Some(arg) = input.next() {
            if arg == "--" {
                out.paths.extend(input.by_ref());
                break;
            }
            if !arg.starts_with('-') || arg == "-" {
                out.paths.push(arg);
                continue;
            }
            let body = arg.trim_start_matches('-');
            let (key, mut value) = match body.split_once('=') {
                Some((k, v)) => (k, Some(v.to_string())),
                None => (body, None),
            };
            if matches!(key, "h" | "help") {
                out.help = true;
                continue;
            }
            if key == "version" {
                out.version = true;
                continue;
            }
            let long = arg.starts_with("--");
            let find = |key: &str| {
                let dashed = dashed(key);
                OPTIONS.iter().find(|o| o.name == dashed || o.short.is_some_and(|s| key.chars().eq([s])))
            };
            let (option, negated) = match find(key) {
                Some(o) => (Some(o), false),
                None => (key.strip_prefix("no-").filter(|_| long).and_then(find), true),
            };
            // `-ofile` and `-rfoo` put the value right after the letter.
            let glued = || {
                let mut chars = body.chars();
                let option = chars.next().filter(|_| !long).and_then(|c| find(&c.to_string()))?;
                (option.kind != Flag).then(|| (option, chars.as_str().to_string()))
            };
            let option = match option {
                Some(o) => o,
                None => match glued() {
                    Some((o, v)) => {
                        value = Some(v);
                        o
                    }
                    None => {
                        unknown.push(key.into());
                        continue;
                    }
                },
            };
            let slot = out.values.entry(option.name).or_default();
            let is_value = |next: &String| !next.starts_with('-') || next.parse::<f64>().is_ok();
            match option.kind {
                Flag if negated => slot.push("false".into()),
                Flag => {
                    let value = value.or_else(|| input.next_if(|n| n == "true" || n == "false"));
                    slot.push(if value.is_none_or(|v| v == "true") { "true" } else { "false" }.into());
                }
                Text | Number => {
                    let value = value.or_else(|| input.next_if(is_value));
                    slot.push(value.unwrap_or(if option.kind == Number { "NaN".into() } else { String::new() }));
                }
                List => {
                    slot.extend(value);
                    while let Some(next) = input.next_if(is_value) {
                        slot.push(next);
                    }
                }
            }
        }
        if !unknown.is_empty() {
            return Err(format!(
                "Unknown argument{}: {}",
                if unknown.len() > 1 { "s" } else { "" },
                unknown.join(", ")
            ));
        }
        if let Some(v) = out.get("http-version").filter(|v| !["auto", "1.1", "2"].contains(v)) {
            return Err(format!(
                "Invalid values:\n  Argument: http-version, Given: \"{v}\", Choices: \"auto\", \"1.1\", \"2\""
            ));
        }
        Ok(out)
    }
}

/// `envVar` and `env-var` are the same option.
fn dashed(key: &str) -> String {
    let mut out = String::new();
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

pub fn run_help() -> String {
    let mut out = String::from("bru run [paths...]\n\nRun one or more requests or folders. Without paths, the whole collection runs.\n\nOptions:\n");
    for o in OPTIONS {
        let dash = if o.name.len() == 1 { "-" } else { "--" };
        let short = o.short.map_or(String::new(), |s| format!("-{s}, "));
        let value = match o.kind {
            Flag => "",
            Text => " <text>",
            Number => " <number>",
            List => " <text...>",
        };
        out += &format!("  {:<38} {}\n", format!("{short}{dash}{}{value}", o.name), o.help);
    }
    out += &format!("  {:<38} {}\n  {:<38} {}\n", "-h, --help", "Show this help", "--version", "Show the version");
    out + "\nExamples:\n  bru run\n  bru run users/create.bru --env local\n  bru run users -r --env-var token=abc --reporter-junit results.xml\n"
}

pub const MAIN_HELP: &str = "Usage: bru <command> [options]

Commands:
  bru run [paths...]  Run one or more requests or folders

Options:
  -h, --help     Show help
      --version  Show the version
";

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Args {
        Args::parse(line.split(' ').map(str::to_string)).unwrap()
    }

    #[test]
    fn reads_values_in_every_form() {
        let a = parse("folder -r --env=Local --env-var a=1 --envVar b=2 -o out.json --no-insecure");
        assert_eq!(a.paths, ["folder"]);
        assert!(a.flag("r") && !a.flag("insecure"));
        assert_eq!((a.get("env"), a.get("output")), (Some("Local"), Some("out.json")));
        assert_eq!(a.all("env-var"), ["a=1", "b=2"]);
    }

    #[test]
    fn flags_do_not_take_paths_and_lists_take_all() {
        let a = parse("--bail ping.bru --reporter-skip-headers a b --delay 5");
        assert_eq!(a.paths, ["ping.bru"]);
        assert_eq!(a.all("reporter-skip-headers"), ["a", "b"]);
        assert_eq!(a.get("delay"), Some("5"));
    }

    #[test]
    fn unknown_options_are_errors() {
        assert_eq!(Args::parse(["--bogus".to_string()]).unwrap_err(), "Unknown argument: bogus");
    }
}
