//! Reads replies by the rules of Node.js, which refuses malformed ones. Its parser, llhttp, words the errors.

use std::io::{self, BufRead, BufReader, Read};

use serde_json::{Map, Value};

use crate::http::{collect, Call, Error, Reply, OWN_NAMES};
use crate::unpack;

/// The status text and the names and values of the headers have to be shorter than this.
const HEADER_LIMIT: usize = 16 * 1024;
/// Node.js leaves out further headers.
const MOST_HEADERS: usize = 1000;

/// Reads the reply to a request. `arm` is called before each wait for more bytes.
pub fn read<R: Read>(
    stream: &mut BufReader<R>,
    arm: &dyn Fn() -> io::Result<()>,
    method: &str,
    call: &Call,
) -> io::Result<Reply> {
    let mut reader = Reader::new(stream, arm, call.is_strict);
    let message = loop {
        let message = reader.message(method == "HEAD")?;
        // Interim replies such as 100 Continue are not the answer.
        if !(100..200).contains(&message.status) || message.status == 101 {
            break message;
        }
        if !message.stays_open() {
            reader.skip(*b"\r\n")?;
            return Err(reader.next().map_or_else(|e| e, |_| after_close()));
        }
    };
    reader.check_rest(&message)?;

    let mut headers = Map::new();
    for (name, value) in message.lines.into_iter().take(MOST_HEADERS).filter(|(name, _)| name != "__proto__") {
        collect(&mut headers, name, value.trim_end_matches([' ', '\t']));
    }
    let encoding = headers.get("content-encoding").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    let is_packed = !call.compressed && unpack::is_known(&encoding);
    if is_packed || (!call.compressed && (method == "HEAD" || message.status == 204)) {
        headers.shift_remove("content-encoding");
    }
    let body = match (message.is_whole, is_packed) {
        (true, true) => unpack::unpack(&encoding, &message.body),
        (true, false) => Ok(message.body),
        (false, true) => Err(Error::coded("ECONNRESET", "aborted")),
        (false, false) => {
            Err(Error { name: "AxiosError", ..Error::coded("ERR_BAD_RESPONSE", "stream has been aborted") })
        }
    };
    let (body, broken) = body.map_or_else(|e| (Vec::new(), Some(e)), |body| (body, None));
    let seen_by_axios = |(name, value): (String, Value)| {
        // Names that axios needs for itself start with a capital letter.
        let is_own = OWN_NAMES.contains(&name.as_str());
        let name = if is_own { name[..1].to_uppercase() + &name[1..] } else { name };
        match value {
            Value::String(text) => (name, text.trim_end_matches([' ', '\t']).into()),
            list => (name, list),
        }
    };
    Ok(Reply {
        status: message.status,
        reason: message.reason,
        version: message.version,
        headers: headers.into_iter().map(seen_by_axios).collect(),
        body,
        broken,
        target: String::new(),
    })
}

/// A reply as it arrived.
#[derive(Default)]
struct Message {
    status: u16,
    reason: String,
    version: String,
    /// The names are lowercase.
    lines: Vec<(String, String)>,
    body: Vec<u8>,
    /// Whether it ended before the connection closed.
    is_whole: bool,
}

impl Message {
    /// Whether further replies may follow on the same connection.
    fn stays_open(&self) -> bool {
        let lines = self.lines.iter().filter(|(k, _)| k == "connection" || k == "proxy-connection");
        let mut parts = lines.flat_map(|(_, v)| v.split(',')).map(|part| part.trim_matches([' ', '\t']));
        match self.version.as_str() {
            "1.1" => !parts.any(|p| p.split([' ', '\t']).next().is_some_and(|w| w.eq_ignore_ascii_case("close"))),
            _ => parts.any(|part| part.eq_ignore_ascii_case("keep-alive")),
        }
    }
}

fn refused(code: &'static str, why: &str) -> io::Error {
    io::Error::other(Error::coded(code, format!("Parse Error: {why}")))
}

fn after_close() -> io::Error {
    refused("HPE_CLOSED_CONNECTION", "Data after `Connection: close`")
}

fn bad_token(why: &str) -> io::Error {
    refused("HPE_INVALID_HEADER_TOKEN", why)
}

fn bad_length(why: &str) -> io::Error {
    refused("HPE_INVALID_CONTENT_LENGTH", why)
}

fn bad_encoding(why: &str) -> io::Error {
    refused("HPE_INVALID_TRANSFER_ENCODING", why)
}

/// Whether something was read to its end, and not only until the connection closed.
fn whole(read: io::Result<()>) -> io::Result<bool> {
    match read {
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        read => read.map(|()| true),
    }
}

fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// Whether a byte may be part of a value: a tab or anything else that is not a control character.
fn is_text(byte: u8) -> bool {
    byte == b'\t' || (byte >= b' ' && byte != 0x7f)
}

struct Reader<'a, R> {
    stream: &'a mut BufReader<R>,
    arm: &'a dyn Fn() -> io::Result<()>,
    is_strict: bool,
    /// How much of the header limit is used.
    size: usize,
    has_length: bool,
    has_encoding: bool,
}

impl<'a, R: Read> Reader<'a, R> {
    fn new(stream: &'a mut BufReader<R>, arm: &'a dyn Fn() -> io::Result<()>, is_strict: bool) -> Self {
        Reader { stream, arm, is_strict, size: 0, has_length: false, has_encoding: false }
    }

    /// The bytes that have arrived. There are none at the end.
    fn more(&mut self) -> io::Result<&[u8]> {
        if self.stream.buffer().is_empty() {
            (self.arm)()?;
        }
        match self.stream.fill_buf() {
            // Servers often close without saying goodbye first.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(&[]),
            read => read,
        }
    }

    fn peek(&mut self) -> io::Result<Option<u8>> {
        Ok(self.more()?.first().copied())
    }

    fn next(&mut self) -> io::Result<u8> {
        let byte = self.peek()?.ok_or(io::ErrorKind::UnexpectedEof)?;
        self.stream.consume(1);
        Ok(byte)
    }

    fn digit(&mut self) -> io::Result<Option<u8>> {
        Ok(self.next()?.checked_sub(b'0').filter(|d| *d < 10))
    }

    fn skip(&mut self, unwanted: [u8; 2]) -> io::Result<()> {
        while self.peek()?.is_some_and(|b| unwanted.contains(&b)) {
            self.stream.consume(1);
        }
        Ok(())
    }

    /// The text before the first byte that does not belong to it.
    fn text(&mut self, belongs: fn(u8) -> bool) -> io::Result<String> {
        let mut out = String::new();
        loop {
            let bytes = self.more()?;
            if bytes.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let n = bytes.iter().position(|b| !belongs(*b)).unwrap_or(bytes.len());
            let has_ended = n < bytes.len();
            // Header bytes are Latin-1.
            out.extend(bytes[..n].iter().copied().map(char::from));
            self.stream.consume(n);
            self.size += n;
            if self.size >= HEADER_LIMIT {
                return Err(refused("HPE_HEADER_OVERFLOW", "Header overflow"));
            }
            if has_ended {
                return Ok(out);
            }
        }
    }

    fn message(&mut self, is_head: bool) -> io::Result<Message> {
        (self.size, self.has_length, self.has_encoding) = (0, false, false);
        self.skip(*b"\r\n")?;
        let mut message = self.start_line()?;
        if self.peek()? == Some(b' ') {
            return Err(refused("HPE_UNEXPECTED_SPACE", "Unexpected space after start line"));
        }
        message.lines = self.headers()?;
        let last = |name: &str| message.lines.iter().rfind(|(k, _)| k == name).map(|(_, v)| v.as_str());
        let body = &mut message.body;
        message.is_whole = if is_head || matches!(message.status, 100..200 | 204 | 304) {
            true
        } else if let Some(encoding) = last("transfer-encoding") {
            let word = encoding.rsplit(',').next().unwrap_or_default().trim_matches([' ', '\t']);
            if word.eq_ignore_ascii_case("chunked") {
                whole(self.chunks(body))?
            } else {
                self.rest(body)?
            }
        } else if let Some(length) = last("content-length") {
            whole(self.exactly(length.trim_end_matches([' ', '\t']).parse().unwrap_or(u64::MAX), body))?
        } else {
            self.rest(body)?
        };
        Ok(message)
    }

    /// The status, the text after it and the version.
    fn start_line(&mut self) -> io::Result<Message> {
        let unknown = || refused("HPE_INVALID_CONSTANT", "Expected HTTP/, RTSP/ or ICE/");
        let first = self.next()?;
        let protocol = [&b"HTTP/"[..], b"RTSP/", b"ICE/"].into_iter().find(|p| p[0] == first).ok_or_else(unknown)?;
        for byte in &protocol[1..] {
            if self.next()? != *byte {
                return Err(unknown());
            }
        }
        let bad_version = |why: &str| refused("HPE_INVALID_VERSION", why);
        let major = self.digit()?.ok_or_else(|| bad_version("Invalid major version"))?;
        if self.next()? != b'.' {
            return Err(bad_version("Expected dot"));
        }
        let minor = self.digit()?.ok_or_else(|| bad_version("Invalid minor version"))?;
        if !matches!((major, minor), (0, 9) | (1, 0 | 1) | (2, 0)) {
            return Err(bad_version("Invalid HTTP version"));
        }
        if self.next()? != b' ' {
            return Err(bad_version("Expected space after version"));
        }
        let mut status = 0;
        for _ in 0..3 {
            let digit = self.digit()?.ok_or_else(|| refused("HPE_INVALID_STATUS", "Invalid status code"))?;
            status = status * 10 + u16::from(digit);
        }
        let mut reason = String::new();
        let end = match self.next()? {
            b' ' => {
                reason = self.text(|b| !matches!(b, b'\r' | b'\n'))?;
                self.next()?
            }
            b'\r' => b'\r',
            _ => return Err(refused("HPE_INVALID_STATUS", "Invalid response status")),
        };
        if end == b'\n' {
            return Err(refused("HPE_CR_EXPECTED", "Missing expected CR after response line"));
        }
        if self.next()? != b'\n' {
            return Err(refused("HPE_STRICT", "Expected LF after CR"));
        }
        Ok(Message { status, reason, version: format!("{major}.{minor}"), ..Message::default() })
    }

    /// Header lines and the empty line after them. The names are lowercase.
    fn headers(&mut self) -> io::Result<Vec<(String, String)>> {
        let mut out: Vec<(String, String)> = Vec::new();
        loop {
            match self.peek()? {
                Some(b'\r') => {
                    self.stream.consume(1);
                    return match self.next()? {
                        b'\n' => Ok(out),
                        _ => Err(refused("HPE_STRICT", "Expected LF after headers")),
                    };
                }
                Some(b'\n') => return Err(bad_token("Invalid header field char")),
                Some(b':') => return Err(bad_token("Invalid header token")),
                _ => {}
            }
            let name = self.text(is_token)?.to_ascii_lowercase();
            let has_own_rules = matches!(
                name.as_str(),
                "connection" | "content-length" | "proxy-connection" | "transfer-encoding" | "upgrade"
            );
            match self.next()? {
                b':' => {}
                b' ' if has_own_rules => return Err(bad_token("Invalid header field char")),
                _ => return Err(bad_token("Invalid header token")),
            }
            let is_length = name == "content-length";
            let is_encoding = name == "transfer-encoding";
            if self.is_strict && is_encoding && self.has_length {
                return Err(bad_encoding("Transfer-Encoding can't be present with Content-Length"));
            }
            if self.is_strict && is_length && self.has_encoding {
                return Err(bad_length("Content-Length can't be present with Transfer-Encoding"));
            }
            let value = self.value(is_length)?;
            if value.is_empty() && is_length {
                return Err(bad_length("Empty Content-Length"));
            }
            if value.is_empty() && is_encoding {
                return Err(bad_encoding("Empty Transfer-Encoding"));
            }
            self.has_length |= is_length;
            self.has_encoding |= is_encoding;
            out.push((name, value));
        }
    }

    fn value(&mut self, is_length: bool) -> io::Result<String> {
        self.skip(*b" \t")?;
        match self.peek()? {
            Some(b'\r') => {
                self.stream.consume(1);
                if self.next()? != b'\n' {
                    return Err(refused("HPE_STRICT", "Expected LF after CR"));
                }
                return match self.peek()?.ok_or(io::ErrorKind::UnexpectedEof)? {
                    b' ' | b'\t' => Err(bad_token("Invalid header value char")),
                    _ => Ok(String::new()),
                };
            }
            Some(b'\n') => return Err(bad_token("Invalid header value char")),
            _ => {}
        }
        if is_length && self.has_length {
            return Err(refused("HPE_UNEXPECTED_CONTENT_LENGTH", "Duplicate Content-Length"));
        }
        let value = self.text(is_text)?;
        let end = self.next()?;
        if is_length {
            let digits = value.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && value[..digits].parse::<u64>().is_err() {
                return Err(bad_length("Content-Length overflow"));
            }
            if !value[digits..].trim_matches([' ', '\t']).is_empty() || !matches!(end, b'\r' | b'\n') {
                return Err(bad_length("Invalid character in Content-Length"));
            }
        }
        match end {
            b'\r' => {}
            b'\n' => return Err(refused("HPE_CR_EXPECTED", "Missing expected CR after header value")),
            _ => return Err(bad_token("Invalid header value char")),
        }
        if self.next()? != b'\n' {
            return Err(refused("HPE_LF_EXPECTED", "Missing expected LF after header value"));
        }
        match self.peek()? {
            Some(b' ' | b'\t') => Err(bad_token("Unexpected whitespace after header value")),
            _ => Ok(value),
        }
    }

    fn exactly(&mut self, mut left: u64, out: &mut Vec<u8>) -> io::Result<()> {
        while left > 0 {
            let bytes = self.more()?;
            if bytes.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let n = bytes.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            out.extend(&bytes[..n]);
            self.stream.consume(n);
            left -= n as u64;
        }
        Ok(())
    }

    /// Everything until the connection closes, which is always whole.
    fn rest(&mut self, out: &mut Vec<u8>) -> io::Result<bool> {
        loop {
            let bytes = self.more()?;
            if bytes.is_empty() {
                return Ok(true);
            }
            out.extend(bytes);
            let n = bytes.len();
            self.stream.consume(n);
        }
    }

    fn chunks(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        loop {
            let size = self.chunk_size()?;
            if size == 0 {
                self.size = 0;
                return self.headers().map(drop);
            }
            self.exactly(size, out)?;
            match self.next()? {
                b'\r' if self.next()? == b'\n' => {}
                b'\n' => return Err(refused("HPE_CR_EXPECTED", "Missing expected CR after chunk data")),
                _ => return Err(refused("HPE_STRICT", "Expected LF after chunk data")),
            }
        }
    }

    fn chunk_size(&mut self) -> io::Result<u64> {
        let bad = |why: &str| refused("HPE_INVALID_CHUNK_SIZE", why);
        let mut size = None;
        let end = loop {
            let byte = self.next()?;
            let Some(digit) = char::from(byte).to_digit(16) else { break byte };
            let next = size.unwrap_or(0u64).checked_mul(16).ok_or_else(|| bad("Chunk size overflow"))?;
            size = Some(next + u64::from(digit));
        };
        let size = size.ok_or_else(|| bad("Invalid character in chunk size"))?;
        match end {
            b'\r' => {}
            b';' => self.chunk_extensions()?,
            b'\n' => return Err(refused("HPE_CR_EXPECTED", "Missing expected CR after chunk size")),
            _ => return Err(bad("Invalid character in chunk size")),
        }
        match self.next()? {
            b'\n' => Ok(size),
            _ => Err(refused("HPE_STRICT", "Expected LF after chunk size")),
        }
    }

    /// `name`, `name=value` or `name="value"`, with `;` between them, up to the end of the line.
    fn chunk_extensions(&mut self) -> io::Result<()> {
        let strict = |what: &str| Err(refused("HPE_STRICT", &format!("Invalid {what}")));
        let no_cr = |what: &str| Err(refused("HPE_CR_EXPECTED", &format!("Missing expected CR after chunk {what}")));
        loop {
            let mut byte = self.next()?;
            if matches!(byte, b' ' | b'\r') {
                return strict("character in chunk extensions");
            }
            while is_token(byte) {
                byte = self.next()?;
            }
            match byte {
                b';' => continue,
                b'\r' => return Ok(()),
                b'\n' => return no_cr("extension name"),
                b'=' => byte = self.next()?,
                _ => return strict("character in chunk extensions name"),
            }
            while is_token(byte) {
                byte = self.next()?;
            }
            let is_quoted = byte == b'"';
            if is_quoted {
                loop {
                    match self.next()? {
                        b'"' => break,
                        b'\\' if !is_text(self.next()?) => {
                            return strict("quoted-pair in chunk extensions quoted value")
                        }
                        b if is_text(b) => {}
                        _ => return strict("character in chunk extensions quoted value"),
                    }
                }
                byte = self.next()?;
            }
            match byte {
                b';' => {}
                b'\r' => return Ok(()),
                b'\n' => return no_cr("extension value"),
                _ if is_quoted => return strict("character in chunk extensions quote value"),
                _ => return strict("character in chunk extensions value"),
            }
        }
    }

    /// Checks what arrived together with the end of a reply. Empty lines and further replies are fine.
    fn check_rest(&mut self, message: &Message) -> io::Result<()> {
        // After 101 the connection belongs to another protocol.
        let is_over = |message: &Message| !message.is_whole || message.status == 101;
        if self.stream.buffer().is_empty() || is_over(message) {
            return Ok(());
        }
        let mut stays_open = message.stays_open();
        let mut rest = BufReader::new(self.stream.buffer());
        let mut next = Reader::new(&mut rest, self.arm, self.is_strict);
        loop {
            next.skip(*b"\r\n")?;
            if next.peek()?.is_none() {
                return Ok(());
            }
            if !stays_open {
                return Err(after_close());
            }
            match next.message(false) {
                Ok(message) if is_over(&message) => return Ok(()),
                Ok(message) => stays_open = message.stays_open(),
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out one byte at a time.
    struct Drip<'a>(&'a [u8]);

    impl Read for Drip<'_> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(out.len()).min(1);
            let (now, later) = self.0.split_at(n);
            out[..n].copy_from_slice(now);
            self.0 = later;
            Ok(n)
        }
    }

    fn outcome(stream: impl Read) -> String {
        match read(&mut BufReader::new(stream), &|| Ok(()), "GET", &Call::default()) {
            Ok(r) => {
                format!("{} {:?} {:?} {:?} {:?}", r.status, r.reason, r.headers, r.body, r.broken.map(|e| e.message))
            }
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn pieces_of_any_size_read_the_same() {
        let length = "Content-Length: 2\r\n\r\nhi";
        let chunked = "Transfer-Encoding: chunked\r\n\r\n";
        for (rest, expected) in [
            (
                format!("X: a\t \r\nx: b\r\n{length}"),
                r#"200 "OK" {"x": String("a, b"), "content-length": String("2")} [104, 105] None"#,
            ),
            (
                format!("{chunked}1;a=\"b\\\"\"\r\nh\r\n1\r\ni\r\n0\r\nX: 1\r\n\r\n"),
                r#"200 "OK" {"transfer-encoding": String("chunked")} [104, 105] None"#,
            ),
            (
                format!("{chunked}5\r\nhi"),
                r#"200 "OK" {"transfer-encoding": String("chunked")} [] Some("stream has been aborted")"#,
            ),
            ("\r\nhi".into(), r#"200 "OK" {} [104, 105] None"#),
            ("X: 1\r\n".into(), "unexpected end of file"),
            (format!("X: {}\r\n{length}", "a".repeat(HEADER_LIMIT)), "Parse Error: Header overflow"),
            (format!("X: a\r\n b\r\n{length}"), "Parse Error: Unexpected whitespace after header value"),
            (format!("{length}\r\n\r\n"), r#"200 "OK" {"content-length": String("2")} [104, 105] None"#),
        ] {
            let text = format!("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n{rest}");
            assert_eq!(outcome(text.as_bytes()), expected);
            assert_eq!(outcome(Drip(text.as_bytes())), expected);
        }
    }

    #[test]
    fn nothing_may_follow_but_replies() {
        let reply = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi";
        assert!(outcome(format!("{reply}{reply}").as_bytes()).starts_with("200"));
        assert_eq!(outcome(format!("{reply}{reply}!").as_bytes()), "Parse Error: Expected HTTP/, RTSP/ or ICE/");
        let last = reply.replace("Content", "Connection: x, close\r\nContent");
        assert_eq!(outcome(format!("{last}!").as_bytes()), "Parse Error: Data after `Connection: close`");
    }
}
