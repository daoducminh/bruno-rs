//! Hands each function to the `bruno-engine` crate, so that rust-anything can call it from Node.js.

#![forbid(unsafe_code)]

use std::path::Path;

use bruno_engine::query::{self, Arg};
use bruno_engine::{auth, cookies::Jar, inspect, jwt, yaml, yml};
use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::Url;

/// The time that the original is recorded at.
const NOW: i64 = 1700000000123;

/// Without random ids and whatever is empty, with sorted keys.
fn clean(v: Value) -> Value {
    match v {
        Value::Array(a) => a.into_iter().map(clean).collect(),
        Value::Object(o) => {
            let is_empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
            let mut kept: Vec<_> = o.into_iter().filter(|(k, v)| k != "uid" && !is_empty(v)).collect();
            kept.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            let kept: Map<_, _> = kept.into_iter().map(|(k, v)| (k, clean(v))).collect();
            js::order_keys(kept).into()
        }
        other => other,
    }
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn address(url: &str) -> Result<Url, String> {
    Url::parse(url).map_err(|_| "Invalid URL".to_string())
}
/// `undefined` as rust-anything writes it.
fn given(v: &Value) -> Option<&Value> {
    Some(v).filter(|v| v.get("$undefined").is_none())
}

pub fn read_yaml(text: String) -> Result<Value, String> {
    yaml::parse(&text).map_err(|_| "not YAML".into())
}
pub fn read_request(text: String) -> Result<Value, String> {
    yml::parse_item(&text).map(clean)
}
pub fn read_folder(text: String) -> Result<Value, String> {
    yml::parse_folder(&text).map(clean)
}
pub fn read_collection(text: String) -> Result<Value, String> {
    let (config, root) = yml::parse_collection(&text)?;
    Ok(clean(json!({"brunoConfig": config, "collectionRoot": root})))
}
pub fn read_environment(text: String) -> Result<Value, String> {
    yml::parse_environment(&text).map(clean)
}
pub fn write_environment(environment: Value) -> Result<String, String> {
    Ok(yml::write_environment(&environment))
}
pub fn parse_json(text: String) -> Result<Value, String> {
    bruno_lang::json::parse(&text)
}
pub fn interpolate(text: String, variables: Value) -> Result<String, String> {
    let none = Map::new();
    let variables = variables.as_object().unwrap_or(&none);
    Ok(bruno_engine::interpolate::interpolate(&text, variables, false))
}
pub fn query(data: Value, path: String, filters: Vec<Value>) -> Result<Vec<Value>, String> {
    let args: Vec<_> = filters
        .iter()
        .map(|f| match f.get("$fn") {
            Some(_) => Arg::Function,
            None => Arg::Value(given(f).cloned()),
        })
        .collect();
    let mut call = |i: usize, item: &Value| {
        Ok(Some(match text(&filters[i]["$fn"]) {
            "all" => true.into(),
            "none" => false.into(),
            "same" => item.clone(),
            _ => json!([item, [item]]),
        }))
    };
    let found = query::get(given(&data).cloned(), Some(&path.into()), &args, &mut call);
    found.map(Vec::from_iter).map_err(|e| text(&e["message"]).into())
}
pub fn format_log(values: Vec<Value>) -> Result<String, String> {
    Ok(inspect::format(&values))
}
pub fn send_cookies(received: Vec<Value>, urls: Vec<String>) -> Result<Vec<String>, String> {
    let mut jar = Jar::default();
    for pair in &received {
        jar.save(text(&pair[0]), text(&pair[1]));
    }
    Ok(urls.iter().map(|url| jar.header(url)).collect())
}
pub fn sign_o_auth1(mut request: Value) -> Result<Value, String> {
    auth::oauth1(&mut request, Path::new("."))?;
    Ok(request)
}
pub async fn sign_digest(url: String, method: String, login: Value, challenge: String) -> Result<String, String> {
    let random = "01".repeat(24);
    let answer = auth::digest(&login, &method, &address(&url)?, &challenge, Some(&random), &mut |_| {});
    Ok(answer.unwrap_or_default())
}
pub async fn sign_edge_grid(config: Value, request: Value) -> Result<String, String> {
    auth::edgegrid(&config, &request).map_err(|e| e.message)
}
pub async fn sign_aws(
    config: Value,
    method: String,
    url: String,
    headers: Vec<Value>,
    body: String,
) -> Result<Vec<Value>, String> {
    let pair = |p: &Value| (text(&p[0]).to_string(), text(&p[1]).to_string());
    let mut all: Vec<_> = headers.iter().map(pair).collect();
    let signed = auth::aws(&config, &method, &address(&url)?, &all, body.as_bytes(), NOW)?;
    all.retain(|(k, _)| !signed.iter().any(|(s, _)| s.eq_ignore_ascii_case(k)));
    all.extend(signed);
    let mut all: Vec<_> = all.iter().map(|(k, v)| (k.to_lowercase(), js::trim(v))).collect();
    all.sort();
    Ok(all.iter().map(|(k, v)| json!([k, v])).collect())
}
pub fn sign_token(payload: Value, secret: Value, options: Value) -> Result<String, String> {
    jwt::sign(given(&payload), given(&secret), &options, seconds())
}
pub fn verify_token(token: Value, secret: Value, options: Value) -> Result<Value, String> {
    jwt::verify(given(&token), given(&secret), &options, seconds())
}
pub fn decode_token(token: Value, options: Value) -> Result<Value, String> {
    jwt::decode(given(&token), &options)
}
fn seconds() -> f64 {
    (NOW / 1000) as f64
}
