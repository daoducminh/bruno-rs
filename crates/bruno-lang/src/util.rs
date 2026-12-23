//! Helpers shared by the parsers and serializers.

use crate::js::{self, json_stringify, split_lines};
use serde_json::{json, Map, Value};

pub const DATA_TYPES: [&str; 4] = ["string", "number", "boolean", "object"];

/// Turns the text form of a variable into the type its annotation names.
/// Text that does not fit the type is returned unchanged.
pub fn parse_value_by_data_type(value: Value, data_type: Option<&str>) -> Value {
    let Some(text) = value.as_str() else { return value };
    match data_type {
        Some("number") if !js::trim(text).is_empty() => {
            let n = js::to_number(text);
            if n.is_nan() { value } else { js::num(n) }
        }
        Some("boolean") => match text {
            "true" => json!(true),
            "false" => json!(false),
            _ => value,
        },
        Some("object") => match js::json_parse(js::trim(text)) {
            Some(v) if v.is_object() || v.is_array() => v,
            _ => value,
        },
        _ => value,
    }
}

pub fn indent(s: &str, levels: usize) -> String {
    if s.is_empty() {
        return String::new();
    }
    let pad = "  ".repeat(levels);
    split_lines(s).iter().map(|l| format!("{pad}{l}")).collect::<Vec<_>>().join("\n")
}

pub fn outdent(s: &str, spaces: usize) -> String {
    let pad = " ".repeat(spaces);
    split_lines(s).iter().map(|l| l.strip_prefix(pad.as_str()).unwrap_or(l)).collect::<Vec<_>>().join("\n")
}

fn leading_blanks(l: &str) -> usize {
    l.bytes().take_while(|b| matches!(b, b' ' | b'\t')).count()
}

pub fn annotation_text_block(content: &str) -> String {
    if !content.contains(['\n', '\r']) {
        return content.to_string();
    }
    let ending = if content.contains("\r\n") {
        "\r\n"
    } else if content.contains('\r') {
        "\r"
    } else {
        "\n"
    };
    let mut lines = split_lines(content);
    if lines.first() == Some(&"") {
        lines.remove(0);
    }
    if lines.last().is_some_and(|l| js::trim(l).is_empty()) {
        lines.pop();
    }
    let blank = |l: &str| js::trim(l).is_empty();
    let min = lines.iter().filter(|l| !blank(l)).map(|l| leading_blanks(l)).min().unwrap_or(0);
    lines.iter().map(|l| if blank(l) { "" } else { &l[min..] }).collect::<Vec<_>>().join(ending)
}

/// Removes the common indentation of an example block.
pub fn dedent(content: &str) -> String {
    let lines: Vec<&str> = content.split('\n').collect();
    let blank = |l: &str| js::trim(l).is_empty();
    let min = lines.iter().filter(|l| !blank(l)).map(|l| leading_blanks(l)).min().unwrap_or(0);
    let out: Vec<&str> = lines.iter().map(|l| if blank(l) { l } else { &l[min..] }).collect();
    js::trim(&out.join("\n")).to_string()
}

pub fn unescape_double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        let replaced = match (c, it.peek()) {
            ('\\', Some('r')) => '\r',
            ('\\', Some('n')) => '\n',
            ('\\', Some('t')) => '\t',
            ('\\', Some('"')) => '"',
            ('\\', Some('\\')) => '\\',
            _ => {
                out.push(c);
                continue;
            }
        };
        it.next();
        out.push(replaced);
    }
    out
}

pub fn escape_double_quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn value_string(value: Option<&Value>) -> String {
    let text = match value {
        None | Some(Value::Null) => return String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v @ (Value::Array(_) | Value::Object(_))) => json_stringify(v, 2),
        Some(v) => js::to_string(v),
    };
    if text.contains(['\n', '\r']) {
        format!("'''\n{}\n'''", indent(&text, 1))
    } else {
        text
    }
}

pub fn key_string(key: &str) -> String {
    if key.contains([':', '"', '{', '}', ' ']) {
        format!("\"{}\"", key.replace('"', "\\\""))
    } else {
        key.to_string()
    }
}

pub fn value_url(url: &str) -> String {
    if url.contains(['\n', '\r']) {
        format!("'''\n{}\n'''", indent(url, 2))
    } else {
        url.to_string()
    }
}

fn is_named(a: &Value, name: &str) -> bool {
    a.get("name").and_then(Value::as_str) == Some(name)
}

pub fn serialize_annotations(annotations: &[Value]) -> String {
    let mut out = String::new();
    for a in annotations {
        let name = a.get("name").map(js::to_string).unwrap_or_default();
        match a.get("value").map(js::to_string) {
            None => out += &format!("@{name}"),
            Some(v) if v.contains('\n') => {
                let v = if name == "description" {
                    v.replace("\\'", "\\\\'").replace("'''", "\\'\\'\\'")
                } else {
                    v
                };
                out += &format!("@{name}('''\n{}\n''')", indent(&v, 1));
            }
            Some(v) if v.contains('\'') => out += &format!("@{name}(\"{}\")", escape_double_quoted(&v)),
            Some(v) => out += &format!("@{name}('{v}')"),
        }
        out.push('\n');
    }
    out
}

/// The annotations to write for a key/value row, description first.
pub fn annotations_of(item: &Value) -> Vec<Value> {
    let all: Vec<Value> = item.get("annotations").and_then(Value::as_array).cloned().unwrap_or_default();
    let (described, other): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| is_named(a, "description"));
    let first = match item.get("description") {
        None | Some(Value::Null) => described.into_iter().next(),
        Some(Value::String(s)) if s.is_empty() => None,
        Some(d) => Some(json!({"name": "description", "value": d})),
    };
    first.into_iter().chain(other).collect()
}

pub fn variable_annotations(item: &Value) -> Vec<Value> {
    let mut item = item.clone();
    if let Some(Value::Array(a)) = item.get_mut("annotations") {
        a.retain(|a| !a.get("name").and_then(Value::as_str).is_some_and(|n| DATA_TYPES.contains(&n)));
    }
    let mut out = annotations_of(&item);
    if let Some(t) = item.get("dataType").and_then(Value::as_str).filter(|t| !t.is_empty() && *t != "string") {
        out.insert(0, json!({ "name": t }));
    }
    out
}

pub fn apply_data_type(annotations: &[Value], row: &mut Map<String, Value>) {
    let named = annotations.iter().rev().filter_map(|a| a.get("name")?.as_str()).find(|n| DATA_TYPES.contains(n));
    let Some(t) = named.filter(|t| *t != "string") else { return };
    row.insert("dataType".into(), json!(t));
    let value = row.get("value").cloned().unwrap_or_default();
    row.insert("value".into(), parse_value_by_data_type(value, Some(t)));
}

pub fn apply_description(annotations: &[Value], row: &mut Map<String, Value>) {
    let Some(a) = annotations.iter().find(|a| is_named(a, "description")) else { return };
    let text = a.get("value").and_then(Value::as_str).unwrap_or("");
    let text = if text.contains('\n') {
        text.replace("\\'\\'\\'", "'''").replace("\\\\'", "\\'")
    } else {
        text.to_string()
    };
    row.insert("description".into(), json!(text));
}

fn valid_environment_name(name: &str) -> bool {
    let reserved = {
        let up = name.to_ascii_uppercase();
        matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (up.len() == 4 && (up.starts_with("COM") || up.starts_with("LPT")) && up.as_bytes()[3].is_ascii_digit())
    };
    !name.is_empty()
        && name.encode_utf16().count() <= 255
        && !reserved
        && !name.contains(|c: char| "<>:\"/\\|?*".contains(c) || (c as u32) < 0x20)
        && !name.starts_with(|c| js::is_js_space(c) || c == '-')
        && !name.ends_with(|c| js::is_js_space(c) || c == '.')
}

/// The `extends` reference of an environment, or None when any name is invalid.
pub fn environment_extends(reference: &Value) -> Option<Value> {
    let name = |v: &Value| v.as_str().map(js::trim).filter(|n| valid_environment_name(n)).map(|n| json!(n));
    match reference {
        Value::Array(a) if !a.is_empty() => a.iter().map(name).collect::<Option<Vec<_>>>().map(Value::Array),
        v => name(v),
    }
}
