//! Reads YAML like the `yaml` npm package and writes single values exactly like it, so that saving
//! a file changes only the lines whose values changed.

use std::collections::HashMap;

use bruno_lang::js;
use saphyr_parser::{Event, Parser, ScalarStyle, Tag};
use serde_json::{Map, Value};

use crate::interpolate::regex;

/// Deeper documents are refused instead of exhausting the stack.
const MAX_DEPTH: usize = 1000;
/// How often anchored values may be repeated.
const MAX_ALIASES: u64 = 100;

/// A value with its anchor and the number of values that its aliases stand for.
struct Node {
    value: Value,
    anchor: usize,
    aliases: u64,
}

enum Open {
    List(Vec<Value>),
    Map(Map<String, Value>, Option<String>),
}

struct Anchored {
    value: Value,
    used: u64,
    aliases: u64,
}

/// The value of the only document in `text`.
pub fn parse(text: &str) -> Result<Value, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // The parser refuses byte order marks inside a document. They are text for the original.
    let mark = ('\u{e000}'..'\u{f8ff}').find(|c| !text.contains(*c)).unwrap_or('\u{feff}');
    let text = &text.replace('\u{feff}', mark.encode_utf8(&mut [0; 4]));
    let mut anchors: HashMap<usize, Anchored> = HashMap::new();
    let mut open: Vec<(Open, usize, u64)> = Vec::new();
    let mut document = None;
    for event in Parser::new_from_str(text) {
        let (event, span) = event.map_err(|e| e.to_string())?;
        let fail =
            |message: &str| Err(format!("{message} at line {}, column {}", span.start.line(), span.start.col() + 1));
        let node = match event {
            Event::DocumentStart(_) if document.is_some() => {
                return Err("Source contains multiple documents; please use YAML.parseAllDocuments()".into())
            }
            Event::SequenceStart(anchor, _) => {
                open.push((Open::List(Vec::new()), anchor, 0));
                None
            }
            Event::MappingStart(anchor, _) => {
                open.push((Open::Map(Map::new(), None), anchor, 0));
                None
            }
            Event::SequenceEnd | Event::MappingEnd => open.pop().map(|(all, anchor, aliases)| {
                let value = match all {
                    Open::List(items) => Value::Array(items),
                    Open::Map(map, _) => Value::Object(map),
                };
                Node { value, anchor, aliases }
            }),
            Event::Scalar(text, style, anchor, tag) => Some(Node {
                value: resolve(&text.replace(mark, "\u{feff}"), style, tag.as_deref()),
                anchor,
                aliases: 1,
            }),
            Event::Alias(id) => {
                let Some(source) = anchors.get_mut(&id) else { return fail("Unresolved alias") };
                source.used += 1;
                let aliases = source.used * source.aliases;
                if aliases > MAX_ALIASES {
                    return Err("Excessive alias count indicates a resource exhaustion attack".into());
                }
                Some(Node { value: source.value.clone(), anchor: 0, aliases })
            }
            _ => None,
        };
        if open.len() > MAX_DEPTH {
            return fail("The document is nested too deeply");
        }
        let Some(Node { value, anchor, aliases }) = node else { continue };
        if anchor > 0 {
            anchors.insert(anchor, Anchored { value: value.clone(), used: 1, aliases });
        }
        match open.last_mut() {
            None => document = Some(value),
            Some((all, _, most)) => {
                *most = aliases.max(*most);
                match all {
                    Open::List(items) => items.push(value),
                    Open::Map(map, key) => match key.take() {
                        Some(key) => {
                            map.insert(key, value);
                        }
                        None => {
                            let name = if value.is_null() { String::new() } else { js::to_string(&value) };
                            if map.contains_key(&name) {
                                return fail("Map keys must be unique");
                            }
                            *key = Some(name);
                        }
                    },
                }
            }
        }
    }
    Ok(js::normalize(document.unwrap_or_default()))
}

/// A single value inside a document.
pub struct Placed {
    /// Such as `runtime.scripts[0].code`.
    pub path: String,
    pub text: String,
    /// Where it starts, counted from 1.
    pub line: usize,
}

/// Finds the single values of a document, as far as it can be read.
pub fn places(text: &str) -> Vec<Placed> {
    enum Next {
        Item(usize),
        Key,
        Value(String),
    }
    let mut out = Vec::new();
    let mut open: Vec<(String, Next)> = Vec::new();
    for (event, span) in Parser::new_from_str(text).map_while(Result::ok) {
        let inside = match &event {
            Event::Scalar(..) | Event::Alias(_) => None,
            Event::SequenceStart(..) => Some(Next::Item(0)),
            Event::MappingStart(..) => Some(Next::Key),
            Event::SequenceEnd | Event::MappingEnd => {
                open.pop();
                continue;
            }
            _ => continue,
        };
        let text = if let Event::Scalar(text, ..) = &event { text.to_string() } else { String::new() };
        let path = match open.last_mut() {
            None => Some(String::new()),
            Some((parent, next)) => match std::mem::replace(next, Next::Key) {
                Next::Item(i) => {
                    *next = Next::Item(i + 1);
                    Some(format!("{parent}[{i}]"))
                }
                Next::Value(key) => Some(if parent.is_empty() { key } else { format!("{parent}.{key}") }),
                Next::Key => {
                    *next = Next::Value(text.clone());
                    None
                }
            },
        };
        match (inside, path) {
            (Some(next), path) => open.push((path.unwrap_or_default(), next)),
            (None, Some(path)) => out.push(Placed { path, text, line: span.start.line() }),
            _ => {}
        }
    }
    out
}

/// The value of a scalar in YAML 1.2's core schema.
fn resolve(text: &str, style: ScalarStyle, tag: Option<&Tag>) -> Value {
    let kind = tag.map(|t| if t.is_yaml_core_schema() { t.suffix.as_str() } else { "str" });
    if kind == Some("str") || (kind.is_none() && style != ScalarStyle::Plain) {
        return text.into();
    }
    let wants = |k: &str| kind.is_none_or(|kind| kind == k);
    let radix = |digits: &str, radix: u32| {
        js::num(digits.chars().filter_map(|c| c.to_digit(radix)).fold(0.0, |n, d| n * f64::from(radix) + f64::from(d)))
    };
    match text {
        "" | "~" | "null" | "Null" | "NULL" if wants("null") => Value::Null,
        "true" | "True" | "TRUE" if wants("bool") => true.into(),
        "false" | "False" | "FALSE" if wants("bool") => false.into(),
        // JSON has no such numbers. Bruno turns them into text wherever it reads them.
        ".nan" | ".NaN" | ".NAN" if wants("float") => "NaN".into(),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" if wants("float") => "Infinity".into(),
        "-.inf" | "-.Inf" | "-.INF" if wants("float") => "-Infinity".into(),
        _ if wants("int") && regex!(r"^0o[0-7]+$").is_match(text) => radix(&text[2..], 8),
        _ if wants("int") && regex!(r"^0x[0-9a-fA-F]+$").is_match(text) => radix(&text[2..], 16),
        _ if wants("int") && regex!(r"^[-+]?[0-9]+$").is_match(text) => js::num(js::parse_float(text)),
        _ if wants("float")
            && regex!(r"^[-+]?(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)(?:[eE][-+]?[0-9]+)?$").is_match(text) =>
        {
            js::num(js::parse_float(text))
        }
        _ => text.into(),
    }
}

/// A value in a block mapping whose values are indented by `indent` spaces.
pub fn value(v: &Value, indent: usize) -> String {
    match v {
        Value::String(s) => plain(s, indent, false),
        v => js::to_string(v),
    }
}

/// A key of such a mapping.
pub fn key(name: &str, indent: usize) -> String {
    plain(name, indent, true)
}

fn plain(s: &str, indent: usize, key: bool) -> String {
    if regex!(r"[\x00-\x08\x0b-\x1f\x7f-\x{9f}]").is_match(s) {
        return double_quoted(s, indent, key);
    }
    let lines = s.contains('\n');
    if key && lines {
        return quoted(s, indent, key);
    }
    let special = regex!(r##"^[\n\t ,\[\]{}#&*!|>'"%@`]|^[?-]$|^[?-][ \t]|[\n:][ \t]|[ \t]\n|[\n\t ]#|[\n\t :]$"##);
    if lines {
        return block(s, indent);
    }
    let marker = key && indent == 2 && regex!(r"(?:^|[\r\x{2028}\x{2029}])(?:%|---|\.\.\.)").is_match(s);
    // Text that would be read back as null, a boolean or a number.
    let typed = regex!(
        r"^(?:~|[Nn]ull|NULL)?$|^(?:[Tt]rue|TRUE|[Ff]alse|FALSE)$|^0o[0-7]+$|^[-+]?[0-9]+$|^0x[0-9a-fA-F]+$|^(?:[-+]?\.(?:inf|Inf|INF)|\.nan|\.NaN|\.NAN)$|^[-+]?(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)[eE][-+]?[0-9]+$|^[-+]?(?:\.[0-9]+|[0-9]+\.[0-9]*)$"
    );
    if special.is_match(s) || marker || typed.is_match(s) {
        return quoted(s, indent, key);
    }
    s.into()
}

fn quoted(s: &str, indent: usize, key: bool) -> String {
    if s.contains('"') && !s.contains('\'') && !(key && s.contains('\n')) && !regex!(r"[ \t]\n|\n[ \t]").is_match(s) {
        let text = after_breaks(s, &format!("\n{}", " ".repeat(indent)), true);
        return format!("'{text}'");
    }
    double_quoted(s, indent, key)
}

fn double_quoted(s: &str, indent: usize, key: bool) -> String {
    let json: Vec<char> = js::quote(s).chars().collect();
    let short = key || json.iter().map(|c| c.len_utf16()).sum::<usize>() < 40;
    let at = |i: usize| json.get(i).copied().unwrap_or_default();
    let mut out = String::new();
    let mut i = 0;
    while i < json.len() {
        if json[i] == ' ' && at(i + 1) == '\\' && at(i + 2) == 'n' {
            out += "\\ ";
            i += 1;
        }
        if json[i] != '\\' {
            out.push(json[i]);
            i += 1;
            continue;
        }
        match at(i + 1) {
            'u' => {
                let code: String = json[i + 2..i + 6].iter().collect();
                out += &match code.as_str() {
                    "0000" => "\\0".into(),
                    "0007" => "\\a".into(),
                    "000b" => "\\v".into(),
                    "001b" => "\\e".into(),
                    code => format!("\\x{}", &code[2..]),
                };
                i += 6;
            }
            'n' if !short && at(i + 2) != '"' => {
                out += "\n\n";
                while at(i + 2) == '\\' && at(i + 3) == 'n' && at(i + 4) != '"' {
                    out.push('\n');
                    i += 2;
                }
                out += &" ".repeat(indent);
                if at(i + 2) == ' ' {
                    out.push('\\');
                }
                i += 2;
            }
            c => {
                out.extend(['\\', c]);
                i += 2;
            }
        }
    }
    out
}

/// Text of several lines, written with `|`.
fn block(s: &str, indent: usize) -> String {
    if regex!(r"\n[\t ]+$").is_match(s) {
        return quoted(s, indent, false);
    }
    let pad = " ".repeat(indent);
    let body = s.trim_end_matches(['\n', '\t', ' ']);
    let end = &s[body.len()..];
    let chomp = match end.find('\n') {
        None => "-",
        Some(i) if !body.is_empty() && i == end.len() - 1 => "",
        Some(_) => "+",
    };
    let end = after_breaks(end.strip_suffix('\n').unwrap_or(end), &pad, false);
    let lead = body.len() - body.trim_start_matches([' ', '\n']).len();
    let size = if body[..lead].contains(' ') { "2" } else { "" };
    format!("|{size}{chomp}\n{pad}{}{end}", after_breaks(body, &pad, true))
}

/// Puts `text` after every run of line breaks, at the end of `s` only if `last`.
fn after_breaks(s: &str, text: &str, last: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\n' && chars.peek().map_or(last, |next| *next != '\n') {
            out += text;
        }
    }
    out
}
