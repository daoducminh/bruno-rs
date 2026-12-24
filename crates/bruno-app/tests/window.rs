//! Uses the whole window like a person: it finds things by their names, clicks, types and looks at what is there
//! afterwards, in the window, in the files and at a small server.

mod server;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use bruno_app::app::App;
use bruno_app::model::preferences::Store;
use eframe::egui::accesskit::Role;
use eframe::egui::{vec2, Key, Modifiers, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, Node};
use server::{serve, Arrived};

const CTRL: Modifiers = Modifiers::COMMAND;

fn answer(request: &Arrived) -> (&'static str, String) {
    const JSON: &str = "200 OK\r\nContent-Type: application/json";
    let path = request.target.split('?').next().unwrap_or_default();
    match path {
        "/users" => (JSON, r#"[{"id":1,"name":"Ada"},{"id":2,"name":"Grace"}]"#.into()),
        "/login" => ("200 OK\r\nContent-Type: application/json\r\nSet-Cookie: session=s3cret; Path=/", "{}".into()),
        "/slow" => {
            std::thread::sleep(Duration::from_secs(8));
            (JSON, "{}".into())
        }
        "/missing" => ("404 Not Found\r\nContent-Type: text/plain", "nobody".into()),
        _ => (JSON, serde_json::json!({ "method": request.method, "target": request.target }).to_string()),
    }
}

/// A window with a collection in a folder of its own.
struct Window {
    harness: Harness<'static, App>,
    folder: tempfile::TempDir,
    shop: PathBuf,
    requests: Receiver<Arrived>,
}

const LIST: &str = "meta {
  name: List users
  type: http
  seq: 1
}

get {
  url: HOST/users?page=2
  body: none
  auth: inherit
}

params:query {
  page: 2
  ~limit: 20
}

headers {
  X-Kind:   list
}

assert {
  res.status: eq 200
  res.body[0].name: eq Ada
}

tests {
  test('it has two', () => {
    expect(res.getBody().length).to.equal(2);
  });
}

example {
  name: As it was
 \u{20}
  request: {
    url: https://example.com/users
    method: get
    mode: none
  }
 \u{20}
  response: {
    status: {
      code: 200
      text: OK
    }
 \u{20}
    body: {
      type: json
      content: '''
        [ ]
      '''
    }
  }
}
";

fn request(name: &str, seq: u32, method: &str, url: &str) -> String {
    let meta = format!("meta {{\n  name: {name}\n  type: http\n  seq: {seq}\n}}\n");
    format!("{meta}\n{method} {{\n  url: {url}\n  body: none\n  auth: inherit\n}}\n")
}

fn write(path: PathBuf, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

impl Window {
    /// Opens the collection “Shop”, whose requests go to a server of its own.
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let shop = folder.path().join("Shop");
        let (port, requests) = serve(answer);
        let host = format!("http://127.0.0.1:{port}");
        write(shop.join("bruno.json"), r#"{"version": "1", "name": "Shop", "type": "collection", "ignore": []}"#);
        write(shop.join("Users/folder.bru"), "meta {\n  name: Users\n  seq: 1\n}\n");
        write(shop.join("Users/List users.bru"), &LIST.replace("HOST", &host));
        write(shop.join("Users/Missing.bru"), &request("Missing", 2, "get", &format!("{host}/missing")));
        write(shop.join("Slow.bru"), &request("Slow", 2, "get", &format!("{host}/slow")));
        write(shop.join("Log in.bru"), &request("Log in", 3, "post", &format!("{host}/login")));
        write(shop.join("environments/Local.bru"), &format!("vars {{\n  host: {host}\n}}\n"));
        let mut window = Self::open(folder, vec![shop.clone()], shop, requests);
        window.sees("Slow");
        window
    }

    fn open(folder: tempfile::TempDir, open: Vec<PathBuf>, shop: PathBuf, requests: Receiver<Arrived>) -> Self {
        let store = Store { folder: folder.path().join("settings") };
        let harness = Harness::builder()
            .with_size([1280.0, 800.0])
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(|cc| App::new(&cc.egui_ctx, Some(store), open));
        Window { harness, folder, shop, requests }
    }

    fn steps(&mut self, count: usize) {
        self.harness.run_steps(count);
    }

    /// Goes on until something is the case.
    fn until(&mut self, what: &str, is_so: impl Fn(&Harness<'static, App>) -> bool) {
        let start = Instant::now();
        loop {
            self.harness.step();
            if is_so(&self.harness) {
                // Whatever has just appeared takes a moment to come to rest.
                self.steps(2);
                return;
            }
            if start.elapsed() > Duration::from_secs(10) {
                panic!("{what}\n{}", self.tree());
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Everything that a screen reader finds.
    fn tree(&self) -> String {
        fn visit(node: Node<'_>, depth: usize, all: &mut String) {
            let data = node.accesskit_node();
            let (label, value) = (data.label().unwrap_or_default(), data.value().unwrap_or_default());
            let is_told = !label.is_empty() || !value.is_empty();
            if is_told && data.role() != Role::TextRun {
                all.push_str(&format!("{:depth$}{:?} {label:?} {value:?}\n", "", data.role()));
            }
            for child in node.children() {
                visit(child, depth + usize::from(is_told), all);
            }
        }
        let mut all = String::new();
        visit(self.harness.root(), 0, &mut all);
        all
    }

    fn sees(&mut self, label: &str) {
        self.until(&format!("“{label}” is not there"), |harness| {
            harness.query_all_by_label(label).next().is_some()
        });
    }

    /// Waits for words that are a part of something.
    fn reads(&mut self, words: &str) {
        self.until(&format!("nothing says “{words}”"), |harness| tells(harness.root(), words));
    }

    fn misses(&mut self, label: &str) {
        self.until(&format!("“{label}” is still there"), |harness| {
            harness.query_all_by_label(label).next().is_none()
        });
    }

    fn click(&mut self, label: &str) {
        self.sees(label);
        self.harness.get_by_label(label).click();
        self.steps(3);
    }

    fn click_a(&mut self, role: Role, label: &str) {
        let found = |harness: &Harness<'static, App>| harness.query_all_by_role_and_label(role, label).next().is_some();
        self.until(&format!("there is no {role:?} “{label}”"), found);
        self.harness.get_by_role_and_label(role, label).click();
        self.steps(3);
    }

    /// Chooses something from the menu that a right click opens.
    fn choose(&mut self, role: Role, label: &str, item: &str) {
        let owner = self.harness.get_by_role_and_label(role, label);
        let place = owner.rect().center();
        owner.click_secondary();
        self.steps(3);
        self.sees(item);
        // The page may have a button with the same name, but the menu opens where somebody has clicked.
        let away = |node: &Node<'_>| node.rect().center().distance(place);
        let nearest = self.harness.get_all_by_label(item).min_by(|a, b| away(a).total_cmp(&away(b)));
        nearest.unwrap().click();
        self.steps(3);
    }

    /// Puts another text into a field.
    fn fill(&mut self, label: &str, text: &str) {
        self.sees(label);
        // A dialog comes after the page behind it.
        self.harness.get_all_by_label(label).last().unwrap().click();
        self.steps(2);
        self.keys(CTRL, Key::A);
        self.write(text);
    }

    fn write(&mut self, text: &str) {
        self.harness.event(eframe::egui::Event::Text(text.into()));
        self.steps(2);
    }

    fn keys(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.steps(2);
    }

    /// Takes something with the mouse and lets go of it somewhere else.
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.harness.hover_at(from);
        self.harness.drag_at(from);
        for step in 1..=8 {
            self.harness.hover_at(from.lerp(to, step as f32 / 8.0));
            self.harness.step();
        }
        self.harness.drop_at(to);
        self.steps(3);
    }

    fn value(&self, label: &str) -> String {
        self.harness.get_by_label(label).value().unwrap_or_default()
    }

    fn file(&self, path: &str) -> String {
        std::fs::read_to_string(self.shop.join(path)).unwrap_or_default()
    }

    /// Opens a request from the list.
    fn show(&mut self, name: &str) {
        if self.harness.query_all_by_role_and_label(Role::TreeItem, name).next().is_none() {
            self.click_a(Role::TreeItem, "Users");
        }
        self.click_a(Role::TreeItem, name);
        self.until("no request is open", |harness| harness.query_by_label("Send").is_some());
    }

    fn arrived(&mut self) -> Arrived {
        self.requests.recv_timeout(Duration::from_secs(10)).expect("nothing has arrived")
    }
}

fn tells(node: Node<'_>, words: &str) -> bool {
    let data = node.accesskit_node();
    let has = |text: Option<String>| text.is_some_and(|text| text.contains(words));
    has(data.label()) || has(data.value()) || node.children().any(|child| tells(child, words))
}

#[test]
fn sends_a_request_and_shows_the_answer() {
    let mut window = Window::new();
    window.show("List users");
    window.click("Send");
    window.sees("200 OK");
    window.reads("\"name\": \"Grace\"");
    let request = window.arrived();
    assert_eq!((request.method.as_str(), request.target.as_str()), ("GET", "/users?page=2"));
    assert_eq!(request.body, b"");
    assert_eq!(request.headers["x-kind"], "list");
    assert!(request.headers["user-agent"].starts_with("bruno-rs/"), "{:?}", request.headers);
    // Two checks and a test.
    window.harness.get_all_by_label("Tests").last().unwrap().click();
    window.sees("it has two");
}

#[test]
fn saves_only_what_somebody_has_changed() {
    let mut window = Window::new();
    let before = window.file("Users/List users.bru");
    window.show("List users");
    let address = window.value("Address");
    window.fill("Address", &format!("{address}&sort=name"));
    // The table next to the address goes along, and what is switched off stays.
    assert_eq!(window.value("Value of sort"), "name");
    assert_eq!(window.value("Value of limit"), "20");
    assert_eq!(window.file("Users/List users.bru"), before);
    window.keys(CTRL, Key::S);
    let after = before.replace("page=2\n", "page=2&sort=name\n").replace("  page: 2\n", "  page: 2\n  sort: name\n");
    let after = after.replace("  X-Kind:   list", "  X-Kind: list");
    assert_eq!(window.file("Users/List users.bru"), after);

    window.click("Use limit");
    assert!(window.value("Address").ends_with("/users?page=2&sort=name&limit=20"), "{}", window.value("Address"));
}

#[test]
fn makes_renames_copies_and_deletes_requests() {
    let mut window = Window::new();
    window.choose(Role::TreeItem, "Users", "New request");
    window.write("Get user");
    window.fill("Address", "http://localhost/users/:id");
    window.click("Create");
    window.misses("Create");
    let file = window.file("Users/Get user.bru");
    assert!(file.contains("url: http://localhost/users/:id") && file.contains("params:path {\n  id: \n}"), "{file}");
    assert_eq!(window.value("Address"), "http://localhost/users/:id");

    // The list has the keys after a click, and gets them back after a dialog.
    window.click_a(Role::TreeItem, "Get user");
    window.keys(Modifiers::NONE, Key::Delete);
    window.reads("“Get user” and its file will be deleted.");
    window.keys(Modifiers::NONE, Key::Escape);
    window.keys(Modifiers::NONE, Key::F2);
    window.keys(CTRL, Key::A);
    window.write("One user");
    window.keys(Modifiers::NONE, Key::Enter);
    window.sees("One user");
    assert_eq!(window.file("Users/Get user.bru"), "");
    assert_eq!(window.file("Users/One user.bru"), file.replace("name: Get user", "name: One user"));

    window.choose(Role::TreeItem, "One user", "Duplicate");
    window.click("Create");
    window.misses("Create");
    let copy = window.file("Users/One user copy.bru");
    assert!(copy.contains("name: One user copy") && copy.contains("seq: 4"), "{copy}");

    window.choose(Role::TreeItem, "One user", "Delete");
    window.reads("“One user” and its file will be deleted.");
    window.click_a(Role::Button, "Delete");
    window.until("the request is still there", |harness| {
        harness.query_all_by_role_and_label(Role::TreeItem, "One user").next().is_none()
    });
    assert_eq!(window.file("Users/One user.bru"), "");
    assert_ne!(window.file("Users/One user copy.bru"), "");
}

#[test]
fn makes_and_renames_folders() {
    let mut window = Window::new();
    window.choose(Role::TreeItem, "Shop", "New folder");
    window.write("Orders");
    window.keys(Modifiers::NONE, Key::Enter);
    window.sees("Orders");
    assert!(window.file("Orders/folder.bru").contains("name: Orders"));
    window.show("List users");
    window.choose(Role::TreeItem, "Users", "Rename");
    window.keys(CTRL, Key::A);
    window.write("People");
    window.keys(Modifiers::NONE, Key::Enter);
    window.sees("People");
    assert!(window.file("People/folder.bru").contains("name: People"));
    // The open request goes along.
    window.click("Send");
    window.sees("200 OK");
    assert!(window.file("People/List users.bru").contains("page=2"));
}

#[test]
fn fills_variables_from_the_chosen_environment() {
    let mut window = Window::new();
    let host =
        window.file("environments/Local.bru").split_once("host: ").unwrap().1.lines().next().unwrap().to_string();
    window.show("Missing");
    window.fill("Address", "{{host}}/{{who}}");
    window.click("No environment");
    window.click("Edit environments");
    window.click("New environment for this collection");
    window.write("Test");
    window.click("Create");
    window.sees("Test");
    window.fill("Name in a new row", "host");
    window.fill("Value of host", &host);
    window.fill("Name in a new row", "who");
    window.fill("Value of who", "s3cret");
    window.click("Keep who secret");
    window.keys(CTRL, Key::S);
    let file = window.file("environments/Test.bru");
    assert_eq!(file, format!("vars {{\n  host: {host}\n}}\nvars:secret [\n  who\n]\n"));
    window.click("Use it");
    window.sees("In use");
    window.click_a(Role::Tab, "Missing, not saved");
    window.click("Send");
    window.sees("200 OK");
    assert_eq!(window.arrived().target, "/s3cret");
}

#[test]
fn completes_the_names_of_variables() {
    let mut window = Window::new();
    window.show("Missing");
    window.click("No environment");
    window.click("Local");
    window.fill("Address", "{{ho");
    window.click("host");
    assert_eq!(window.value("Address"), "{{host}}");
    // The cursor stays in the field, behind what has just come.
    window.write("/users?a={{h");
    window.keys(Modifiers::NONE, Key::Enter);
    assert_eq!(window.value("Address"), "{{host}}/users?a={{host}}");
    window.click("Send");
    window.sees("200 OK");
    assert!(window.arrived().target.starts_with("/users?a=http"));
}

#[test]
fn runs_a_folder() {
    let mut window = Window::new();
    window.choose(Role::TreeItem, "Users", "Run");
    window.sees("Run 2 requests");
    window.click("Run 2 requests");
    window.sees("Missing, 404");
    window.sees("2 passed");
    window.click("List users, 200, 3/3 tests");
    window.reads("\"name\": \"Ada\"");
    assert_eq!(window.arrived().target, "/users?page=2");
    assert_eq!(window.arrived().target, "/missing");
}

#[test]
fn asks_before_changes_are_lost() {
    let mut window = Window::new();
    let before = window.file("Users/Missing.bru");
    window.show("Missing");
    window.fill("Address", "http://localhost/other");
    window.keys(CTRL, Key::W);
    window.reads("“Missing” has changes that are not saved.");
    window.keys(Modifiers::NONE, Key::Escape);
    window.misses("Discard");
    window.keys(CTRL, Key::W);
    window.click("Cancel");
    assert_eq!(window.value("Address"), "http://localhost/other");
    window.keys(CTRL, Key::W);
    window.click("Discard");
    window.misses("Send");
    assert_eq!(window.file("Users/Missing.bru"), before);

    window.show("Missing");
    assert!(window.value("Address").ends_with("/missing"));
    window.fill("Address", "http://localhost/other");
    window.keys(CTRL, Key::W);
    window.keys(Modifiers::NONE, Key::Enter);
    window.misses("Send");
    assert!(window.file("Users/Missing.bru").contains("url: http://localhost/other"));
}

#[test]
fn shows_what_scripts_write() {
    let mut window = Window::new();
    let path = window.shop.join("Log in.bru");
    let file = std::fs::read_to_string(&path).unwrap();
    let script = "\nscript:post-response {\n  console.log('status', res.status);\n  bru.setVar('token', 'abc');\n}\n";
    std::fs::write(&path, file + script).unwrap();
    window.show("Log in");
    window.click("Scripts");
    window.click("After the answer");
    window.reads("console.log('status'");
    window.click("Send");
    window.sees("200 OK");
    window.click_a(Role::Button, "Console");
    window.reads("status 200");
    window.harness.get_all_by_label("Network").last().unwrap().click();
    window.reads("/login");
}

#[test]
fn keeps_cookies() {
    let mut window = Window::new();
    window.show("Log in");
    window.click("Send");
    window.sees("200 OK");
    assert!(!window.arrived().headers.contains_key("cookie"));
    window.click("Send");
    window.steps(2);
    window.sees("200 OK");
    assert_eq!(window.arrived().headers["cookie"], "session=s3cret");
    window.click("Cookies");
    window.reads("s3cret");
    window.click("Change session");
    window.fill("Value", "other");
    window.click("Save");
    window.reads("other");
    window.click("Delete session");
    window.reads("No server has set any yet");
    window.click("Done");
    window.click("Send");
    assert!(!window.arrived().headers.contains_key("cookie"));
}

#[test]
fn finds_a_request_by_its_name() {
    let mut window = Window::new();
    window.keys(CTRL, Key::K);
    window.write("lst us");
    window.keys(Modifiers::NONE, Key::Enter);
    window.until("the request is not open", |harness| {
        harness
            .query_by_label("Address")
            .and_then(|node| node.value())
            .is_some_and(|url| url.ends_with("/users?page=2"))
    });
}

#[test]
fn writes_the_request_as_code() {
    let mut window = Window::new();
    window.show("List users");
    window.click("As code");
    window.reads("curl");
    let code = window.value("Code");
    assert!(code.contains("/users?page=2'") && code.contains("'X-Kind: list'"), "{code}");
    window.keys(Modifiers::NONE, Key::Escape);
    window.misses("Code");
}

#[test]
fn takes_a_curl_command_as_an_address() {
    let mut window = Window::new();
    window.show("Missing");
    window.fill(
        "Address",
        "curl -X PUT http://localhost/a?b=1 -H 'X-One: 1' -d '{\"a\":1}' -H 'Content-Type: application/json'",
    );
    assert_eq!(window.value("Address"), "http://localhost/a?b=1");
    window.sees("Method PUT");
    window.click_a(Role::Tab, "Headers");
    assert_eq!(window.value("Value of X-One"), "1");
}

#[test]
fn asks_for_values_before_it_sends() {
    let mut window = Window::new();
    window.show("Missing");
    let address = window.value("Address");
    window.fill("Address", &format!("{address}?code={{{{?Code}}}}"));
    window.click("Send");
    window.reads("The request asks for");
    window.write("42");
    window.keys(Modifiers::NONE, Key::Enter);
    assert_eq!(window.arrived().target, "/missing?code=42");
    window.sees("404 Not Found");
}

#[test]
fn stops_a_request() {
    let mut window = Window::new();
    window.show("Slow");
    window.click("Send");
    window.until("it does not wait", |harness| harness.query_all_by_label("Stop").next().is_some());
    window.keys(CTRL, Key::Enter);
    window.misses("Stop");
    window.sees("Send");
}

#[test]
fn takes_over_what_other_programs_write() {
    let mut window = Window::new();
    window.show("Missing");
    let path = window.shop.join("Users/Missing.bru");
    let file = window.file("Users/Missing.bru");
    std::fs::write(&path, file.replace("/missing", "/other")).unwrap();
    window.until("the address is the old one", |harness| {
        harness.get_by_label("Address").value().is_some_and(|url| url.ends_with("/other"))
    });
    std::fs::write(window.shop.join("Users/Another.bru"), request("Another", 9, "get", "http://localhost")).unwrap();
    window.sees("Another");
    std::fs::remove_file(window.shop.join("Users/Another.bru")).unwrap();
    window.misses("Another");

    // What somebody has typed here stays.
    window.fill("Address", "http://localhost/mine");
    std::fs::write(&path, file.replace("/missing", "/theirs")).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    window.steps(3);
    assert_eq!(window.value("Address"), "http://localhost/mine");
}

#[test]
fn opens_everything_again() {
    let mut window = Window::new();
    window.show("Missing");
    window.show("List users");
    window.fill("Address", "http://localhost/not-saved");
    window.steps(2);
    let Window { mut harness, folder, shop, requests } = window;
    harness.state_mut().remember();
    drop(harness);
    let mut window = Window::open(folder, Vec::new(), shop, requests);
    window.sees("Send");
    window.click_a(Role::Tab, "List users");
    window.until("the page is empty", |harness| harness.query_by_label("Address").is_some());
}

#[test]
fn starts_with_a_new_collection() {
    let folder = tempfile::tempdir().unwrap();
    let shop = folder.path().join("My API");
    let (port, requests) = serve(answer);
    let mut window = Window::open(folder, Vec::new(), shop.clone(), requests);
    // The list has the same button as the page.
    window.sees("New collection");
    window.harness.get_all_by_label("New collection").last().unwrap().click();
    window.steps(3);
    window.write("My API");
    let parent = shop.parent().unwrap().to_string_lossy().into_owned();
    window.fill("In this folder", &parent);
    window.click("Create");
    window.until("it is not in the list", |harness| {
        harness.query_all_by_role_and_label(Role::TreeItem, "My API").next().is_some()
    });
    assert!(window.file("opencollection.yml").contains("name: My API"));

    // A request does not need a file to be sent.
    window.keys(CTRL, Key::N);
    window.write(&format!("http://127.0.0.1:{port}/users"));
    window.keys(CTRL, Key::Enter);
    window.sees("200 OK");
    window.keys(CTRL, Key::S);
    window.reads("Save the request");
    window.keys(CTRL, Key::A);
    window.write("All users");
    window.click("Save");
    window.sees("All users");
    assert!(window.file("All users.yml").contains("/users"));
}

#[test]
fn moves_tabs_and_requests_with_the_mouse() {
    let mut window = Window::new();
    window.show("List users");
    for name in ["List users", "Missing", "Slow"] {
        window.choose(Role::TreeItem, name, "Open in a new tab");
    }
    let strip = |window: &Window| {
        let tabs = window.harness.query_all_by_role(Role::Tab).filter(|node| node.rect().top() < 30.0);
        tabs.filter_map(|node| node.accesskit_node().label()).collect::<Vec<String>>()
    };
    assert_eq!(strip(&window), ["List users", "Missing", "Slow"]);
    let place =
        |window: &Window, role: Role, name: &str| window.harness.get_by_role_and_label(role, name).rect().center();
    let (from, to) = (place(&window, Role::Tab, "List users"), place(&window, Role::Tab, "Slow"));
    window.drag(from, to + vec2(4.0, 0.0));
    assert_eq!(strip(&window), ["Missing", "Slow", "List users"]);

    let from = place(&window, Role::TreeItem, "List users");
    let to = place(&window, Role::TreeItem, "Slow");
    window.drag(from, to - vec2(0.0, 11.0));
    assert_eq!(window.file("Users/List users.bru"), "");
    assert!(window.file("List users.bru").contains("name: List users"));
    // The open page has gone along.
    window.click_a(Role::Tab, "List users");
    window.click("Send");
    window.sees("200 OK");
}

/// Somebody who cannot see the window needs a name for every field.
#[test]
fn everything_has_a_name() {
    let mut window = Window::new();
    let check = |window: &Window, place: &str| {
        let unnamed = window.harness.unnamed_widgets();
        assert!(unnamed.is_empty(), "{place}: {unnamed:?}\n{}", window.tree());
    };
    check(&window, "the start");
    window.show("List users");
    for part in ["Params", "Body", "Headers", "Sign-in", "Variables", "Scripts", "Checks", "Tests"] {
        if window.harness.query_all_by_role_and_label(Role::Tab, part).next().is_none() {
            window.click("More tabs");
            window.click(part);
        } else {
            window.harness.get_all_by_role_and_label(Role::Tab, part).next().unwrap().click();
            window.steps(3);
        }
        check(&window, part);
    }
    window.click("Send");
    window.sees("200 OK");
    window.keys(CTRL, Key::F);
    check(&window, "the answer");
    for (dialog, keys) in [("Search", Key::K), ("Preferences", Key::Comma)] {
        window.keys(CTRL, keys);
        window.steps(2);
        check(&window, dialog);
        window.keys(Modifiers::NONE, Key::Escape);
        window.steps(2);
    }
    window.click("As code");
    check(&window, "the code");
    window.keys(Modifiers::NONE, Key::Escape);
    window.click("Cookies");
    window.click("New cookie");
    check(&window, "a cookie");
    window.keys(Modifiers::NONE, Key::Escape);
    window.click_a(Role::Button, "Console");
    check(&window, "the console");
    for item in ["New request", "New folder", "Rename"] {
        window.choose(Role::TreeItem, "Users", item);
        check(&window, item);
        window.click("Cancel");
    }
    window.choose(Role::TreeItem, "Users", "Run");
    check(&window, "the runner");
    window.keys(CTRL, Key::E);
    window.reads("Secret values stay on this computer");
    check(&window, "the environments");
    for whose in ["Shop", "Users"] {
        window.choose(Role::TreeItem, whose, "Settings");
        for part in ["Headers", "Sign-in", "Variables", "Scripts", "Tests", "Docs", "Network"] {
            if window.harness.query_all_by_role_and_label(Role::Tab, part).next().is_some() {
                window.harness.get_all_by_role_and_label(Role::Tab, part).next().unwrap().click();
                window.steps(3);
                check(&window, part);
            }
        }
    }
}
