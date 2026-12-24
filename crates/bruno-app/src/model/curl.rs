//! Reads a command for `curl`, so that somebody can paste one into the address of a request.

use serde_json::{json, Value};

use super::address::query_of;
use super::json::{put, text};

/// What a command would send.
#[derive(Default, Debug, PartialEq)]
pub struct Found {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
    pub auth: Value,
    /// Whether it goes where the server sends it.
    pub follows: bool,
}

/// Splits a command into words, as a shell does.
fn words(command: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // A line that goes on behind a sign for that, which is `^` on Windows.
            '\\' | '^' if chars.peek().is_some_and(|c| matches!(c, '\n' | '\r')) => {
                while chars.next_if(|c| matches!(c, '\n' | '\r')).is_some() {}
            }
            '\\' => word.get_or_insert_default().extend(chars.next()),
            '\'' => word.get_or_insert_default().extend(chars.by_ref().take_while(|c| *c != '\'')),
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                escaped(&mut chars, word.get_or_insert_default());
            }
            '"' => {
                let word = word.get_or_insert_default();
                while let Some(c) = chars.next().filter(|c| *c != '"') {
                    match (c, chars.peek()) {
                        ('\\', Some('"' | '\\' | '$' | '`')) => word.extend(chars.next()),
                        ('\\', Some('\n')) => drop(chars.next()),
                        _ => word.push(c),
                    }
                }
            }
            c if c.is_whitespace() => found.extend(word.take()),
            c => word.get_or_insert_default().push(c),
        }
    }
    found.extend(word);
    found
}

/// The rest of `$'…'`, where signs are written with a backslash.
fn escaped(chars: &mut std::iter::Peekable<std::str::Chars>, word: &mut String) {
    while let Some(c) = chars.next().filter(|c| *c != '\'') {
        if c != '\\' {
            word.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => word.push('\n'),
            Some('t') => word.push('\t'),
            Some('r') => word.push('\r'),
            Some('x') => word.extend(hex(chars, 2)),
            Some('u') => word.extend(hex(chars, 4)),
            Some('U') => word.extend(hex(chars, 8)),
            Some(other) => word.push(other),
            None => {}
        }
    }
}

fn hex(chars: &mut std::iter::Peekable<std::str::Chars>, most: usize) -> Option<char> {
    let mut code = 0;
    for _ in 0..most {
        match chars.next_if(char::is_ascii_hexdigit).and_then(|c| c.to_digit(16)) {
            Some(digit) => code = code * 16 + digit,
            None => break,
        }
    }
    char::from_u32(code)
}

/// Options that a value follows but that change nothing here.
const SKIPPED: [&str; 34] = [
    "-o",
    "--output",
    "-w",
    "--write-out",
    "-c",
    "--cookie-jar",
    "-m",
    "--max-time",
    "--connect-timeout",
    "--retry",
    "--retry-delay",
    "--retry-max-time",
    "--max-redirs",
    "-x",
    "--proxy",
    "-U",
    "--proxy-user",
    "--cacert",
    "--capath",
    "-E",
    "--cert",
    "--cert-type",
    "--key",
    "--key-type",
    "--pass",
    "--resolve",
    "--interface",
    "--ciphers",
    "-r",
    "--range",
    "--limit-rate",
    "-K",
    "--config",
    "--noproxy",
];

/// Short options with a value, which can stand right behind them.
const SHORT: &str = "XHdFuAebTowcmxUErK";

/// What a command would send. Nothing if the text is none.
pub fn parse(command: &str) -> Option<Found> {
    let start = command.trim_start();
    let rest = start.strip_prefix("curl.exe").or(start.strip_prefix("curl"))?;
    rest.starts_with(char::is_whitespace).then_some(())?;
    let mut words = words(rest).into_iter();
    let mut found = Found::default();
    let (mut data, mut form) = (Vec::<(String, bool)>::new(), Vec::<Value>::new());
    let (mut is_get, mut is_json, mut scheme) = (false, false, "basic");
    let (mut user, mut file) = (None, None);
    while let Some(word) = words.next() {
        let (option, mut inline) = match word.as_str() {
            long if long.starts_with("--") => match long.split_once('=') {
                Some((option, value)) => (option.to_string(), Some(value.to_string())),
                None => (long.to_string(), None),
            },
            short if short.starts_with('-') && short.len() > 1 => {
                // `-sSXPOST` is `-s -S -X POST`.
                let at = short.char_indices().skip(1).find(|(_, c)| SHORT.contains(*c));
                match at {
                    Some((at, c)) => {
                        let value = &short[at + c.len_utf8()..];
                        let flags = &short[1..at];
                        found.follows |= flags.contains('L');
                        is_get |= flags.contains('G');
                        (format!("-{c}"), (!value.is_empty()).then(|| value.to_string()))
                    }
                    None => {
                        found.follows |= short.contains('L');
                        is_get |= short.contains('G');
                        if short.contains('I') {
                            found.method = "HEAD".into();
                        }
                        continue;
                    }
                }
            }
            _ => {
                if found.url.is_empty() {
                    found.url = word;
                }
                continue;
            }
        };
        let mut value = || inline.take().or_else(|| words.next()).unwrap_or_default();
        match option.as_str() {
            "-X" | "--request" => found.method = value().to_uppercase(),
            "-H" | "--header" => {
                let header = value();
                let (name, value) = header.split_once(':').unwrap_or((header.trim_end_matches(';'), ""));
                if !name.trim().is_empty() {
                    found.headers.push((name.trim().into(), value.trim().into()));
                }
            }
            "-d" | "--data" | "--data-ascii" | "--data-binary" => {
                let value = value();
                match value.strip_prefix('@') {
                    Some(path) => file = Some(path.to_string()),
                    None => data.push((value, false)),
                }
            }
            "--data-raw" => data.push((value(), false)),
            "--data-urlencode" => data.push((value(), true)),
            "--json" => {
                is_json = true;
                data.push((value(), false));
            }
            "-F" | "--form" => form.push(part(&value(), true)),
            "--form-string" => form.push(part(&value(), false)),
            "-T" | "--upload-file" => {
                file = Some(value());
                if found.method.is_empty() {
                    found.method = "PUT".into();
                }
            }
            "-u" | "--user" => user = Some(value()),
            "--digest" => scheme = "digest",
            "--ntlm" => scheme = "ntlm",
            "--basic" => scheme = "basic",
            "--oauth2-bearer" => found.auth = json!({"mode": "bearer", "bearer": {"token": value()}}),
            "--aws-sigv4" => {
                scheme = "awsv4";
                let provider = value();
                let mut parts = provider.split(':').skip(2);
                let mut next = || parts.next().unwrap_or_default().to_string();
                found.auth = json!({"mode": "awsv4", "awsv4": {"region": next(), "service": next()}});
            }
            "-A" | "--user-agent" => found.headers.push(("User-Agent".into(), value())),
            "-e" | "--referer" => found.headers.push(("Referer".into(), value())),
            "-b" | "--cookie" => {
                let value = value();
                // Without `=` it is a file with cookies.
                if value.contains('=') {
                    found.headers.push(("Cookie".into(), value));
                }
            }
            "--url" => found.url = value(),
            "-G" | "--get" => is_get = true,
            "-I" | "--head" => found.method = "HEAD".into(),
            "-L" | "--location" => found.follows = true,
            option if SKIPPED.contains(&option) => drop(value()),
            _ => {}
        }
    }
    if found.url.is_empty() {
        return None;
    }
    if let Some(user) = user {
        let (name, password) = user.split_once(':').unwrap_or((&user, ""));
        match scheme {
            "awsv4" => {
                put(&mut found.auth, "awsv4.accessKeyId", name);
                put(&mut found.auth, "awsv4.secretAccessKey", password);
            }
            "ntlm" => {
                let (domain, name) = name.split_once('\\').unwrap_or(("", name));
                found.auth =
                    json!({"mode": "ntlm", "ntlm": {"username": name, "password": password, "domain": domain}});
            }
            _ => found.auth = json!({"mode": scheme, scheme: {"username": name, "password": password}}),
        }
    }
    if is_json {
        for (name, value) in [("Content-Type", "application/json"), ("Accept", "application/json")] {
            if !found.headers.iter().any(|(known, _)| known.eq_ignore_ascii_case(name)) {
                found.headers.push((name.into(), value.into()));
            }
        }
    }
    take_bearer(&mut found);
    let joined = join(&data);
    if is_get {
        if !joined.is_empty() {
            let sign = if found.url.contains('?') { '&' } else { '?' };
            found.url = format!("{}{sign}{joined}", found.url);
        }
    } else if !form.is_empty() {
        found.body = json!({"mode": "multipartForm", "multipartForm": form});
        // Its boundary is another one each time.
        found.headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    } else if let Some(path) = file.filter(|_| data.is_empty()) {
        found.body = json!({"mode": "file", "file": [{"filePath": path, "contentType": "", "selected": true}]});
    } else if !data.is_empty() {
        found.body = body(&joined, &mut found.headers);
    }
    if found.method.is_empty() {
        found.method = if found.body.is_null() { "GET" } else { "POST" }.into();
    }
    Some(found)
}

/// A token in a header is a way to sign in.
fn take_bearer(found: &mut Found) {
    let at = found.headers.iter().position(|(name, value)| {
        let scheme = value.split_whitespace().next().unwrap_or_default();
        name.eq_ignore_ascii_case("authorization") && scheme.eq_ignore_ascii_case("bearer")
    });
    if let Some(at) = at.filter(|_| found.auth.is_null()) {
        let (_, value) = found.headers.remove(at);
        let token = value.split_once(' ').map_or("", |(_, token)| token.trim());
        found.auth = json!({"mode": "bearer", "bearer": {"token": token}});
    }
}

/// All data of a command as one text.
fn join(data: &[(String, bool)]) -> String {
    let encode = |text: &str| -> String {
        let safe = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        text.bytes().map(|b| if safe(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
    };
    let one = |(text, is_encoded): &(String, bool)| match (is_encoded, text.split_once('=')) {
        (false, _) => text.clone(),
        (true, Some(("", value))) => encode(value),
        (true, Some((name, value))) => format!("{name}={}", encode(value)),
        (true, None) => encode(text),
    };
    data.iter().map(one).collect::<Vec<_>>().join("&")
}

/// A field of a form, like `name=value` or `name=@file;type=text/plain`.
fn part(field: &str, reads_files: bool) -> Value {
    let (name, value) = field.split_once('=').unwrap_or((field, ""));
    let mut pieces = if reads_files { value.split(";type=") } else { value.split("\0") };
    let (value, kind) = (pieces.next().unwrap_or_default(), pieces.next().unwrap_or_default());
    match value.strip_prefix('@').filter(|_| reads_files) {
        Some(files) => {
            let files: Vec<&str> = files.split(',').map(|file| file.trim_matches('"')).collect();
            json!({"name": name, "type": "file", "value": files, "contentType": kind, "enabled": true})
        }
        None => json!({"name": name, "type": "text", "value": value, "contentType": kind, "enabled": true}),
    }
}

/// The body in the mode that fits its type. The mode brings the usual header, so that one goes.
fn body(data: &str, headers: &mut Vec<(String, String)>) -> Value {
    let known = headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    let kind = known.map(|(_, value)| value.to_ascii_lowercase());
    let looks_like_json =
        || serde_json::from_str::<serde::de::IgnoredAny>(data).is_ok() && data.starts_with(['{', '[']);
    let mode = match kind.as_deref() {
        Some(kind) if kind.contains("json") => "json",
        Some(kind) if kind.contains("xml") => "xml",
        Some(kind) if kind.contains("sparql") => "sparql",
        Some(kind) if kind.contains("x-www-form-urlencoded") => "formUrlEncoded",
        Some(_) => "text",
        None if looks_like_json() => "json",
        None if data.contains('=') && !data.contains(char::is_whitespace) => "formUrlEncoded",
        None => "text",
    };
    if mode == "formUrlEncoded" {
        let plain = |text: &str| {
            let text = text.replace('+', " ");
            let bytes = text.as_bytes();
            let mut out = Vec::new();
            let mut at = 0;
            while at < bytes.len() {
                let code = text.get(at + 1..at + 3).filter(|_| bytes[at] == b'%');
                match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
                    Some(byte) => (out.push(byte), at += 3).1,
                    None => (out.push(bytes[at]), at += 1).1,
                }
            }
            String::from_utf8(out).unwrap_or(text)
        };
        let pairs = query_of(&format!("?{data}"));
        let rows =
            pairs.iter().map(|(name, value)| json!({"name": plain(name), "value": plain(value), "enabled": true}));
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        return json!({"mode": mode, mode: rows.collect::<Vec<_>>()});
    }
    json!({"mode": mode, mode: data})
}

/// Puts what a command would send into a request.
pub fn fill(item: &mut Value, found: Found) {
    put(item, "request.method", found.method);
    put(item, "request.url", found.url);
    let headers = found.headers.into_iter().map(|(name, value)| json!({"name": name, "value": value, "enabled": true}));
    put(item, "request.headers", headers.collect::<Vec<_>>());
    if !found.auth.is_null() {
        put(item, "request.auth", found.auth);
    }
    if text(item, "type") == "graphql-request" {
        let sent: Value = serde_json::from_str(text(&found.body, "json")).unwrap_or_default();
        let variables = sent.get("variables").map(super::json::shown).unwrap_or_default();
        put(
            item,
            "request.body",
            json!({
                "mode": "graphql", "graphql": {"query": text(&sent, "query"), "variables": variables},
            }),
        );
    } else if found.body.is_null() {
        put(item, "request.body", json!({"mode": "none"}));
    } else {
        put(item, "request.body", found.body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(found: &Found) -> Vec<(&str, &str)> {
        found.headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect()
    }

    #[test]
    fn words_are_split_like_in_a_shell() {
        assert_eq!(words(r#"a 'b c' "d \"e\" $f" g\ h"#), ["a", "b c", "d \"e\" $f", "g h"]);
        assert_eq!(words("a \\\n b ^\r\n c ''"), ["a", "b", "c", ""]);
        assert_eq!(words(r"$'a\n\x41\u00e9\'b'"), ["a\nAé'b"]);
    }

    #[test]
    fn other_texts_are_no_commands() {
        for text in ["", "curl", "curly https://a", "https://a.b/curl x", "curl -v"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_command_from_a_browser_is_read() {
        let found = parse(
            "curl 'https://a.b/c?d=1' \\\n  -X 'PUT' \\\n  -H 'accept: */*' \\\n  -H 'authorization: Bearer x.y' \\\n  \
             -H 'content-type: application/json' \\\n  --data-raw '{\"e\":\"f\"}' --compressed",
        )
        .unwrap();
        assert_eq!((found.method.as_str(), found.url.as_str()), ("PUT", "https://a.b/c?d=1"));
        assert_eq!(headers(&found), [("accept", "*/*"), ("content-type", "application/json")]);
        assert_eq!(found.auth, json!({"mode": "bearer", "bearer": {"token": "x.y"}}));
        assert_eq!(found.body, json!({"mode": "json", "json": "{\"e\":\"f\"}"}));
    }

    #[test]
    fn options_can_be_short() {
        let found = parse("curl -sSLXPATCH -uu:p:q -d a=1 -db=2%20c https://a").unwrap();
        assert_eq!((found.method.as_str(), found.url.as_str(), found.follows), ("PATCH", "https://a", true));
        assert_eq!(found.auth, json!({"mode": "basic", "basic": {"username": "u", "password": "p:q"}}));
        let rows =
            json!([{"name": "a", "value": "1", "enabled": true}, {"name": "b", "value": "2 c", "enabled": true}]);
        assert_eq!(found.body, json!({"mode": "formUrlEncoded", "formUrlEncoded": rows}));
        assert_eq!(parse("curl -I https://a").unwrap().method, "HEAD");
        assert_eq!(parse("curl https://a").unwrap().method, "GET");
    }

    #[test]
    fn data_can_go_into_the_address() {
        let found = parse("curl -G https://a/b --data-urlencode 'q=x y' -d c=1").unwrap();
        assert_eq!((found.method.as_str(), found.url.as_str()), ("GET", "https://a/b?q=x%20y&c=1"));
        assert!(found.body.is_null());
    }

    #[test]
    fn forms_have_texts_and_files() {
        let found = parse("curl https://a -F a=1 -F 'b=@/tmp/x.png;type=image/png' --form-string c=@d").unwrap();
        let rows = json!([
            {"name": "a", "type": "text", "value": "1", "contentType": "", "enabled": true},
            {"name": "b", "type": "file", "value": ["/tmp/x.png"], "contentType": "image/png", "enabled": true},
            {"name": "c", "type": "text", "value": "@d", "contentType": "", "enabled": true},
        ]);
        assert_eq!(found.body, json!({"mode": "multipartForm", "multipartForm": rows}));
        assert_eq!(found.method, "POST");
    }

    #[test]
    fn a_request_takes_a_command_over() {
        let mut item = super::super::request::blank("http-request");
        fill(&mut item, parse("curl https://a -d '{\"b\":1}'").unwrap());
        assert_eq!(text(&item, "request.body.json"), "{\"b\":1}");
        assert_eq!(text(&item, "request.auth.mode"), "inherit");
        let mut item = super::super::request::blank("graphql-request");
        let command = r#"curl https://a --json '{"query":"{ a }","variables":{"b":1}}'"#;
        fill(&mut item, parse(command).unwrap());
        assert_eq!(text(&item, "request.body.graphql.query"), "{ a }");
        assert_eq!(text(&item, "request.body.graphql.variables"), "{\n  \"b\": 1\n}");
    }
}
