//! Turns collection files into the item tree the runner works with, and back.

use bruno_lang::js;
use serde_json::{json, Map, Value};

use crate::yml;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Bru,
    Yml,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Bru => "bru",
            Format::Yml => "yml",
        }
    }
    pub fn collection_file(self) -> &'static str {
        match self {
            Format::Bru => "collection.bru",
            Format::Yml => "opencollection.yml",
        }
    }
    pub fn folder_file(self) -> &'static str {
        match self {
            Format::Bru => "folder.bru",
            Format::Yml => "folder.yml",
        }
    }
}

pub fn parse_request(text: &str, format: Format) -> Result<Value, String> {
    match format {
        Format::Bru => bruno_lang::bru_to_json(text).map(|j| request_from_bru(&j)),
        Format::Yml => yml::parse_item(text),
    }
}

pub fn parse_folder(text: &str, format: Format) -> Result<Value, String> {
    match format {
        Format::Bru => parse_bru_collection(text),
        Format::Yml => yml::parse_folder(text),
    }
}

pub fn parse_bru_collection(text: &str) -> Result<Value, String> {
    bruno_lang::collection_bru_to_json(text).map(|j| collection_from_bru(&j))
}

pub fn parse_environment(text: &str, format: Format) -> Result<Value, String> {
    if format == Format::Yml {
        return yml::parse_environment(text);
    }
    let mut env = bruno_lang::bru_to_env_json(text)?;
    if let Some(vars) = env.get_mut("variables").and_then(Value::as_array_mut) {
        for v in vars {
            v["type"] = "text".into();
        }
    }
    Ok(env)
}

/// Lodash `get(json, path, fallback)`: only a missing value falls back.
pub fn or(v: &Value, path: &str, fallback: Value) -> Value {
    js::get(v, path).cloned().unwrap_or(fallback)
}

fn set(map: &mut Map<String, Value>, key: &str, value: Option<&Value>) {
    if let Some(v) = value {
        map.insert(key.into(), v.clone());
    }
}

fn sequence(seq: Option<&Value>) -> Value {
    match seq {
        Some(Value::String(s)) => js::num(js::to_number(s)),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

fn request_kind(kind: Option<&str>) -> &'static str {
    match kind {
        Some("graphql") => "graphql-request",
        Some("grpc") => "grpc-request",
        Some("ws") => "ws-request",
        _ => "http-request",
    }
}

fn array_or_empty(v: Option<&Value>) -> Value {
    v.filter(|v| v.is_array()).cloned().unwrap_or_else(|| json!([]))
}

fn request_from_bru(j: &Value) -> Value {
    let mut out = Map::new();
    if js::get_str(j, "meta.type") == Some("app") {
        out.insert("type".into(), "app".into());
        set(&mut out, "name", js::get(j, "meta.name"));
        out.insert("seq".into(), sequence(js::get(j, "meta.seq")));
        out.insert("tags".into(), array_or_empty(js::get(j, "meta.tags")));
        out.insert("settings".into(), or(j, "settings", json!({})));
        out.insert("app".into(), json!({"code": or(j, "app.code", Value::Null)}));
        out.insert("request".into(), Value::Null);
        return out.into();
    }
    let kind = request_kind(js::get_str(j, "meta.type"));
    out.insert("type".into(), kind.into());
    set(&mut out, "name", js::get(j, "meta.name"));
    out.insert("seq".into(), sequence(js::get(j, "meta.seq")));
    out.insert("settings".into(), or(j, "settings", json!({})));
    let app = j.get("app").filter(|a| js::truthy(a)).map_or(
        Value::Null,
        |a| json!({"code": or(a, "code", Value::Null), "enabled": a.get("enabled") == Some(&Value::Bool(true))}),
    );
    out.insert("app".into(), app);
    out.insert("tags".into(), array_or_empty(js::get(j, "meta.tags")));

    let grpc = kind == "grpc-request";
    let mut request = Map::new();
    let method = if grpc {
        or(j, "grpc.method", "".into())
    } else {
        js::get(j, "http.method").filter(|m| !m.is_null()).map_or(String::new(), js::to_string).to_uppercase().into()
    };
    request.insert("method".into(), method);
    let url = match kind {
        "grpc-request" => js::get(j, "grpc.url"),
        "ws-request" => js::get(j, "ws.url"),
        _ => None,
    };
    set(&mut request, "url", url.or_else(|| js::get(j, "http.url")));
    request.insert("headers".into(), or(j, if grpc { "metadata" } else { "headers" }, json!([])));
    for (key, empty) in [
        ("auth", json!({})),
        ("body", json!({})),
        ("script", json!({})),
        ("vars", json!({})),
        ("assertions", json!([])),
        ("tests", "".into()),
        ("docs", "".into()),
    ] {
        request.insert(key.into(), or(j, key, empty));
    }
    if grpc {
        for key in ["methodType", "protoPath"] {
            set(&mut request, key, js::get(j, &format!("grpc.{key}")).filter(|v| js::truthy(v)));
        }
    }
    let message = json!([{"name": "message 1", "content": "{}"}]);
    match kind {
        "grpc-request" => {
            request["auth"]["mode"] = or(j, "grpc.auth", "none".into());
            request.insert("body".into(), or(j, "body", json!({"mode": "grpc", "grpc": message})));
        }
        "ws-request" => {
            request["auth"]["mode"] = or(j, "ws.auth", "none".into());
            request.insert("body".into(), or(j, "body", json!({"mode": "ws", "ws": message})));
        }
        _ => {
            request.insert("params".into(), or(j, "params", json!([])));
            request["auth"]["mode"] = or(j, "http.auth", "none".into());
            request["body"]["mode"] = or(j, "http.body", "none".into());
        }
    }
    let mut request = Value::Object(request);
    add_oauth2_parameters(j, &mut request["auth"]);
    out.insert("request".into(), request);

    let method = js::get(j, "http.method");
    let examples = j.get("examples").and_then(Value::as_array).into_iter().flatten();
    out.insert("examples".into(), examples.map(|e| example_from_bru(e, method)).collect());
    out.into()
}

fn add_oauth2_parameters(j: &Value, auth: &mut Value) {
    let Some(grant) = js::get_str(j, "auth.oauth2.grantType").filter(|g| !g.is_empty()) else { return };
    let mut all = Map::new();
    for (target, prefix, wanted, places) in [
        ("authorization", "auth_req", matches!(grant, "authorization_code" | "implicit"), 2),
        ("token", "access_token_req", grant != "implicit", 3),
        ("refresh", "refresh_token_req", grant != "implicit", 3),
    ] {
        let mut list = Vec::new();
        let sources = [("headers", "headers"), ("queryparams", "queryparams"), ("bodyvalues", "body")];
        for (suffix, send_in) in sources.into_iter().take(if wanted { places } else { 0 }) {
            let rows = j.get(format!("oauth2_additional_parameters_{prefix}_{suffix}")).and_then(Value::as_array);
            for row in rows.into_iter().flatten() {
                let mut row = row.clone();
                row["sendIn"] = send_in.into();
                list.push(row);
            }
        }
        if !list.is_empty() {
            all.insert(target.into(), list.into());
        }
    }
    if !all.is_empty() {
        auth["oauth2"]["additionalParameters"] = all.into();
    }
}

fn example_from_bru(e: &Value, method: Option<&Value>) -> Value {
    let number = |v: &Value| js::to_number(&js::to_string(v));
    let mut status = or(e, "response.status", "200".into());
    let mut text = or(e, "response.statusText", "OK".into());
    if number(&status).is_nan() && !number(&text).is_nan() {
        std::mem::swap(&mut status, &mut text);
    }
    let code = number(&status);
    let mut out = Map::from_iter([("type".to_string(), Value::from("http-request"))]);
    set(&mut out, "name", e.get("name"));
    out.insert("description".into(), or(e, "description", "".into()));
    let mut request = Map::new();
    let own = js::get(e, "request.method").filter(|m| js::truthy(m));
    let method = own.or(method.filter(|m| js::truthy(m))).cloned().unwrap_or_else(|| "GET".into());
    request.insert("method".into(), method);
    set(&mut request, "url", js::get(e, "request.url"));
    request.insert("headers".into(), or(e, "request.headers", json!([])));
    request.insert("body".into(), or(e, "request.body", json!({"mode": "none"})));
    request.insert("params".into(), or(e, "request.params", json!([])));
    out.insert("request".into(), request.into());
    let headers = js::get(e, "response.headers").and_then(Value::as_array).into_iter().flatten().map(|h| {
        let mut row = Map::new();
        set(&mut row, "name", h.get("name"));
        set(&mut row, "value", h.get("value"));
        Value::Object(row)
    });
    out.insert(
        "response".into(),
        json!({
            "headers": headers.collect::<Value>(),
            "status": if code.is_nan() || code == 0.0 { js::num(200.0) } else { js::num(code) },
            "statusText": if js::truthy(&text) { text } else { "OK".into() },
            "body": {
                "type": or(e, "response.body.type", "json".into()),
                "content": or(e, "response.body.content", "".into()),
            },
        }),
    );
    out.into()
}

fn collection_from_bru(j: &Value) -> Value {
    let mut out = json!({
        "request": {
            "headers": or(j, "headers", json!([])),
            "auth": or(j, "auth", json!({})),
            "script": or(j, "script", json!({})),
            "vars": or(j, "vars", json!({})),
            "tests": or(j, "tests", "".into()),
        },
        "settings": or(j, "settings", json!({})),
        "docs": or(j, "docs", "".into()),
    });
    if let Some(meta) = j.get("meta").filter(|m| js::truthy(m)) {
        out["meta"] = meta_block(meta, true);
    }
    add_oauth2_parameters(j, &mut out["request"]["auth"]);
    out
}

fn meta_block(meta: &Value, tags: bool) -> Value {
    let mut out = Map::new();
    set(&mut out, "name", meta.get("name"));
    if let Some(seq) = meta.get("seq") {
        let n = match seq {
            Value::String(s) => js::to_number(s),
            v => v.as_f64().unwrap_or(0.0),
        };
        out.insert("seq".into(), js::num(if n.is_nan() { 1.0 } else { n }));
    }
    let tags = if tags { normalize_tags(meta.get("tags")) } else { Vec::new() };
    if !tags.is_empty() {
        out.insert("tags".into(), tags.into());
    }
    out.into()
}

pub fn stringify_bru_collection(root: &Value) -> String {
    let mut out = json!({
        "headers": or(root, "request.headers", json!([])),
        "script": {
            "req": or(root, "request.script.req", "".into()),
            "res": or(root, "request.script.res", "".into()),
        },
        "vars": {
            "req": or(root, "request.vars.req", json!([])),
            "res": or(root, "request.vars.res", json!([])),
        },
        "tests": or(root, "request.tests", "".into()),
        "auth": or(root, "request.auth", json!({})),
        "docs": or(root, "docs", "".into()),
    });
    if let Some(meta) = root.get("meta").filter(|m| js::truthy(m)) {
        out["meta"] = meta_block(meta, false);
    }
    bruno_lang::json_to_collection_bru(&out)
}

/// Trims tags and drops empty and repeated ones.
pub fn normalize_tags(tags: Option<&Value>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        let tag = js::trim(tag);
        if !tag.is_empty() && !out.iter().any(|t| t == tag) {
            out.push(tag.into());
        }
    }
    out
}
