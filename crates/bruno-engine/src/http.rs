//! A small HTTP/1.1 client that puts exactly the bytes Bruno does on the wire.

use std::fmt;
use std::io::{self, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use base64::prelude::{Engine, BASE64_STANDARD as B64};
use bruno_core::regex;
use bruno_lang::js;
use serde_json::{Map, Value};
use url::{Host, Url};

use crate::address::{host_with_port, path_and_query};
use crate::network::Transport;
use crate::reply;
use crate::tls::{self, ReadWrite as Stream};
use crate::watch::{Guard, Watch};

#[derive(Debug, Clone)]
pub struct Error {
    /// The class of the error that Node.js throws.
    pub name: &'static str,
    pub message: String,
    pub code: Option<&'static str>,
    /// What OpenSSL noted before that.
    pub earlier: &'static [&'static str],
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error { name: "Error", message: message.into(), code: None, earlier: &[] }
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
    /// The body is the text of a form. Node.js sends it together with the headers, all of it as UTF-8.
    pub is_form: bool,
    /// Leaves out the `Connection` header.
    pub omit_connection: bool,
    /// Leaves a compressed reply as it is.
    pub compressed: bool,
    /// Refuses replies with both a `Content-Length` and a `Transfer-Encoding`, as Node.js does unless Bruno tells it
    /// otherwise.
    pub is_strict: bool,
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub reason: String,
    pub version: String,
    /// Lowercase names; `set-cookie` is always a list.
    pub headers: Map<String, Value>,
    pub body: Vec<u8>,
    /// Why the body cannot be unpacked.
    pub broken: Option<Error>,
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
    deadline: Deadline,
    /// Requests to a plain HTTP proxy name the whole URL.
    absolute: bool,
    proxy_auth: Option<String>,
    watch: Watch,
    _guard: Guard,
}

pub fn default_port(scheme: &str) -> u16 {
    if scheme == "https" {
        443
    } else {
        80
    }
}

impl Transport {
    pub fn connect(&self, url: &Url, timeout: Option<Duration>) -> Result<Connection, Error> {
        let deadline = timeout.map(|t| Instant::now() + t);
        let watch = &self.watch;
        watch.check()?;
        let secure = url.scheme() == "https";
        let host = url.host_str().unwrap_or_default().to_string();
        let port = url.port().unwrap_or(default_port(url.scheme()));
        let proxy =
            self.proxy_for(url).map(|uri| Url::parse(&uri)).transpose().map_err(|_| Error::new("Invalid URL"))?;
        // Errors in the client certificate come first.
        let tls = match secure || proxy.as_ref().is_some_and(|proxy| proxy.scheme() == "https") {
            true => Some(tls::config(self)?),
            false => None,
        };
        let wrap = |host: &str, socket: Box<dyn Stream>| match &tls {
            Some(config) => tls::wrap(config, host, socket, watch),
            None => Ok(socket),
        };
        let open = |stream: Box<dyn Stream>, socket, guard| Connection {
            stream: BufReader::new(stream),
            socket,
            deadline,
            absolute: false,
            proxy_auth: None,
            watch: watch.clone(),
            _guard: guard,
        };
        let Some(proxy) = proxy else {
            let socket = dial(url.host().map(|h| h.to_owned()), &host, port, deadline)?;
            let (clone, guard) = (clone_socket(&socket)?, watch.guard(&socket)?);
            note_connection(watch, &host, &socket);
            return Ok(open(wrap(&host, Box::new(socket))?, clone, guard));
        };
        let proxy_host = proxy.host_str().unwrap_or_default().to_string();
        let socks = proxy.scheme().starts_with("socks");
        let proxy_port = proxy.port().unwrap_or(if socks { 1080 } else { default_port(proxy.scheme()) });
        let decode = crate::address::decode_component;
        let (user, password) = (decode(proxy.username()), decode(proxy.password().unwrap_or_default()));
        let mut socket = dial(proxy.host().map(|h| h.to_owned()), &proxy_host, proxy_port, deadline)?;
        let (clone, guard) = (clone_socket(&socket)?, watch.guard(&socket)?);
        watch.note(|| format!("Using the proxy {}://{proxy_host}:{proxy_port}", proxy.scheme()));
        note_connection(watch, &proxy_host, &socket);
        if socks {
            socks_handshake(&mut socket, proxy.scheme(), &user, &password, &host, port)?;
            return Ok(open(wrap(&host, Box::new(socket))?, clone, guard));
        }
        let login = self.proxy.as_ref().and_then(|p| p.login.as_deref());
        let auth = login.map(basic).or_else(|| credentials(&proxy));
        let mut stream: Box<dyn Stream> = Box::new(socket);
        if proxy.scheme() == "https" {
            stream = wrap(&proxy_host, stream)?;
        }
        if !secure {
            return Ok(Connection { absolute: true, proxy_auth: auth, ..open(stream, clone, guard) });
        }
        let line = auth.map_or(String::new(), |a| format!("Proxy-Authorization: {a}\r\n"));
        let hello =
            format!("CONNECT {host}:{port} HTTP/1.1\r\n{line}Host: {host}:{port}\r\nProxy-Connection: close\r\n\r\n");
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
        let refusal = |stream| Box::new(Refusal { head: io::Cursor::new(head), rest: stream });
        Ok(open(if opened { wrap(&host, stream)? } else { refusal(stream) }, clone, guard))
    }
}

impl Transport {
    /// Opens a connection for a single exchange.
    pub fn call(&self, call: &Call, url: &Url) -> Result<(Reply, Headers), (Error, Headers)> {
        self.check(call, url).map_err(|e| (e, Headers::new()))?;
        match self.connect(call.via.as_ref().unwrap_or(url), call.timeout) {
            Ok(mut connection) => connection.send(call, url),
            Err(e) => Err((e.clone(), self.unreached(&e, call, url))),
        }
    }

    /// What Node.js refuses before it has a request whose headers could be shown.
    pub fn check(&self, call: &Call, url: &Url) -> Result<(), Error> {
        check(call, url)?;
        let is_own = url.scheme() == "https" && self.proxy_for(url).is_none();
        if is_own {
            self.check_identity()
        } else {
            Ok(())
        }
    }

    /// Tells whoever follows that nobody could be reached. Gives what would have been sent.
    pub fn unreached(&self, e: &Error, call: &Call, url: &Url) -> Headers {
        let headers = self.unsent(call, url);
        self.watch.sent(&call.method.to_uppercase(), &shown_address(call, url), &headers, call.body.as_deref());
        self.watch.answered(&Err(e.clone()), 0);
        headers
    }

    /// What would have been sent, which is shown even when nobody answered.
    pub fn unsent(&self, call: &Call, url: &Url) -> Headers {
        let proxy = self.proxy_for(url).filter(|p| url.scheme() == "http" && !p.starts_with("socks"));
        let auth = proxy.as_deref().and_then(|p| Url::parse(p).ok()).and_then(|p| credentials(&p));
        masked(complete(call, url, proxy.is_some(), auth.as_deref()))
    }
}

/// The `Proxy-Authorization` value for a proxy address with a user.
fn credentials(proxy: &Url) -> Option<String> {
    let decode = crate::address::decode_component;
    let pair = format!("{}:{}", decode(proxy.username()), decode(proxy.password().unwrap_or_default()));
    (!proxy.username().is_empty() || proxy.password().is_some()).then(|| basic(&pair))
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
        Some((_, host)) if host.is_empty() => *host = host_with_port(call.via.as_ref().unwrap_or(url)),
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

fn check(call: &Call, url: &Url) -> Result<(), Error> {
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

/// The headers of a body that cannot be read, by its size if that is known.
pub fn announced(call: &Call, url: &Url, size: Option<u64>) -> Headers {
    let mut headers = complete(call, url, false, None);
    let is_length = |name: &str| name.eq_ignore_ascii_case("content-length");
    match size {
        Some(size) => {
            headers.iter_mut().filter(|(k, _)| is_length(k)).for_each(|(_, v)| *v = size.to_string());
        }
        None => {
            headers.retain(|(k, _)| !is_length(k));
            headers.push(("Transfer-Encoding".into(), "chunked".into()));
        }
    }
    headers
}

/// Hides proxy credentials.
fn masked(mut headers: Headers) -> Headers {
    for (_, v) in headers.iter_mut().filter(|(k, _)| k.eq_ignore_ascii_case("proxy-authorization")) {
        *v = "*".repeat(v.len());
    }
    headers
}

fn note_connection(watch: &Watch, host: &str, socket: &TcpStream) {
    watch.note(|| match socket.peer_addr() {
        Ok(at) => format!("Connected to {host} ({}) port {}", at.ip(), at.port()),
        Err(_) => format!("Connected to {host}"),
    });
}

/// The whole address, with the query that a script gave apart from it.
fn shown_address(call: &Call, url: &Url) -> String {
    match &call.target {
        // A proxy gets the whole address.
        Some(target) if target.starts_with("http://") => target.clone(),
        Some(target) => format!("{}://{}{target}", url.scheme(), host_with_port(url)),
        None => url.to_string(),
    }
}

fn clone_socket(s: &TcpStream) -> Result<TcpStream, Error> {
    s.try_clone().map_err(|e| Error::new(e.to_string()))
}

/// When a request must be done, if there is a limit.
type Deadline = Option<Instant>;

fn dial(host: Option<Host>, name: &str, port: u16, deadline: Deadline) -> Result<TcpStream, Error> {
    let unknown = |code| Error::coded(code, format!("getaddrinfo {code} {name}"));
    let found: Vec<SocketAddr> = match host {
        Some(Host::Ipv4(ip)) => vec![(ip, port).into()],
        Some(Host::Ipv6(ip)) => vec![(ip, port).into()],
        _ => (name, port).to_socket_addrs().map_err(|e| unknown(lookup_error(&e)))?.collect(),
    };
    reach(found, deadline)?.ok_or_else(|| unknown("ENOTFOUND"))
}

/// Tells whether a name does not exist, or nobody could be asked for it.
fn lookup_error(e: &io::Error) -> &'static str {
    const TRY_AGAIN: i32 = 11002;
    // Other systems than Windows give no number, only the words of their C library.
    let text = e.to_string();
    let is_open = text.contains("Temporary failure") || text.contains("Try again");
    if is_open || cfg!(windows) && e.raw_os_error() == Some(TRY_AGAIN) {
        "EAI_AGAIN"
    } else {
        "ENOTFOUND"
    }
}

/// How long Node.js waits for one of several addresses before it tries the next.
const ATTEMPT: Duration = Duration::from_millis(250);

/// Connects to the first address that answers. Without any address there is nothing to connect to.
fn reach(found: Vec<SocketAddr>, deadline: Deadline) -> Result<Option<TcpStream>, Error> {
    // Each address once, and the kinds of addresses in turn.
    let mut once: Vec<SocketAddr> = Vec::new();
    for address in found {
        if !once.contains(&address) {
            once.push(address);
        }
    }
    let first = once.first().map(SocketAddr::is_ipv6);
    let (same, other): (Vec<_>, Vec<_>) = once.iter().partition(|a| Some(a.is_ipv6()) == first);
    let addresses: Vec<_> = (0..once.len()).flat_map(|i| [same.get(i), other.get(i)]).flatten().collect();
    let mut errors = Vec::new();
    for (i, address) in addresses.iter().enumerate() {
        let left = deadline.map_or(Duration::from_secs(120), |at| {
            at.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))
        });
        let is_last = i + 1 == addresses.len();
        match TcpStream::connect_timeout(address, if is_last { left } else { left.min(ATTEMPT) }) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                let _ = s.set_read_timeout(deadline.map(|_| left));
                return Ok(Some(s));
            }
            Err(e) => match deadline {
                Some(at) if Instant::now() >= at => return Err(timeout_error()),
                _ => errors.push(connect_error(&e, address)),
            },
        }
    }
    match errors.len() {
        0 => Ok(None),
        1 => Err(errors.remove(0)),
        _ => {
            let message = errors.iter().map(|e| e.message.as_str()).collect::<Vec<_>>().join("; ");
            Err(Error { name: "AggregateError", code: errors[0].code, ..Error::new(message) })
        }
    }
}

fn connect_error(e: &io::Error, address: &SocketAddr) -> Error {
    const NO_FAMILY: i32 = if cfg!(target_os = "linux") {
        97
    } else if cfg!(windows) {
        10047
    } else {
        47
    };
    let place = format!("{}:{}", address.ip(), address.port());
    let local = if address.is_ipv6() { ":::0" } else { "0.0.0.0:0" };
    // What the system knows at once is reported with the local end.
    let (code, local) = match e.kind() {
        io::ErrorKind::ConnectionRefused => ("ECONNREFUSED", None),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ("ETIMEDOUT", None),
        io::ErrorKind::HostUnreachable => ("EHOSTUNREACH", None),
        io::ErrorKind::NetworkUnreachable => ("ENETUNREACH", Some(local)),
        io::ErrorKind::PermissionDenied => ("EACCES", Some(local)),
        _ if e.raw_os_error() == Some(NO_FAMILY) => ("EAFNOSUPPORT", Some("undefined:undefined")),
        _ => return Error::new(format!("connect {e} {place}")),
    };
    let local = local.map_or(String::new(), |local| format!(" - Local ({local})"));
    Error::coded(code, format!("connect {code} {place}{local}"))
}

/// The message for a request that took too long. The one who set the limit knows how it was written.
pub const TIMED_OUT: &str = "timeout exceeded";

fn timeout_error() -> Error {
    Error::coded("ECONNABORTED", TIMED_OUT)
}

fn io_error(e: &io::Error, deadline: Deadline) -> Error {
    if let Some(e) = e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
        return e.clone();
    }
    match (e.kind(), deadline) {
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, Some(_)) => timeout_error(),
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
        let (method, start) = (call.method.to_uppercase(), Instant::now());
        self.watch.sent(&method, &shown_address(call, url), &masked(headers.clone()), call.body.as_deref());
        let result = self.watch.check().and_then(|()| self.exchange(&method, call, url, &headers));
        self.watch.answered(&result, start.elapsed().as_millis() as u64);
        match result {
            Ok(reply) => Ok((reply, masked(headers))),
            Err(e) => Err((e, masked(headers))),
        }
    }

    fn exchange(&mut self, method: &str, call: &Call, url: &Url, headers: &Headers) -> Result<Reply, Error> {
        let target = target(call, url, self.absolute);
        let mut head = format!("{method} {target} HTTP/1.1\r\n").into_bytes();
        // Otherwise the bytes of a header are Latin-1.
        let is_utf8 = call.is_form && call.body.as_ref().is_some_and(|b| !b.is_empty()) && !is_chunked(headers);
        for (name, value) in headers {
            head.extend(name.bytes().chain(*b": "));
            match is_utf8 {
                true => head.extend(value.bytes()),
                false => head.extend(value.chars().map(|c| c as u8)),
            }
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
        arm(&self.socket, deadline)?;
        let stream = self.stream.get_mut();
        stream.write_all(&head).map_err(fail)?;
        // A server may answer and close before it has read everything.
        if let Err(e) = stream.write_all(&body) {
            if !matches!(e.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset) {
                return Err(fail(e));
            }
        }
        let _ = stream.flush();
        let Connection { stream, socket, .. } = self;
        let arm = || arm(socket, deadline).map_err(io::Error::other);
        let reply = reply::read(stream, &arm, method, call).map_err(fail)?;
        Ok(Reply { target, ..reply })
    }
}

/// Gives a socket the time that is left.
fn arm(socket: &TcpStream, deadline: Deadline) -> Result<(), Error> {
    if let Some(at) = deadline {
        let left = at.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(timeout_error)?;
        let _ = socket.set_read_timeout(Some(left));
        let _ = socket.set_write_timeout(Some(left));
    }
    Ok(())
}

/// The name axios gives itself when nobody chose another one.
pub const AXIOS: &str = "axios/1.21.0";

/// The header value for a `user:password`.
pub fn basic(login: &str) -> String {
    format!("Basic {}", B64.encode(login))
}

/// Node.js adds the header for a login after all others.
pub fn basic_login(headers: &mut Headers, url: &Url, login: &str) {
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        headers.push(("Host".into(), host_with_port(url)));
    }
    headers.push(("Authorization".into(), basic(login)));
}

/// What axios accepts unless it is told otherwise.
pub const ACCEPT: &str = "application/json, text/plain, */*";

/// Headers with the value of each. `None` is one that nobody has set yet; null is one that must not be sent.
pub type Slots = Vec<(String, Option<Value>)>;

pub const OWN_NAMES: [&str; 11] = [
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values come from Node.js and axios.
    #[test]
    fn tries_every_address_of_a_name() {
        let listen = || std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let [open, one, two] = [listen(), listen(), listen()];
        let [open_at, one_at, two_at] = [&open, &one, &two].map(|l| l.local_addr().expect("its address"));
        drop((one, two));
        assert!(matches!(reach(vec![one_at, open_at], None), Ok(Some(_))));
        assert!(matches!(reach(vec![], None), Ok(None)));
        let refused = |all: Vec<SocketAddr>| reach(all, None).expect_err("nobody listens");
        let [first, second] = [one_at, two_at].map(|a| format!("connect ECONNREFUSED {a}"));
        assert_eq!(refused(vec![one_at, one_at]).message, first);
        let both = refused(vec![one_at, two_at]);
        assert_eq!(both.message, format!("{first}; {second}"));
        assert_eq!((both.name, both.code), ("AggregateError", Some("ECONNREFUSED")));
    }

    #[test]
    fn unreachable_addresses_are_reported_like_in_node() {
        let error = |kind: io::ErrorKind, address: &str| {
            connect_error(&kind.into(), &address.parse().expect("an address")).message
        };
        let unreachable = io::ErrorKind::NetworkUnreachable;
        assert_eq!(error(unreachable, "224.0.0.1:80"), "connect ENETUNREACH 224.0.0.1:80 - Local (0.0.0.0:0)");
        assert_eq!(error(unreachable, "[2001:db8::1]:80"), "connect ENETUNREACH 2001:db8::1:80 - Local (:::0)");
        assert_eq!(error(io::ErrorKind::TimedOut, "192.0.2.1:80"), "connect ETIMEDOUT 192.0.2.1:80");
    }
}
