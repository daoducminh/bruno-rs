//! The `res('data.items[?].name', filter)` query language.

use bruno_lang::js;
use serde_json::Value;

use crate::interpolate::regex;

/// Answers a `[?]` step: the argument's index and the item it is asked about.
/// `None` stands for JavaScript's `undefined`.
pub type Filter<'a> = dyn FnMut(usize, &Value) -> Result<Option<Value>, String> + 'a;

enum Token {
    Index(usize),
    Name(String),
}

pub fn get(source: &Value, path: &str, args: usize, filter: &mut Filter) -> Result<Option<Value>, String> {
    let path: String = path.chars().filter(|c| !js::is_js_space(*c)).collect();
    let separator = regex!(r"\.{1,2}|\[\?\]|\[[0-9]+\]");
    let mut parts = Vec::new();
    let mut last = 0;
    for m in separator.find_iter(&path) {
        parts.extend([&path[last..m.start()], m.as_str()]);
        last = m.end();
    }
    parts.push(&path[last..]);
    let tokens = parts.into_iter().filter(|p| !p.is_empty()).map(|p| {
        let text = p.replace(['[', ']'], "");
        match js::parse_int(&text) {
            Some(n) => Token::Index(n as usize),
            None => Token::Name(text),
        }
    });

    let mut at = Some(source.clone());
    let mut previous = String::new();
    let mut used = 0;
    for token in tokens {
        let Some(value) = at.as_ref().filter(|v| !v.is_null()) else { break };
        match &token {
            Token::Name(t) if t == "." || t == ".." => {}
            Token::Name(t) if t == "?" => {
                if used == args {
                    return Err(format!("missing function for {previous}"));
                }
                at = filter_or_map(value, used, filter)?;
                used += 1;
            }
            Token::Index(i) => at = value.get(i).cloned().and_then(normalize),
            Token::Name(t) => at = field(value, t, previous == ".."),
        }
        previous = match token {
            Token::Index(i) => i.to_string(),
            Token::Name(t) => t,
        };
    }
    Ok(at)
}

/// Flattens nested arrays and drops nulls; an empty array becomes `undefined`.
fn normalize(value: Value) -> Option<Value> {
    let Value::Array(items) = value else { return Some(value) };
    let mut flat = Vec::new();
    for item in items {
        match normalize(item) {
            Some(Value::Array(a)) => flat.extend(a),
            Some(Value::Null) | None => {}
            Some(v) => flat.push(v),
        }
    }
    (!flat.is_empty()).then_some(Value::Array(flat))
}

fn field(source: &Value, name: &str, deep: bool) -> Option<Value> {
    let found = match source {
        Value::Array(a) => Value::Array(a.iter().filter_map(|v| field(v, name, deep)).collect()),
        Value::Object(o) if deep => {
            let own = o.get(name).cloned();
            let below = o
                .iter()
                .filter(|(k, v)| *k != name && (v.is_object() || v.is_array()))
                .filter_map(|(_, v)| field(v, name, deep));
            Value::Array(own.into_iter().chain(below).collect())
        }
        Value::Object(o) => o.get(name)?.clone(),
        _ => return None,
    };
    normalize(found)
}

fn filter_or_map(source: &Value, index: usize, filter: &mut Filter) -> Result<Option<Value>, String> {
    let list = source.as_array();
    let items = list.map_or(std::slice::from_ref(source), Vec::as_slice);
    let mut kept = Vec::new();
    for item in items.iter().filter(|i| !i.is_null()) {
        match filter(index, item)? {
            Some(Value::Bool(true)) => kept.push(item.clone()),
            Some(Value::Null | Value::Bool(false)) | None => {}
            Some(mapped) => kept.push(mapped),
        }
    }
    Ok(match list {
        Some(_) => normalize(Value::Array(kept)),
        None => kept.into_iter().next().and_then(normalize),
    })
}

/// A filter given as an object: every one of its fields must be equal.
pub fn matches_object(pattern: &Value, item: &Value) -> bool {
    pattern.as_object().is_some_and(|p| {
        p.iter().all(|(k, v)| {
            !v.is_object() && !v.is_array() && item.get(k).is_some_and(|i| same(i, v))
        })
    })
}

fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}
