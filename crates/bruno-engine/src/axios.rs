//! `bru.sendRequest` and `require('axios')`: requests made by scripts.

use std::time::Duration;

use base64::prelude::{Engine, BASE64_STANDARD as B64};
use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::Url;

use crate::address::form_encode;
use crate::http::{self, outgoing_headers, Call, Reply, Transport};
use crate::prepare::{as_binary, header_name};

fn failure(message: String, code: &str, config: &Value) -> Value {
    json!({"message": message, "name": "AxiosError", "code": code, "isAxiosError": true, "config": config})
}

/// Performs a request described by an axios config. Errors are values, as scripts receive them.
pub fn send(config: &Value, transport: &Transport) -> Result<Value, Value> {
    let config = &if config.is_string() { json!({"url": config}) } else { config.clone() };
    let get = |k: &str| js::get_str(config, k).unwrap_or_default();
    let mut method = Some(get("method").to_uppercase()).filter(|m| !m.is_empty()).unwrap_or_else(|| "GET".into());
    let mut headers = config.get("headers").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut body: Option<Vec<u8>> = match config.get("data") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone().into_bytes()),
        Some(v) => Some(as_binary(v).unwrap_or_else(|| {
            let form = header_name(&headers, "content-type")
                .is_some_and(|k| js::to_string(&headers[k]).contains("application/x-www-form-urlencoded"));
            match v.as_object() {
                Some(o) if form => form_encode(o.iter().map(|(k, v)| (k.as_str(), js::to_string(v)))).into_bytes(),
                _ => {
                    if header_name(&headers, "content-type").is_none() {
                        headers.insert("Content-Type".into(), "application/json".into());
                    }
                    js::json_stringify(v, 0).into_bytes()
                }
            }
        })),
    };
    if let Some(user) = js::get_str(config, "auth.username") {
        let pair = format!("{user}:{}", js::get_str(config, "auth.password").unwrap_or_default());
        headers.insert("Authorization".into(), format!("Basic {}", B64.encode(pair)).into());
    }
    let address = match (get("baseURL"), get("url")) {
        (base, path) if !base.is_empty() && !crate::address::has_scheme(path) => {
            format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
        }
        (_, url) => url.to_string(),
    };
    let mut url = Url::parse(&address).map_err(|_| failure("Invalid URL".into(), "ERR_INVALID_URL", config))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(failure(format!("Unsupported protocol {}:", url.scheme()), "ERR_BAD_REQUEST", config));
    }
    for (name, value) in config.get("params").and_then(Value::as_object).into_iter().flatten().filter(|(_, v)| !v.is_null()) {
        match value {
            Value::Array(all) => {
                for v in all {
                    url.query_pairs_mut().append_pair(&format!("{name}[]"), &js::to_string(v));
                }
            }
            v => {
                url.query_pairs_mut().append_pair(name, &js::to_string(v));
            }
        }
    }
    let timeout = config.get("timeout").and_then(Value::as_f64).filter(|t| *t > 0.0).map(|t| Duration::from_secs_f64(t / 1000.0));
    let limit = config.get("maxRedirects").and_then(Value::as_u64).unwrap_or(5);
    let mut hops = 0;
    let reply = loop {
        let call = Call {
            method: method.clone(),
            url: url.to_string(),
            headers: outgoing_headers(&method, &headers, body.as_deref(), &[], Some("axios/1.21.0")),
            body: body.clone(),
            timeout,
            omit_connection: false,
        };
        let problem = |e: http::Error| failure(e.message, e.code.unwrap_or("ERR_NETWORK"), config);
        let (reply, _) = transport.connect(&url, timeout).map_err(problem)?.send(&call, &url).map_err(|(e, _)| problem(e))?;
        let next = matches!(reply.status, 301..=303 | 307 | 308).then(|| reply.header("location")).flatten();
        let Some(next) = next.filter(|_| limit > 0).and_then(|l| url.join(l).ok()) else { break reply };
        hops += 1;
        if hops > limit {
            return Err(failure("Maximum number of redirects exceeded".into(), "ERR_FR_TOO_MANY_REDIRECTS", config));
        }
        if (reply.status == 303 && method != "HEAD") || (matches!(reply.status, 301 | 302) && method == "POST") {
            method = "GET".into();
            body = None;
            headers.retain(|k, _| !k.to_lowercase().starts_with("content-"));
        }
        if url.host() != next.host() {
            headers.retain(|k, _| !["authorization", "cookie", "proxy-authorization"].contains(&k.to_lowercase().as_str()));
        }
        url = next;
    };
    let response = json!({
        "status": reply.status, "statusText": reply.reason, "headers": reply.headers,
        "config": config, "data": parse_data(&reply),
    });
    if (200..300).contains(&reply.status) {
        return Ok(response);
    }
    let code = if reply.status < 500 { "ERR_BAD_REQUEST" } else { "ERR_BAD_RESPONSE" };
    let mut error = failure(format!("Request failed with status code {}", reply.status), code, config);
    error["status"] = reply.status.into();
    error["response"] = response;
    Err(error)
}

fn parse_data(reply: &Reply) -> Value {
    let text = String::from_utf8_lossy(&reply.body);
    let text = text.trim_start_matches('\u{feff}');
    js::json_parse(text).unwrap_or_else(|| text.into())
}

/// The smaller objects the `axios` library shows inside the sandbox.
pub fn trimmed(result: Result<Value, Value>) -> Result<Value, Value> {
    let pick = |v: &Value, keys: &[&str]| -> Value {
        Value::Object(keys.iter().filter_map(|k| Some((k.to_string(), v.get(*k)?.clone()))).collect::<Map<_, _>>())
    };
    match result {
        Ok(r) => Ok(pick(&r, &["status", "headers", "data"])),
        Err(e) => {
            let mut out = pick(&e, &["message", "code", "isAxiosError"]);
            if let Some(r) = e.get("response") {
                out["response"] = pick(r, &["status", "statusText", "headers", "data"]);
            }
            if let Some(c) = e.get("config") {
                out["config"] = pick(c, &["url", "method", "headers", "data"]);
            }
            Err(out)
        }
    }
}
