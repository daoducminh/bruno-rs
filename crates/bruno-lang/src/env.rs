//! Environment files: `.bru` environments and `.env`.

use crate::js::{self, merge, trim};
use crate::ohm::{Grammar, Node};
use crate::parse::{Dialect, Reader};
use crate::util::*;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

static GRAMMAR: LazyLock<Grammar> = LazyLock::new(|| Grammar::new(include_str!("../grammars/environment.ohm")));

impl Reader<'_> {
    fn env_rows(&self, block: &Node) -> Vec<Map<String, Value>> {
        let m = &self.m;
        let Some(list) = m.find(block, "dictionary").and_then(|d| m.find(d, "pairlist")) else { return Vec::new() };
        let mut out = Vec::new();
        for p in m.all(list, "pair") {
            let key = m.find(p, "key").map(|k| m.text(k)).unwrap_or_default();
            let value = match m.find(p, "value").and_then(|v| m.only(v)) {
                Some(v) if m.name(v) == "multilinetextblock" => {
                    let content = m.find(v, "multilinetextblockcontent").map(|c| m.text(c)).unwrap_or_default();
                    js::split_lines(&content).iter().map(|l| js::skip_chars(l, 4)).collect::<Vec<_>>().join("\n")
                }
                Some(v) => m.text(v),
                None => String::new(),
            };
            let row = self.env_row(trim(&key), trim(&value), &self.annotations(p));
            out.extend(split_stacked_descriptions(row));
        }
        out
    }

    fn env_row(&self, key: &str, value: &str, annotations: &[Value]) -> Map<String, Value> {
        let (name, enabled) = match key.strip_prefix('~') {
            Some(rest) => (rest, false),
            None => (key, true),
        };
        let mut row = Map::new();
        row.insert("name".into(), json!(name));
        row.insert("value".into(), json!(value));
        row.insert("enabled".into(), json!(enabled));
        if !annotations.is_empty() {
            row.insert("annotations".into(), json!(annotations));
            apply_description(annotations, &mut row);
        }
        apply_data_type(annotations, &mut row);
        row
    }

    fn env_block(&self, n: &Node) -> Value {
        let m = &self.m;
        let secret = |rows: Vec<Map<String, Value>>, secret: bool| -> Value {
            let rows = rows.into_iter().map(|mut r| {
                r.insert("secret".into(), json!(secret));
                Value::Object(r)
            });
            json!({ "variables": rows.collect::<Vec<_>>() })
        };
        match m.name(n) {
            "vars" => secret(self.env_rows(n), false),
            "secretvars" => {
                let list = m.find(n, "array").and_then(|a| m.find(a, "valuelist"));
                let rows = list.map(|l| m.all(l, "arrayvalue")).unwrap_or_default().into_iter().filter_map(|v| {
                    let name = m.nth_text(v, 2);
                    let name = trim(&name);
                    (!name.is_empty()).then(|| self.env_row(name, "", &self.annotations(v)))
                });
                secret(rows.collect(), true)
            }
            "externalsecrets" => {
                let kind = m.find(n, "externalsecretsname").map(|t| m.text(t)).unwrap_or_default();
                let rows: Vec<Value> = self
                    .env_rows(n)
                    .into_iter()
                    .map(|r| json!({"name": r["name"], "value": r["value"]}))
                    .collect();
                json!({"externalSecrets": {"type": kind, "variables": rows}})
            }
            "extends" => {
                let reference = match m.find(n, "extendsname") {
                    Some(name) => json!(trim(&m.nth_text(name, 1))),
                    None => self.extends_list(n),
                };
                environment_extends(&reference).map_or(json!({}), |e| json!({ "extends": e }))
            }
            "color" => json!({ "color": trim(&m.nth_text(n, 1)) }),
            _ => json!({}),
        }
    }

    fn extends_list(&self, n: &Node) -> Value {
        let m = &self.m;
        let list = m.find(n, "extendslist").and_then(|l| m.find(l, "extendsvaluelist"));
        list.map(|l| m.all(l, "extendsvalue"))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| m.only(v))
            .map(|v| {
                if m.name(v) == "quotedextendsvalue" {
                    unescape_double_quoted(&m.nth_text(v, 1))
                } else {
                    trim(&m.text(v)).to_string()
                }
            })
            .filter(|name| !name.is_empty())
            .map(Value::from)
            .collect()
    }
}

/// With several `@description`s on one variable, all but the last become rows
/// of their own.
fn split_stacked_descriptions(row: Map<String, Value>) -> Vec<Map<String, Value>> {
    let all = row.get("annotations").and_then(Value::as_array).cloned().unwrap_or_default();
    let (mut described, mut other): (Vec<Value>, Vec<Value>) =
        all.into_iter().partition(|a| a["name"] == "description");
    if described.len() <= 1 {
        return vec![row];
    }
    let text = |a: &Value| a.get("value").cloned().unwrap_or(json!(""));
    let last = described.pop().unwrap_or_default();
    let mut out: Vec<Map<String, Value>> = described
        .iter()
        .map(|a| {
            let orphan =
                json!({"name": "", "value": "", "enabled": row["enabled"], "annotations": [a], "description": text(a)});
            orphan.as_object().cloned().unwrap_or_default()
        })
        .collect();
    let mut main = row;
    main.insert("description".into(), text(&last));
    other.push(last);
    main.insert("annotations".into(), Value::Array(other));
    out.push(main);
    out
}

/// Parses an environment file.
pub fn bru_to_env_json(input: &str) -> Result<Value, String> {
    let r = Reader { m: GRAMMAR.parse(input)?, dialect: Dialect::Request };
    let blocks: Vec<&Node> = r.m.rules(&r.m.root);
    if blocks.is_empty() {
        return Ok(json!({ "variables": [] }));
    }
    let mut out = json!({});
    for b in blocks {
        merge(&mut out, r.env_block(b), true);
    }
    Ok(out)
}

fn extends_item(name: &str) -> String {
    if name.contains(['[', ']', ',', '"']) || trim(name) != name {
        format!("\"{}\"", escape_double_quoted(name))
    } else {
        name.to_string()
    }
}

/// Writes an environment file.
pub fn env_json_to_bru(env: &Value) -> String {
    let empty = Vec::new();
    let variables = env.get("variables").and_then(Value::as_array).unwrap_or(&empty);
    let flag = |v: &Value, k: &str| v.get(k).is_some_and(js::truthy);
    let head = |v: &Value| {
        let name = v.get("name").map_or("undefined".into(), js::to_string);
        let off = if flag(v, "enabled") { "" } else { "~" };
        format!("{}{off}{name}", serialize_annotations(&variable_annotations(v)))
    };
    let mut out = String::new();
    match env.get("extends").and_then(environment_extends) {
        Some(Value::String(s)) => out += &format!("extends: {s}\n"),
        Some(Value::Array(a)) => {
            let items: Vec<_> = a.iter().filter_map(Value::as_str).map(|n| indent(&extends_item(n), 1)).collect();
            out += &format!("extends [\n{}\n]\n", items.join(",\n"));
        }
        _ => {}
    }
    if variables.is_empty() {
        out += "vars {\n}\n";
    }
    let vars: Vec<_> = variables
        .iter()
        .filter(|v| !flag(v, "secret"))
        .map(|v| indent(&format!("{}: {}", head(v), value_string(v.get("value"))), 1))
        .collect();
    if !vars.is_empty() {
        out += &format!("vars {{\n{}\n}}\n", vars.join("\n"));
    }
    let secrets: Vec<_> = variables.iter().filter(|v| flag(v, "secret")).map(|v| indent(&head(v), 1)).collect();
    if !secrets.is_empty() {
        out += &format!("vars:secret [\n{}\n]\n", secrets.join(",\n"));
    }
    if let Some(ext) = env.get("externalSecrets").filter(|e| flag(e, "type")) {
        let rows = ext.get("variables").and_then(Value::as_array).unwrap_or(&empty);
        let rows: Vec<_> = rows
            .iter()
            .map(|v| {
                let name = v.get("name").map(js::to_string).unwrap_or_default();
                indent(&format!("{name}: {}", value_string(v.get("value"))), 1)
            })
            .collect();
        out += &format!("vars:externalsecrets:{} {{\n{}\n}}\n", js::to_string(&ext["type"]), rows.join("\n"));
    }
    if let Some(color) = env.get("color").filter(|c| js::truthy(c)) {
        out += &format!("color: {}\n", js::to_string(color));
    }
    out
}

static DOTENV_LINE: LazyLock<Regex> = LazyLock::new(|| {
    let space = r"[\s\u{feff}]";
    let pattern = format!(
        r#"(?m)^{space}*(?:export{space}+)?([A-Za-z0-9_.-]+)(?:{space}*={space}*?|:{space}+?)({space}*'(?:\\'|[^'])*'|{space}*"(?:\\"|[^"])*"|{space}*`(?:\\`|[^`])*`|[^#\r\n]+)?{space}*(?:#[^\n\r]*)?$"#
    );
    Regex::new(&pattern).expect("dotenv pattern") // INFALLIBLE: constant pattern covered by tests
});

/// Parses a `.env` file.
pub fn dotenv_to_json(input: &str) -> Map<String, Value> {
    let text = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Map::new();
    for c in DOTENV_LINE.captures_iter(&text) {
        let raw = trim(c.get(2).map_or("", |m| m.as_str()));
        let quote = raw.chars().next().filter(|q| matches!(q, '\'' | '"' | '`'));
        let mut value = match quote {
            Some(q) if raw.len() >= 2 && raw.ends_with(q) => raw[1..raw.len() - 1].to_string(),
            _ => raw.to_string(),
        };
        if quote == Some('"') {
            value = value.replace("\\n", "\n").replace("\\r", "\r");
        }
        out.insert(c[1].to_string(), json!(value));
    }
    js::order_keys(out)
}
