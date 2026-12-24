//! Makes the output of two programs comparable by removing what is not part of the port. Both the
//! original and this program go through the same filter, when cases are recorded and when they
//! are replayed.
//!
//! - times and durations, the day in the scope of an AWS signature and the time in an EdgeGrid one
//! - the random identifiers of test results
//! - stack frames inside Node.js, Bruno's own source and its sandbox, and the column of the others
//! - warnings of Node.js, what it prints around an uncaught error, and the properties of errors
//!   about YAML
//! - multipart request data in reports, where the original writes the state of a JavaScript object

use std::sync::LazyLock;

use regex::{Captures, Regex};

macro_rules! regex {
    ($pattern:literal) => {{
        static REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
        &*REGEX
    }};
}

/// Standard output or standard error.
pub fn text(output: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut rest = output.split('\n');
    // Whether the last error is about the syntax of a YAML file.
    let mut is_yaml = false;
    while let Some(line) = rest.next() {
        is_yaml |= line.contains(": YAMLParseError: ");
        if regex!(r"^(/\S+\.js|node:internal/\S+):\d+$").is_match(line) {
            // The place of an uncaught error: file, source line, caret and an empty line.
            rest.by_ref().find(|l| l.is_empty());
        } else if regex!(r"^\(node:\d+\) |^Timeout duration was set to 1\.$|^\(Use `node --trace-").is_match(line) {
            // A warning, and how to find where it comes from.
        } else if regex!(r"^Node\.js v\d").is_match(line) {
            lines.pop_if(|l| l.is_empty());
        } else if regex!(r"^\s*Host: ").is_match(line) {
            // The error again, with a message that can have several lines, before the frames of the sandbox.
            rest.by_ref().find(|l| l.trim_start().starts_with("at "));
        } else if regex!(
            r"^(?:\x1b\[90m)?\s+at .*(/reference/bruno/|node:|\(<anonymous>\)(?: \{)?$|\(eval\.js:|<input>)"
        )
        .is_match(line)
        {
            // The properties of an error begin on the line of its last frame.
            if !line.ends_with(" {") {
                continue;
            }
            if std::mem::take(&mut is_yaml) {
                rest.by_ref().find(|l| *l == "}");
            } else if let Some(last) = lines.last_mut() {
                last.push_str(" {");
            }
        } else if regex!(r"^\s+at ").is_match(line) {
            lines.push(regex!(r"(:\d+):\d+(\)?)$").replace(line, "$1$2").into());
        } else {
            let line = regex!(r" - \d+ ms").replace_all(line, " - 0 ms");
            let blank = |c: &Captures| format!("{}{}│", &c[1], " ".repeat(c[2].chars().count()));
            lines.push(regex!(r"^(│ Duration \(ms\) *│)([^│]*)│").replace(&line, blank).into());
        }
    }
    lines.join("\n")
}

/// The JSON and JUnit reports that these arguments ask for.
pub fn reports(args: &[String]) -> impl Iterator<Item = &String> {
    let asks = |option: &str| regex!(r"^(--reporter-j\w+|--output|-\w*o)$").is_match(option);
    args.windows(2).filter(move |pair| asks(&pair[0])).map(|pair| &pair[1])
}

/// A JSON or JUnit report.
pub fn report(content: &str) -> String {
    let content = regex!(r#""(responseTime|runDuration|duration)": \d+(\.\d+)?"#).replace_all(content, "\"$1\": 0");
    let content = regex!(r#" (time|timestamp|hostname)="[^"]*""#).replace_all(&content, " $1=\"\"");
    let content = regex!(r#""uid": "[\w-]{21}""#).replace_all(&content, "\"uid\": \"RANDOM\"");
    let content = regex!(r"(Credential=[^/]*)/\d{8}/").replace_all(&content, "$1/19700101/");
    let edgegrid = regex!(r#"timestamp=[^;"]*;nonce=[\da-f]{8}-[\da-f-]{27};signature=[\w+/=]*"#);
    let content = edgegrid.replace_all(&content, "timestamp=NOW;nonce=RANDOM;signature=OF-BOTH");
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut lines: Vec<String> = Vec::new();
    let mut rest = content.split('\n');
    // Whether the request that is being read has a multipart body.
    let mut multipart = false;
    while let Some(line) = rest.next() {
        match line.trim_start() {
            start if start.starts_with("\"method\": ") => multipart = false,
            start if regex!(r#"(?i)^"content-type": "multipart/"#).is_match(start) => multipart = true,
            _ => {}
        }
        if multipart && regex!(r#"^\s*"data": (\[\]|\{\}),?$"#).is_match(line) {
            multipart = false;
            lines.push(regex!(r"(\[\]|\{\})").replace(line, "\"multipart form\"").into());
        } else if multipart && regex!(r#"^\s*"data": [\[{]$"#).is_match(line) {
            multipart = false;
            let end = rest.by_ref().find(|l| indent(l) == indent(line)).unwrap_or_default();
            lines.push(format!(
                "{}\"multipart form\"{}",
                &line[..line.len() - 1],
                if end.ends_with(',') { "," } else { "" }
            ));
        } else {
            lines.push(line.into());
        }
    }
    lines.join("\n")
}
