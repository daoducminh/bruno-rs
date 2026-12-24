//! `bru.sendRequest` and `require('axios')`: requests made by scripts.

use std::time::{Duration, Instant};

use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::Url;

use crate::address::{
    check_slashes, decode_component, encode_component, full_address, nested_pairs, parsed, path_and_query, same_origin,
};
use crate::http::{basic_login, outgoing_headers, Call, Error, Headers, Reply, Transport, Unusable, AXIOS};
use crate::prepare::header_name;
use crate::send::body_bytes;

/// A request that follows redirects like the `follow-redirects` package.
pub struct Request {
    pub method: String,
    pub url: Url,
    /// The path and query with the parameters that axios adds as they are.
    pub target: Option<String>,
    pub headers: Map<String, Value>,
    pub body: Option<Vec<u8>>,
    /// `user:password` for basic authentication.
    pub login: Option<String>,
    pub timeout: Option<Duration>,
    pub redirects: u64,
}

/// How many redirects `follow-redirects` allows unless told otherwise.
pub const REDIRECTS: u64 = 21;

impl Request {
    fn outgoing(&self) -> Headers {
        outgoing_headers(&self.method, &self.headers, self.body.as_deref(), &[], Some(AXIOS))
    }

    pub fn send(mut self, transport: &Transport) -> Result<Reply, Error> {
        if self.login.is_none() && (!self.url.username().is_empty() || self.url.password().is_some()) {
            self.login = Some(login(self.url.username(), self.url.password().unwrap_or_default()));
        }
        let mut hops = 0;
        loop {
            let mut headers = self.outgoing();
            if let Some(login) = &self.login {
                basic_login(&mut headers, &self.url, login);
            }
            let call = Call {
                method: self.method.clone(),
                target: self.target.take(),
                headers,
                body: self.body.clone(),
                timeout: self.timeout,
                omit_connection: false,
            };
            let (reply, _) = transport.call(&call, &self.url).map_err(|(e, _)| e)?;
            let location = reply
                .header("location")
                .filter(|l| !l.is_empty() && self.redirects > 0 && (300..400).contains(&reply.status));
            let Some(location) = location else { return Ok(reply) };
            hops += 1;
            if hops > self.redirects {
                return Err(Error::coded("ERR_FR_TOO_MANY_REDIRECTS", "Maximum number of redirects exceeded"));
            }
            let refused =
                |why: &str| Error::coded("ERR_FR_REDIRECTION_FAILURE", format!("Redirected request failed: {why}"));
            // An address without a host leads to the one that the request was meant for.
            let is_host = |k: &str| k.eq_ignore_ascii_case("host");
            let host = self.headers.iter().rfind(|(k, _)| is_host(k)).map(|(_, v)| js::to_string(v));
            let relative = !location
                .split_once(':')
                .is_some_and(|(s, _)| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            if let Some(host) = host.as_ref().filter(|_| relative) {
                // One that is no host changes nothing.
                let _ = url::quirks::set_host(&mut self.url, js::trim(host));
            }
            let next = self.url.join(location).map_err(|_| refused("Invalid URL"))?;
            if !matches!(next.scheme(), "http" | "https") {
                return Err(refused(&format!("Unsupported protocol {}:", next.scheme())));
            }
            if (reply.status == 303 && !matches!(self.method.as_str(), "GET" | "HEAD"))
                || (reply.status < 303 && reply.status > 300 && self.method == "POST")
            {
                self.method = "GET".into();
                self.body = None;
                self.headers.retain(|k, _| !k.to_lowercase().starts_with("content-"));
            }
            self.headers.retain(|k, _| !is_host(k) && !k.eq_ignore_ascii_case("proxy-authorization"));
            let there = url::quirks::host(&next);
            let known = host.is_none_or(|h| there == js::trim(&h) || there.ends_with(&format!(".{}", js::trim(&h))));
            if !known || !same_origin(self.url.as_str(), next.as_str()) {
                self.headers.retain(|k, _| !["authorization", "cookie"].contains(&k.to_lowercase().as_str()));
            }
            if !same_origin(self.url.as_str(), next.as_str()) {
                self.login = None;
            }
            self.url = next;
        }
    }
}

/// `params` as axios writes them into the address.
fn query_string(params: &Value) -> String {
    let encode =
        |s: &str| encode_component(s).replace("%3A", ":").replace("%24", "$").replace("%2C", ",").replace("%20", "+");
    nested_pairs(params).iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

/// How long a request may take; nothing means as long as it needs.
pub fn timeout(v: Option<&Value>) -> Result<Option<Duration>, String> {
    let Some(v) = v.filter(|v| js::truthy(v)) else { return Ok(None) };
    let ms = js::parse_int(&js::to_string(v)).ok_or("error trying to parse `config.timeout` to int")?;
    Ok((ms > 0.0).then(|| Duration::from_secs_f64(ms.min(i32::MAX as f64) / 1000.0)))
}

fn login(user: &str, password: &str) -> String {
    format!("{}:{}", decode_component(user), decode_component(password))
}

/// The configuration that axios reports with a response or an error.
fn shown(config: &Value, request: &Request) -> Value {
    let mut out = config.clone();
    out["headers"] = request.outgoing().into_iter().map(|(k, v)| (k, v.into())).collect::<Map<_, _>>().into();
    out["method"] = request.method.to_lowercase().into();
    if let Some(body) = &request.body {
        out["data"] = String::from_utf8_lossy(body).into();
    }
    out
}

/// Where axios sends a request to.
pub fn destination(address: &str) -> Result<Url, String> {
    check_slashes(address)?;
    let url = parsed(address)?;
    match url.scheme() {
        "http" | "https" => Ok(url),
        scheme => Err(format!("Unsupported protocol {scheme}:")),
    }
}

/// Performs a request described by an axios config. Errors are values, as scripts receive them.
/// `bru` is set for `bru.sendRequest`, whose results have more fields than those of the `axios` library.
pub fn send(config: &Value, transport: &Transport, bru: bool) -> Result<Value, Value> {
    let config = &if config.is_object() { config.clone() } else { json!({"url": config}) };
    let get = |k: &str| js::get_str(config, k).unwrap_or_default();
    let failed = |e: &Error, config: &Value, response: Option<&Value>| {
        let mut out = match bru {
            true => {
                let (name, stack) = named(e);
                json!({"name": name, "message": e.message, "stack": stack, "config": config})
            }
            false => json!({"message": e.message}),
        };
        if let Some(code) = e.code {
            out["code"] = code.into();
        }
        if !bru {
            out["isAxiosError"] = true.into();
            if let Some(response) = response {
                out["response"] = pick(response, &["status", "statusText", "headers", "data"]);
            }
            out["config"] = pick(config, &["url", "method", "headers", "data"]);
        } else if let Some(response) = response {
            out["status"] = response["status"].clone();
        }
        out
    };
    let fail = |message: String, code: &'static str, config: &Value| failed(&Error::coded(code, message), config, None);
    let mut headers = config.get("headers").and_then(Value::as_object).cloned().unwrap_or_default();
    let is_json = header_name(&headers, "content-type").is_some_and(|k| js::to_string(&headers[k]).contains("json"));
    let body = match config.get("data") {
        // `bru.sendRequest` leaves text with a JSON content type alone.
        Some(Value::String(s)) if bru && is_json => Some(s.clone().into_bytes()).filter(|s| !s.is_empty()),
        data => body_bytes(data, &mut headers).map_err(|m| fail(m, "ERR_BAD_REQUEST", config))?,
    };
    let auth = config.get("auth").filter(|a| js::truthy(a));
    let under_base = config.get("allowAbsoluteUrls") == Some(&Value::Bool(false));
    let address = full_address(get("baseURL"), get("url"), under_base)
        .map_err(|message| fail(message, "ERR_INVALID_URL", config))?;
    let url = Url::parse(&address).map_err(|_| {
        invalid_url(if config.get("url").is_some_and(Value::is_string) { &address } else { "undefined" }, bru)
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(fail(format!("Unsupported protocol {}:", url.scheme()), "ERR_BAD_REQUEST", config));
    }
    let params = config.get("params").filter(|p| js::truthy(p));
    if params.is_some_and(|p| !p.is_object() && !p.is_array()) {
        let mut error = fail("target must be an object".into(), "ERR_BAD_REQUEST", config);
        if bru {
            let line = "TypeError: target must be an object";
            (error["name"], error["stack"]) = ("TypeError".into(), format!("{line}\nCaused by: {line}").into());
        }
        (error["url"], error["exists"]) = (config["url"].clone(), true.into());
        return Err(error);
    }
    let target = params.map(query_string).filter(|added| !added.is_empty()).map(|added| {
        let own = path_and_query(&url);
        format!("{own}{}{added}", if own.contains('?') { '&' } else { '?' })
    });
    let request = Request {
        method: Some(get("method").to_uppercase()).filter(|m| !m.is_empty()).unwrap_or_else(|| "GET".into()),
        url,
        target,
        headers,
        body,
        login: auth.map(|a| {
            format!(
                "{}:{}",
                js::get_str(a, "username").unwrap_or_default(),
                js::get_str(a, "password").unwrap_or_default()
            )
        }),
        timeout: timeout(config.get("timeout")).map_err(|m| fail(m, "ERR_BAD_OPTION_VALUE", config))?,
        redirects: config.get("maxRedirects").and_then(Value::as_u64).unwrap_or(REDIRECTS),
    };
    let config = &shown(config, &request);
    let (method, host) = (request.method.clone(), crate::address::host_with_port(&request.url));
    let start = Instant::now();
    let transport = transport.starting_at(request.url.as_str()).map_err(|e| match e {
        Unusable::Address(uri) => invalid_url(&uri, bru),
        e => json!({"name": "Error", "message": e.to_string(), "stack": format!("Error: {e}")}),
    })?;
    let reply = request.send(&transport).map_err(|e| failed(&e, config, None))?;
    let millis = start.elapsed().as_millis() as u64;
    let response = json!({
        "status": reply.status, "statusText": reply.reason, "headers": reply.headers, "config": config,
        "request": {"method": method, "path": reply.target, "host": host},
        "data": parse_data(&reply), "duration": millis, "responseTime": millis,
    });
    if (200..300).contains(&reply.status) {
        return Ok(if bru { response } else { pick(&response, &["status", "headers", "data"]) });
    }
    let code = if (400..500).contains(&reply.status) { "ERR_BAD_REQUEST" } else { "ERR_BAD_RESPONSE" };
    let error = Error::coded(code, format!("Request failed with status code {}", reply.status));
    Err(failed(&error, config, Some(&response)))
}

/// Node.js itself refuses these, so the error is not one of axios.
fn invalid_url(input: &str, bru: bool) -> Value {
    let (message, code) = ("Invalid URL", "ERR_INVALID_URL");
    match bru {
        true => {
            json!({"name": "TypeError", "message": message, "stack": format!("TypeError: {message}"), "code": code, "input": input})
        }
        false => json!({"message": message, "code": code}),
    }
}

/// The name and the stack of an error. Those that axios did not make itself keep their name and are the cause of another one.
fn named(e: &Error) -> (String, String) {
    let name = match e.code {
        Some(code) if code.starts_with("ERR_FR_") => format!("Error [{code}]"),
        Some("ECONNABORTED" | "ERR_BAD_REQUEST" | "ERR_BAD_RESPONSE" | "ERR_BAD_OPTION_VALUE" | "ERR_INVALID_URL") => {
            return ("AxiosError".into(), format!("AxiosError: {}", e.message));
        }
        _ => "Error".into(),
    };
    let line = format!("{name}: {}", e.message);
    let stack = format!("{line}\nCaused by: {line}");
    (name, stack)
}

fn parse_data(reply: &Reply) -> Value {
    let text = String::from_utf8_lossy(&reply.body);
    let text = text.trim_start_matches('\u{feff}');
    js::json_parse(text).unwrap_or_else(|| text.into())
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    keys.iter().filter_map(|k| Some((k.to_string(), v.get(*k)?.clone()))).collect::<Map<_, _>>().into()
}
