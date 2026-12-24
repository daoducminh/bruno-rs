//! What an interface needs from the engine: to follow a request, to stop it, to ask for variables, and to get back
//! what scripts changed.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bruno_engine::collection::Collection;
use bruno_engine::filestore::Format;
use bruno_engine::prepare::Scopes;
use bruno_engine::runner::{Mode, Options, Runner};
use bruno_engine::watch::{Event, Phase, Watch, STOPPED};
use serde_json::{json, Value};
use tempfile::TempDir;

/// Answers every request with a JSON text, which is also a token, and with a cookie. Only at `/wait` it says nothing.
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let answer = |stream: TcpStream| {
        let mut reader = BufReader::new(&stream);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
            if line.trim().is_empty() {
                break;
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        let path = first.split(' ').nth(1).unwrap();
        if path.starts_with("/wait") {
            std::thread::sleep(Duration::from_secs(30));
        }
        let body = json!({"path": path, "access_token": "abc"}).to_string();
        let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nset-cookie: seen=yes; Path=/\r\n";
        write!(&stream, "{head}content-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
    };
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            std::thread::spawn(move || answer(stream.unwrap()));
        }
    });
    address
}

fn request(name: &str, url: &str, more: &str) -> String {
    format!(
        "meta {{\n  name: {name}\n  type: http\n  seq: 1\n}}\n\nget {{\n  url: {url}\n  body: none\n  auth: none\n}}\n{more}"
    )
}

struct Setup {
    folder: TempDir,
    runner: Runner,
    events: Arc<Mutex<Vec<Event>>>,
}

fn setup(files: &[(&str, &str)]) -> Setup {
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("bruno.json"), r#"{"version": "1", "name": "test", "type": "collection"}"#).unwrap();
    for (name, content) in files {
        fs::write(folder.path().join(name), content).unwrap();
    }
    let collection = Collection::load(folder.path(), Format::Bru, &mut |path, e| panic!("{}: {e}", path.display()));
    let collection = collection.unwrap_or_else(|_| panic!("the collection does not load"));
    let options = Options { mode: Mode::Standalone, ..Options::default() };
    let mut runner = Runner::new(collection, Scopes::default(), options);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    runner.watch = Watch::new(move |event| sink.lock().unwrap().push(event));
    Setup { folder, runner, events }
}

impl Setup {
    fn run(&mut self, file: &str) -> Value {
        let item = self.runner.collection.tree_path(&self.folder.path().join(file)).pop().unwrap();
        self.runner.run(&item)
    }

    /// Stops the run a moment after it has begun, and gives what it says and how long it still took.
    fn stopped(&mut self, file: &str) -> (Value, Duration) {
        let watch = self.runner.watch.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            watch.stop();
            Instant::now()
        });
        let result = self.run(file);
        let end = Instant::now();
        (result, end - stopper.join().unwrap())
    }

    /// One word or two for each event.
    fn story(&self) -> Vec<String> {
        let phase = |phase: &Phase| phase.title().to_string();
        let tell = |event: &Event| match event {
            Event::Console { level, text, .. } => Some(format!("{level}: {text}")),
            Event::Warning(text) => Some(format!("warning: {text}")),
            Event::Script(p) => Some(phase(p)),
            Event::ScriptFailed { phase: p, message, .. } => Some(format!("{} failed: {message}", phase(p))),
            Event::Unknown(names) => Some(format!("unknown: {}", names.join(", "))),
            Event::Body(body) => Some(format!("body: {body}")),
            Event::Nested(path) => Some(format!("nested: {}", path.as_deref().unwrap_or("done"))),
            Event::Note { .. } => None,
            Event::Sent { purpose, method, url, .. } => {
                let path = url.split_once("://").and_then(|(_, rest)| rest.find('/').map(|at| &rest[at..]));
                Some(format!("{purpose:?} {method} {}", path.unwrap_or_default()))
            }
            Event::Received { reply, .. } => Some(format!("got {}", reply.status)),
            Event::Failed { message, .. } => Some(format!("failed: {message}")),
        };
        self.events.lock().unwrap().iter().filter_map(tell).collect()
    }
}

#[test]
fn tells_what_happens() {
    let address = server();
    let more = format!(
        "\nscript:pre-request {{\n  console.log('before', 1);\n  await bru.sendRequest({{ url: 'http://{address}/helper' }});\n  await bru.runRequest('second');\n}}\n\nscript:post-response {{\n  res.setBody({{ mine: true }});\n}}\n\ntests {{\n  test('fine', () => expect(res.body.mine).to.equal(true));\n  throw new Error('oh no');\n}}\n"
    );
    let mut setup = setup(&[
        ("first.bru", &request("first", &format!("http://{address}/first?who={{{{nobody}}}}"), &more)),
        ("second.bru", &request("second", &format!("http://{address}/second"), "")),
    ]);
    let result = setup.run("first.bru");
    assert_eq!(
        setup.story(),
        [
            "Pre-Request Script",
            "log: before 1",
            "Script GET /helper",
            "got 200",
            "nested: second.bru",
            "Request GET /second",
            "got 200",
            "nested: done",
            "unknown: nobody",
            "Request GET /first?who={{nobody}}",
            "got 200",
            "Post-Response Script",
            "Test Script",
            "Test Script failed: oh no",
            r#"body: {"mine":true}"#,
        ]
    );
    assert_eq!((&result["status"], &result["response"]["status"]), (&json!("pass"), &json!(200)));
    let tests: Vec<_> = result["testResults"].as_array().unwrap().iter().map(|t| &t["status"]).collect();
    assert_eq!(tests, ["pass", "fail"]);
    let events = setup.events.lock().unwrap();
    let place = events.iter().find_map(|e| match e {
        Event::ScriptFailed { place, .. } => Some(place.clone()),
        _ => None,
    });
    assert!(place.unwrap().contains(">"), "the text shows the line of the mistake");
    let raw = events.iter().rev().find_map(|e| match e {
        Event::Received { reply, .. } => Some(reply.body.clone()),
        _ => None,
    });
    assert_eq!(raw.unwrap(), br#"{"path":"/first?who={{nobody}}","access_token":"abc"}"#);
}

#[test]
fn tells_that_nobody_answers() {
    let mut setup = setup(&[("a.bru", &request("a", "http://127.0.0.1:1/x", ""))]);
    let result = setup.run("a.bru");
    let error = result["error"].as_str().unwrap();
    assert!(error.contains("ECONNREFUSED"), "{error}");
    assert_eq!(setup.story(), ["Request GET /x".to_string(), format!("failed: {error}")]);
}

#[test]
fn stops_wherever_it_waits() {
    let address = server();
    let script =
        |code: &str| request("a", &format!("http://{address}/x"), &format!("\nscript:pre-request {{\n  {code}\n}}\n"));
    for (what, file) in [
        ("a server", request("a", &format!("http://{address}/wait"), "")),
        ("a loop", script("while (true) {}")),
        ("a loop that waits", script("while (true) { await null; }")),
        ("a pause", script("await bru.sleep(30000);")),
        ("a request of a script", script(&format!("await bru.sendRequest({{ url: 'http://{address}/wait' }});"))),
    ] {
        let mut setup = setup(&[("a.bru", &file)]);
        let (result, late) = setup.stopped("a.bru");
        assert!(late < Duration::from_secs(3), "{what}: {late:?}");
        assert_eq!(result["status"], "error", "{what}");
        assert!(setup.runner.watch.is_stopped());
        // Nothing starts any more.
        assert_eq!(setup.run("a.bru")["status"], "error", "{what}");
    }
    let mut setup = setup(&[("a.bru", &request("a", &format!("http://{address}/x"), ""))]);
    setup.runner.watch.stop();
    assert_eq!(setup.run("a.bru")["error"], STOPPED);
}

#[test]
fn asks_for_variables() {
    let address = server();
    let url = format!("http://{address}/{{{{?Which one}}}}/{{{{second}}}}");
    let mut setup = setup(&[("a.bru", &request("a", &url, ""))]);
    let item = setup.runner.collection.tree_path(&setup.folder.path().join("a.bru")).pop().unwrap();
    setup.runner.scopes.env.insert("second".into(), "{{?Another}}".into());
    assert_eq!(setup.runner.prompts_of(&item).unwrap(), ["Which one", "Another"]);
    setup.runner.scopes.prompt.insert("?Which one".into(), "this".into());
    setup.runner.scopes.prompt.insert("?Another".into(), "that".into());
    assert_eq!(setup.run("a.bru")["response"]["data"]["path"], "/this/that");
    // A run cannot ask.
    setup.runner.options.mode = Mode::Runner;
    let skipped = setup.run("a.bru");
    assert_eq!(skipped["status"], "skipped");
    assert_eq!(skipped["response"]["statusText"], "Request has been skipped due to containing prompt variables");
}

#[test]
fn fetches_a_token_alone() {
    let address = server();
    let more = format!(
        "\nauth:oauth2 {{\n  grant_type: client_credentials\n  access_token_url: http://{address}/{{{{where}}}}\n  client_id: me\n  credentials_id: mine\n  token_header_prefix: Bearer\n}}\n"
    );
    let file = request("a", &format!("http://{address}/x"), &more).replace("auth: none", "auth: oauth2");
    let mut setup = setup(&[("a.bru", &file)]);
    setup.runner.scopes.runtime.insert("where".into(), "token".into());
    let item = setup.runner.collection.tree_path(&setup.folder.path().join("a.bru")).pop().unwrap();
    assert_eq!(setup.runner.token_of(&item), Ok(Some("abc".into())));
    assert_eq!(setup.story(), ["Token POST /token", "got 200"]);
    let url = format!("http://{address}/token");
    assert_eq!(setup.runner.tokens.get("mine", &url).unwrap()["path"], "/token");
    // The request uses the same one.
    assert_eq!(setup.run("a.bru")["request"]["headers"]["Authorization"], "Bearer abc");
    assert_eq!(setup.story().len(), 4);
}

#[test]
fn gives_back_what_scripts_change() {
    let address = server();
    let more = "\nscript:post-response {\n  bru.setCollectionVar('count', 2);\n  bru.setVar('mode', req.getExecutionMode());\n}\n";
    let settings = "vars:pre-request {\n  count: 1\n}\n";
    let file = request("a", &format!("http://{address}/x"), more);
    let mut setup = setup(&[("a.bru", &file), ("collection.bru", settings)]);
    setup.run("a.bru");
    assert_eq!(Value::from(setup.runner.changed_collection.clone().unwrap()), json!({"count": 2}));
    assert_eq!(setup.runner.scopes.runtime["mode"], "standalone");
    let row = &setup.runner.collection.root["request"]["vars"]["req"][0];
    assert_eq!((&row["name"], &row["value"], &row["dataType"]), (&json!("count"), &json!(2), &json!("number")));
    // Whoever follows the run saves the file.
    assert_eq!(fs::read_to_string(setup.folder.path().join("collection.bru")).unwrap(), settings);
}

#[test]
fn keeps_cookies_for_all() {
    let address = server();
    let file = request("a", &format!("http://{address}/x"), "");
    let mut first = setup(&[("a.bru", &file)]);
    let mut second = setup(&[("a.bru", &file)]);
    second.runner.cookies = first.runner.cookies.clone();
    first.run("a.bru");
    let sent = |setup: &mut Setup| setup.run("a.bru")["request"]["headers"]["Cookie"].clone();
    assert_eq!(sent(&mut second), "seen=yes");
    second.runner.options.send_no_cookies = true;
    assert_eq!(sent(&mut second), Value::Null);

    let jar = first.runner.cookies.clone();
    let all = jar.lock().all();
    assert_eq!(all.len(), 1);
    let facts = (&all[0]["key"], &all[0]["value"], &all[0]["domain"], &all[0]["path"]);
    assert_eq!(facts, (&json!("seen"), &json!("yes"), &json!("127.0.0.1"), &json!("/")));
    let mut other = all[0].clone();
    (other["value"], other["expires"]) = ("no".into(), "2999-01-02T03:04:05.000Z".into());
    jar.lock().put(&other);
    let changed = jar.lock().all();
    assert_eq!((changed.len(), &changed[0]["value"], &changed[0]["expires"]), (1, &json!("no"), &other["expires"]));
    other["expires"] = "2001-01-02T03:04:05.000Z".into();
    jar.lock().put(&other);
    assert!(jar.lock().all().is_empty(), "nobody needs a cookie that is out of date");
    jar.lock().put(&all[0]);
    jar.lock().remove("127.0.0.1", Some(("/", "another")));
    assert_eq!(jar.lock().all().len(), 1);
    jar.lock().remove("127.0.0.1", None);
    assert!(jar.lock().all().is_empty());
}
