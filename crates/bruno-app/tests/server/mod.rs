//! A small server for the tests. A test says what comes back, and gets what has arrived.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::Duration;

/// A request as it has arrived.
#[derive(Debug)]
pub struct Arrived {
    pub method: String,
    pub target: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

fn read(stream: &mut BufReader<TcpStream>) -> Option<Arrived> {
    let mut line = String::new();
    let next = |stream: &mut BufReader<TcpStream>, line: &mut String| {
        line.clear();
        stream.read_line(line).ok().filter(|count| *count > 0).map(|_| line.trim_end().to_string())
    };
    let first = next(stream, &mut line)?;
    let mut words = first.split(' ');
    let (method, target) = (words.next()?.to_string(), words.next()?.to_string());
    let mut headers = BTreeMap::new();
    while let Some(header) = next(stream, &mut line).filter(|line| !line.is_empty()) {
        let (name, value) = header.split_once(':')?;
        headers.insert(name.to_lowercase(), value.trim().to_string());
    }
    if headers.get("expect").is_some_and(|value| value == "100-continue") {
        stream.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n").ok()?;
    }
    let mut body = Vec::new();
    if headers.get("transfer-encoding").is_some_and(|value| value == "chunked") {
        loop {
            let size = usize::from_str_radix(&next(stream, &mut line)?, 16).ok()?;
            let mut chunk = vec![0; size + 2];
            stream.read_exact(&mut chunk).ok()?;
            body.extend(&chunk[..size]);
            if size == 0 {
                break;
            }
        }
    } else if let Some(size) = headers.get("content-length").and_then(|size| size.parse().ok()) {
        body.resize(size, 0);
        stream.read_exact(&mut body).ok()?;
    }
    Some(Arrived { method, target, headers, body })
}

/// Gives `answer` everything that arrives. It returns the status with the headers, and the body.
pub fn serve(answer: fn(&Arrived) -> (&'static str, String)) -> (u16, Receiver<Arrived>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, receiver) = channel();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let sender = sender.clone();
            thread::spawn(move || {
                stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
                let mut stream = BufReader::new(stream);
                let Some(request) = read(&mut stream) else { return };
                let (first, body) = answer(&request);
                let size = body.len();
                let body = if request.method == "HEAD" { "" } else { &body };
                // A test may be over by now.
                let _ = sender.send(request);
                let answer = format!("HTTP/1.1 {first}\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{body}");
                let _ = stream.get_mut().write_all(answer.as_bytes());
            });
        }
    });
    (port, receiver)
}
