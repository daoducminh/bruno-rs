//! Sends a prepared request: cookies, redirects and per-request authentication.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use bruno_lang::js;
use serde_json::{Map, Value};
use url::Url;

use crate::address::{decode_component, same_origin};
use crate::cookies::Jar;
use crate::http::{self, outgoing_headers, Call, Headers, Reply, Transport};
use crate::prepare::{as_binary, header_name, resolve};
use crate::{auth, time};

pub const USER_AGENT: &str = "bruno-runtime/1.16.0";

pub struct Failure {
    pub message: String,
    pub sent: Headers,
}

pub struct Exchange {
    pub reply: Reply,
    pub sent: Headers,
    pub url: Url,
    pub millis: u64,
}

/// Request settings that decide how redirects are followed.
pub struct Redirects {
    pub follow: bool,
    pub limit: u64,
    pub forward_auth: bool,
}

pub struct Sender<'a> {
    pub transport: &'a Transport,
    /// `None` when cookies are turned off.
    pub cookies: Option<&'a Rc<RefCell<Jar>>>,
    pub redirects: Redirects,
    pub timeout: Option<Duration>,
    /// Default headers to leave out.
    pub omit: Vec<String>,
    /// Headers a script deleted.
    pub deleted: Vec<String>,
    pub ntlm: Option<Value>,
    pub aws: Option<Value>,
    pub digest: Option<Value>,
    pub edgegrid: Option<Value>,
    /// Why the body cannot be read to its end.
    pub broken: Option<String>,
}

/// The bytes of a request body.
/// Turns a request's data into bytes the way axios does, which can add a content type.
pub fn body_bytes(data: Option<&Value>, headers: &mut Map<String, Value>) -> Result<Option<Vec<u8>>, String> {
    let Some(data) = data else { return Ok(None) };
    if let Some(bytes) = as_binary(data) {
        return Ok(Some(bytes));
    }
    let kind = header_name(headers, "content-type").map(|k| &headers[k]).filter(|v| js::truthy(v)).map_or(String::new(), js::to_string);
    let text = match data {
        Value::Object(_) | Value::Array(_) if kind.contains("application/x-www-form-urlencoded") => crate::address::nested_form(data),
        Value::String(s) if kind.contains("application/json") && js::json_parse(s).is_some() => js::trim(s).to_string(),
        Value::String(s) if !kind.contains("application/json") => s.clone(),
        v if v.is_object() || v.is_array() || kind.contains("application/json") => {
            if header_name(headers, "content-type").is_none() {
                headers.insert("Content-Type".into(), "application/json".into());
            }
            js::json_stringify(v, 0)
        }
        v if js::truthy(v) => return Err("Data after transformation must be a string, an ArrayBuffer, a Buffer, or a Stream".into()),
        _ => String::new(),
    };
    Ok(Some(text.into_bytes()).filter(|t| !t.is_empty()))
}

/// A `multipart/form-data` body from the rows of the form.
pub fn multipart(rows: &[Value], collection: &Path, boundary: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut part = |name: &str, file: Option<&str>, kind: Option<&str>, content: &[u8]| {
        let file = file.map_or(String::new(), |f| format!("; filename=\"{f}\""));
        let kind = kind.map_or(String::new(), |k| format!("\r\nContent-Type: {k}"));
        out.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"{file}{kind}\r\n\r\n").bytes());
        out.extend(content);
        out.extend(b"\r\n");
    };
    for row in rows {
        let name = js::get_str(row, "name").unwrap_or_default();
        let kind = js::get_str(row, "contentType").filter(|k| !k.is_empty());
        let value = row.get("value").unwrap_or(&Value::Null);
        let values = value.as_array().map_or(std::slice::from_ref(value), Vec::as_slice);
        if js::get_str(row, "type") == Some("file") {
            for path in values.iter().filter_map(Value::as_str) {
                let path = resolve(collection, js::trim(path));
                let content = std::fs::read(&path).map_err(|e| crate::script::node_io_error(&e, "open", &path))?;
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                let guess = mime_guess::from_path(&path).first_raw().unwrap_or("application/octet-stream");
                part(name, Some(&file), Some(kind.unwrap_or(guess)), &content);
            }
        } else {
            values.iter().for_each(|v| part(name, None, kind, js::to_string(v).as_bytes()));
        }
    }
    out.extend(format!("--{boundary}--\r\n").bytes());
    Ok(out)
}

impl Sender<'_> {
    pub fn send(&self, request: &Value) -> Result<Exchange, Failure> {
        let fail = |message: String| Failure { message, sent: Vec::new() };
        let mut method = js::get_str(request, "method").filter(|m| !m.is_empty()).unwrap_or("GET").to_uppercase();
        let mut address = js::get_str(request, "url").unwrap_or_default().to_string();
        let mut headers = request.get("headers").and_then(Value::as_object).cloned().unwrap_or_default();
        headers.retain(|k, _| !self.deleted.iter().any(|d| d.eq_ignore_ascii_case(k)));
        let mut body = body_bytes(request.get("data"), &mut headers).map_err(fail)?;
        let gone = |name: &str| {
            let explicit = header_name(&headers, name).is_some_and(|k| !headers[k].is_null() && headers[k] != Value::Bool(false));
            let named = |list: &[String]| list.iter().any(|n| n.trim().eq_ignore_ascii_case(name));
            named(&self.deleted) || (named(&self.omit) && !explicit)
        };
        let omit_connection = gone("connection");
        let omit: Vec<String> = ["user-agent", "accept", "accept-encoding", "content-type", "content-length"]
            .into_iter()
            .filter(|n| gone(n))
            .map(str::to_string)
            .collect();

        let (mut hops, mut spent) = (0, Duration::ZERO);
        let (mut digest, mut sign) = (self.digest.as_ref(), true);
        loop {
            let url = Url::parse(&address).map_err(|_| fail("Invalid URL".into()))?;
            if !matches!(url.scheme(), "http" | "https") {
                return Err(fail(format!("Unsupported protocol {}:", url.scheme())));
            }
            let mut now = headers.clone();
            self.authorize(&mut now, &method, &url, body.as_deref(), request, sign)?;
            if let Some(line) = self.cookies.map(|c| c.borrow_mut().header(&address)).filter(|l| !l.is_empty()) {
                let name = header_name(&now, "cookie").cloned().unwrap_or_else(|| "cookie".into());
                now.insert(name, line.into());
            }
            let mut out = outgoing_headers(&method, &now, body.as_deref(), &omit, Some(USER_AGENT));
            if !url.username().is_empty() || url.password().is_some() {
                // A user in the URL replaces any other authentication.
                let login = format!("{}:{}", decode_component(url.username()), decode_component(url.password().unwrap_or_default()));
                http::basic_login(&mut out, &url, &login);
            }
            let shown = out.clone();
            let call = Call { method: method.clone(), url: address.clone(), headers: out, body: body.clone(), timeout: self.timeout, omit_connection };
            if let Some(message) = &self.broken {
                return Err(Failure { message: message.clone(), sent: http::streaming(&call, &url) });
            }
            let start = Instant::now();
            let (reply, sent) = self.exchange(call, &url).map_err(|(e, sent)| Failure { message: e.message, sent })?;
            spent += start.elapsed();

            let location = matches!(reply.status, 301..=303 | 307 | 308)
                .then(|| reply.header("location").filter(|l| !l.is_empty()).map(str::to_string))
                .flatten()
                .filter(|_| self.redirects.follow && hops < self.redirects.limit);
            let Some(location) = location else {
                let answer = digest.take().filter(|_| reply.status == 401).and_then(|c| self.answer_digest(c, &reply, &headers, &method, &url));
                if let Some(answer) = answer {
                    // The second attempt starts from what the first one sent.
                    headers = shown.into_iter().map(|(k, v)| (k, v.into())).collect();
                    headers.insert("Authorization".into(), answer.into());
                    continue;
                }
                let millis = (spent.as_secs_f64() * 1000.0).round() as u64;
                return Ok(Exchange { reply, sent, url, millis });
            };
            hops += 1;
            let next = if location.to_lowercase().starts_with("http://") || location.to_lowercase().starts_with("https://") {
                location
            } else {
                url.join(&location).map_err(|_| fail("Invalid URL".into()))?.to_string()
            };
            if let Some(jar) = self.cookies {
                save_cookies(jar, &address, &reply);
            }
            if reply.status <= 303 && method != "HEAD" {
                method = "GET".into();
                body = None;
                headers.retain(|k, _| !matches!(k.as_str(), "content-length" | "Content-Length" | "content-type" | "Content-Type"));
            }
            if !same_origin(&address, &next) {
                sign = false;
                headers.retain(|k, _| !k.to_lowercase().starts_with("x-amz-"));
                if !self.redirects.forward_auth {
                    headers.retain(|k, _| !matches!(k.to_lowercase().as_str(), "authorization" | "proxy-authorization"));
                }
            }
            address = next;
        }
    }

    fn authorize(&self, headers: &mut Map<String, Value>, method: &str, url: &Url, body: Option<&[u8]>, request: &Value, sign: bool) -> Result<(), Failure> {
        if let Some(config) = &self.edgegrid {
            let mut view = request.clone();
            view["url"] = url.as_str().into();
            view["method"] = method.into();
            view["headers"] = headers.clone().into();
            let value = auth::edgegrid(config, &view).map_err(|message| {
                eprintln!("EdgeGrid signing error: {message}");
                Failure { message, sent: Vec::new() }
            })?;
            headers.insert("Authorization".into(), value.into());
        }
        if let Some(config) = self.aws.as_ref().filter(|_| sign) {
            let known = outgoing_headers(method, headers, None, &["accept-encoding".into()], None);
            for (name, value) in auth::aws(config, method, url, &known, body.unwrap_or_default(), time::now_ms()) {
                let name = header_name(headers, &name).cloned().unwrap_or(name);
                headers.insert(name, value.into());
            }
        }
        Ok(())
    }

    fn answer_digest(&self, config: &Value, reply: &Reply, headers: &Map<String, Value>, method: &str, url: &Url) -> Option<String> {
        let challenge = reply.header("www-authenticate").filter(|c| c.to_lowercase().contains("digest"))?;
        if header_name(headers, "authorization").is_some() {
            return None;
        }
        println!("Processing Digest Authentication Challenge\n{challenge}");
        auth::digest(config, method, url, challenge, None, &mut |line| println!("{line}"))
    }

    /// One request and its answer, plus the extra steps NTLM needs on the same connection.
    fn exchange(&self, mut call: Call, url: &Url) -> Result<(Reply, Headers), (http::Error, Headers)> {
        let Some(config) = &self.ntlm else { return self.transport.call(&call, url) };
        let mut connection = self.transport.connect(url, self.timeout).map_err(|e| (e, Vec::new()))?;
        let mut last = connection.send(&call, url)?;
        for _ in 0..2 {
            let challenge = last.0.header("www-authenticate").unwrap_or_default().to_string();
            if last.0.status != 401 || !challenge.contains("NTLM") {
                break;
            }
            let hello = challenge.len() < 50;
            let machine = hostname::get().unwrap_or_default().to_string_lossy().into_owned();
            let answer = if hello { Ok(auth::ntlm_hello(config, &machine)) } else { auth::ntlm_answer(config, &challenge, &machine, None, time::now_ms()) };
            let answer = answer.map_err(|e| (http::Error::new(e), Vec::new()))?;
            call.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
            call.headers.push(("Authorization".into(), answer));
            if !hello {
                call.headers.push(("X-retry".into(), "false".into()));
            }
            if last.0.header("connection").is_some_and(|c| c.eq_ignore_ascii_case("close")) {
                connection = self.transport.connect(url, self.timeout).map_err(|e| (e, Vec::new()))?;
            }
            last = connection.send(&call, url)?;
            if !hello {
                break;
            }
        }
        Ok(last)
    }
}

pub fn save_cookies(jar: &RefCell<Jar>, url: &str, reply: &Reply) {
    for cookie in reply.set_cookies().filter(|c| !c.is_empty()) {
        jar.borrow_mut().save(url, cookie);
    }
}
