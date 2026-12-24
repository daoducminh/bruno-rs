//! The HTTP server the recorded cases talk to. It answers the same way every time and can show
//! exactly what reached it, so a case records what a program puts on the wire.
//!
//! - `/reply?status=&reason=&h=Name: value&body=&b64=&chunked=1` answers with just that
//! - `/raw?b64=` answers with these very bytes and hangs up
//! - `/token?…` hands out an OAuth 2 token; the request that uses it shows how it was asked for
//! - `/digest?…` and `/ntlm` ask for credentials first
//! - `/drop` hangs up, `/wait?ms=` answers late, `CONNECT` is refused
//! - anything else, proxied requests included, is echoed as JSON

use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

type Tokens = Arc<Mutex<HashMap<String, Value>>>;

struct Request {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

struct Reply {
    /// Without one the body is everything that is sent.
    status: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    chunked: bool,
}

/// Serves until the listener fails. Every connection gets its own thread.
pub fn serve(listener: TcpListener) {
    let tokens = Tokens::default();
    for stream in listener.incoming() {
        let (Ok(stream), tokens) = (stream, tokens.clone()) else { return };
        std::thread::spawn(move || drop(converse(stream, &tokens)));
    }
}

fn converse(stream: TcpStream, tokens: &Tokens) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    while let Some(request) = read_request(&mut reader)? {
        let Some(reply) = answer(&request, tokens) else { return Ok(()) };
        if reply.status.is_empty() {
            return writer.write_all(&reply.body);
        }
        let mut head = format!("HTTP/1.1 {}\r\n", reply.status);
        for (name, value) in &reply.headers {
            head += &format!("{name}: {value}\r\n");
        }
        let bodyless = request.method == "HEAD" || reply.status.starts_with("204") || reply.status.starts_with("304");
        head += &if reply.chunked {
            "Transfer-Encoding: chunked\r\n\r\n".into()
        } else {
            format!("Content-Length: {}\r\n\r\n", reply.body.len())
        };
        writer.write_all(head.as_bytes())?;
        if reply.chunked {
            for piece in reply.body.chunks(5) {
                writer.write_all(&[format!("{:x}\r\n", piece.len()).as_bytes(), piece, b"\r\n"].concat())?;
            }
            writer.write_all(b"0\r\n\r\n")?;
        } else if !bodyless {
            writer.write_all(&reply.body)?;
        }
        if request.header("connection").is_some_and(|c| c.eq_ignore_ascii_case("close")) {
            return Ok(());
        }
    }
    Ok(())
}

fn read_request(reader: &mut BufReader<TcpStream>) -> std::io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut words = line.split_whitespace().map(String::from);
    let (Some(method), Some(target)) = (words.next(), words.next()) else { return Ok(None) };
    let mut request = Request { method, target, headers: Vec::new(), body: Vec::new() };
    loop {
        let mut raw = Vec::new();
        reader.read_until(b'\n', &mut raw)?;
        // Header values are Latin-1 on the wire.
        let line: String = raw.iter().map(|b| char::from(*b)).collect();
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        request.headers.push((name.into(), value.trim().into()));
    }
    if request.header("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size)?;
            let size = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
            let mut piece = vec![0; size + 2];
            reader.read_exact(&mut piece)?;
            if size == 0 {
                break;
            }
            request.body.extend(&piece[..size]);
        }
    } else if let Some(length) = request.header("content-length").and_then(|l| l.parse().ok()) {
        request.body = vec![0; length];
        reader.read_exact(&mut request.body)?;
    }
    Ok(Some(request))
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    fn describe(&self) -> Value {
        json!({
            "method": self.method,
            "url": self.target,
            "headers": self.headers.iter().map(|(n, v)| format!("{n}: {v}")).collect::<Vec<_>>(),
            "body": String::from_utf8_lossy(&self.body),
        })
    }
}

fn decode(text: &str, plus: bool) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 2;
            }
            (b'+', _) if plus => out.push(b' '),
            (b, _) => out.push(b),
        }
        i += 1;
    }
    out
}

fn from_base64(text: &str) -> Vec<u8> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut bits, mut have) = (0u32, 0);
    for value in text.bytes().filter_map(|b| alphabet.iter().position(|a| *a == b)) {
        bits = bits << 6 | value as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    out
}

fn json_reply(value: &Value) -> Reply {
    Reply {
        status: "200 OK".into(),
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: value.to_string().into_bytes(),
        chunked: false,
    }
}

fn unauthorized(challenge: &str) -> Reply {
    Reply {
        status: "401 Unauthorized".into(),
        headers: vec![("WWW-Authenticate".into(), challenge.into())],
        body: b"who are you?".to_vec(),
        chunked: false,
    }
}

fn answer(request: &Request, tokens: &Tokens) -> Option<Reply> {
    let (path, query) = request.target.split_once('?').unwrap_or((&request.target, ""));
    let given: Vec<(String, Vec<u8>)> = query
        .split('&')
        .map(|p| p.split_once('=').unwrap_or((p, "")))
        .map(|(n, v)| (n.into(), decode(v, true)))
        .collect();
    let all = |name: &str| -> Vec<String> {
        given.iter().filter(|(n, _)| n == name).map(|(_, v)| String::from_utf8_lossy(v).into_owned()).collect()
    };
    let first = |name: &str| all(name).into_iter().next();
    if request.method == "CONNECT" {
        return Some(Reply { status: "502 Bad Gateway".into(), headers: Vec::new(), body: Vec::new(), chunked: false });
    }
    Some(match path {
        "/drop" => return None,
        "/reply" => {
            let status = first("status").unwrap_or("200".into());
            let reason = first("reason").unwrap_or(if status == "200" { "OK".into() } else { "Whatever".into() });
            Reply {
                status: format!("{status} {reason}"),
                headers: all("h").iter().filter_map(|h| h.split_once(": ")).map(|(n, v)| (n.into(), v.into())).collect(),
                body: first("b64").map_or(first("body").unwrap_or_default().into_bytes(), |b| from_base64(&b)),
                chunked: first("chunked").is_some(),
            }
        }
        "/raw" => Reply {
            status: String::new(),
            headers: Vec::new(),
            body: from_base64(&first("b64").unwrap_or_default()),
            chunked: false,
        },
        "/token" => {
            let asked = request.describe();
            let mut hash = DefaultHasher::new();
            asked.to_string().hash(&mut hash);
            let token = format!("token-{:016x}", hash.finish());
            tokens.lock().ok()?.insert(token.clone(), asked);
            match first("reply") {
                Some(text) => json_reply(&serde_json::from_str(&text.replace("TOKEN", &token)).unwrap_or(Value::Null)),
                None => json_reply(&json!({"access_token": token, "token_type": "Bearer", "expires_in": 3600})),
            }
        }
        "/digest" if request.header("authorization").is_none() => unauthorized(&first("challenge").unwrap_or(
            r#"Digest realm="parity", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c0", qop="auth", opaque="5ccc069c403ebaf9f0171e9517f40e41""#.into(),
        )),
        "/ntlm" => match request.header("authorization") {
            None => unauthorized("NTLM"),
            // A first message is answered with a challenge for the domain `PARITY`.
            Some(a) if a.starts_with("NTLM TlRMTVNTUAAB") => unauthorized(
                "NTLM TlRMTVNTUAACAAAADAAMADgAAAAFgokAASNFZ4mrze8AAAAAAAAAAHIAcgBEAAAABgGxHQAAAA9QAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAQAMAFMARQBSAFYARQBSAAQAHABwAGEAcgBpAHQAeQAuAGUAeABhAG0AcABsAGUAAwAqAHMAZQByAHYAZQByAC4AcABhAHIAaQB0AHkALgBlAHgAYQBtAHAAbABlAAAAAAA=",
            ),
            Some(_) => match first("to") {
                Some(to) => Reply { status: "307 Temporary Redirect".into(), headers: vec![("Location".into(), to)], body: Vec::new(), chunked: false },
                None => json_reply(&json!({"method": request.method, "url": request.target, "signed": true})),
            },
        },
        _ => {
            if path == "/wait" {
                std::thread::sleep(Duration::from_millis(first("ms").and_then(|m| m.parse().ok()).unwrap_or(0)));
            }
            let mut shown = request.describe();
            let text = shown.to_string();
            // The way a token was asked for is part of what the program sent.
            let used = tokens.lock().ok()?.iter().find(|(token, _)| text.contains(token.as_str())).map(|(_, asked)| asked.clone());
            if let Some(asked) = used {
                shown["tokenRequest"] = asked;
            }
            json_reply(&shown)
        }
    })
}
