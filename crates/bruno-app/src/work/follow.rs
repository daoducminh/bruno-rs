//! Puts together what a request has sent and received, from the events of the engine.

use std::collections::HashMap;
use std::sync::Arc;

use bruno_core::request::as_binary;
use bruno_engine::http::Headers;
use bruno_engine::watch::{Event, Phase, Purpose};
use bruno_lang::js;
use serde_json::Value;

use crate::model::json::{is_set, rows, shown, text};

/// A line about a connection, with the time in milliseconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub at: i64,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u64,
    pub reason: String,
    pub version: String,
    pub headers: Headers,
    pub body: Arc<Vec<u8>>,
}

/// One request over the network, with its answer.
#[derive(Clone, Debug)]
pub struct Call {
    /// The number that all exchanges of a call share.
    pub id: u64,
    pub purpose: Purpose,
    /// The request that a script has run, if this is for it.
    pub nested: Option<String>,
    pub at: i64,
    pub method: String,
    pub url: String,
    pub headers: Headers,
    pub body: Arc<Vec<u8>>,
    pub answer: Option<Answer>,
    pub failure: Option<String>,
    pub millis: Option<u64>,
    pub notes: Vec<Note>,
}

impl Call {
    pub fn is_open(&self) -> bool {
        self.answer.is_none() && self.failure.is_none()
    }

    /// Whether it is for the request itself, not for a script or a token.
    pub fn is_main(&self) -> bool {
        self.purpose == Purpose::Request && self.nested.is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckKind {
    PreRequest,
    PostResponse,
    Test,
    Assertion,
}

/// A test or an assertion with what came out of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub kind: CheckKind,
    pub name: String,
    pub is_passed: bool,
    pub error: Option<String>,
}

/// Where a script has failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Mistake {
    pub phase: Phase,
    pub message: String,
    /// The lines around it.
    pub place: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    Answered,
    /// There is no answer, for this reason.
    Failed(String),
    Skipped(String),
}

/// What a request has got in the end.
#[derive(Clone, Debug)]
pub struct Response {
    pub ending: Ending,
    pub status: u64,
    pub reason: String,
    pub headers: Headers,
    pub body: Arc<Vec<u8>>,
    pub millis: u64,
    pub size: usize,
    pub checks: Vec<Check>,
    pub unknown: Vec<String>,
    pub mistakes: Vec<Mistake>,
}

impl Response {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map_or("", |(_, value)| value)
    }

    pub fn content_type(&self) -> &str {
        self.header("content-type")
    }

    /// How many checks have passed, and how many have not.
    pub fn score(&self) -> (usize, usize) {
        let passed = self.checks.iter().filter(|check| check.is_passed).count();
        (passed, self.checks.len() - passed)
    }

    /// Whether everything went as it should.
    pub fn is_good(&self) -> bool {
        self.ending == Ending::Answered && self.score().1 == 0 && self.mistakes.is_empty()
    }
}

/// A line on the console.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: i64,
    /// `log`, `info`, `warn`, `error` or `debug`.
    pub level: String,
    pub text: String,
    /// The request that wrote it.
    pub source: String,
}

/// Collects the events of one request while it runs.
#[derive(Default)]
pub struct Follower {
    pub calls: Vec<Call>,
    /// Lines about connections that no request has used yet.
    waiting: HashMap<u64, Vec<Note>>,
    nested: Vec<String>,
    changed_body: Option<Arc<Vec<u8>>>,
    unknown: Vec<String>,
    mistakes: Vec<Mistake>,
}

impl Follower {
    /// Takes an event in and returns the line for the console, if there is one.
    pub fn take(&mut self, event: Event, at: i64, source: &str) -> Option<Line> {
        let line = |level: &str, text: String| Some(Line { at, level: level.into(), text, source: source.into() });
        let is_own = self.nested.is_empty();
        match event {
            Event::Console { level, text, .. } => return line(&level, text),
            Event::Warning(text) => return line("warn", text),
            Event::Script(_) => {}
            Event::ScriptFailed { phase, message, place } => {
                let text = format!("{}: {message}", phase.title());
                if is_own {
                    self.mistakes.push(Mistake { phase, message, place });
                }
                return line("error", text);
            }
            Event::Unknown(names) if is_own => self.unknown = names,
            Event::Body(value) if is_own => self.changed_body = Some(Arc::new(bytes_of(&value))),
            Event::Unknown(_) | Event::Body(_) => {}
            Event::Nested(Some(name)) => self.nested.push(name),
            Event::Nested(None) => drop(self.nested.pop()),
            Event::Note { call, text } => {
                let note = Note { at, text };
                match self.calls.iter_mut().rfind(|open| open.id == call && open.is_open()) {
                    Some(open) => open.notes.push(note),
                    None => self.waiting.entry(call).or_default().push(note),
                }
            }
            Event::Sent { call, purpose, method, url, headers, body } => {
                let body = Arc::new(body);
                self.open(call, purpose, at, |open| Call { method, url, headers, body, ..open });
            }
            Event::Received { call, reply, millis } => {
                let answer = Answer {
                    status: reply.status.into(),
                    reason: reply.reason,
                    version: reply.version,
                    headers: header_list(&Value::Object(reply.headers)),
                    body: Arc::new(reply.body),
                };
                let failure = reply.broken.map(|broken| broken.message);
                self.close(call, at, |open| Call { answer: Some(answer), failure, millis: Some(millis), ..open });
            }
            Event::Failed { call, message, millis } => {
                self.close(call, at, |open| Call { failure: Some(message), millis: Some(millis), ..open });
            }
        }
        None
    }

    fn open(&mut self, id: u64, purpose: Purpose, at: i64, fill: impl FnOnce(Call) -> Call) {
        let call = Call {
            id,
            purpose,
            nested: self.nested.last().cloned(),
            at,
            method: String::new(),
            url: String::new(),
            headers: Vec::new(),
            body: Arc::default(),
            answer: None,
            failure: None,
            millis: None,
            notes: self.waiting.remove(&id).unwrap_or_default(),
        };
        self.calls.push(fill(call));
    }

    fn close(&mut self, id: u64, at: i64, fill: impl FnOnce(Call) -> Call) {
        match self.calls.iter().rposition(|open| open.id == id && open.is_open()) {
            Some(place) => {
                let call = self.calls.remove(place);
                self.calls.insert(place, fill(call));
            }
            // It failed before it could send anything.
            None => self.open(id, Purpose::Request, at, fill),
        }
    }

    /// The answer, once the engine has given its result.
    pub fn finish(&mut self, result: &Value) -> Response {
        let last = self.calls.iter().rev().find(|call| call.is_main()).and_then(|call| call.answer.as_ref());
        let body = self.changed_body.take().or_else(|| last.map(|answer| answer.body.clone())).unwrap_or_default();
        let error = shown(&result["error"]);
        let ending = match text(result, "status") {
            "skipped" => Ending::Skipped(shown(&result["response"]["statusText"])),
            "error" => Ending::Failed(if error.is_empty() { "The request failed".into() } else { error }),
            _ => Ending::Answered,
        };
        let is_answered = ending == Ending::Answered;
        let response = &result["response"];
        let number = |name: &str| response.get(name).and_then(Value::as_f64).unwrap_or(0.0);
        let mut checks = Vec::new();
        for (kind, field) in [
            (CheckKind::PreRequest, "preRequestTestResults"),
            (CheckKind::PostResponse, "postResponseTestResults"),
            (CheckKind::Test, "testResults"),
            (CheckKind::Assertion, "assertionResults"),
        ] {
            checks.extend(rows(result, field).iter().map(|row| check(kind, row)));
        }
        Response {
            ending,
            status: if is_answered { number("status") as u64 } else { 0 },
            reason: shown(&response["statusText"]),
            headers: header_list(&response["headers"]),
            body: if is_answered { body } else { Arc::default() },
            millis: number("responseTime") as u64,
            size: number("size") as usize,
            checks,
            unknown: std::mem::take(&mut self.unknown),
            mistakes: std::mem::take(&mut self.mistakes),
        }
    }
}

fn check(kind: CheckKind, row: &Value) -> Check {
    let described = text(row, "description");
    let name = if kind == CheckKind::Assertion || described.is_empty() {
        format!("{} {}", shown(&row["lhsExpr"]), shown(&row["rhsExpr"])).trim().to_string()
    } else {
        described.into()
    };
    let error = shown(row.get("error").unwrap_or(&Value::Null));
    let is_passed = text(row, "status") == "pass";
    Check { kind, name, is_passed, error: (!is_passed && !error.is_empty()).then_some(error) }
}

/// Every header with its value. One that came several times has as many lines.
fn header_list(headers: &Value) -> Headers {
    let mut list = Vec::new();
    for (name, value) in headers.as_object().into_iter().flatten() {
        match value {
            Value::Array(values) => list.extend(values.iter().map(|value| (name.clone(), js::to_string(value)))),
            value => list.push((name.clone(), js::to_string(value))),
        }
    }
    list
}

/// What a script has made the body.
fn bytes_of(value: &Value) -> Vec<u8> {
    match value {
        Value::Null => Vec::new(),
        Value::String(text) => text.clone().into_bytes(),
        other => as_binary(other).unwrap_or_else(|| js::json_stringify(other, 0).into_bytes()),
    }
}

/// Whether a result stands for a request that has been skipped.
pub fn is_skipped(result: &Value) -> bool {
    is_set(result, "skipped") || text(result, "status") == "skipped"
}

#[cfg(test)]
mod tests {
    use super::*;
    use bruno_engine::http::Reply;
    use serde_json::json;

    fn sent(call: u64, purpose: Purpose, url: &str) -> Event {
        let headers = vec![("accept".into(), "*/*".into())];
        Event::Sent { call, purpose, method: "GET".into(), url: url.into(), headers, body: b"hi".to_vec() }
    }

    fn received(call: u64, status: u16, body: &str) -> Event {
        let headers = json!({"content-type": "text/plain", "set-cookie": ["a=1", "b=2"]});
        let reply = Reply {
            status,
            reason: "OK".into(),
            version: "1.1".into(),
            headers: headers.as_object().unwrap().clone(),
            body: body.into(),
            broken: None,
            target: "/".into(),
        };
        Event::Received { call, reply, millis: 5 }
    }

    #[test]
    fn calls_get_their_notes_and_answers() {
        let mut follower = Follower::default();
        let mut take = |event| follower.take(event, 1, "a.bru");
        take(Event::Note { call: 1, text: "connecting".into() });
        take(sent(1, Purpose::Request, "http://x/1"));
        take(received(1, 302, ""));
        // The same call goes on at another address.
        take(sent(1, Purpose::Request, "http://x/2"));
        take(Event::Note { call: 1, text: "waiting".into() });
        take(Event::Nested(Some("b.bru".into())));
        take(sent(2, Purpose::Request, "http://y"));
        take(received(2, 200, "nested"));
        take(Event::Nested(None));
        take(received(1, 200, "body"));
        take(Event::Failed { call: 3, message: "no such host".into(), millis: 2 });

        let calls = &follower.calls;
        let urls: Vec<_> = calls.iter().map(|call| call.url.as_str()).collect();
        assert_eq!(urls, ["http://x/1", "http://x/2", "http://y", ""]);
        assert_eq!(calls[0].notes[0].text, "connecting");
        assert_eq!(calls[1].notes[0].text, "waiting");
        assert_eq!(calls[2].nested.as_deref(), Some("b.bru"));
        assert_eq!(calls[3].failure.as_deref(), Some("no such host"));
        assert!(calls.iter().all(|call| !call.is_open()));

        let result = json!({"status": "pass", "error": null, "response": {
            "status": 200, "statusText": "OK", "headers": {"set-cookie": ["a=1", "b=2"]}, "responseTime": 12, "size": 4,
        }});
        let calls = follower.calls.split_off(3);
        assert_eq!(calls.len(), 1);
        let response = follower.finish(&result);
        assert_eq!((response.ending, response.status, response.millis), (Ending::Answered, 200, 12));
        assert_eq!(*response.body, b"body", "not the one of the nested request");
        assert_eq!(response.headers, [("set-cookie".into(), "a=1".into()), ("set-cookie".into(), "b=2".into())]);
    }

    #[test]
    fn scripts_leave_their_marks() {
        let mut follower = Follower::default();
        let log = Event::Console { level: "info".into(), values: vec![], text: "hello".into() };
        let line = follower.take(log, 7, "a.bru").unwrap();
        assert_eq!(line, Line { at: 7, level: "info".into(), text: "hello".into(), source: "a.bru".into() });
        follower.take(Event::Unknown(vec!["host".into()]), 7, "");
        follower.take(Event::Body(json!({"a": 1})), 7, "");
        let failed = Event::ScriptFailed { phase: Phase::Tests, message: "oh".into(), place: "> 1 | oh".into() };
        assert_eq!(follower.take(failed, 7, "").unwrap().text, "Test Script: oh");

        let response = follower.finish(&json!({
            "status": "pass", "response": {"status": 200},
            "testResults": [{"description": "works", "status": "pass"}, {"description": "Test Script Error", "status": "fail", "error": "oh"}],
            "assertionResults": [{"lhsExpr": "res.status", "rhsExpr": "eq 201", "status": "fail", "error": "expected 200"}],
        }));
        assert_eq!(*response.body, br#"{"a":1}"#);
        assert_eq!((response.score(), response.is_good()), ((1, 2), false));
        assert_eq!(response.checks[2].name, "res.status eq 201");
        assert_eq!(response.unknown, ["host"]);
        assert_eq!(response.mistakes.len(), 1);
    }

    #[test]
    fn a_failure_has_no_body() {
        let mut follower = Follower::default();
        follower.take(sent(1, Purpose::Request, "http://x"), 0, "");
        follower.take(received(1, 200, "body"), 0, "");
        let response =
            follower.finish(&json!({"status": "error", "error": "it broke", "response": {"status": "error"}}));
        assert_eq!(response.ending, Ending::Failed("it broke".into()));
        assert!(response.body.is_empty() && response.status == 0);
        let skipped = follower.finish(&json!({"status": "skipped", "response": {"statusText": "by a script"}}));
        assert_eq!(skipped.ending, Ending::Skipped("by a script".into()));
    }
}
