//! Calls recorded from Bruno's packages, asked of this crate. No Node.js needed.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use bruno_lang::js;
use serde_json::Value;

#[rustfmt::skip] // It has the format of its own crate.
#[path = "../../../rust/bruno-core-port/src/port.rs"]
mod port;

/// None of the functions waits for anything.
fn now<T>(work: impl Future<Output = T>) -> T {
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("nothing here waits"),
    }
}

fn call(name: &str, args: Vec<Value>) -> Result<Value, String> {
    let value = |i: usize| args.get(i).cloned().unwrap_or_default();
    let text = |i: usize| value(i).as_str().unwrap_or_default().to_string();
    let list = |i: usize| value(i).as_array().cloned().unwrap_or_default();
    match name {
        "readYaml" => port::read_yaml(text(0)),
        "readRequest" => port::read_request(text(0)),
        "readFolder" => port::read_folder(text(0)),
        "readCollection" => port::read_collection(text(0)),
        "readEnvironment" => port::read_environment(text(0)),
        "writeEnvironment" => port::write_environment(value(0)).map(Value::from),
        "writeRequest" => port::write_request(value(0), text(1)).map(Value::from),
        "writeFolder" => port::write_folder(value(0), text(1)).map(Value::from),
        "writeCollection" => port::write_collection(value(0), value(1), text(2)).map(Value::from),
        "parseJson" => port::parse_json(text(0)),
        "interpolate" => port::interpolate(text(0), value(1)).map(Value::from),
        "query" => port::query(value(0), text(1), list(2)).map(Value::from),
        "decomment" => port::decomment(text(0)).map(Value::from),
        "formatLog" => port::format_log(list(0), value(1) == true).map(Value::from),
        "sendCookies" => {
            let urls = list(1).iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect();
            port::send_cookies(list(0), urls).map(Value::from)
        }
        "signOAuth1" => port::sign_o_auth1(value(0)),
        "signDigest" => now(port::sign_digest(text(0), text(1), value(2), text(3))).map(Value::from),
        "signEdgeGrid" => now(port::sign_edge_grid(value(0), value(1))).map(Value::from),
        "signAws" => now(port::sign_aws(value(0), text(1), text(2), value(3), text(4))),
        "signToken" => port::sign_token(value(0), value(1), value(2)).map(Value::from),
        "verifyToken" => port::verify_token(value(0), value(1), value(2)),
        "decodeToken" => port::decode_token(value(0), value(1)),
        _ => Err(format!("no such function: {name}")),
    }
}

#[test]
fn recorded_calls() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rust/bruno-core-port/cases.jsonl");
    let cases = std::fs::read_to_string(file).unwrap();
    let mut wrong = Vec::new();
    for (i, line) in cases.lines().enumerate() {
        let case = js::json_parse(line).unwrap();
        let name = case["fn"].as_str().unwrap();
        let wanted = match case.get("error") {
            Some(message) => Err(message.as_str().unwrap().to_string()),
            None => Ok(case["ok"].clone()),
        };
        let found = call(name, case["args"].as_array().cloned().unwrap_or_default());
        // The order of keys and the way of writing numbers are part of the answer.
        let shown = |v: &Result<Value, String>| v.as_ref().map(|v| js::json_stringify(v, 0)).map_err(String::clone);
        let (found, wanted) = (shown(&found), shown(&wanted));
        if found != wanted {
            wrong.push(format!("line {}: {name}\n  wanted {wanted:?}\n  found  {found:?}", i + 1));
        }
    }
    assert!(!cases.is_empty());
    assert!(wrong.is_empty(), "{} calls differ:\n{}", wrong.len(), wrong[..wrong.len().min(5)].join("\n"));
}
