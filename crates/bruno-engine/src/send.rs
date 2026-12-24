//! Sends a prepared request: cookies, redirects and per-request authentication.

use std::path::Path;
use std::time::{Duration, Instant};

use bruno_core::regex;
use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::Url;

use crate::address::{decode_component, same_origin, Nesting};
use crate::axios::header_lines;
use crate::cookies::SharedJar;
use crate::files::{self, resolve};
use crate::http::{self, lines, outgoing_headers, Call, Headers, Reply, Slots};
use crate::inspect::Thrown;
use crate::network::Transport;
use crate::request::{as_binary, header_name};
use crate::watch::Watch;
use crate::{auth, style, time};

/// What the original calls itself.
pub const USER_AGENT: &str = "bruno-runtime/1.16.0";

/// The headers every request starts from.
fn defaults(agent: &str) -> Slots {
    let mut slots = http::axios_defaults();
    slots.push(("User-Agent".into(), Some(agent.into())));
    slots
}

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
    /// What the program calls itself.
    pub agent: &'a str,
    /// Where the cookies come from, unless none are sent.
    pub sent_cookies: Option<&'a SharedJar>,
    /// Where the cookies of the servers go, unless none are kept.
    pub kept_cookies: Option<&'a SharedJar>,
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
    /// The body is a form.
    pub is_form: bool,
    /// Why the body cannot be read to its end.
    pub broken: Option<Broken>,
}

/// Turns a request's data into bytes the way axios does, which can add a content type.
pub fn body_bytes(data: Option<&Value>, headers: &mut Map<String, Value>) -> Result<Option<Vec<u8>>, String> {
    let Some(data) = data else { return Ok(None) };
    if let Some(bytes) = as_binary(data) {
        return Ok(Some(bytes));
    }
    let kind = header_name(headers, "content-type")
        .map(|k| &headers[k])
        .filter(|v| js::truthy(v))
        .map_or(String::new(), js::to_string);
    let text = match data {
        Value::Object(_) | Value::Array(_) if kind.contains("application/x-www-form-urlencoded") => {
            Nesting::new(None).form(data)
        }
        Value::String(s) if kind.contains("application/json") && js::json_parse(s).is_some() => js::trim(s).to_string(),
        Value::String(s) if !kind.contains("application/json") => s.clone(),
        v if v.is_object() || v.is_array() || kind.contains("application/json") => {
            if header_name(headers, "content-type").is_none() {
                headers.insert("Content-Type".into(), "application/json".into());
            }
            js::json_stringify(v, 0)
        }
        v if js::truthy(v) => return Err(crate::axios::NO_BODY.into()),
        _ => String::new(),
    };
    Ok(Some(text.into_bytes()).filter(|t| !t.is_empty()))
}

/// The content type of an uploaded file. A name without a dot counts as an extension itself.
fn type_of_file(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or(name, |(_, extension)| extension).to_lowercase();
    let mut types = include_str!("../js/mime.types").lines().map(|line| line.split(' '));
    types
        .find_map(|mut words| words.next().filter(|_| words.any(|e| e == extension)))
        .unwrap_or("application/octet-stream")
}

/// A line that is in no form by chance, like that of the `form-data` package.
pub fn new_boundary() -> String {
    format!("{}{}", "-".repeat(26), hex::encode(rand::random::<[u8; 12]>()))
}

/// Why a form cannot be sent to its end.
pub enum Broken {
    /// A value that no stream takes, noticed before anything is sent.
    Value(String),
    /// A file that cannot be read, noticed after the headers. They have the size of the form,
    /// unless a file is missing.
    File { why: Thrown, size: Option<u64> },
}

/// A `multipart/form-data` body from the rows of the form, and what goes wrong when it is sent.
/// The errors are those of the `form-data` package.
pub fn multipart(data: &Value, collection: &Path, boundary: &str) -> Result<(Vec<u8>, Option<Broken>), String> {
    let mut out = Vec::new();
    let mut broken = None;
    let mut unread = Some(0);
    let mut part = |row: &Value, file: Option<&str>, content: &[u8]| {
        let word = |k: &str| row.get(k).map_or("undefined".into(), js::to_string);
        let quoted = |s: &str| s.replace('\r', "%0D").replace('\n', "%0A").replace('"', "%22");
        let kind = row.get("contentType").filter(|k| js::truthy(k)).map(js::to_string);
        let kind =
            kind.or(file.map(|f| type_of_file(f).into())).map_or(String::new(), |k| format!("\r\nContent-Type: {k}"));
        let file = file.map_or(String::new(), |f| format!("; filename=\"{}\"", quoted(f)));
        out.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"{file}{kind}\r\n\r\n",
                quoted(&word("name"))
            )
            .bytes(),
        );
        out.extend(content);
        out.extend(b"\r\n");
    };
    let rows: Vec<&Value> = match data {
        Value::Array(rows) => rows.iter().collect(),
        Value::Object(rows) => rows.values().collect(),
        _ => Vec::new(),
    };
    for row in rows {
        let value = row.get("value");
        match (js::get_str(row, "type"), value) {
            (Some("text"), None) => part(row, None, b"undefined"),
            (Some("text"), Some(value)) => {
                for one in value.as_array().map_or(std::slice::from_ref(value), Vec::as_slice) {
                    match one {
                        Value::Array(_) => return Err("Arrays are not supported.".into()),
                        Value::Object(_) => return Err("source.on is not a function".into()),
                        Value::Bool(_) => {
                            let what =
                                "The \"chunk\" argument must be of type string or an instance of Buffer or Uint8Array.";
                            broken.get_or_insert_with(|| {
                                Broken::Value(format!("{what} Received {}", js::received(Some(one))))
                            });
                        }
                        one => part(row, None, js::to_string(one).as_bytes()),
                    }
                }
            }
            (Some("file"), Some(paths)) if js::truthy(paths) => {
                for path in paths.as_array().ok_or("filePaths.forEach is not a function")? {
                    let path = match path {
                        Value::String(path) => resolve(collection, js::trim(path)),
                        Value::Null => return Err("Cannot read properties of null (reading 'trim')".into()),
                        _ => return Err("filePath.trim is not a function".into()),
                    };
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let content = files::read(&path).or_else(|why| {
                        if name.contains('\0') {
                            return Err(why.message);
                        }
                        unread = unread.zip(std::fs::metadata(&path).ok()).map(|(sum, file)| sum + file.len());
                        broken.get_or_insert(Broken::File { why, size: None });
                        Ok(Vec::new())
                    })?;
                    part(row, Some(&name), &content);
                }
            }
            _ => {}
        }
    }
    if !out.is_empty() {
        out.extend(format!("--{boundary}--\r\n").bytes());
    }
    if let Some(Broken::File { size, .. }) = &mut broken {
        *size = unread.map(|unread| unread + out.len() as u64);
    }
    Ok((out, broken))
}

impl Sender<'_> {
    pub fn send(&self, request: &Value) -> Result<Exchange, Failure> {
        let fail = |message: String| Failure { message, sent: Vec::new() };
        let mut method = js::get_str(request, "method").filter(|m| !m.is_empty()).unwrap_or("GET").to_uppercase();
        let mut address = js::get_str(request, "url").unwrap_or_default().to_string();
        let mut headers = request.get("headers").and_then(Value::as_object).cloned().unwrap_or_default();
        headers.retain(|k, _| !self.deleted.iter().any(|d| d.eq_ignore_ascii_case(k)));
        // axios reads a name with a colon as a whole header, and sets it instead.
        for (name, value) in self.omit.iter().chain(&self.deleted).flat_map(|name| header_lines(&name.to_lowercase())) {
            let is_default = defaults(self.agent).iter().any(|(k, v)| v.is_some() && k.eq_ignore_ascii_case(&name));
            if !is_default && header_name(&headers, &name).is_none() {
                headers.insert(name, value);
            }
        }
        let gone = |name: &str| {
            let explicit =
                header_name(&headers, name).is_some_and(|k| !headers[k].is_null() && headers[k] != Value::Bool(false));
            let named = |list: &[String]| list.iter().any(|n| n.trim().eq_ignore_ascii_case(name));
            named(&self.deleted) || (named(&self.omit) && !explicit)
        };
        let omit_connection = gone("connection");
        let omit: Vec<&str> = ["user-agent", "accept", "accept-encoding", "content-type", "content-length"]
            .into_iter()
            .filter(|n| gone(n))
            .collect();
        let has_type = header_name(&headers, "content-type").is_some();
        let mut body = body_bytes(request.get("data"), &mut headers).map_err(fail)?;
        if !has_type && omit.contains(&"content-type") {
            headers.shift_remove("Content-Type");
        }

        let (mut hops, mut spent) = (0, Duration::ZERO);
        let (mut digest, mut aws, mut ntlm) = (self.digest.as_ref(), self.aws.as_ref(), self.ntlm.as_ref());
        // The headers of the first AWS signature, which the following ones start from.
        let mut unsigned: Option<Map<String, Value>> = None;
        loop {
            if let Some(config) = &self.edgegrid {
                // The signature covers the headers that axios has by then. One without a value counts as the word for it.
                let mut known = headers.clone();
                for (name, value) in
                    [("accept", http::ACCEPT), ("content-type", "undefined"), ("user-agent", self.agent)]
                {
                    if header_name(&known, name).is_none() {
                        known.insert(name.into(), value.into());
                    }
                }
                let view = json!({ "url": address, "method": method, "headers": known, "data": request.get("data") });
                let value = auth::edgegrid(config, &view).map_err(|why| {
                    let watch = &self.transport.watch;
                    watch.warn(&format!("EdgeGrid signing error: {}", why.show(watch.errors())));
                    fail(why.message)
                })?;
                headers.insert("Authorization".into(), value.into());
            }
            let url = Url::parse(&address).map_err(|_| fail("Invalid URL".into()))?;
            match url.scheme() {
                "http" | "https" => {}
                // axios lets this one pass, Node.js does not.
                "file" => return Err(fail("Protocol \"file:\" not supported. Expected \"http:\"".into())),
                scheme => return Err(fail(format!("Unsupported protocol {scheme}:"))),
            }
            if let Some(config) = aws {
                headers = unsigned.get_or_insert_with(|| headers.clone()).clone();
                let mut known = outgoing_headers(&method, defaults(self.agent), &headers, None);
                // This one comes later.
                known.retain(|k, _| k != "Accept-Encoding" || headers.contains_key(k));
                let known = lines(&known).map_err(|e| fail(e.message))?;
                for (name, value) in
                    auth::aws(config, &method, &address, &known, body.as_deref().unwrap_or_default(), time::now_ms())
                        .map_err(fail)?
                {
                    let name = header_name(&headers, &name).cloned().unwrap_or(name);
                    headers.insert(name, value.into());
                }
            }
            let line = self.sent_cookies.map(|c| c.lock().header(&address)).transpose().map_err(fail)?;
            if let Some(line) = line.filter(|l| !l.is_empty()) {
                let name = header_name(&headers, "cookie").cloned().unwrap_or_else(|| "cookie".into());
                headers.insert(name, line.into());
            }
            for name in &omit {
                if header_name(&headers, name).is_none() {
                    headers.insert(name.to_string(), Value::Null);
                }
            }
            // Another request for the same call starts from what this one sends.
            headers = outgoing_headers(&method, defaults(self.agent), &headers, body.as_deref());
            let mut out = lines(&headers).map_err(|e| fail(e.message))?;
            let has_user = !url.username().is_empty() || url.password().is_some();
            if has_user {
                // A user in the URL replaces any other authentication.
                headers.retain(|k, _| !k.eq_ignore_ascii_case("authorization"));
                let login = format!(
                    "{}:{}",
                    decode_component(url.username()),
                    decode_component(url.password().unwrap_or_default())
                );
                http::basic_login(&mut out, &url, &login);
            }
            let call = Call {
                method: method.clone(),
                headers: out,
                body: body.clone(),
                timeout: self.timeout,
                is_form: self.is_form,
                omit_connection,
                ..Call::default()
            };
            match &self.broken {
                Some(Broken::Value(message)) => return Err(fail(message.clone())),
                Some(Broken::File { why, size }) => {
                    return Err(Failure { message: why.message.clone(), sent: http::announced(&call, &url, *size) })
                }
                None => {}
            }
            let start = Instant::now();
            let (reply, sent) =
                self.exchange(ntlm, call, &url).map_err(|(e, sent)| Failure { message: e.message, sent })?;
            spent += start.elapsed();

            let location = matches!(reply.status, 301..=303 | 307 | 308)
                .then(|| reply.header("location").filter(|l| !l.is_empty()).map(str::to_string))
                .flatten()
                .filter(|_| self.redirects.follow && hops < self.redirects.limit);
            let Some(location) = location else {
                let refused = digest.take().filter(|_| reply.status == 401);
                let watch = &self.transport.watch;
                let answer = refused.map(|c| answer_digest(c, &reply, &headers, &method, &address, watch));
                if let Some(answer) = answer.transpose().map_err(fail)?.flatten() {
                    let name = header_name(&headers, "authorization").cloned();
                    headers.insert(name.unwrap_or_else(|| "Authorization".into()), answer.into());
                    continue;
                }
                if reply.broken.is_some() {
                    return Err(Failure { message: http::UNREADABLE.into(), sent });
                }
                let millis = (spent.as_secs_f64() * 1000.0).round() as u64;
                return Ok(Exchange { reply, sent, url, millis });
            };
            hops += 1;
            let next =
                if location.to_lowercase().starts_with("http://") || location.to_lowercase().starts_with("https://") {
                    location
                } else {
                    url.join(&location).map_err(|_| fail("Invalid URL".into()))?.to_string()
                };
            if let Some(jar) = self.kept_cookies {
                save_cookies(jar, &address, &reply).map_err(fail)?;
            }
            if reply.status <= 303 && method != "HEAD" {
                method = "GET".into();
                body = None;
                headers.retain(|k, _| {
                    !matches!(k.as_str(), "content-length" | "Content-Length" | "content-type" | "Content-Type")
                });
            }
            let same = same_origin(&address, &next);
            // NTLM goes on only after a request that needed it.
            let negotiated = sent
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("authorization") && regex!(r"(?i)^\s*NTLM(\s|$)").is_match(v));
            ntlm = ntlm.filter(|_| negotiated && (same || self.redirects.forward_auth));
            if !same {
                aws = None;
                headers.retain(|k, _| !k.to_lowercase().starts_with("x-amz-"));
                if !self.redirects.forward_auth {
                    headers
                        .retain(|k, _| !matches!(k.to_lowercase().as_str(), "authorization" | "proxy-authorization"));
                }
            }
            address = next;
        }
    }

    /// One request and its answer, plus the extra steps NTLM needs on the same connection.
    fn exchange(
        &self,
        ntlm: Option<&Value>,
        mut call: Call,
        url: &Url,
    ) -> Result<(Reply, Headers), (http::Error, Headers)> {
        let Some(config) = ntlm else { return self.transport.call(&call, url) };
        self.transport.check(&call, url).map_err(|e| (e, Vec::new()))?;
        let connect = |call: &Call| {
            let unreached = |e: http::Error| (e.clone(), self.transport.unreached(&e, call, url));
            self.transport.connect(url, self.timeout).map_err(unreached)
        };
        let mut connection = connect(&call)?;
        let mut last = connection.send(&call, url)?;
        for _ in 0..2 {
            let challenge = last.0.header("www-authenticate").unwrap_or_default().to_string();
            if last.0.status != 401 || !challenge.contains("NTLM") {
                break;
            }
            let hello = challenge.len() < 50;
            let machine = hostname::get().unwrap_or_default().to_string_lossy().into_owned();
            let answer = if hello {
                Ok(auth::ntlm_hello(config, &machine))
            } else {
                auth::ntlm_answer(config, &challenge, &machine, None, time::now_ms())
            };
            let answer = answer.map_err(|e| (http::Error::new(e), Vec::new()))?;
            call.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
            call.headers.push(("Authorization".into(), answer));
            if !hello {
                call.headers.push(("X-retry".into(), "false".into()));
            }
            if last.0.header("connection").is_some_and(|c| c.eq_ignore_ascii_case("close")) {
                connection = connect(&call)?;
            }
            last = connection.send(&call, url)?;
            if !hello {
                break;
            }
        }
        Ok(last)
    }
}

/// The `Authorization` header for the next try, if the server asked for one of this kind.
fn answer_digest(
    config: &Value,
    reply: &Reply,
    headers: &Map<String, Value>,
    method: &str,
    url: &str,
    watch: &Watch,
) -> Result<Option<String>, String> {
    let Some(challenge) = reply.header("www-authenticate") else { return Ok(None) };
    // A header counts in these two spellings only.
    if ["Authorization", "authorization"].iter().any(|name| headers.get(*name).is_some_and(js::truthy)) {
        return Ok(None);
    }
    auth::digest(config, method, url, challenge, None, &mut |values| {
        // The original prints these steps.
        if !watch.is_on() {
            style::log(values)
        }
    })
}

pub fn save_cookies(jar: &SharedJar, url: &str, reply: &Reply) -> Result<(), String> {
    reply.set_cookies().filter(|c| !c.is_empty()).try_for_each(|cookie| jar.lock().save(url, cookie))
}
