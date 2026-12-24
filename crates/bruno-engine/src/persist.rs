//! Writes variables that scripts changed back to their files.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bruno_lang::js;
use serde_json::{json, Map, Value};

use crate::collection::Collection;
use crate::filestore::{self, Format};
use crate::interpolate::{odd_number, Vars};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EnvFormat {
    Json,
    Store(Format),
}

/// The environment file that a run writes changed variables to.
#[derive(Clone, Debug)]
pub struct EnvFile {
    pub path: PathBuf,
    pub format: EnvFormat,
    /// Variables that come from other files and must not be copied here.
    pub foreign: Vec<Value>,
    /// Values from the command line, which must not reach the disk.
    pub overrides: HashMap<String, String>,
}

fn name(v: &Value) -> &str {
    js::get_str(v, "name").unwrap_or_default()
}

fn disabled(v: &Value) -> bool {
    v.get("enabled") == Some(&Value::Bool(false))
}

fn is_secret(v: &Value) -> bool {
    v.get("secret").is_some_and(js::truthy)
}

/// Fills in the value and its type.
fn set_value(entry: &mut Value, value: &Value) {
    entry["value"] = odd_number(value).map_or(value.clone(), |n| n.trim_end_matches('n').into());
    let kind = match value {
        Value::Number(_) => "number",
        Value::Bool(_) => "boolean",
        Value::Object(_) | Value::Array(_) => "object",
        Value::Null | Value::String(_) => {
            if let Some(o) = entry.as_object_mut() {
                o.shift_remove("dataType");
            }
            return;
        }
    };
    entry["dataType"] = kind.into();
}

fn hide(entry: &mut Value) {
    entry["secret"] = true.into();
    entry["value"] = "".into();
}

pub fn merge_environment(rows: &[Value], vars: &Vars, file: &EnvFile) -> Vec<Value> {
    let mut wanted: Map<String, Value> = vars.clone();
    wanted.shift_remove("__name__");
    let all: HashSet<String> = wanted.keys().cloned().collect();
    wanted.retain(|k, v| {
        !file.foreign.iter().any(|f| name(f) == k && f.get("value") == Some(v))
            && file.overrides.get(k).is_none_or(|o| v.as_str() != Some(o))
    });
    let foreign_secret = |n: &str| file.foreign.iter().any(|f| is_secret(f) && name(f) == n);
    let mut out: Vec<Value> = rows
        .iter()
        .filter(|r| disabled(r) || all.contains(name(r)) || file.overrides.contains_key(name(r)))
        .map(|r| {
            let mut r = r.clone();
            let Some(value) = wanted.get(name(&r)).filter(|_| !disabled(&r)) else { return r };
            if is_secret(&r) || foreign_secret(name(&r)) {
                hide(&mut r);
            } else {
                set_value(&mut r, value);
            }
            r
        })
        .collect();
    let taken: HashSet<String> =
        out.iter().filter(|r| !disabled(r) || is_secret(r)).map(|r| name(r).to_string()).collect();
    for (key, value) in wanted.into_iter().filter(|(k, _)| !taken.contains(k)) {
        let mut entry = json!({"name": key, "value": "", "type": "text", "enabled": true, "secret": false});
        if foreign_secret(&key) {
            hide(&mut entry)
        } else {
            set_value(&mut entry, &value)
        }
        out.push(entry);
    }
    out
}

pub fn merge_collection(rows: &[Value], vars: &Vars) -> Vec<Value> {
    let mut out: Vec<Value> = rows
        .iter()
        .filter(|r| disabled(r) || vars.contains_key(name(r)))
        .map(|r| {
            let mut r = r.clone();
            if let Some(value) = vars.get(name(&r)).filter(|_| !disabled(&r)) {
                set_value(&mut r, value);
            }
            r
        })
        .collect();
    let taken: HashSet<String> = out.iter().filter(|r| !disabled(r)).map(|r| name(r).to_string()).collect();
    for (key, value) in vars.iter().filter(|(k, _)| !taken.contains(*k)) {
        let mut entry = json!({"name": key, "value": "", "type": "request", "enabled": true});
        set_value(&mut entry, value);
        out.push(entry);
    }
    out
}

/// Reads and checks a JSON environment.
pub fn parse_json_environment(text: &str) -> Result<Value, String> {
    let parsed: Value = bruno_lang::json::parse(text)?;
    if !parsed.get("variables").is_some_and(Value::is_array) {
        return Err(r#"Invalid environment JSON: expected a single environment object with a "variables" array"#.into());
    }
    Ok(parsed)
}

fn write_if_changed(path: &Path, content: &str, existing: &str) -> Result<(), String> {
    if content == existing {
        return Ok(());
    }
    std::fs::write(path, content).map_err(|e| crate::files::node_io_error(&e, "open", path))
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| crate::files::node_io_error(&e, "open", path))
}

pub fn save_environment(file: &EnvFile, vars: &Vars) -> Result<(), String> {
    if !file.path.exists() {
        return Ok(());
    }
    let existing = read(&file.path)?;
    let rows = |v: &Value| v.get("variables").and_then(Value::as_array).cloned().unwrap_or_default();
    let content = match file.format {
        EnvFormat::Json => {
            let mut parsed = parse_json_environment(&existing)?;
            let old: Vec<Value> = rows(&parsed).into_iter().filter(js::truthy).collect();
            parsed["variables"] = merge_environment(&old, vars, file).into();
            js::json_stringify(&parsed, 2) + "\n"
        }
        EnvFormat::Store(format) => {
            let text = if format == Format::Bru { existing.replace("\r\n", "\n") } else { existing.clone() };
            let mut parsed = filestore::parse_environment(&text, format)?;
            parsed["variables"] = merge_environment(&rows(&parsed), vars, file).into();
            match format {
                Format::Bru => bruno_lang::env_json_to_bru(&parsed),
                Format::Yml => crate::yml::write_environment(&parsed),
            }
        }
    };
    write_if_changed(&file.path, &content, &existing)
}

/// Updates the collection's own variables in memory and on disk.
pub fn save_collection(collection: &mut Collection, vars: &Vars) -> Result<(), String> {
    let path = collection.path.join(collection.format.collection_file());
    let root = &mut collection.root;
    let rows = js::get(root, "request.vars.req").and_then(Value::as_array).cloned().unwrap_or_default();
    for key in [&["request"][..], &["request", "vars"]] {
        let slot = key.iter().fold(&mut *root, |v, k| &mut v[*k]);
        if !slot.is_object() {
            *slot = json!({});
        }
    }
    root["request"]["vars"]["req"] = merge_collection(&rows, vars).into();
    if collection.format == Format::Yml {
        return Err(
            "bruno-rs cannot write collection variables to opencollection.yml yet; they apply to this run only".into(),
        );
    }
    let content = filestore::stringify_bru_collection(root);
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    write_if_changed(&path, &content, &existing)
}
