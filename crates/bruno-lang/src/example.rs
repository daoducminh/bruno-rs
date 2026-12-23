//! Saved examples inside a request file.

use crate::js::{self, merge, trim};
use crate::ohm::Grammar;
use crate::parse::{Dialect, Reader};
use crate::util::*;
use serde_json::{json, Value};
use std::sync::LazyLock;

static EXAMPLE: LazyLock<Grammar> = LazyLock::new(|| Grammar::new(include_str!("../grammars/example.ohm")));
static REQUEST: LazyLock<Grammar> = LazyLock::new(|| Grammar::new(include_str!("../grammars/example-request.ohm")));
static RESPONSE: LazyLock<Grammar> = LazyLock::new(|| Grammar::new(include_str!("../grammars/example-response.ohm")));

pub fn parse_example(input: &str) -> Result<Value, String> {
    let m = EXAMPLE.parse(input)?;
    let mut out = json!({});
    for n in m.rules(&m.root) {
        let part = match m.name(n) {
            "name" => json!({ "name": trim(&m.nth_text(n, 4)) }),
            "description" => {
                let v = m.find(n, "textvalue").and_then(|v| m.only(v));
                let text = match v {
                    Some(v) if m.name(v) == "multilinetextblock" => {
                        let body = outdent(&m.nth_text(v, 1), 2);
                        match m.find(v, "contenttypeannotation") {
                            Some(c) => format!("{body} {}", m.text(c)),
                            None => body,
                        }
                    }
                    Some(v) => m.text(v),
                    None => String::new(),
                };
                json!({ "description": trim(&text) })
            }
            "request" => {
                let content: String = m.all(n, "requestcontent").iter().map(|c| m.text(c)).collect();
                json!({ "request": parse_request(&outdent(&content, 2))? })
            }
            "response" => {
                let content = m.find(n, "responsecontent").map(|c| m.text(c)).unwrap_or_default();
                json!({ "response": parse_response(&outdent(&content, 2))? })
            }
            _ => continue,
        };
        merge(&mut out, part, false);
    }
    Ok(out)
}

fn parse_request(input: &str) -> Result<Value, String> {
    let r = Reader { m: REQUEST.parse(input)?, dialect: Dialect::Example };
    let m = &r.m;
    let mut out = json!({});
    for n in m.rules(&m.root).into_iter().filter_map(|c| m.only(c)) {
        let text = || trim(&m.nth_text(n, 4)).to_string();
        let part = match m.name(n) {
            "requesturl" => json!({ "url": text() }),
            "requestmethod" => json!({ "method": text() }),
            "requestmode" => {
                let mode = text();
                json!({"body": {"mode": if mode.is_empty() { "none" } else { &mode }}})
            }
            _ => r.block(n),
        };
        merge(&mut out, part, true);
    }
    Ok(out)
}

fn response_content(source: &str) -> String {
    let s = source.strip_prefix("'''").unwrap_or(source);
    let s = s.strip_suffix("'''").unwrap_or(s);
    let s = s.strip_suffix("  ").unwrap_or(s);
    let s = s.strip_prefix('\n').unwrap_or(s);
    outdent(s.strip_suffix('\n').unwrap_or(s), 4)
}

fn parse_response(input: &str) -> Result<Value, String> {
    let r = Reader { m: RESPONSE.parse(input)?, dialect: Dialect::Example };
    let m = &r.m;
    let mut out = json!({});
    for n in m.rules(&m.root).into_iter().filter_map(|c| m.only(c)) {
        let part = match m.name(n) {
            "responseheaders" => json!({ "headers": r.rows(n, None, false) }),
            "responsestatus" => {
                let pairs = r.pairs(n);
                let get = |k: &str| pairs.iter().find(|p| p.key == k).map(|p| p.value.clone()).filter(js::truthy);
                json!({"status": get("code").unwrap_or(json!(200)), "statusText": get("text").unwrap_or(json!("OK"))})
            }
            "responsebodyblock" => {
                let mut body = json!({});
                for f in m.find(n, "responsebodyfields").map(|f| m.rules(f)).unwrap_or_default() {
                    if m.name(f) == "responsebodytype" {
                        body["type"] = json!(trim(&m.nth_text(f, 5)));
                    } else if let Some(t) = m.find(f, "multilinetextblock") {
                        body["content"] = json!(response_content(&m.text(t)));
                    }
                }
                json!({ "body": body })
            }
            _ => continue,
        };
        merge(&mut out, part, false);
    }
    Ok(out)
}
