//! Runs the code that the app writes for requests, and looks at what arrives at a server.
//!
//! It needs the languages, so it only runs when somebody asks for it. What is not installed is left out:
//!
//!     cargo test -p bruno-app --test snippets -- --ignored --nocapture
//!
//! With the name of a language at the end, only that one runs.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::thread;
use std::time::Duration;

use bruno_app::model::snippet::{Body, Content, Part, Sketch, Target};

const TEXT: &str = "{\n  \"a\": \"it's $HOME ${x} #{x} #$x `y` %s %d \\\\ \\n é 日本\",\n  \"b\": '''\n}";
const ODD: &str = "it's \"fine\" $HOME \\ `x` #{y}";
const BYTES: &[u8] = b"\x00\x01\xff\xfe\r\nabc\"'\\";

/// A request as it has arrived.
#[derive(Debug)]
struct Arrived {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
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

/// Answers everything with `hello`, and sends `/from` to `/to`.
fn serve() -> (u16, Receiver<Arrived>) {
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
                let first = match request.target.as_str() {
                    "/from" => "302 Found\r\nLocation: /to",
                    _ => "200 OK",
                };
                let body = if request.method == "HEAD" { "" } else { "hello" };
                sender.send(request).unwrap();
                let answer = format!("HTTP/1.1 {first}\r\nContent-Length: 5\r\nConnection: close\r\n\r\n{body}");
                let _ = stream.get_mut().write_all(answer.as_bytes());
            });
        }
    });
    (port, receiver)
}

fn command(target: Target, folder: &Path, code: &str) -> Option<Command> {
    let (file, program, arguments): (&str, &str, &[&str]) = match target {
        Target::Curl => ("run.sh", "sh", &["run.sh"]),
        Target::JavaScript => ("run.mjs", "node", &["run.mjs"]),
        Target::Python => ("run.py", "python3", &["run.py"]),
        Target::Go => ("run.go", "go", &["run", "run.go"]),
        Target::Java => ("Main.java", "java", &["Main.java"]),
        Target::Php => ("run.php", "php", &["run.php"]),
        Target::Ruby => ("run.rb", "ruby", &["run.rb"]),
        Target::PowerShell => ("run.ps1", "pwsh", &["run.ps1"]),
        Target::CSharp => ("Program.cs", "dotnet", &["run"]),
        Target::Rust => ("main.rs", "cargo", &["run", "--quiet"]),
        Target::Http => return None,
    };
    std::fs::write(folder.join(file), code).unwrap();
    if target == Target::Rust {
        let feature = code.lines().next().unwrap().trim_start_matches("// ");
        let project = "[package]\nname = \"snippet\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[[bin]]\nname = \
                       \"snippet\"\npath = \"main.rs\"\n\n[workspace]\n\n[dependencies]\n";
        std::fs::write(folder.join("Cargo.toml"), format!("{project}{feature}\n")).unwrap();
    }
    if target == Target::CSharp {
        let project = "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>\
                       net8.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup></Project>";
        std::fs::write(folder.join("run.csproj"), project).unwrap();
    }
    let version = if program == "go" { "version" } else { "--version" };
    Command::new(program).arg(version).output().ok()?;
    let mut command = Command::new(program);
    command.args(arguments).current_dir(folder);
    // This machine may send everything else over a proxy.
    for name in ["http_proxy", "HTTP_PROXY", "all_proxy", "ALL_PROXY"] {
        command.env_remove(name);
    }
    if target == Target::Rust {
        command.env("CARGO_TARGET_DIR", Path::new(env!("CARGO_TARGET_TMPDIR")).join("snippet"));
    }
    Some(command)
}

/// Name, file name, type and content.
type Field = (String, Option<String>, Option<String>, Vec<u8>);

/// The parts of a form.
fn parts(request: &Arrived) -> Vec<Field> {
    let kind = &request.headers["content-type"];
    let boundary = format!("--{}", kind.split("boundary=").nth(1).unwrap().trim_matches('"'));
    let find = |bytes: &[u8], wanted: &[u8]| bytes.windows(wanted.len()).position(|part| part == wanted);
    let mut rest = &request.body[..];
    let mut out = Vec::new();
    while let Some(start) = find(rest, boundary.as_bytes()) {
        rest = &rest[start + boundary.len()..];
        if rest.starts_with(b"--") {
            break;
        }
        rest = &rest[2..];
        let middle = find(rest, b"\r\n\r\n").unwrap();
        let head = String::from_utf8(rest[..middle].to_vec()).unwrap();
        let end = find(rest, format!("\r\n{boundary}").as_bytes()).unwrap();
        let content = rest[middle + 4..end].to_vec();
        let word = |name: &str| {
            let after = head.split(&format!("{name}=")).nth(1)?;
            Some(after.split([';', '\r']).next().unwrap().trim_matches('"').to_string())
        };
        let kind = head.lines().find(|line| line.to_lowercase().starts_with("content-type:"));
        let kind = kind.map(|line| line[13..].trim().to_string());
        out.push((word(" name").unwrap(), word("filename"), kind, content));
    }
    out
}

/// Runs one program and gives back everything that has arrived.
fn arrived(target: Target, name: &str, sketch: &Sketch, requests: &Receiver<Arrived>) -> Option<Vec<Arrived>> {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.bin"), BYTES).unwrap();
    let code = sketch.write(target);
    let output = command(target, folder.path(), &code)?.output().unwrap();
    let (out, trouble) = (String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "{target:?}, {name}:\n{code}\n{out}\n{trouble}");
    if sketch.method != "HEAD" {
        assert!(out.contains("hello"), "{target:?}, {name}: {out}\n{trouble}");
    }
    // Net::HTTP of Ruby does not follow, and the remarks say so.
    let is_told = target == Target::Ruby && name == "follow" && !sketch.remarks(target).is_empty();
    if target != Target::Curl {
        assert!(out.contains(if name == "stay" || is_told { "302" } else { "200" }), "{target:?}, {name}: {out}");
    }
    Some(requests.try_iter().collect())
}

fn try_all(target: Target) {
    let (port, requests) = serve();
    let base = |method: &str, path: &str, body: Body| Sketch {
        method: method.into(),
        url: format!("http://127.0.0.1:{port}{path}"),
        headers: vec![("Accept".into(), "text/plain".into()), ("X-Odd".into(), ODD.into())],
        body,
        follows: true,
        ..Sketch::default()
    };
    let with_type = |mut sketch: Sketch, kind: &str| {
        sketch.headers.push(("Content-Type".into(), kind.into()));
        sketch
    };
    let part = |name: &str, content, kind: Option<&str>| Part {
        name: name.into(),
        content,
        content_type: kind.map(Into::into),
    };

    let sketch = base("GET", "/users?a=1&b=%20x&c=it's", Body::None);
    let Some(got) = arrived(target, "get", &sketch, &requests) else {
        println!("{target:?} is not installed");
        return;
    };
    assert_eq!(got.len(), 1, "{target:?}");
    // Some write the quote in another way, which means the same.
    let address = got[0].target.replace("%27", "'");
    assert_eq!((got[0].method.as_str(), address.as_str()), ("GET", "/users?a=1&b=%20x&c=it's"), "{target:?}");
    assert_eq!(got[0].headers["accept"], "text/plain", "{target:?}");
    assert_eq!(got[0].headers["x-odd"], ODD, "{target:?}");
    assert!(got[0].body.is_empty(), "{target:?}");

    for text in [TEXT, "one line", "ends\n", "quote\n\"", "windows\r\nlines"] {
        let sketch = with_type(base("POST", "/text", Body::Text(text.into())), "application/json");
        let got = arrived(target, "text", &sketch, &requests).unwrap();
        assert_eq!(String::from_utf8_lossy(&got[0].body), text, "{target:?}");
        assert_eq!(got[0].headers["content-type"], "application/json", "{target:?}");
    }

    let rows = [("a b", "c&d=e"), ("plus", "1 + 1"), ("é", "日本 $x #{y}"), ("empty", "")];
    let rows: Vec<(String, String)> = rows.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
    let sketch = with_type(base("POST", "/form", Body::Form(rows.clone())), "application/x-www-form-urlencoded");
    let got = arrived(target, "form", &sketch, &requests).unwrap();
    let found: Vec<(String, String)> = url::form_urlencoded::parse(&got[0].body).into_owned().collect();
    assert_eq!(found, rows, "{target:?}");
    assert!(got[0].headers["content-type"].starts_with("application/x-www-form-urlencoded"), "{target:?}");

    let sketch = with_type(base("PUT", "/file", Body::File("a.bin".into())), "application/octet-stream");
    let got = arrived(target, "file", &sketch, &requests).unwrap();
    assert_eq!((got[0].method.as_str(), &got[0].body[..]), ("PUT", BYTES), "{target:?}");

    let list = vec![
        part("text", Content::Text("it's \"a\" $x #{y} é\nline".into()), None),
        part("json", Content::Text("{\"a\": 1}".into()), Some("application/json")),
        part("file", Content::File("a.bin".into()), None),
        part("typed", Content::File("a.bin".into()), Some("image/png")),
    ];
    let sketch = base("POST", "/parts", Body::Parts(list));
    let got = arrived(target, "parts", &sketch, &requests).unwrap();
    let found = parts(&got[0]);
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    assert_eq!(found.len(), 4, "{target:?}: {}", text(&got[0].body));
    let first = text(&found[0].3);
    // The standard of fetch asks for other ends of lines, and the remarks say so.
    let first = if sketch.remarks(target).is_empty() { first } else { first.replace("\r\n", "\n") };
    assert_eq!((found[0].0.as_str(), first.as_str()), ("text", "it's \"a\" $x #{y} é\nline"), "{target:?}");
    assert_eq!((found[1].0.as_str(), text(&found[1].3)), ("json", "{\"a\": 1}".into()), "{target:?}");
    assert_eq!((found[2].1.as_deref(), &found[2].3[..]), (Some("a.bin"), BYTES), "{target:?}");
    assert_eq!((found[3].1.as_deref(), &found[3].3[..]), (Some("a.bin"), BYTES), "{target:?}");
    if target != Target::PowerShell {
        assert_eq!(found[1].2.as_deref(), Some("application/json"), "{target:?}");
        assert_eq!(found[3].2.as_deref(), Some("image/png"), "{target:?}");
    }

    let got = arrived(target, "delete", &base("DELETE", "/users/1", Body::None), &requests).unwrap();
    assert_eq!((got[0].method.as_str(), got[0].body.len()), ("DELETE", 0), "{target:?}");
    let got = arrived(target, "head", &base("HEAD", "/users", Body::None), &requests).unwrap();
    assert_eq!(got[0].method, "HEAD", "{target:?}");

    let mut sketch = base("GET", "/from", Body::None);
    let got = arrived(target, "follow", &sketch, &requests).unwrap();
    assert!(got.len() == 2 || target == Target::Ruby, "{target:?}: {got:?}");
    sketch.follows = false;
    let got = arrived(target, "stay", &sketch, &requests).unwrap();
    assert_eq!(got.len(), 1, "{target:?}");
    println!("{target:?} is fine");
}

macro_rules! languages {
    ($($name:ident: $target:ident),* $(,)?) => {
        $(
            #[test]
            #[ignore = "needs the language"]
            fn $name() {
                try_all(Target::$target);
            }
        )*

        #[test]
        fn every_language_has_a_test() {
            let tested = [Target::Http, $(Target::$target),*];
            assert!(Target::ALL.iter().all(|(target, ..)| tested.contains(target)));
        }
    };
}

languages! {
    curl: Curl,
    javascript: JavaScript,
    python: Python,
    go: Go,
    rust: Rust,
    java: Java,
    csharp: CSharp,
    php: Php,
    ruby: Ruby,
    powershell: PowerShell,
}

#[test]
fn the_plain_text_is_a_request() {
    let (port, requests) = serve();
    let sketch = Sketch {
        method: "POST".into(),
        url: format!("http://127.0.0.1:{port}/a?b=c#d"),
        headers: vec![("X-Odd".into(), ODD.into())],
        body: Body::Text(TEXT.into()),
        ..Sketch::default()
    };
    let code = sketch.write(Target::Http);
    let (head, body) = code.split_once("\n\n").unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(format!("{}\r\n\r\n{body}", head.replace('\n', "\r\n")).as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.ends_with("hello"));
    let got = requests.recv().unwrap();
    assert_eq!((got.method.as_str(), got.target.as_str()), ("POST", "/a?b=c"));
    assert_eq!(String::from_utf8_lossy(&got.body), TEXT);
    assert_eq!(got.headers["host"], format!("127.0.0.1:{port}"));
}
