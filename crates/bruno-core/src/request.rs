//! The parts of a prepared request.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Map, Value};

/// Bytes inside a JSON value.
pub fn binary(bytes: &[u8]) -> Value {
    json!({"$binary": B64.encode(bytes)})
}

pub fn as_binary(v: &Value) -> Option<Vec<u8>> {
    let o = v.as_object().filter(|o| o.len() == 1)?;
    B64.decode(o.get("$binary")?.as_str()?).ok()
}

pub fn header_name<'a>(headers: &'a Map<String, Value>, name: &str) -> Option<&'a String> {
    headers.keys().find(|k| k.eq_ignore_ascii_case(name))
}

pub fn header<'a>(request: &'a Value, name: &str) -> Option<&'a Value> {
    let headers = request.get("headers")?.as_object()?;
    headers.get(header_name(headers, name)?)
}

pub fn content_type(request: &Value) -> String {
    header(request, "content-type").and_then(Value::as_str).unwrap_or_default().to_string()
}
