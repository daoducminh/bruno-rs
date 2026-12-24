//! Loads environment files, including the ones they extend.

use std::path::Path;

use bruno_lang::js;
use serde_json::{json, Value};

use crate::collection::{inherit_environment, variables_map};
use crate::filestore::{self, Format};
use crate::interpolate::Vars;
use crate::persist::{parse_json_environment, EnvFormat};

pub struct Loaded {
    pub variables: Vars,
    pub inherited: Vec<Value>,
    pub own: Vec<Value>,
}

pub fn format_of(path: &Path) -> EnvFormat {
    match extension(path).as_str() {
        "json" => EnvFormat::Json,
        "yml" => EnvFormat::Store(Format::Yml),
        _ => EnvFormat::Store(Format::Bru),
    }
}

fn extension(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn parse(path: &Path) -> Result<Value, String> {
    let text = std::fs::read(path).map_err(|e| crate::script::node_io_error(&e, "open", path))?;
    let text = String::from_utf8_lossy(&text);
    match format_of(path) {
        EnvFormat::Json => {
            let parsed = parse_json_environment(&text)?;
            let rows = parsed["variables"].as_array().into_iter().flatten().filter(|v| js::truthy(v)).map(|v| {
                json!({
                    "name": v.get("name"), "value": v.get("value"), "type": filestore::or(v, "type", "text".into()),
                    "enabled": v.get("enabled") != Some(&Value::Bool(false)), "secret": filestore::or(v, "secret", false.into()),
                })
            });
            Ok(json!({"name": parsed.get("name"), "variables": rows.collect::<Vec<_>>()}))
        }
        EnvFormat::Store(Format::Bru) => filestore::parse_environment(&text.replace("\r\n", "\n"), Format::Bru),
        EnvFormat::Store(format) => filestore::parse_environment(&text, format),
    }
}

/// `name` is what the environment is called; `None` uses the file's own name.
pub fn load(path: &Path, name: Option<&str>, inherit: bool, warn: &mut dyn FnMut(String)) -> Result<Loaded, String> {
    let environment = parse(path)?;
    let rows = |e: &Value| -> Vec<Value> {
        let all = e.get("variables").and_then(Value::as_array).into_iter().flatten();
        all.filter(|v| v.get("enabled").is_some_and(js::truthy)).cloned().collect()
    };
    let own = rows(&environment);
    let mut inherited = Vec::new();
    if inherit && environment.get("extends").is_some_and(js::truthy) {
        let folder = path.parent().unwrap_or(Path::new("."));
        let mut files: Vec<_> =
            std::fs::read_dir(folder).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        files.sort();
        let mut broken = None;
        let siblings: Vec<_> = files
            .iter()
            .filter(|f| extension(f) == extension(path))
            .filter_map(|f| match parse(f) {
                Err(e) if matches!(format_of(f), EnvFormat::Store(Format::Bru)) => {
                    broken.get_or_insert(e);
                    Some((stem(f), Value::Null))
                }
                parsed => Some((stem(f), parsed.ok()?)),
            })
            .collect();
        let found = inherit_environment(&environment, &stem(path), &siblings);
        if let Some(missing) = found.missing {
            warn(format!("Referenced parent environment not found: {missing}"));
        }
        if let Some(cycle) = found.cycle {
            warn(format!("Circular environment inheritance: {}", cycle.join(" → ")));
        }
        if let Some(e) = broken {
            // Even a file that is not in the chain ends the original's run.
            return Err(e);
        }
        inherited = found.variables;
    }
    let mut variables = variables_map(inherited.iter().chain(&own));
    let called = match format_of(path) {
        EnvFormat::Json => js::get_str(&environment, "name").map(js::trim).filter(|n| !n.is_empty()),
        _ => name,
    };
    variables.insert("__name__".into(), called.map_or_else(|| stem(path), str::to_string).into());
    Ok(Loaded { variables, inherited, own })
}
