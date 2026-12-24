//! A small HTTP/1.1 client that puts exactly the bytes Bruno does on the wire.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use base64::prelude::{Engine, BASE64_STANDARD as B64};
use bruno_core::regex;
use bruno_lang::js;
use serde_json::{Map, Value};
use url::{Host, Url};

use crate::address::{host_with_port, path_and_query};
use crate::tls::{self, ReadWrite as Stream};

#[derive(Debug, Clone)]
pub struct Error {
    /// The class of the error that Node.js throws.
    pub name: &'static str,
    pub message: String,
    pub code: Option<&'static str>,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error { name: "Error", message: message.into(), code: None }
    }
    pub fn coded(code: &'static str, message: impl Into<String>) -> Self {
        Error { code: Some(code), ..Error::new(message) }
    }
    pub fn of_type(code: &'static str, message: impl Into<String>) -> Self {
        Error { name: "TypeError", ..Error::coded(code, message) }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

pub type Headers = Vec<(String, String)>;

#[derive(Clone, Default, Debug)]
pub struct Proxy {
    /// Empty when the settings name no protocol or no host.
    pub uri: String,
    /// Hosts that are reached directly.
    pub bypass: String,
}

/// A client certificate, as PEM files or as one pfx file.
#[derive(Clone, Default, Debug)]
pub struct Identity {
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    pub pfx: Option<PathBuf>,
    pub passphrase: String,
    /// What Node.js says about a path that is not a text.
    pub no_path: Option<String>,
}

/// Why a request cannot begin.
pub enum Unusable {
    /// Which files of its client certificate cannot be read, and why.
    Certificate(&'static str, String),
    /// What is wrong with the proxy.
    Proxy(String),
    /// The address of the proxy, which is not a URL.
    Address(String),
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Unusable::Certificate(files, why) => write!(f, "Error reading {files} file: {why}"),
            Unusable::Proxy(why) => f.write_str(why),
            Unusable::Address(_) => f.write_str("Invalid URL"),
        }
    }
}

/// How connections are made: trust, client certificates and proxies.
#[derive(Clone, Default, Debug)]
pub struct Transport {
    pub insecure: bool,
    pub ca_file: Option<PathBuf>,
    pub ignore_truststore: bool,
    /// The client certificate of this request, see `starting_at`.
    pub identity: Option<Identity>,
    /// Client certificates by domain; `*` in a domain matches anything.
    pub identities: Vec<(String, Identity)>,
    pub proxy: Option<Proxy>,
    /// Proxies from the environment: for http, for https, and the no_proxy list.
    pub system: Option<(Option<String>, Option<String>, String)>,
}

#[derive(Clone, Default)]
pub struct Call {
    pub method: String,
    /// The path and query, if they are not those of the address.
    pub target: Option<String>,
    /// Where to connect, if not to the host of the address.
    pub via: Option<Url>,
    pub headers: Headers,
    pub body: Option<Vec<u8>>,
    pub timeout: Option<Duration>,
    /// Leaves out the `Connection` header.
    pub omit_connection: bool,
    /// Leaves a compressed reply as it is.
    pub compressed: bool,
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub reason: String,
    pub version: String,
    /// Lowercase names; `set-cookie` is always a list.
    pub headers: Map<String, Value>,
    pub body: Vec<u8>,
    /// The path and query that were asked for.
    pub target: String,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.as_str()
    }
    pub fn set_cookies(&self) -> impl Iterator<Item = &str> {
        self.headers.get("set-cookie").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
    }
}

/// A proxy's refusal to open a tunnel, which stands in for the server's answer.
struct Refusal {
    head: io::Cursor<Vec<u8>>,
    rest: Box<dyn Stream>,
}

impl Read for Refusal {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.head.read(buf)? {
            0 => self.rest.read(buf),
            n => Ok(n),
        }
    }
}

impl Write for Refusal {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An open connection that can carry several exchanges.
pub struct Connection {
    stream: BufReader<Box<dyn Stream>>,
    socket: TcpStream,
    deadline: Option<(Instant, Duration)>,
    /// Requests to a plain HTTP proxy name the whole URL.
    absolute: bool,
    proxy_auth: Option<String>,
}

pub fn default_port(scheme: &str) -> u16 {
    if scheme == "https" {
        443
    } else {
        80
    }
}

/// The `no_proxy` rules of the `proxy-from-env` package.
pub fn should_use_proxy(url: &Url, bypass: &str) -> bool {
    if bypass == "*" {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    let port = url.port().unwrap_or(default_port(url.scheme()));
    bypass.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|s| !s.is_empty()).all(|rule| {
        let (name, rule_port) = match rule.rsplit_once(':') {
            Some((n, p)) if !n.is_empty() && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
                (n, p.parse().unwrap_or(0))
            }
            _ => (rule, 0),
        };
        if rule_port != 0 && rule_port != port {
            return true;
        }
        if !name.starts_with(['.', '*']) {
            return host != name;
        }
        !host.ends_with(name.strip_prefix('*').unwrap_or(name))
    })
}

impl Transport {
    /// The first certificate whose domain matches an `https` URL.
    pub fn identity_for(&self, url: &str) -> Option<&Identity> {
        let matches = |domain: &str| {
            let pattern = domain.split('*').map(regex::escape).collect::<Vec<_>>().join(".*");
            regex::Regex::new(&format!("^https://{pattern}")).is_ok_and(|r| r.is_match(url))
        };
        self.identities.iter().find(|(domain, _)| matches(domain)).map(|(_, i)| i)
    }

    /// The transport for a request that begins at `url`. Redirects keep its client certificate.
    pub fn starting_at(&self, url: &str) -> Result<Transport, Unusable> {
        let identity = self.identity_for(url).cloned();
        if let Some(Identity { cert, key, pfx, no_path, .. }) = &identity {
            let files = if pfx.is_some() { "pfx" } else { "cert/key" };
            let unread = |f: &PathBuf| Some(crate::files::node_io_error(&std::fs::read(f).err()?, "open", f));
            if let Some(why) = no_path.clone().or_else(|| [cert, key, pfx].into_iter().flatten().find_map(unread)) {
                return Err(Unusable::Certificate(files, why));
            }
        }
        if let Ok(target) = Url::parse(url) {
            let uri = self.proxy_for(&target).filter(|uri| Url::parse(uri).is_err());
            let name = if target.scheme() == "https" { "https_proxy" } else { "http_proxy" };
            match (uri, &self.proxy) {
                (None, _) => {}
                (Some(_), None) => return Err(Unusable::Proxy(format!("Invalid system {name}"))),
                (Some(uri), _) if uri.is_empty() => {
                    return Err(Unusable::Proxy(
                        "Proxy protocol and hostname are required when proxy is enabled".into(),
                    ))
                }
                (Some(uri), _) => return Err(Unusable::Address(uri)),
            }
        }
        Ok(Transport { identity, ..self.clone() })
    }

    fn proxy_for(&self, url: &Url) -> Option<String> {
        if let Some(p) = &self.proxy {
            return should_use_proxy(url, &p.bypass).then(|| p.uri.clone());
        }
        let (http, https, none) = self.system.as_ref()?;
        let uri = if url.scheme() == "https" { https } else { http };
        uri.clone().filter(|_| should_use_proxy(url, none))
    }

    pub fn connect(&self, url: &Url, timeout: Option<Duration>) -> Result<Connection, Error> {
        let deadline = timeout.map(|t| (Instant::now() + t, t));
        let secure = url.scheme() == "https";
        let host = url.host_str().unwrap_or_default().to_string();
        let port = url.port().unwrap_or(default_port(url.scheme()));
        let Some(uri) = self.proxy_for(url) else {
            let socket = dial(url.host().map(|h| h.to_owned()), &host, port, deadline)?;
            let clone = clone_socket(&socket)?;
            let stream: Box<dyn Stream> =
                if secure { tls::wrap(self, &host, Box::new(socket))? } else { Box::new(socket) };
            return Ok(Connection {
                stream: BufReader::new(stream),
                socket: clone,
                deadline,
                absolute: false,
                proxy_auth: None,
            });
        };
        let proxy = Url::parse(&uri).map_err(|_| Error::new("Invalid URL"))?;
        let proxy_host = proxy.host_str().unwrap_or_default().to_string();
        let socks = proxy.scheme().starts_with("socks");
        let proxy_port = proxy.port().unwrap_or(if socks { 1080 } else { default_port(proxy.scheme()) });
        let decode = crate::address::decode_component;
        let (user, password) = (decode(proxy.username()), decode(proxy.password().unwrap_or_default()));
        let mut socket = dial(proxy.host().map(|h| h.to_owned()), &proxy_host, proxy_port, deadline)?;
        let clone = clone_socket(&socket)?;
        if socks {
            socks_handshake(&mut socket, proxy.scheme(), &user, &password, &host, port)?;
            let stream: Box<dyn Stream> =
                if secure { tls::wrap(self, &host, Box::new(socket))? } else { Box::new(socket) };
            return Ok(Connection {
                stream: BufReader::new(stream),
                socket: clone,
                deadline,
                absolute: false,
                proxy_auth: None,
            });
        }
        let auth = credentials(&proxy);
        let mut stream: Box<dyn Stream> =
            if proxy.scheme() == "https" { tls::wrap(self, &proxy_host, Box::new(socket))? } else { Box::new(socket) };
        if secure {
            let line = auth.map_or(String::new(), |a| format!("Proxy-Authorization: {a}\r\n"));
            let hello = format!(
                "CONNECT {host}:{port} HTTP/1.1\r\n{line}Host: {host}:{port}\r\nProxy-Connection: close\r\n\r\n"
            );
            stream.write_all(hello.as_bytes()).and_then(|()| stream.flush()).map_err(|e| io_error(&e, deadline))?;
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") {
                match stream.read(&mut byte) {
                    Ok(0) => return Err(Error::new("Proxy connection ended before receiving CONNECT response")),
                    Ok(_) => head.push(byte[0]),
                    Err(e) => return Err(io_error(&e, deadline)),
                }
            }
            let opened = String::from_utf8_lossy(&head).split(' ').nth(1) == Some("200");
            let stream: Box<dyn Stream> = if opened {
                tls::wrap(self, &host, stream)?
            } else {
                Box::new(Refusal { head: io::Cursor::new(head), rest: stream })
            };
            return Ok(Connection {
                stream: BufReader::new(stream),
                socket: clone,
                deadline,
                absolute: false,
                proxy_auth: None,
            });
        }
        Ok(Connection { stream: BufReader::new(stream), socket: clone, deadline, absolute: true, proxy_auth: auth })
    }
}

impl Transport {
    /// Opens a connection for a single exchange.
    pub fn call(&self, call: &Call, url: &Url) -> Result<(Reply, Headers), (Error, Headers)> {
        check(call, url).map_err(|e| (e, Headers::new()))?;
        match self.connect(call.via.as_ref().unwrap_or(url), call.timeout) {
            Ok(mut connection) => connection.send(call, url),
            Err(e) => {
                // What would have been sent is shown even when nobody answered.
                let proxy = self.proxy_for(url).filter(|p| url.scheme() == "http" && !p.starts_with("socks"));
                let auth = proxy.as_deref().and_then(|p| Url::parse(p).ok()).and_then(|p| credentials(&p));
                Err((e, masked(complete(call, url, proxy.is_some(), auth.as_deref()))))
            }
        }
    }
}

/// The `Proxy-Authorization` value for a proxy address with a user.
pub fn credentials(proxy: &Url) -> Option<String> {
    let decode = crate::address::decode_component;
    let pair = format!("{}:{}", decode(proxy.username()), decode(proxy.password().unwrap_or_default()));
    (!proxy.username().is_empty() || proxy.password().is_some()).then(|| format!("Basic {}", B64.encode(pair)))
}

/// Adds one more header line to those that were read before.
pub fn collect(out: &mut Map<String, Value>, name: String, value: &str) {
    const ONCE: &[&str] = &[
        "age",
        "authorization",
        "content-length",
        "content-type",
        "etag",
        "expires",
        "from",
        "host",
        "if-modified-since",
        "if-unmodified-since",
        "last-modified",
        "location",
        "max-forwards",
        "proxy-authorization",
        "referer",
        "retry-after",
        "server",
        "user-agent",
    ];
    match out.get_mut(&name) {
        _ if name == "set-cookie" => {
            if let Value::Array(all) = out.entry(name).or_insert_with(|| Value::Array(Vec::new())) {
                all.push(value.into());
            }
        }
        Some(Value::String(old)) => {
            if !ONCE.contains(&name.as_str()) {
                *old += if name == "cookie" { "; " } else { ", " };
                *old += value;
            }
        }
        _ => {
            out.insert(name, value.into());
        }
    }
}

fn has(headers: &Headers, name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

/// Adds the headers that Node.js adds, which depend on the connection and the body.
fn complete(call: &Call, url: &Url, proxied: bool, proxy_auth: Option<&str>) -> Headers {
    let mut headers = call.headers.clone();
    match headers.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("host")) {
        Some((_, host)) if host.is_empty() => *host = host_with_port(url),
        Some(_) => {}
        None => headers.push(("Host".into(), host_with_port(url))),
    }
    if let Some(auth) = proxy_auth {
        headers.push(("Proxy-Authorization".into(), auth.into()));
    }
    if proxied && !has(&headers, "proxy-connection") {
        headers.push(("Proxy-Connection".into(), "Keep-Alive".into()));
    }
    if !call.omit_connection && !has(&headers, "connection") {
        headers.push(("Connection".into(), "keep-alive".into()));
    }
    let bodyless =
        matches!(call.method.to_uppercase().as_str(), "GET" | "HEAD" | "DELETE" | "OPTIONS" | "TRACE" | "CONNECT");
    if !bodyless && !has(&headers, "content-length") && !has(&headers, "transfer-encoding") {
        headers.push(match call.body {
            None if !has(&headers, "trailer") => ("Content-Length".into(), "0".into()),
            _ => ("Transfer-Encoding".into(), "chunked".into()),
        });
    }
    headers
}

/// Whether the body goes out in chunks. Without them Node.js trusts `Content-Length`, right or wrong.
fn is_chunked(headers: &Headers) -> bool {
    headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("transfer-encoding") && regex!("(?i)(^|[^0-9a-z_])chunked([^0-9a-z_]|$)").is_match(v)
    })
}

/// What Node.js refuses before it opens a connection.
pub fn check(call: &Call, url: &Url) -> Result<(), Error> {
    let is_token =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    let refused =
        |what: &str, word: &str| Error::of_type(BAD_TOKEN, format!("{what} must be a valid HTTP token [\"{word}\"]"));
    if !is_token(&call.method) {
        return Err(refused("Method", &call.method));
    }
    if let Some((name, _)) = call.headers.iter().find(|(name, _)| !is_token(name)) {
        return Err(refused("Header name", name));
    }
    if has(&call.headers, "trailer") && !is_chunked(&complete(call, url, false, None)) {
        return Err(Error::coded(BAD_TRAILER, "Trailers are invalid with this transfer encoding"));
    }
    Ok(())
}

// What Node.js calls the errors of requests that it refuses to begin.
pub const BAD_TOKEN: &str = "ERR_INVALID_HTTP_TOKEN";
pub const BAD_TYPE: &str = "ERR_INVALID_ARG_TYPE";
pub const BAD_TRAILER: &str = "ERR_HTTP_TRAILER_INVALID";

/// The headers of a body of unknown length.
pub fn streaming(call: &Call, url: &Url) -> Headers {
    let mut headers = complete(call, url, false, None);
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-length"));
    headers.push(("Transfer-Encoding".into(), "chunked".into()));
    headers
}

/// Hides proxy credentials.
fn masked(mut headers: Headers) -> Headers {
    for (_, v) in headers.iter_mut().filter(|(k, _)| k.eq_ignore_ascii_case("proxy-authorization")) {
        *v = "*".repeat(v.len());
    }
    headers
}

fn clone_socket(s: &TcpStream) -> Result<TcpStream, Error> {
    s.try_clone().map_err(|e| Error::new(e.to_string()))
}

fn dial(host: Option<Host>, name: &str, port: u16, deadline: Option<(Instant, Duration)>) -> Result<TcpStream, Error> {
    let addresses: Vec<_> = match host {
        Some(Host::Ipv4(ip)) => vec![(ip, port).into()],
        Some(Host::Ipv6(ip)) => vec![(ip, port).into()],
        // Resolvers may not know subdomains of localhost, which always mean this machine.
        Some(Host::Domain(d))
            if d.to_lowercase().ends_with(".localhost") && (d.as_str(), port).to_socket_addrs().is_err() =>
        {
            vec![([127, 0, 0, 1], port).into()]
        }
        _ => (name, port)
            .to_socket_addrs()
            .map_err(|_| Error::coded("ENOTFOUND", format!("getaddrinfo ENOTFOUND {name}")))?
            .collect(),
    };
    let mut first = None;
    for address in addresses {
        let limit = deadline.map_or(Duration::from_secs(120), |(at, _)| {
            at.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))
        });
        match TcpStream::connect_timeout(&address, limit) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                let _ = s.set_read_timeout(deadline.map(|_| limit));
                return Ok(s);
            }
            Err(e) => {
                let error = match e.kind() {
                    io::ErrorKind::ConnectionRefused => {
                        Error::coded("ECONNREFUSED", format!("connect ECONNREFUSED {address}"))
                    }
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => match deadline {
                        Some((_, t)) => timeout_error(t),
                        None => Error::coded("ETIMEDOUT", format!("connect ETIMEDOUT {address}")),
                    },
                    io::ErrorKind::NetworkUnreachable => {
                        Error::coded("ENETUNREACH", format!("connect ENETUNREACH {address}"))
                    }
                    io::ErrorKind::HostUnreachable => {
                        Error::coded("EHOSTUNREACH", format!("connect EHOSTUNREACH {address}"))
                    }
                    _ => Error::new(format!("connect {e} {address}")),
                };
                first.get_or_insert(error);
            }
        }
    }
    Err(first.unwrap_or_else(|| Error::coded("ENOTFOUND", format!("getaddrinfo ENOTFOUND {name}"))))
}

fn timeout_error(t: Duration) -> Error {
    Error::coded("ECONNABORTED", format!("timeout of {}ms exceeded", t.as_millis()))
}

fn io_error(e: &io::Error, deadline: Option<(Instant, Duration)>) -> Error {
    if let Some(e) = e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
        return e.clone();
    }
    match (e.kind(), deadline) {
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, Some((_, t))) => timeout_error(t),
        (io::ErrorKind::UnexpectedEof, _) => Error::coded("ECONNRESET", "socket hang up"),
        (io::ErrorKind::ConnectionReset, _) => Error::coded("ECONNRESET", "read ECONNRESET"),
        (io::ErrorKind::BrokenPipe, _) => Error::coded("EPIPE", "write EPIPE"),
        _ => tls::error(e),
    }
}

fn socks_handshake(
    s: &mut TcpStream,
    scheme: &str,
    user: &str,
    password: &str,
    host: &str,
    port: u16,
) -> Result<(), Error> {
    let fail = |e: io::Error| Error::new(format!("Socks5 proxy failure: {e}"));
    let refused = |why: &str| Error::new(format!("Socks5 proxy rejected connection - {why}"));
    let (host, port_bytes) = (host.as_bytes(), port.to_be_bytes());
    let length = |b: &[u8]| u8::try_from(b.len()).map_err(|_| refused("value too long"));
    if scheme.starts_with("socks4") {
        let mut hello = vec![4, 1, port_bytes[0], port_bytes[1], 0, 0, 0, 1];
        hello.extend(user.bytes().chain([0]).chain(host.iter().copied()).chain([0]));
        s.write_all(&hello).map_err(fail)?;
        let mut answer = [0; 8];
        s.read_exact(&mut answer).map_err(fail)?;
        return if answer[1] == 90 { Ok(()) } else { Err(refused("request refused")) };
    }
    s.write_all(if user.is_empty() { &[5, 1, 0] } else { &[5, 2, 0, 2] }).map_err(fail)?;
    let mut method = [0; 2];
    s.read_exact(&mut method).map_err(fail)?;
    if method[1] == 2 {
        let mut login = vec![1, length(user.as_bytes())?];
        login.extend(user.bytes());
        login.push(length(password.as_bytes())?);
        login.extend(password.bytes());
        s.write_all(&login).map_err(fail)?;
        s.read_exact(&mut method).map_err(fail)?;
        if method[1] != 0 {
            return Err(refused("authentication failed"));
        }
    } else if method[1] != 0 {
        return Err(refused("no accepted authentication type"));
    }
    let mut ask = vec![5, 1, 0, 3, length(host)?];
    ask.extend(host.iter().chain(&port_bytes));
    s.write_all(&ask).map_err(fail)?;
    let mut head = [0; 4];
    s.read_exact(&mut head).map_err(fail)?;
    if head[1] != 0 {
        return Err(refused(
            ["", "Failure", "NotAllowed", "NetworkUnreachable", "HostUnreachable", "ConnectionRefused"]
                .get(head[1] as usize)
                .unwrap_or(&"Failure"),
        ));
    }
    let rest = match head[3] {
        1 => 4,
        4 => 16,
        _ => {
            let mut n = [0];
            s.read_exact(&mut n).map_err(fail)?;
            n[0] as usize
        }
    };
    s.read_exact(&mut vec![0; rest + 2]).map_err(fail)
}

/// What Node.js says about a body whose compression is broken.
pub const UNREADABLE: &str =
    "The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object. Received undefined";

/// The path and query as sent on the request line. A proxy gets the whole address.
fn target(call: &Call, url: &Url, absolute: bool) -> String {
    let origin = if absolute { format!("{}://{}", url.scheme(), host_with_port(url)) } else { String::new() };
    origin + &call.target.clone().unwrap_or_else(|| path_and_query(url))
}

impl Connection {
    /// Sends a call; returns the reply and every header that went out.
    pub fn send(&mut self, call: &Call, url: &Url) -> Result<(Reply, Headers), (Error, Headers)> {
        let headers = complete(call, url, self.absolute, self.proxy_auth.as_deref());
        match self.exchange(&call.method.to_uppercase(), call, url, &headers) {
            Ok(reply) => Ok((reply, masked(headers))),
            Err(e) => Err((e, masked(headers))),
        }
    }

    fn exchange(&mut self, method: &str, call: &Call, url: &Url, headers: &Headers) -> Result<Reply, Error> {
        let target = target(call, url, self.absolute);
        let mut head = format!("{method} {target} HTTP/1.1\r\n").into_bytes();
        for (name, value) in headers {
            head.extend(name.bytes().chain(*b": "));
            // Header bytes are Latin-1.
            head.extend(value.chars().map(|c| c as u8));
            head.extend(b"\r\n");
        }
        head.extend(b"\r\n");
        let mut body = std::borrow::Cow::from(call.body.as_deref().unwrap_or_default());
        if is_chunked(headers) {
            let size = if body.is_empty() { String::new() } else { format!("{:x}\r\n", body.len()) };
            let end = if body.is_empty() { "0\r\n\r\n" } else { "\r\n0\r\n\r\n" };
            body = [size.as_bytes(), &body, end.as_bytes()].concat().into();
        }
        let deadline = self.deadline;
        let fail = |e: io::Error| io_error(&e, deadline);
        self.arm()?;
        let stream = self.stream.get_mut();
        stream.write_all(&head).map_err(fail)?;
        // A server may answer and close before it has read everything.
        if let Err(e) = stream.write_all(&body) {
            if !matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset) {
                return Err(fail(e));
            }
        }
        let _ = stream.flush();
        let mut reply = self.read_reply(method, call.compressed).map_err(fail)?;
        reply.target = target;
        Ok(reply)
    }

    fn arm(&mut self) -> Result<(), Error> {
        if let Some((at, total)) = self.deadline {
            let left = at
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or_else(|| timeout_error(total))?;
            let _ = self.socket.set_read_timeout(Some(left));
            let _ = self.socket.set_write_timeout(Some(left));
        }
        Ok(())
    }

    fn line(&mut self) -> io::Result<String> {
        self.arm().map_err(|_| io::ErrorKind::TimedOut)?;
        let mut line = Vec::new();
        self.stream.read_until(b'\n', &mut line)?;
        if line.pop() != Some(b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        // Header bytes are Latin-1.
        Ok(line.into_iter().map(char::from).collect())
    }

    fn take(&mut self, mut left: usize, out: &mut Vec<u8>) -> io::Result<()> {
        while left > 0 {
            self.arm().map_err(|_| io::ErrorKind::TimedOut)?;
            let available = self.stream.fill_buf()?;
            if available.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let n = available.len().min(left);
            out.extend(&available[..n]);
            self.stream.consume(n);
            left -= n;
        }
        Ok(())
    }

    fn read_reply(&mut self, method: &str, compressed: bool) -> io::Result<Reply> {
        let (status, reason, version, mut headers) = loop {
            let line = self.line()?;
            let bad = || io::Error::other(Error::coded("HPE_INVALID_CONSTANT", "Parse Error: Expected HTTP/"));
            let rest = line.strip_prefix("HTTP/").ok_or_else(bad)?;
            let (version, rest) = rest.split_once(' ').ok_or_else(bad)?;
            let (code, reason) = rest.split_once(' ').unwrap_or((rest, ""));
            let status = Some(code).filter(|c| c.len() == 3).and_then(|c| c.parse::<u16>().ok());
            let status = status.ok_or_else(|| {
                io::Error::other(Error::coded("HPE_INVALID_STATUS", "Parse Error: Invalid status code"))
            })?;
            let headers = self.read_headers()?;
            // Interim replies such as 100 Continue are not the answer.
            if status >= 200 || status == 101 {
                break (status, reason.to_string(), version.to_string(), headers);
            }
        };
        let mut body = Vec::new();
        let text = |h: &Map<String, Value>, k: &str| h.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        if method == "HEAD" || status == 204 || status == 304 || status == 101 {
        } else if text(&headers, "transfer-encoding").to_lowercase().contains("chunked") {
            loop {
                let size = self.line()?;
                let size =
                    usize::from_str_radix(size.split(';').next().unwrap_or_default().trim(), 16).map_err(|_| {
                        io::Error::other(Error::coded(
                            "HPE_INVALID_CHUNK_SIZE",
                            "Parse Error: Invalid character in chunk size",
                        ))
                    })?;
                if size == 0 {
                    while !self.line()?.is_empty() {}
                    break;
                }
                self.take(size, &mut body)?;
                self.line()?;
            }
        } else if let Ok(length) = text(&headers, "content-length").parse() {
            self.take(length, &mut body)?;
        } else {
            loop {
                self.arm().map_err(|_| io::ErrorKind::TimedOut)?;
                match self.stream.fill_buf() {
                    Ok([]) => break,
                    Ok(b) => {
                        let n = b.len();
                        body.extend(b);
                        self.stream.consume(n);
                    }
                    // Servers often close without saying goodbye first.
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(e),
                }
            }
        }
        let encoding = text(&headers, "content-encoding").to_lowercase();
        if !compressed && matches!(encoding.as_str(), "gzip" | "x-gzip" | "compress" | "x-compress" | "deflate" | "br")
        {
            headers.shift_remove("content-encoding");
            if !body.is_empty() {
                body = decode(&encoding, &body).map_err(|_| io::Error::other(UNREADABLE))?;
            }
        }
        Ok(Reply { status, reason, version, headers, body, target: String::new() })
    }

    fn read_headers(&mut self) -> io::Result<Map<String, Value>> {
        let mut out = Map::new();
        loop {
            let line = self.line()?;
            if line.is_empty() {
                return Ok(out);
            }
            let Some((name, value)) = line.split_once(':') else { continue };
            collect(&mut out, name.to_lowercase(), value.trim_matches([' ', '\t']));
        }
    }
}

/// Unpacks a body.
fn decode(encoding: &str, body: &[u8]) -> io::Result<Vec<u8>> {
    match encoding {
        "br" => unbrotli(body),
        // Some servers send raw deflate data without the zlib wrapper.
        "deflate" if body.first().is_some_and(|b| *b != 0x78) => unzip(&[&[0x78, 0x9c], body].concat()),
        _ => unzip(body),
    }
}

fn unbrotli(body: &[u8]) -> io::Result<Vec<u8>> {
    use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};
    let mut state = BrotliState::new(StandardAlloc::default(), StandardAlloc::default(), StandardAlloc::default());
    let (mut left, mut read, mut total) = (body.len(), 0, 0);
    let (mut out, mut buffer) = (Vec::new(), vec![0; 1 << 16]);
    loop {
        let (mut room, mut written) = (buffer.len(), 0);
        let result = BrotliDecompressStream(
            &mut left,
            &mut read,
            body,
            &mut room,
            &mut written,
            &mut buffer,
            &mut total,
            &mut state,
        );
        out.extend_from_slice(&buffer[..written]);
        match result {
            BrotliResult::NeedsMoreOutput => {}
            BrotliResult::ResultFailure => {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "Decompression failed"))
            }
            BrotliResult::ResultSuccess | BrotliResult::NeedsMoreInput => return Ok(out),
        }
    }
}

/// Unpacks gzip members or a zlib stream, as the content says.
fn unzip(body: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    if !body.starts_with(&[0x1f, 0x8b]) {
        as_far_as_possible(flate2::read::ZlibDecoder::new(body).read_to_end(&mut out))?;
        return Ok(out);
    }
    let mut rest = body;
    // Zeros after a member are padding; anything else has to be another member.
    while rest.first().is_some_and(|b| *b != 0) {
        if rest.iter().zip([0x1f, 0x8b]).any(|(a, b)| *a != b) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "incorrect header check"));
        }
        let mut member = flate2::bufread::GzDecoder::new(rest);
        as_far_as_possible(member.read_to_end(&mut out))?;
        rest = member.into_inner();
    }
    Ok(out)
}

/// Data that ends too early gives what came before.
fn as_far_as_possible(read: io::Result<usize>) -> io::Result<()> {
    match read {
        Err(e) if e.kind() != io::ErrorKind::UnexpectedEof => Err(e),
        _ => Ok(()),
    }
}

/// The name axios gives itself when nobody chose another one.
pub const AXIOS: &str = "axios/1.21.0";

/// Node.js adds the header for a login after all others.
pub fn basic_login(headers: &mut Headers, url: &Url, login: &str) {
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        headers.push(("Host".into(), host_with_port(url)));
    }
    headers.push(("Authorization".into(), format!("Basic {}", B64.encode(login))));
}

/// What axios accepts unless it is told otherwise.
pub const ACCEPT: &str = "application/json, text/plain, */*";

/// Headers with the value of each. `None` is one that nobody has set yet; null is one that must not be sent.
pub type Slots = Vec<(String, Option<Value>)>;

const OWN_NAMES: [&str; 11] = [
    "clear",
    "concat",
    "constructor",
    "delete",
    "get",
    "getSetCookie",
    "has",
    "normalize",
    "set",
    "toJSON",
    "toString",
];

/// The headers axios starts from.
pub fn axios_defaults() -> Slots {
    vec![("Accept".into(), Some(ACCEPT.into())), ("Content-Type".into(), None)]
}

/// Adds the headers axios adds, in the order it sends them. A value can be a list.
pub fn outgoing_headers(
    method: &str,
    mut slots: Slots,
    given: &Map<String, Value>,
    body: Option<&[u8]>,
) -> Map<String, Value> {
    let mut set =
        |name: &str, value: Value, replace: bool| match slots.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(name)) {
            Some(slot) if replace || slot.1.is_none() => slot.1 = Some(value),
            Some(_) => {}
            // Names that axios needs for itself start with a capital letter.
            None if OWN_NAMES.contains(&name) => slots.push((name[..1].to_uppercase() + &name[1..], Some(value))),
            None => slots.push((name.into(), Some(value))),
        };
    let (tidy_names, others): (Vec<_>, Vec<_>) =
        given.iter().filter(|(name, _)| !js::trim(name).is_empty()).partition(|(name, _)| js::trim(name) == *name);
    for (name, value) in tidy_names {
        set(name, tidy(value), true);
    }
    if matches!(method, "POST" | "PUT" | "PATCH") {
        set("Content-Type", "application/x-www-form-urlencoded".into(), false);
    }
    // Names with blanks around them are corrected last.
    for (name, value) in others {
        set(js::trim(name), tidy(value), true);
    }
    set("User-Agent", AXIOS.into(), false);
    if let Some(body) = body {
        set("Content-Length", body.len().to_string().into(), false);
    }
    set("Accept-Encoding", "gzip, compress, deflate, br".into(), false);
    let is_sent = |v: &Value| !v.is_null() && *v != Value::Bool(false);
    slots.into_iter().filter_map(|(k, v)| Some((k, v.filter(is_sent)?))).collect()
}

/// The text without some characters, and without blanks around it.
fn strip(value: &Value, is_kept: fn(char) -> bool) -> String {
    let text: String = js::to_string(value).chars().filter(|c| *c == '\t' || is_kept(*c)).collect();
    text.trim_matches([' ', '\t']).into()
}

/// A header value as axios keeps it: without control characters.
fn tidy(value: &Value) -> Value {
    match value {
        Value::Null | Value::Bool(false) => value.clone(),
        Value::Array(all) => all.iter().map(tidy).collect(),
        v => strip(v, |c| !c.is_ascii_control()).into(),
    }
}

/// A header value as it is sent, where only Latin-1 is possible.
fn latin(value: &Value) -> String {
    match value {
        Value::Array(all) => all.iter().map(latin).collect::<Vec<_>>().join(","),
        v => strip(v, |c| !c.is_ascii_control() && c <= '\u{ff}'),
    }
}

/// The header lines that Node.js writes. Every value of a list gets its own, except in `Cookie`.
pub fn lines(headers: &Map<String, Value>) -> Result<Headers, Error> {
    let mut out = Headers::new();
    for (name, value) in headers {
        match value {
            Value::Array(_) if name.eq_ignore_ascii_case("host") => {
                let why = "The \"options.headers.host\" property must be of type string. Received an instance of Array";
                return Err(Error::of_type(BAD_TYPE, why));
            }
            Value::Array(all) if all.len() > 1 && name.eq_ignore_ascii_case("cookie") => {
                out.push((name.clone(), all.iter().map(latin).collect::<Vec<_>>().join("; ")));
            }
            Value::Array(all) => out.extend(all.iter().map(|v| (name.clone(), latin(v)))),
            v => out.push((name.clone(), latin(v))),
        }
    }
    Ok(out)
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Payload Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a Teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Entity",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        511 => "Network Authentication Required",
        _ => "",
    }
}
