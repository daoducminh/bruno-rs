//! `bru.sendRequest` and `require('axios')`: requests made by scripts.

use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

use base64::Engine;
use bruno_lang::{js, json};
use serde_json::{json, Map, Value};
use url::Url;

use crate::address::{
    check_slashes, decode_component, encode_component, full_address, host_with_port, parsed, path_and_query,
    same_origin, Nesting,
};
use crate::http::{self, axios_defaults, basic_login, collect, lines, outgoing_headers, Call, Error, Reply, Slots};
use crate::interpolate::odd_number;
use crate::network::{Network, Proxy, Transport, Unusable};
use crate::request::{as_binary, header_name};
use crate::send::{body_bytes, multipart, new_boundary};
use crate::watch::Purpose;

/// A request that follows redirects like the `follow-redirects` package.
pub struct Request {
    pub method: String,
    pub url: Url,
    /// The path and query with the parameters that axios adds as they are.
    pub target: Option<String>,
    /// The headers it starts from.
    pub defaults: Slots,
    pub headers: Map<String, Value>,
    pub body: Option<Vec<u8>>,
    pub is_form: bool,
    /// `user:password` for basic authentication.
    pub login: Option<String>,
    pub timeout: Option<Duration>,
    /// How many redirects may follow each other. Without a number they are returned like any answer.
    pub redirects: Option<f64>,
    /// The proxy for this request alone.
    pub proxy: Option<Proxy>,
    /// Leaves a compressed answer as it is.
    pub compressed: bool,
    pub is_strict: bool,
}

/// How many redirects `follow-redirects` allows unless told otherwise.
const REDIRECTS: f64 = 21.0;

impl Request {
    pub fn new(method: String, url: Url) -> Request {
        Request {
            method,
            url,
            target: None,
            defaults: axios_defaults(),
            headers: Map::new(),
            body: None,
            is_form: false,
            login: None,
            timeout: None,
            redirects: Some(REDIRECTS),
            proxy: None,
            compressed: false,
            is_strict: false,
        }
    }

    fn outgoing(&self) -> Map<String, Value> {
        outgoing_headers(&self.method, self.defaults.clone(), &self.headers, self.body.as_deref())
    }

    /// The call for the present address, and the connections it needs if a proxy was named.
    fn call(&mut self, transport: &Transport) -> Result<(Call, Option<Transport>), Error> {
        let mut call = Call {
            method: self.method.clone(),
            target: self.target.take(),
            headers: lines(&self.outgoing())?,
            body: self.body.clone(),
            is_form: self.is_form,
            timeout: self.timeout,
            compressed: self.compressed,
            is_strict: self.is_strict,
            ..Call::default()
        };
        let mut named = None;
        if let Some(proxy) = &self.proxy {
            let is_plain = self.url.scheme() == "http";
            let tunnel = (!is_plain).then(|| proxy.clone());
            named = Some(Transport { proxy: tunnel, system: None, ..transport.clone() });
            // Plain requests ask the proxy for the whole address.
            if is_plain {
                let host = host_with_port(&self.url);
                let path = call.target.take().unwrap_or_else(|| path_and_query(&self.url));
                call.target = Some(format!("http://{host}{path}"));
                let login = proxy.login.as_deref().filter(|login| !login.is_empty());
                call.headers.extend(login.map(|login| ("Proxy-Authorization".into(), http::basic(login))));
                if !call.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
                    call.headers.push(("host".into(), host));
                }
                call.via = Url::parse(&proxy.uri).ok();
            }
        }
        if let Some(login) = &self.login {
            basic_login(&mut call.headers, &self.url, login);
        }
        Ok((call, named))
    }

    pub fn send(mut self, transport: &Transport) -> Result<Reply, Error> {
        if self.login.is_none() && (!self.url.username().is_empty() || self.url.password().is_some()) {
            self.login = Some(login(self.url.username(), self.url.password().unwrap_or_default()));
        }
        let mut hops = 0.0;
        let by_itself = Transport { watch: transport.watch.clone(), ..Transport::default() };
        loop {
            let transport = if transport.is_for(&self.url) { transport } else { &by_itself };
            let (mut call, named) = self.call(transport)?;
            // Only Bruno's own connections put up with both kinds of length.
            call.is_strict |= transport.only.is_none();
            let transport = named.as_ref().unwrap_or(transport);
            let (reply, _) = transport.call(&call, &self.url).map_err(|(e, _)| e)?;
            let location = reply.header("location").filter(|l| !l.is_empty() && (300..400).contains(&reply.status));
            let (Some(location), Some(most)) = (location, self.redirects) else { return Ok(reply) };
            hops += 1.0;
            if hops > most {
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
fn query_string(params: &Value, serializer: Option<&Value>) -> String {
    let encode =
        |s: &str| encode_component(s).replace("%3A", ":").replace("%24", "$").replace("%2C", ",").replace("%20", "+");
    let pairs = Nesting::new(serializer).pairs(params);
    pairs.iter().map(|(k, v)| format!("{}={}", encode(k), encode(&js::to_string(v)))).collect::<Vec<_>>().join("&")
}

/// The headers in a text with one per line.
pub fn header_lines(text: &str) -> Map<String, Value> {
    let mut out = Map::new();
    for (name, value) in text.split('\n').filter_map(|line| line.split_once(':')) {
        collect(&mut out, js::trim(name).to_lowercase(), js::trim(value));
    }
    out
}

/// The headers that a request starts from and those that its config sets.
fn headers_of(config: &Value, method: &str) -> Result<(Slots, Map<String, Value>), Error> {
    const METHODS: [&str; 11] =
        ["get", "delete", "head", "options", "post", "put", "patch", "purge", "link", "unlink", "query"];
    let mut own = Map::new();
    let given = match config.get("headers") {
        None => return Ok((axios_defaults(), own)),
        Some(Value::Object(given)) => given,
        // Anything else replaces the headers of axios.
        Some(Value::String(text)) => return Ok((Slots::new(), header_lines(text))),
        Some(Value::Array(pairs)) => {
            for pair in pairs {
                let pair = pair.as_array();
                let pair = pair.ok_or_else(|| Error {
                    name: "TypeError",
                    ..Error::new("Object iterator must return a key-value pair")
                })?;
                let part = |i: usize| pair.get(i).cloned().unwrap_or(Value::Null);
                let name = js::to_string(&part(0));
                let value = match own.shift_remove(&name) {
                    None => part(1),
                    Some(Value::Array(all)) => all.into_iter().chain([part(1)]).collect(),
                    Some(first) => json!([first, part(1)]),
                };
                own.insert(name, value);
            }
            return Ok((Slots::new(), own));
        }
        Some(_) => return Ok((Slots::new(), own)),
    };
    let group = |name: &str| ["common"].iter().chain(&METHODS).find(|g| g.eq_ignore_ascii_case(name)).copied();
    // Groups hold headers for every request or for those of one method.
    let is_group = |name: &str, value: &Value| group(name).is_some() && (value.is_null() || value.is_object());
    let common = given.iter().find(|(name, _)| group(name) == Some("common")).map(|(_, v)| v);
    let defaults = if common.is_none_or(Value::is_object) { axios_defaults() } else { Slots::new() };
    let of_method = given.iter().find(|(name, _)| group(name) == Some(&method.to_lowercase())).map(|(_, v)| v);
    let grouped = [common, of_method].into_iter().flatten().filter_map(Value::as_object).flatten();
    for (name, value) in grouped.chain(given.iter().filter(|(name, value)| !is_group(name, value))) {
        let name = header_name(&own, name).unwrap_or(name).clone();
        own.insert(name, value.clone());
    }
    Ok((defaults, own))
}

fn is_form_type(content_type: &str) -> bool {
    content_type.contains("multipart/form-data")
}

/// The body axios makes of `data`, which can set the content type.
fn body_of(config: &Value, headers: &mut Map<String, Value>, bru: bool) -> Result<Option<Vec<u8>>, Error> {
    let kind = header_name(headers, "content-type").map_or(String::new(), |k| js::to_string(&headers[k]));
    let nesting = Nesting::new(config.get("formSerializer"));
    let refused = |why: String| Error::coded("ERR_BAD_REQUEST", why);
    let data = config.get("data");
    match data {
        // `bru.sendRequest` leaves text with a JSON content type alone.
        Some(Value::String(s)) if is_off(config, "transformRequest") || (bru && kind.contains("json")) => {
            Ok(Some(s.clone().into_bytes()).filter(|s| !s.is_empty()))
        }
        Some(v) if is_off(config, "transformRequest") && as_binary(v).is_none() => {
            if js::truthy(v) {
                Err(refused(NO_BODY.into()))
            } else {
                Ok(None)
            }
        }
        Some(fields @ (Value::Object(_) | Value::Array(_))) if as_binary(fields).is_none() => {
            if kind.contains("application/x-www-form-urlencoded") {
                Ok(Some(nesting.form(fields).into_bytes()).filter(|text| !text.is_empty()))
            } else if is_form_type(&kind) {
                // Truth values become text here, unlike in the forms of a collection.
                let text = |v: Value| if v.is_boolean() { js::to_string(&v).into() } else { v };
                let row = |(name, value)| json!({"type": "text", "name": name, "value": [text(value)]});
                let rows = nesting.pairs(fields).into_iter().map(row).collect();
                let mark = new_boundary();
                let name = header_name(headers, "content-type").cloned().unwrap_or_default();
                headers.insert(name, format!("multipart/form-data; boundary={mark}").into());
                let failed = |why: String| {
                    let name = if why.ends_with(" is not a function") { "TypeError" } else { "Error" };
                    Error { name, ..Error::new(why) }
                };
                multipart(&rows, "".as_ref(), &mark).map(|(form, _)| Some(form)).map_err(failed)
            } else {
                body_bytes(data, headers).map_err(refused)
            }
        }
        _ => body_bytes(data, headers).map_err(refused),
    }
}

pub const NO_BODY: &str = "Data after transformation must be a string, an ArrayBuffer, a Buffer, or a Stream";

/// Whether the config turns off one of the steps between the script and the wire.
fn is_off(config: &Value, step: &str) -> bool {
    config.get(step).is_some_and(|v| v.is_null() || v.as_array().is_some_and(Vec::is_empty))
}

/// What a script gets to see of an answer's body.
fn content(config: &Value, reply: &Reply) -> Result<Value, Error> {
    let kind = config.get("responseType").filter(|v| js::truthy(v)).map(js::to_string);
    if kind.as_deref() == Some("arraybuffer") {
        return Ok(json!({"type": "Buffer", "data": reply.body}));
    }
    let encoding = config.get("responseEncoding").map(js::to_string);
    let body = &reply.body[..];
    let text = match encoding.as_deref().unwrap_or("utf8").to_lowercase().as_str() {
        _ if body.is_empty() => String::new(),
        "utf8" | "utf-8" => String::from_utf8_lossy(body).into_owned(),
        "latin1" | "binary" => body.iter().copied().map(char::from).collect(),
        "ascii" => body.iter().map(|b| char::from(b & 0x7f)).collect(),
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => {
            let units: Vec<u16> = body.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
            String::from_utf16_lossy(&units)
        }
        "hex" => hex::encode(body),
        "base64" => base64::prelude::BASE64_STANDARD.encode(body),
        "base64url" => base64::prelude::BASE64_URL_SAFE_NO_PAD.encode(body),
        _ => {
            let word = encoding.unwrap_or_default();
            return Err(Error::of_type("ERR_UNKNOWN_ENCODING", format!("Unknown encoding: {word}")));
        }
    };
    let text = match text.strip_prefix('\u{feff}') {
        Some(rest) if encoding.is_none_or(|e| e == "utf8") => rest.to_string(),
        _ => text,
    };
    // Everything that looks like JSON is read as JSON, unless that was turned off.
    let is_on = |name: &str| config.get("transitional").and_then(|all| all.get(name)).is_none_or(js::truthy);
    let is_json = kind.as_deref() == Some("json");
    let wants_json = is_json || (kind.is_none() && is_on("forcedJSONParsing"));
    if text.is_empty() || !wants_json || is_off(config, "transformResponse") {
        return Ok(text.into());
    }
    match json::parse(&text) {
        Err(why) if is_json && !is_on("silentJSONParsing") => {
            Err(Error { name: "SyntaxError", ..Error::coded("ERR_BAD_RESPONSE", why) })
        }
        parsed => Ok(parsed.unwrap_or_else(|_| text.into())),
    }
}

/// The proxy that a config names for its request alone.
fn proxy_of(config: &Value, url: &Url) -> Result<Option<Proxy>, Error> {
    let Some(proxy) = config.get("proxy").filter(|p| p.is_object()) else { return Ok(None) };
    let of = |v: &Value, name: &str| v.get(name).filter(|v| js::truthy(v)).map_or(String::new(), js::to_string);
    let get = |name: &str| of(proxy, name);
    let is_plain = url.scheme() == "http";
    let login = match proxy.get("auth").filter(|a| js::truthy(a)) {
        _ if !get("username").is_empty() => Some(format!("{}:{}", get("username"), get("password"))),
        None => None,
        Some(Value::String(login)) => Some(login.clone()),
        Some(auth) if auth.is_object() || auth.is_array() => match (of(auth, "username"), of(auth, "password")) {
            (user, password) if user.is_empty() && password.is_empty() => {
                return Err(Error::coded("ERR_BAD_OPTION", "Invalid proxy authorization"))
            }
            (user, password) => Some(format!("{user}:{password}")),
        },
        Some(other) if is_plain => {
            let why = "The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object.";
            return Err(Error::of_type(http::BAD_TYPE, format!("{why} Received type {}", kind_of(other))));
        }
        Some(_) => None,
    };
    let is_text = |name: &str| proxy.get(name).is_none_or(|v| !js::truthy(v) || v.is_string());
    let no_text =
        |what: &str| Err(Error { name: "TypeError", ..Error::new(format!("{what}.includes is not a function")) });
    if !is_text("protocol") {
        return no_text(if is_plain { "proxyProtocol" } else { "rawProxyProtocol" });
    }
    if !is_plain && !(is_text("hostname") && is_text("host")) {
        return no_text("proxyHost");
    }
    let host = [get("hostname"), get("host"), "localhost".into()].into_iter().find(|h| !h.is_empty());
    let given = host.unwrap_or_default();
    let scheme = [get("protocol"), "http".into()].into_iter().find(|p| !p.is_empty()).unwrap_or_default();
    // A tunnel only asks whether it is `https`.
    let scheme = scheme.split(':').next().filter(|s| is_plain || *s == "https").unwrap_or("http");
    let host = if given.contains(':') && !given.starts_with('[') { format!("[{given}]") } else { given.clone() };
    let port = proxy.get("port").filter(|p| js::truthy(p));
    if is_plain && !matches!(scheme, "http" | "https") {
        return Err(Error { name: "AssertionError", ..Error::coded("ERR_ASSERTION", "protocol mismatch") });
    }
    let is_port = |p: &Value| (0.0..65536.0).contains(&number(p)) && number(p).fract() == 0.0;
    if let Some(port) = port.filter(|p| is_plain && !is_port(p)) {
        let why = format!("Port should be >= 0 and < 65536. Received type {}.", kind_of(port));
        return Err(Error { name: "RangeError", ..Error::coded("ERR_SOCKET_BAD_PORT", why) });
    }
    let uri = format!("{scheme}://{host}{}", port.map_or(String::new(), |p| format!(":{}", js::to_string(p))));
    // Without a tunnel the name is looked up as it is. A tunnel needs an address.
    let is_name = given.parse::<Ipv6Addr>().is_ok() || !given.contains(['/', '\\', '?', '#', '@', ':', '%', '[']);
    match parsed(&uri) {
        Ok(_) if is_name || !is_plain => Ok(Some(Proxy { uri, bypass: String::new(), login })),
        _ if is_plain => Err(Error::coded("ENOTFOUND", format!("getaddrinfo ENOTFOUND {given}"))),
        _ => Err(Error::of_type("ERR_INVALID_URL", uri)),
    }
}

/// A plain value as Node.js names it in its errors.
fn kind_of(v: &Value) -> String {
    match v {
        Value::Bool(b) => format!("boolean ({b})"),
        Value::String(s) => format!("string ('{s}')"),
        v => format!("number ({})", js::to_string(v)),
    }
}

/// The number that JavaScript compares with, as in `size > limit`.
fn number(value: &Value) -> f64 {
    match value {
        Value::Null | Value::Bool(false) => 0.0,
        Value::Bool(true) => 1.0,
        v => js::to_number(&js::to_string(v)),
    }
}

/// How long a request may take; nothing means as long as it needs.
pub fn timeout(v: Option<&Value>) -> Result<Option<Duration>, Error> {
    let Some(v) = v.filter(|v| js::truthy(v) && odd_number(v) != Some("NaN")) else { return Ok(None) };
    let Some(ms) = js::parse_int(&js::to_string(v)) else {
        return Err(Error::coded("ERR_BAD_OPTION_VALUE", "error trying to parse `config.timeout` to int"));
    };
    if ms < 0.0 {
        let rule = "It must be a non-negative finite number.";
        let message = format!("The value of \"msecs\" is out of range. {rule} Received {ms}");
        return Err(Error { name: "RangeError", ..Error::coded("ERR_OUT_OF_RANGE", message) });
    }
    Ok((ms > 0.0).then(|| Duration::from_secs_f64(ms.min(i32::MAX as f64) / 1000.0)))
}

fn login(user: &str, password: &str) -> String {
    format!("{}:{}", decode_component(user), decode_component(password))
}

/// The configuration that axios reports with a response or an error.
fn shown(config: &Value, method: &str, headers: Map<String, Value>, body: Option<&[u8]>) -> Value {
    let mut out = config.clone();
    let word = |v: &Value| if v.is_null() { String::new() } else { js::to_string(v) };
    let joined = |v: Value| match v {
        Value::Array(all) => all.iter().map(word).collect::<Vec<_>>().join(", ").into(),
        v => v,
    };
    out["headers"] = headers.into_iter().map(|(k, v)| (k, joined(v))).collect::<Map<_, _>>().into();
    out["method"] = method.to_lowercase().into();
    if let Some(body) = body {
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
pub fn send(config: &Value, network: &Network, bru: bool) -> Result<Value, Value> {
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
    // An error that comes before axios has anything to say about it.
    let thrown = |e: &Error| {
        let mut out = json!({"message": e.message});
        if bru {
            // Those from OpenSSL are not named in the stack.
            let code = e.code.filter(|code| !code.starts_with("ERR_OSSL_") && !code.starts_with("ERR_CRYPTO_"));
            let code = code.map_or(String::new(), |code| format!(" [{code}]"));
            out = json!({"name": e.name, "message": e.message, "stack": format!("{}{code}: {}", e.name, e.message)});
            if !e.earlier.is_empty() {
                out["opensslErrorStack"] = e.earlier.into();
            }
            if let ["error", _, library, _, reason] = e.message.split(':').collect::<Vec<_>>()[..] {
                (out["library"], out["reason"]) = (library.into(), reason.into());
            }
        }
        out.as_object_mut().map(|out| e.code.map(|code| out.insert("code".into(), code.into())));
        out
    };
    let transport = match bru {
        true => network.for_script(get("url"), Purpose::Script).map_err(|e| match e {
            Unusable::Address(uri) => invalid_url(&uri, true),
            Unusable::Because(e) => thrown(&e),
        })?,
        false => Transport {
            system: network.system.clone(),
            watch: network.watch.call(Purpose::Script),
            ..Transport::default()
        },
    };
    let http2 = config.get("httpVersion").filter(|v| number(v) != 1.0);
    let stream = config.get("responseType").filter(|v| *v == "stream");
    let socket = config.get("socketPath").filter(|v| js::truthy(v));
    let unknown = [("httpVersion", http2), ("responseType: stream", stream), ("socketPath", socket)];
    if let Some((name, _)) = unknown.iter().find(|(_, given)| given.is_some()) {
        return Err(thrown(&Error::new(format!("bruno-rs does not support the request option `{name}`"))));
    }
    let method = Some(get("method").to_uppercase()).filter(|m| !m.is_empty()).unwrap_or_else(|| "GET".into());
    let (defaults, mut headers) = headers_of(config, &method).map_err(|e| thrown(&e))?;
    let is_form = config.get("data").is_some_and(|d| (d.is_object() || d.is_array()) && as_binary(d).is_none())
        && header_name(&headers, "content-type").is_some_and(|k| is_form_type(&js::to_string(&headers[k])));
    let (body, refused) = match body_of(config, &mut headers, bru) {
        Err(e) if e.code.is_none() => return Err(thrown(&e)),
        Err(e) => (None, Some(e)),
        Ok(body) => (body, None),
    };
    // What axios reports of a request, without the headers that it adds after the step that failed.
    let config_before = |headers: &Map<String, Value>, added: &[&str]| {
        let mut all = outgoing_headers(&method, defaults.clone(), headers, body.as_deref());
        let is_later = |name: &str| added.iter().any(|n| n.eq_ignore_ascii_case(name));
        all.retain(|name, _| !is_later(name) || header_name(headers, name).is_some());
        shown(config, &method, all, body.as_deref())
    };
    let config_at_first = || config_before(&headers, &["User-Agent", "Content-Length", "Accept-Encoding"]);
    let auth = config.get("auth").filter(|a| js::truthy(a));
    let under_base = config.get("allowAbsoluteUrls") == Some(&Value::Bool(false));
    let address = full_address(get("baseURL"), get("url"), under_base)
        .map_err(|message| fail(message, "ERR_INVALID_URL", &config_at_first()))?;
    let url = Url::parse(&address).map_err(|_| {
        invalid_url(if config.get("url").is_some_and(Value::is_string) { &address } else { "undefined" }, bru)
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(fail(format!("Unsupported protocol {}:", url.scheme()), "ERR_BAD_REQUEST", &config_at_first()));
    }
    if let Some(e) = refused {
        return Err(failed(&e, &config_before(&headers, &["Content-Length", "Accept-Encoding"]), None));
    }
    let limit = |name: &str| config.get(name).map(|v| (number(v), js::to_string(v))).filter(|(most, _)| *most > -1.0);
    let size = body.as_ref().map_or(0, Vec::len) as f64;
    let is_too_large = limit("maxBodyLength").is_some_and(|(most, _)| size > most);
    let too_large =
        |config: &Value| Err(fail("Request body larger than maxBodyLength limit".into(), "ERR_BAD_REQUEST", config));
    if is_too_large && !is_form {
        return too_large(&config_before(&headers, &["Accept-Encoding"]));
    }
    if auth.is_some() || !url.username().is_empty() || url.password().is_some() {
        headers.retain(|name, _| !name.eq_ignore_ascii_case("authorization"));
    }
    let params = config.get("params").filter(|p| js::truthy(p));
    if params.is_some_and(|p| !p.is_object() && !p.is_array()) {
        let why = "target must be an object";
        let mut error = fail(why.into(), "ERR_BAD_REQUEST", &config_before(&headers, &["Accept-Encoding"]));
        if bru {
            let line = format!("TypeError: {why}");
            (error["name"], error["stack"]) = ("TypeError".into(), format!("{line}\nCaused by: {line}").into());
        }
        return Err(error);
    }
    let added = params.map(|p| query_string(p, config.get("paramsSerializer"))).filter(|added| !added.is_empty());
    let config = &config_before(&headers, &[]);
    // The size of a form shows only while it is sent.
    if is_too_large {
        return too_large(config);
    }
    let request = Request {
        target: added.map(|added| {
            let own = path_and_query(&url);
            format!("{own}{}{added}", if own.contains('?') { '&' } else { '?' })
        }),
        defaults,
        headers,
        body,
        is_form,
        is_strict: !bru,
        login: auth.map(|a| {
            let word = |k: &str| a.get(k).filter(|v| js::truthy(v)).map_or(String::new(), js::to_string);
            format!("{}:{}", word("username"), word("password"))
        }),
        timeout: timeout(config.get("timeout")).map_err(|e| failed(&e, config, None))?,
        redirects: match config.get("maxRedirects") {
            Some(v) if v.as_f64() == Some(0.0) => None,
            Some(v) if js::truthy(v) => Some(number(v)).filter(|most| !most.is_nan()).or(Some(f64::INFINITY)),
            _ => Some(REDIRECTS),
        },
        proxy: proxy_of(config, &url).map_err(|e| match e.code {
            Some("ERR_BAD_OPTION") => failed(&e, &json!({"proxy": config["proxy"]}), None),
            Some("ERR_INVALID_URL") => invalid_url(&e.message, bru),
            Some("ENOTFOUND") => failed(&e, config, None),
            Some("ERR_ASSERTION") if bru => {
                let mut out = thrown(&e);
                let scheme = config["proxy"]["protocol"].as_str().unwrap_or_default();
                out["actual"] = if scheme.contains(':') { scheme.into() } else { format!("{scheme}:").into() };
                let more = [("generatedMessage", json!(false)), ("expected", "http:".into())];
                for (key, value) in more.into_iter().chain([("operator", "==".into()), ("diff", "simple".into())]) {
                    out[key] = value;
                }
                out
            }
            _ => thrown(&e),
        })?,
        compressed: config.get("decompress") == Some(&Value::Bool(false)),
        ..Request::new(method, url)
    };
    let (method, host) = (request.method.clone(), host_with_port(&request.url));
    let start = Instant::now();
    let reply = request.send(&transport).map_err(|mut e| match e.code {
        Some(http::BAD_TOKEN | http::BAD_TYPE | http::BAD_TRAILER) => thrown(&e),
        Some("ECONNABORTED") => {
            let own = config.get("timeoutErrorMessage").filter(|v| js::truthy(v)).map(js::to_string);
            e.message = own.unwrap_or_else(|| format!("timeout of {}ms exceeded", js::to_string(&config["timeout"])));
            if js::get(config, "transitional.clarifyTimeoutError").is_some_and(js::truthy) {
                e.code = Some("ETIMEDOUT");
            }
            failed(&Error { name: "AxiosError", ..e }, config, None)
        }
        _ => failed(&e, config, None),
    })?;
    if let Some((_, most)) = limit("maxContentLength").filter(|(most, _)| reply.body.len() as f64 > *most) {
        return Err(fail(format!("maxContentLength size of {most} exceeded"), "ERR_BAD_RESPONSE", config));
    }
    let millis = start.elapsed().as_millis() as u64;
    let mut headers = reply.headers.clone();
    // In JSON, axios makes one text of a list.
    if let Some(cookies) = headers.get_mut("set-cookie") {
        *cookies = reply.set_cookies().collect::<Vec<_>>().join(", ").into();
    }
    let mut response = json!({
        "status": reply.status, "statusText": reply.reason, "headers": headers, "config": config,
        "request": {"method": method, "path": reply.target, "host": host},
        "data": null, "duration": millis, "responseTime": millis,
    });
    if let Some(e) = &reply.broken {
        response.as_object_mut().map(|all| all.shift_remove("data"));
        return Err(failed(e, config, Some(&response)));
    }
    response["data"] = content(config, &reply).map_err(|e| failed(&e, config, Some(&response)))?;
    let accepts_all = config.get("validateStatus").is_some_and(|v| !js::truthy(v));
    if accepts_all || (200..300).contains(&reply.status) {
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
        Some(
            "ECONNABORTED"
            | "ERR_BAD_REQUEST"
            | "ERR_BAD_RESPONSE"
            | "ERR_BAD_OPTION"
            | "ERR_BAD_OPTION_VALUE"
            | "ERR_INVALID_URL",
        ) if e.name == "Error" => {
            return ("AxiosError".into(), format!("AxiosError: {}", e.message));
        }
        _ => e.name.into(),
    };
    let line = format!("{name}: {}", e.message);
    let stack = match e.name {
        "AxiosError" => line,
        "AggregateError" => format!("{line}\nCaused by: {name} [{}]: ", e.code.unwrap_or_default()),
        _ => format!("{line}\nCaused by: {line}"),
    };
    (name, stack)
}

fn pick(v: &Value, keys: &[&str]) -> Value {
    keys.iter().filter_map(|k| Some((k.to_string(), v.get(*k)?.clone()))).collect::<Map<_, _>>().into()
}
