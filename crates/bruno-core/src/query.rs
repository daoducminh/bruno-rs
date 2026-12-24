//! The `res('data.items[?].name', filter)` query language.

use bruno_lang::js;
use serde_json::{json, Value};

use crate::regex;

/// What stands behind a `[?]` step.
pub enum Arg {
    Function,
    /// Anything else; `None` is `undefined`.
    Value(Option<Value>),
}

/// Calls the function behind a `[?]` step with one item. `None` stands for `undefined`,
/// and whatever the function throws is the error.
pub type Call<'a> = dyn FnMut(usize, &Value) -> Result<Option<Value>, Value> + 'a;

enum Token {
    Index(f64),
    Name(String),
}

/// An error as JavaScript shows it.
fn error(name: &str, message: impl Into<String>) -> Value {
    json!({"name": name, "message": message.into()})
}

fn type_error(message: impl Into<String>) -> Value {
    error("TypeError", message)
}

/// `parseInt(text)`, which also knows hexadecimal numbers.
pub fn parse_int(text: &str) -> Option<f64> {
    let text = js::trim(text);
    let digits = text.trim_start_matches(['+', '-']);
    let Some(hex) = digits.strip_prefix("0x").or(digits.strip_prefix("0X")).filter(|_| text.len() - digits.len() < 2)
    else {
        return js::parse_int(text);
    };
    let end = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
    let value = hex[..end].bytes().fold(0.0, |n, b| n * 16.0 + f64::from((b as char).to_digit(16).unwrap_or(0)));
    (end > 0).then_some(if text.starts_with('-') { -value } else { value })
}

pub fn get(source: Option<Value>, path: Option<&Value>, args: &[Arg], call: &mut Call) -> Result<Option<Value>, Value> {
    let path = match path {
        Some(Value::String(s)) => s,
        None => return Err(type_error("Cannot read properties of undefined (reading 'replace')")),
        Some(Value::Null) => return Err(type_error("Cannot read properties of null (reading 'replace')")),
        Some(_) => return Err(type_error("o.replace is not a function")),
    };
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
        parse_int(&text).map_or(Token::Name(text), Token::Index)
    });

    let mut at = source;
    let mut previous = String::new();
    let mut args = args.iter().enumerate();
    for token in tokens {
        let Some(value) = at.as_ref().filter(|v| !v.is_null()) else { break };
        match &token {
            Token::Name(t) if t == "." || t == ".." => {}
            Token::Name(t) if t == "?" => match args.next() {
                None | Some((_, Arg::Value(None | Some(Value::Null)))) => {
                    return Err(error("Error", format!("missing function for {previous}")));
                }
                Some((i, arg)) => at = filter_or_map(value, i, arg, call)?,
            },
            Token::Index(i) => at = member(value, &js::number_to_string(*i)).and_then(normalize),
            Token::Name(t) => at = field(value, t, previous == "..")?,
        }
        previous = match token {
            Token::Index(i) => js::number_to_string(i),
            Token::Name(t) => t,
        };
    }
    Ok(at)
}

/// `value[key]` for plain data.
fn member(value: &Value, key: &str) -> Option<Value> {
    let index = || js::array_index_key(key).map(|i| i as usize);
    match value {
        Value::Object(o) => o.get(key).cloned(),
        Value::Array(a) if key == "length" => Some(a.len().into()),
        Value::Array(a) => a.get(index()?).cloned(),
        Value::String(s) if key == "length" => Some(s.encode_utf16().count().into()),
        Value::String(s) => s.encode_utf16().nth(index()?).map(|unit| String::from_utf16_lossy(&[unit]).into()),
        _ => None,
    }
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

fn field(source: &Value, name: &str, deep: bool) -> Result<Option<Value>, Value> {
    let all = |items: &mut dyn Iterator<Item = &Value>| -> Result<Vec<Value>, Value> {
        let mut found = Vec::new();
        for item in items {
            found.extend(field(item, name, deep)?);
        }
        Ok(found)
    };
    Ok(match source {
        Value::Null => return Err(type_error(format!("Cannot read properties of null (reading '{name}')"))),
        Value::Array(a) => normalize(Value::Array(all(&mut a.iter())?)),
        Value::Object(o) if deep => {
            let below = all(&mut o
                .iter()
                .filter(|(k, v)| *k != name && !v.is_string() && !v.is_number() && !v.is_boolean())
                .map(|(_, v)| v))?;
            normalize(Value::Array(o.get(name).cloned().into_iter().chain(below).collect()))
        }
        Value::Object(o) => o.get(name).cloned().and_then(normalize),
        _ => None,
    })
}

fn filter_or_map(source: &Value, index: usize, arg: &Arg, call: &mut Call) -> Result<Option<Value>, Value> {
    let list = source.as_array();
    let items = list.map_or(std::slice::from_ref(source), Vec::as_slice);
    let mut kept = Vec::new();
    for item in items.iter().filter(|i| !i.is_null()) {
        let answer = match arg {
            Arg::Function => call(index, item)?,
            Arg::Value(Some(pattern @ (Value::Object(_) | Value::Array(_)))) => Some(matches(pattern, item).into()),
            Arg::Value(_) => return Err(type_error("n is not a function")),
        };
        match answer {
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
fn matches(pattern: &Value, item: &Value) -> bool {
    let equal = |key: &str, wanted: &Value| member(item, key).is_some_and(|v| same(&v, wanted));
    match pattern {
        Value::Object(p) => p.iter().all(|(k, v)| equal(k, v)),
        Value::Array(p) => p.iter().enumerate().all(|(i, v)| equal(&i.to_string(), v)),
        _ => false,
    }
}

/// `===` for values that come from different places.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Object(_) | Value::Array(_), _) => false,
        _ => a == b,
    }
}
