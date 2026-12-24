//! Reads and changes the JSON that stands for requests and settings. Paths look like `request.auth.mode`.

use bruno_lang::js;
use serde_json::{json, Value};

/// The text at a path, or nothing.
pub fn text<'a>(value: &'a Value, path: &str) -> &'a str {
    js::get_str(value, path).unwrap_or_default()
}

pub fn rows<'a>(value: &'a Value, path: &str) -> &'a [Value] {
    js::get(value, path).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

pub fn is_set(value: &Value, path: &str) -> bool {
    js::get(value, path).is_some_and(js::truthy)
}

/// What a value looks like in a field: nothing for `null`, and no quotes around text.
pub fn shown(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Object(_) | Value::Array(_) => js::json_stringify(value, 2),
        other => js::to_string(other),
    }
}

/// The place at a path. What is missing on the way becomes an object.
pub fn place<'a>(value: &'a mut Value, path: &str) -> &'a mut Value {
    path.split('.').fold(value, |at, key| {
        if !at.is_object() {
            *at = json!({});
        }
        &mut at[key]
    })
}

pub fn put(value: &mut Value, path: &str, new: impl Into<Value>) {
    *place(value, path) = new.into();
}

/// Removes what is at a path, if it is there.
pub fn remove(value: &mut Value, path: &str) {
    let (above, key) = path.rsplit_once('.').map_or((None, path), |(above, key)| (Some(above), key));
    let holder = match above {
        Some(above) if js::get(value, above).is_none() => return,
        Some(above) => place(value, above),
        None => value,
    };
    if let Some(fields) = holder.as_object_mut() {
        fields.shift_remove(key);
    }
}

/// Changes a text at a path. An empty one does not come into being.
pub fn put_text(value: &mut Value, path: &str, new: &str) {
    if text(value, path) != new || !new.is_empty() && js::get(value, path).is_none() {
        put(value, path, new);
    }
}

/// The rows at a path, to change them.
pub fn rows_mut<'a>(value: &'a mut Value, path: &str) -> &'a mut Vec<Value> {
    let place = place(value, path);
    if !place.is_array() {
        *place = json!([]);
    }
    place.as_array_mut().expect("it is an array now")
}

pub fn is_on(row: &Value) -> bool {
    row.get("enabled").is_none_or(js::truthy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_lead_into_objects() {
        let mut value = json!({"a": {"b": "x"}});
        put(&mut value, "a.c.d", 1);
        assert_eq!(value, json!({"a": {"b": "x", "c": {"d": 1}}}));
        remove(&mut value, "a.c.d");
        remove(&mut value, "a.x.y");
        remove(&mut value, "z");
        assert_eq!(value, json!({"a": {"b": "x", "c": {}}}));
        assert_eq!((text(&value, "a.b"), text(&value, "a.z")), ("x", ""));
        put_text(&mut value, "a.z", "");
        assert_eq!(value["a"].get("z"), None);
    }
}
