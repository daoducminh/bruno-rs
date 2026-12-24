//! Hands each function to the `bruno-core` crate, so that rust-anything can call it from Node.js.

#![forbid(unsafe_code)]

use std::path::Path;

use bruno_core::filestore::{self, Format};
use bruno_core::inspect::{self, Look};
use bruno_core::query::{self, Arg};
use bruno_core::{auth, cookies::Jar, jwt, regex, yaml, yml};
use bruno_lang::js;
use serde_json::{Map, Value, json};

/// The time that the original is recorded at.
const NOW: i64 = 1700000000123;

/// Without random ids and whatever is empty, with sorted keys.
fn clean(v: Value) -> Value {
    match v {
        Value::Array(a) => a.into_iter().map(clean).collect(),
        Value::Object(o) => {
            let is_empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
            let mut kept: Vec<_> = o
                .into_iter()
                .filter(|(k, v)| k != "uid" && k != "itemUid" && !is_empty(v))
                .collect();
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
/// `undefined` as rust-anything writes it.
fn given(v: &Value) -> Option<&Value> {
    Some(v).filter(|v| v.get("$undefined").is_none())
}

pub fn read_yaml(text: String) -> Result<Value, String> {
    yaml::parse(&text)
}
pub fn read_request(text: String) -> Result<Value, String> {
    yml::parse_item(&text).map(clean)
}
pub fn read_folder(text: String) -> Result<Value, String> {
    yml::parse_folder(&text).map(clean)
}
pub fn read_collection(text: String) -> Result<Value, String> {
    let (config, root) = yml::parse_collection(&text)?;
    Ok(clean(
        json!({"brunoConfig": config, "collectionRoot": root}),
    ))
}
pub fn read_environment(text: String) -> Result<Value, String> {
    yml::parse_environment(&text).map(clean)
}
pub fn write_environment(environment: Value) -> Result<String, String> {
    Ok(yml::write_environment(&environment))
}
fn format(name: &str) -> Result<Format, String> {
    match name {
        "bru" => Ok(Format::Bru),
        "yml" => Ok(Format::Yml),
        _ => Err(format!("Unsupported format: {name}")),
    }
}
pub fn write_request(item: Value, format: String) -> Result<String, String> {
    filestore::stringify_request(&item, self::format(&format)?)
}
pub fn write_folder(root: Value, format: String) -> Result<String, String> {
    let format = self::format(&format)?;
    Ok(filestore::stringify_folder(&root, format))
}
pub fn write_collection(root: Value, config: Value, format: String) -> Result<String, String> {
    let format = self::format(&format)?;
    Ok(filestore::stringify_collection(&root, &config, format))
}
pub fn parse_json(text: String) -> Result<Value, String> {
    bruno_lang::json::parse(&text)
}
pub fn interpolate(text: String, variables: Value) -> Result<String, String> {
    let none = Map::new();
    let variables = variables.as_object().unwrap_or(&none);
    Ok(bruno_core::interpolate::interpolate(
        &text, variables, false,
    ))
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
    found
        .map(Vec::from_iter)
        .map_err(|e| text(&e["message"]).into())
}
pub fn decomment(body: String) -> Result<String, String> {
    bruno_core::decomment(&body)
}
pub fn format_log(mut values: Vec<Value>, colors: bool) -> Result<String, String> {
    let mut raw = false;
    values.iter_mut().for_each(|v| unnamed(v, &mut raw));
    inspect::format(&values, Look { colors, raw }).map_err(String::from)
}
/// Values that JSON has no form for are given by name, such as `$NaN`. The port knows them by a NUL.
fn unnamed(v: &mut Value, found: &mut bool) {
    let odd = regex!(r"^\$(?:undefined|NaN|-?Infinity|-0|(?:0|-?[1-9][0-9]*)n|Symbol\([a-z ]*\))$");
    match v {
        Value::Array(a) => a.iter_mut().for_each(|v| unnamed(v, found)),
        Value::Object(o) => o.values_mut().for_each(|v| unnamed(v, found)),
        Value::String(s) if odd.is_match(s) => {
            s.replace_range(..1, "\0");
            *found = true;
        }
        _ => {}
    }
}
pub fn send_cookies(received: Vec<Value>, urls: Vec<String>) -> Result<Vec<String>, String> {
    let mut jar = Jar::default();
    for pair in &received {
        jar.save(text(&pair[0]), text(&pair[1]))?;
    }
    urls.iter().map(|url| jar.header(url)).collect()
}
pub fn sign_o_auth1(mut request: Value) -> Result<Value, String> {
    auth::oauth1(&mut request, Path::new("."))?;
    Ok(request)
}
pub async fn sign_digest(
    url: String,
    method: String,
    login: Value,
    challenge: String,
) -> Result<String, String> {
    if !auth::has_login(&login) {
        return Ok(String::new());
    }
    let random = "01".repeat(24);
    let answer = auth::digest(
        &login,
        &method,
        &url,
        &challenge,
        Some(&random),
        &mut |_| {},
    )?;
    Ok(answer.unwrap_or_default())
}
pub async fn sign_edge_grid(config: Value, request: Value) -> Result<String, String> {
    auth::edgegrid(&config, &request).map_err(|e| e.message)
}
pub async fn sign_aws(
    config: Value,
    method: String,
    url: String,
    headers: Value,
    body: String,
) -> Result<Value, String> {
    let given = headers.as_object().into_iter().flatten();
    // axios keeps no blanks around a value.
    let mut all: Vec<_> = given
        .map(|(k, v)| (k.clone(), text(v).trim_matches([' ', '\t']).to_string()))
        .collect();
    let signed = auth::aws(&config, &method, &url, &all, body.as_bytes(), NOW)?;
    all.retain(|(k, _)| !signed.iter().any(|(s, _)| s.eq_ignore_ascii_case(k)));
    all.extend(signed);
    let mut all: Vec<_> = all
        .iter()
        .map(|(k, v)| (k.to_lowercase(), js::trim(v)))
        .collect();
    all.sort();
    Ok(all
        .into_iter()
        .map(|(k, v)| (k, v.into()))
        .collect::<Map<_, _>>()
        .into())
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
