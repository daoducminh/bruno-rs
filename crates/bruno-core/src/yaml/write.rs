//! Writes documents and single values like the `yaml` package, so that saving a file changes only the
//! lines whose values changed.

use bruno_lang::js;
use serde_json::Value;

use super::compose::{self, meaning, Content, Meaning};
use super::tree::Kind;
use crate::inspect::length;
use crate::regex;

/// A whole document, with maps and lists on lines of their own.
pub fn document(v: &Value) -> String {
    format!("{}\n", nested(v, 0))
}

/// A value whose lines after the first start at `column`.
fn nested(v: &Value, column: usize) -> String {
    let lines: Vec<String> = match v {
        Value::Object(fields) if !fields.is_empty() => fields
            .iter()
            .map(|(name, v)| {
                let inner = column + 2;
                let is_block =
                    v.as_object().is_some_and(|v| !v.is_empty()) || v.as_array().is_some_and(|v| !v.is_empty());
                let gap = if is_block { format!("\n{}", " ".repeat(inner)) } else { " ".into() };
                format!("{}:{gap}{}", key(name, inner), nested(v, inner))
            })
            .collect(),
        Value::Array(rows) if !rows.is_empty() => rows.iter().map(|v| format!("- {}", nested(v, column + 2))).collect(),
        Value::Object(_) => return "{}".into(),
        Value::Array(_) => return "[]".into(),
        v => return value(v, column),
    };
    lines.join(&format!("\n{}", " ".repeat(column)))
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
    if has_control(s) {
        return double_quoted(s, indent, key);
    }
    let lines = s.contains('\n');
    if key && lines {
        return quoted(s, indent, key);
    }
    if lines {
        return block(s, indent);
    }
    let marker = key && indent == 2 && regex!(r"(?:^|[\r\x{2028}\x{2029}])(?:%|---|\.\.\.)").is_match(s);
    if marker || is_special(s) || meaning(s, None) != Meaning::Text {
        return quoted(s, indent, key);
    }
    s.into()
}

fn has_control(s: &str) -> bool {
    regex!(r"[\x00-\x08\x0b-\x1f\x7f-\x{9f}]").is_match(s)
}

/// Whether some of the text would be read as something else than text.
fn is_special(s: &str) -> bool {
    regex!(r##"^[\n\t ,\[\]{}#&*!|>'"%@`]|^[?-]$|^[?-][ \t]|[\n:][ \t]|[ \t]\n|[\n\t ]#|[\n\t :]$"##).is_match(s)
}

fn quoted(s: &str, indent: usize, key: bool) -> String {
    if s.contains('"') && !s.contains('\'') {
        return single_quoted(s, indent, key);
    }
    double_quoted(s, indent, key)
}

fn single_quoted(s: &str, indent: usize, key: bool) -> String {
    if (key && s.contains('\n')) || regex!(r"[ \t]\n|\n[ \t]").is_match(s) {
        return double_quoted(s, indent, key);
    }
    format!("'{}'", folded(&s.replace('\'', "''"), indent))
}

/// Text in which one more line break stands for all but the first.
fn folded(s: &str, indent: usize) -> String {
    after_breaks(s, &format!("\n{}", " ".repeat(indent)), true)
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

/// A map or list as text in brackets, which is what it becomes as a key.
pub fn flow(node: &compose::Value) -> String {
    flow_collection(node, 0)
}

fn flow_collection(node: &compose::Value, indent: usize) -> String {
    let (open, close, items): (_, _, Vec<String>) = match &node.content {
        Content::List(items) => ('[', ']', items.iter().map(|item| flow_node(item, indent + 4, false)).collect()),
        Content::Map(pairs) => {
            let only_keys = pairs.iter().all(|(_, value)| value.is_none());
            let pair = |(key, value): &(_, Option<_>)| flow_pair(key, value.as_ref(), indent + 2, only_keys);
            ('{', '}', pairs.iter().map(pair).collect())
        }
        _ => return flow_node(node, indent, false),
    };
    if items.is_empty() {
        return format!("{open}{close}");
    }
    let width = 1 + items.iter().map(|item| length(item) + 3).sum::<usize>();
    if width <= 80 && !items.iter().any(|item| item.contains('\n')) {
        return format!("{open} {} {close}", items.join(", "));
    }
    let pad = " ".repeat(indent);
    format!("{open}\n{pad}  {}\n{pad}{close}", items.join(&format!(",\n{pad}  ")))
}

fn flow_pair(key: &compose::Value, value: Option<&compose::Value>, indent: usize, only_keys: bool) -> String {
    let is_collection = |node: &compose::Value| matches!(node.content, Content::List(_) | Content::Map(_));
    let is_explicit = match key.content {
        Content::Scalar { style, .. } => style == Kind::BlockScalarHeader,
        _ => true,
    };
    let name = flow_node(key, indent + 2, !is_explicit && !only_keys);
    let Some(value) = value else {
        return match name.as_str() {
            "" => "?".into(),
            _ if is_explicit => format!("? {name}"),
            _ => name,
        };
    };
    let head = if is_explicit { format!("? {name}\n{}:", " ".repeat(indent)) } else { format!("{name}:") };
    let text = flow_node(value, indent + 2, false);
    if text.is_empty() {
        head
    } else if !is_explicit && is_collection(value) && text.contains('\n') {
        format!("{head}\n{}{text}", " ".repeat(indent + 2))
    } else {
        format!("{head} {text}")
    }
}

fn flow_node(node: &compose::Value, indent: usize, key: bool) -> String {
    let text = match &node.content {
        Content::Alias { name, .. } => return format!("*{name}"),
        Content::Scalar { meaning: Meaning::Null | Meaning::Bool(_), text, .. } => text.clone(),
        Content::Scalar { meaning: Meaning::Number(n), text, .. } => number(*n, text),
        Content::Scalar { meaning: Meaning::Text, text, style } => match style {
            Kind::DoubleQuoted => double_quoted(text, indent, key),
            _ if has_control(text) => double_quoted(text, indent, key),
            Kind::SingleQuoted => single_quoted(text, indent, key),
            Kind::Scalar
                if !(key && text.contains('\n'))
                    && !text.contains(['[', ']', '{', '}', ','])
                    && !is_special(text)
                    && meaning(text, None) == Meaning::Text =>
            {
                folded(text, indent)
            }
            _ => quoted(text, indent, key),
        },
        _ => flow_collection(node, indent),
    };
    match &node.anchor {
        Some(anchor) => format!("&{} {text}", anchor.name),
        None => text,
    }
}

/// A number in the form that it had.
fn number(n: f64, text: &str) -> String {
    if let Some(prefix @ ("0x" | "0o")) = text.get(..2) {
        let digits = text[2..].trim_start_matches('0').to_ascii_lowercase();
        return format!("{prefix}{}", if digits.is_empty() { "0" } else { &digits });
    }
    if !n.is_finite() {
        return if n.is_nan() {
            ".nan"
        } else if n < 0.0 {
            "-.inf"
        } else {
            ".inf"
        }
        .into();
    }
    if text.contains(['e', 'E']) {
        let text = format!("{n:e}");
        return if text.contains("e-") { text } else { text.replace('e', "e+") };
    }
    let mut out = if n == 0.0 && n.is_sign_negative() { "-0".into() } else { js::number_to_string(n) };
    let zeros = text.find('.').filter(|_| text.ends_with('0')).map(|dot| text.len() - dot - 1);
    if let Some(wanted) = zeros.filter(|_| !out.contains('e')) {
        if !out.contains('.') {
            out.push('.');
        }
        let known = out.len() - out.find('.').map_or(0, |dot| dot + 1);
        out += &"0".repeat(wanted.saturating_sub(known));
    }
    out
}
