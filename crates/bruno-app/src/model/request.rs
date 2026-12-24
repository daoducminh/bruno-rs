//! New requests, and what of a request goes into a file.

use serde_json::{json, Value};

use super::json::{is_set, rows_mut, text};

/// A request that nobody has filled in. `kind` is `http-request` or `graphql-request`.
pub fn blank(kind: &str) -> Value {
    let is_graph = kind == "graphql-request";
    json!({
        "type": kind,
        "name": "",
        "seq": 1,
        // The sign-in does not go to servers that nobody has named.
        "settings": {"encodeUrl": false, "timeout": "inherit", "forwardAuthorizationHeader": false},
        "tags": [],
        "request": {
            "method": if is_graph { "POST" } else { "GET" },
            "url": "",
            "headers": [],
            "auth": {"mode": "inherit"},
            "body": {"mode": if is_graph { "graphql" } else { "none" }},
            "script": {},
            "vars": {},
            "assertions": [],
            "tests": "",
            "docs": "",
            "params": [],
        },
        "examples": [],
    })
}

/// The same with what the settings of a collection say about new requests.
pub fn blank_for(config: &Value) -> Value {
    let kind = if text(config, "presets.requestType") == "graphql" { "graphql-request" } else { "http-request" };
    let mut request = blank(kind);
    request["request"]["url"] = text(config, "presets.requestUrl").into();
    request
}

/// The request as it is written: without tabs in JSON, and without an app that has no code.
pub fn for_file(item: &Value) -> Value {
    let mut item = item.clone();
    if text(&item, "request.body.mode") == "json" {
        let json = text(&item, "request.body.json").replace('\t', "  ");
        if item["request"]["body"].get("json").is_some_and(Value::is_string) {
            item["request"]["body"]["json"] = json.into();
        }
    }
    if text(&item, "type") != "app" && !is_set(&item, "app.enabled") && text(&item, "app.code").is_empty() {
        if let Some(fields) = item.as_object_mut() {
            fields.shift_remove("app");
        }
    }
    if item.get("examples").is_some_and(Value::is_array) {
        for example in rows_mut(&mut item, "examples") {
            let status = example.get("response").and_then(|response| response.get("status")).and_then(Value::as_str);
            if let Some(status) = status.and_then(|status| status.trim().parse::<u64>().ok()) {
                example["response"]["status"] = status.into();
            }
        }
    }
    item
}

/// The methods that people choose from. Others can be typed in.
pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::json::put;
    use bruno_core::filestore::{parse_request, stringify_request, Format};

    #[test]
    fn a_blank_request_survives_a_file() {
        for format in [Format::Bru, Format::Yml] {
            for kind in ["http-request", "graphql-request"] {
                let mut request = blank(kind);
                request["name"] = "New one".into();
                let written = stringify_request(&for_file(&request), format).unwrap();
                let again = parse_request(&written, format).unwrap();
                for path in ["name", "type", "request.method", "request.auth.mode", "request.body.mode"] {
                    assert_eq!(text(&again, path), text(&request, path), "{path} {written}");
                }
                assert_eq!(stringify_request(&for_file(&again), format).unwrap(), written);
            }
        }
    }

    #[test]
    fn tabs_become_spaces() {
        let mut request = blank("http-request");
        put(&mut request, "request.body", json!({"mode": "json", "json": "{\n\t\"a\": 1}", "text": "\t"}));
        let written = for_file(&request);
        assert_eq!(text(&written, "request.body.json"), "{\n  \"a\": 1}");
        assert_eq!(text(&written, "request.body.text"), "\t");
    }
}
