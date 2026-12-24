//! `{{variable}}` interpolation.

use crate::mock;
use bruno_lang::js;
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

pub type Vars = Map<String, Value>;

/// A pattern that is built once.
#[doc(hidden)]
#[macro_export]
macro_rules! regex {
    ($re:literal) => {{
        static RE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($re).expect("valid pattern"));
        &*RE
    }};
}

static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([^}]+)\}\}").expect("valid pattern"));

/// Numbers that JSON has no form for, such as `NaN` and big integers, are text behind a NUL in variables:
/// `"\0NaN"`, `"\010n"`. Gives the text without the NUL.
pub fn odd_number(v: &Value) -> Option<&str> {
    v.as_str()?.strip_prefix('\0').filter(|t| regex!(r"^(?:NaN|-?Infinity|-?[0-9]+n)$").is_match(t))
}

pub fn interpolate(text: &str, vars: &Vars, escape_json: bool) -> String {
    if !text.contains("{{") {
        return text.to_string();
    }
    let text = with_mocks(text, escape_json).into_owned();
    let vars = mock_object(vars, escape_json);
    let mut state = State::default();
    replace(&text, &vars, &mut state)
}

/// Interpolates every string inside a value, keys excluded.
pub fn interpolate_value(value: &Value, vars: &Vars) -> Value {
    match value {
        Value::String(s) => interpolate(s, vars, false).into(),
        Value::Array(a) => a.iter().map(|v| interpolate_value(v, vars)).collect(),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), interpolate_value(v, vars))).collect()),
        other => other.clone(),
    }
}

fn with_mocks(text: &str, escape_json: bool) -> Cow<'_, str> {
    if !text.contains("{{$") {
        return Cow::Borrowed(text);
    }
    regex!(r"\{\{\$((?-u:\w)+)\}\}").replace_all(text, |c: &Captures| match mock::generate(&c[1]) {
        Some(v) if escape_json => escape(&v),
        Some(v) => v,
        None => c[0].to_string(),
    })
}

fn mock_object(vars: &Vars, escape_json: bool) -> Vars {
    vars.iter()
        .map(|(k, v)| {
            let v = match v {
                Value::String(s) => with_mocks(s, escape_json).into_owned().into(),
                Value::Object(o) => mock_object(o, escape_json).into(),
                other => other.clone(),
            };
            (k.clone(), v)
        })
        .collect()
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

#[derive(Default)]
struct State {
    visited: HashSet<String>,
    results: HashMap<String, String>,
}

fn replace(text: &str, vars: &Vars, state: &mut State) -> String {
    let mut text = text.to_string();
    loop {
        let mut found = false;
        // The original tests each value with the same global regex it replaces
        // with, so a test resumes where the previous successful one ended.
        let mut resume = 0;
        let next = PLACEHOLDER.replace_all(&text, |c: &Captures| {
            let (whole, name) = (&c[0], &c[1]);
            let value = lookup(vars, name).map(|v| match &v {
                Value::Object(_) | Value::Array(_) => js::json_stringify(&v, 0),
                other => match odd_number(other) {
                    Some(number) => number.trim_end_matches('n').into(),
                    None => js::to_string(other),
                },
            });
            if let Some(done) = state.results.get(whole) {
                return done.clone();
            }
            let nested = value.as_deref().is_some_and(|v| test_from(v, &mut resume));
            if value.is_none() {
                resume = 0;
            }
            let result = if nested && !state.visited.contains(whole) {
                state.visited.insert(whole.to_string());
                replace(value.as_deref().unwrap_or_default(), vars, state)
            } else {
                state.visited.insert(whole.to_string());
                value.unwrap_or_else(|| whole.to_string())
            };
            state.results.insert(whole.to_string(), result.clone());
            found = true;
            result
        });
        let next = next.into_owned();
        text = next;
        if !found {
            return text;
        }
    }
}

/// `regex.test(value)` for a global regex: starts at `from` (UTF-16 units) and
/// moves it past the match, or back to 0.
fn test_from(value: &str, from: &mut usize) -> bool {
    let start = value
        .char_indices()
        .scan(0, |units, (i, c)| {
            let at = *units;
            *units += c.len_utf16();
            Some((at, i))
        })
        .find(|(at, _)| at >= from)
        .map_or(value.len(), |(_, i)| i);
    let past_end = *from > value.encode_utf16().count();
    match PLACEHOLDER.find_at(value, start).filter(|_| !past_end) {
        Some(m) => {
            *from = value[..m.end()].encode_utf16().count();
            true
        }
        None => {
            *from = 0;
            false
        }
    }
}

/// Lodash `get` on the variables: the whole name first, then as a path.
pub fn lookup(vars: &Vars, name: &str) -> Option<Value> {
    if let Some(v) = vars.get(name) {
        return Some(v.clone());
    }
    if !name.contains(['.', '[']) {
        return None;
    }
    let mut keys = path(name).into_iter();
    let mut at = vars.get(&keys.next()?)?.clone();
    for key in keys {
        at = child(&at, &key)?;
    }
    Some(at)
}

fn child(v: &Value, key: &str) -> Option<Value> {
    let index = || key.parse::<usize>().ok().filter(|i| i.to_string() == key);
    match v {
        Value::Object(o) => o.get(key).cloned(),
        Value::Array(a) if key == "length" => Some(a.len().into()),
        Value::Array(a) => a.get(index()?).cloned(),
        Value::String(s) if key == "length" => Some(s.encode_utf16().count().into()),
        Value::String(s) => {
            let unit = s.encode_utf16().nth(index()?)?;
            Some(String::from_utf16_lossy(&[unit]).into())
        }
        _ => None,
    }
}

fn path(name: &str) -> Vec<String> {
    static PART: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
        fancy_regex::Regex::new(
            r#"[^.\[\]]+|\[(?:(-?\d+(?:\.\d+)?)|(["'])((?:(?!\2)[^\\]|\\.)*?)\2)\]|(?=(?:\.|\[\])(?:\.|\[\]|$))"#,
        )
        .expect("valid pattern")
    });
    let mut keys = Vec::new();
    if name.starts_with('.') {
        keys.push(String::new());
    }
    // Not `captures_iter`: it leaves out an empty match right after another one, JavaScript does not.
    let mut at = 0;
    while let Ok(Some(c)) = PART.captures_from_pos(name, at) {
        let Some(whole) = c.get(0) else { break };
        keys.push(match (c.get(1), c.get(2), c.get(3)) {
            (Some(n), ..) => n.as_str().to_string(),
            (_, Some(_), Some(s)) => regex!(r"\\(\\)?").replace_all(s.as_str(), "$1").into_owned(),
            _ => whole.as_str().to_string(),
        });
        // An empty match is in front of a `.` or `[`, one byte.
        at = if whole.as_str().is_empty() { whole.end() + 1 } else { whole.end() };
    }
    keys
}

/// The names asked for by `{{?name}}` placeholders anywhere in a value.
pub fn prompt_variables(value: &Value, found: &mut Vec<String>) {
    names(value, regex!(r"\{\{\?([^{}\s](?:[^{}]*[^{}\s])?)\}\}"), found);
}

/// The names of all placeholders anywhere in a value. In one that is filled in, these are the unknown ones.
pub fn placeholders(value: &Value, found: &mut Vec<String>) {
    names(value, &PLACEHOLDER, found);
}

fn names(value: &Value, pattern: &Regex, found: &mut Vec<String>) {
    match value {
        Value::String(s) => {
            for c in pattern.captures_iter(s) {
                if !found.iter().any(|f| f == &c[1]) {
                    found.push(c[1].to_string());
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| names(v, pattern, found)),
        Value::Object(o) => o.values().for_each(|v| names(v, pattern, found)),
        _ => {}
    }
}
