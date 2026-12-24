//! Calls recorded from Bruno's parsers and writers, asked of this crate. No Node.js needed.

use bruno_lang::js;
use serde_json::Value;

#[rustfmt::skip] // It has the format of its own crate.
#[path = "../../../rust/bruno-lang-port/src/port.rs"]
mod port;

fn call(name: &str, arg: Value) -> Result<Value, String> {
    let text = |v: Value| v.as_str().map(str::to_string).ok_or("not text".to_string());
    match name {
        "parseRequestFile" => port::parse_request_file(text(arg)?),
        "parseCollectionFile" => port::parse_collection_file(text(arg)?),
        "parseEnvironmentFile" => port::parse_environment_file(text(arg)?),
        "parseDotEnvFile" => port::parse_dot_env_file(text(arg)?),
        "writeRequestFile" => port::write_request_file(arg).map(Value::from),
        "writeCollectionFile" => port::write_collection_file(arg).map(Value::from),
        "writeEnvironmentFile" => port::write_environment_file(arg).map(Value::from),
        _ => Err(format!("no such function: {name}")),
    }
}

#[test]
fn recorded_calls() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rust/bruno-lang-port/cases.jsonl");
    let cases = std::fs::read_to_string(file).unwrap();
    let mut wrong = Vec::new();
    for (i, line) in cases.lines().enumerate() {
        let mut case = js::json_parse(line).unwrap();
        let name = case["fn"].as_str().unwrap().to_string();
        let wanted = match case.get("error") {
            Some(message) => Err(message.as_str().unwrap().to_string()),
            None => Ok(case["ok"].clone()),
        };
        let found = call(&name, case["args"][0].take());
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
