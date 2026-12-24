//! JSON back to `.bru`.

use crate::js::{self, truthy};
use crate::util::*;
use serde_json::{json, Value};

fn items<'a>(v: &'a Value, path: &str) -> &'a [Value] {
    js::get(v, path).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn is(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(truthy)
}

/// `${v || ''}`
fn or_empty(v: &Value, key: &str) -> String {
    v.get(key).filter(|v| truthy(v)).map(js::to_string).unwrap_or_default()
}

/// `${v}`
fn plain(v: &Value, key: &str) -> String {
    v.get(key).map_or("undefined".into(), js::to_string)
}

fn non_empty<'a>(v: &'a Value, path: &str) -> Option<&'a str> {
    js::get_str(v, path).filter(|s| !s.is_empty())
}

fn block(name: &str, body: &str) -> String {
    format!("{name} {{\n{}\n}}\n\n", indent(body, 1))
}

/// A dictionary block whose body may be empty.
fn dict(name: &str, lines: &[String]) -> String {
    let body: String = lines.iter().map(|l| format!("\n{}", indent(l, 1))).collect();
    format!("{name} {{{body}\n}}\n\n")
}

fn row(item: &Value, prefix: &str, quoted: bool) -> String {
    let name = plain(item, "name");
    let name = if quoted { key_string(&name) } else { name };
    format!("{}{prefix}{name}: {}", serialize_annotations(&annotations_of(item)), value_string(item.get("value")))
}

/// Enabled rows, then disabled ones.
fn toggled(rows: &[Value], quoted_on: bool, quoted_off: bool) -> Vec<String> {
    let on = rows.iter().filter(|r| is(r, "enabled")).map(|r| row(r, "", quoted_on));
    let off = rows.iter().filter(|r| !is(r, "enabled")).map(|r| row(r, "~", quoted_off));
    on.chain(off).collect()
}

fn vars(name: &str, rows: &[Value]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    for (enabled, local, prefix) in [(true, false, ""), (true, true, "@"), (false, false, "~"), (false, true, "~@")] {
        for v in rows.iter().filter(|v| is(v, "enabled") == enabled && is(v, "local") == local) {
            let head = serialize_annotations(&variable_annotations(v));
            lines.push(format!("{head}{prefix}{}: {}", plain(v, "name"), value_string(v.get("value"))));
        }
    }
    dict(name, &lines)
}

fn text_blocks(json: &Value, blocks: &[(&str, &str)]) -> String {
    blocks.iter().filter_map(|(path, name)| non_empty(json, path).map(|t| block(name, t))).collect()
}

fn credentials(name: &str, auth: &Value, keys: &[&str], print: fn(&Value, &str) -> String) -> String {
    let lines: Vec<_> = keys.iter().map(|k| indent(&format!("{k}: {}", print(auth, k)), 1)).collect();
    format!("auth:{name} {{\n{}\n}}\n\n", lines.join("\n"))
}

/// The original leaves an empty line at the end of this block.
fn ntlm(a: &Value, print: fn(&Value, &str) -> String) -> String {
    let s = credentials("ntlm", a, &["username", "password", "domain"], print);
    format!("{}\n}}\n\n", &s[..s.len() - 3])
}

fn oauth1(a: &Value) -> String {
    let e = |k: &str| or_empty(a, k);
    let key = if a.get("privateKeyType") == Some(&json!("file")) {
        format!("@file({})", e("privateKey"))
    } else {
        value_string(Some(&json!(e("privateKey"))))
    };
    let lines = [
        ("consumer_key", e("consumerKey")),
        ("consumer_secret", e("consumerSecret")),
        ("access_token", e("accessToken")),
        ("token_secret", e("accessTokenSecret")),
        ("callback_url", e("callbackUrl")),
        ("verifier", e("verifier")),
        ("signature_method", e("signatureMethod")),
        ("private_key", key),
        ("timestamp", e("timestamp")),
        ("nonce", e("nonce")),
        ("version", e("version")),
        ("realm", e("realm")),
        ("placement", e("placement")),
        ("include_body_hash", if is(a, "includeBodyHash") { plain(a, "includeBodyHash") } else { "false".into() }),
    ];
    let lines: Vec<_> = lines.iter().map(|(k, v)| indent(&format!("{k}: {v}"), 1)).collect();
    format!("auth:oauth1 {{\n{}\n}}\n\n", lines.join("\n"))
}

fn oauth2(a: &Value) -> String {
    let grant = js::get_str(a, "grantType").unwrap_or("");
    let keys: &[&str] = match grant {
        "password" => &[
            "access_token_url",
            "refresh_token_url",
            "username",
            "password",
            "client_id",
            "client_secret",
            "scope",
            "credentials_placement",
        ],
        "authorization_code" => &[
            "callback_url",
            "authorization_url",
            "access_token_url",
            "refresh_token_url",
            "client_id",
            "client_secret",
            "scope",
            "state",
            "pkce",
            "credentials_placement",
        ],
        "client_credentials" => {
            &["access_token_url", "refresh_token_url", "client_id", "client_secret", "scope", "credentials_placement"]
        }
        "implicit" => &["callback_url", "authorization_url", "client_id", "scope", "state"],
        _ => &[],
    };
    let mut out = String::new();
    if !keys.is_empty() {
        let mut lines = vec![format!("grant_type: {grant}")];
        for k in keys {
            let v = or_empty(a, &camel(k));
            lines.push(format!("{k}: {}", if *k == "pkce" && v.is_empty() { "false" } else { &v }));
        }
        lines.push(format!("credentials_id: {}", or_empty(a, "credentialsId")));
        let source = or_empty(a, "tokenSource");
        lines.push(format!("token_source: {}", if source.is_empty() { "access_token" } else { &source }));
        lines.push(format!("token_placement: {}", or_empty(a, "tokenPlacement")));
        if a.get("tokenPlacement") == Some(&json!("header")) {
            lines.push(format!("token_header_prefix: {}", or_empty(a, "tokenHeaderPrefix")));
        } else {
            lines.push(format!("token_query_key: {}", or_empty(a, "tokenQueryKey")));
        }
        let flag = |k: &str, default: bool| match a.get(k) {
            None | Some(Value::Null) => default.to_string(),
            Some(v) => js::to_string(v),
        };
        lines.push(format!("auto_fetch_token: {}", flag("autoFetchToken", true)));
        if grant != "implicit" {
            lines.push(format!("auto_refresh_token: {}", flag("autoRefreshToken", false)));
        }
        let lines: Vec<_> = lines.iter().map(|l| indent(l, 1)).collect();
        out += &format!("auth:oauth2 {{\n{}\n}}\n\n", lines.join("\n"));
    }
    if let Some(extra) = a.get("additionalParameters").filter(|e| truthy(e)) {
        for (group, name, parts) in [
            ("authorization", "auth_req", &["headers", "queryparams"][..]),
            ("token", "access_token_req", &["headers", "queryparams", "body"]),
            ("refresh", "refresh_token_req", &["headers", "queryparams", "body"]),
        ] {
            for part in parts {
                let rows: Vec<&Value> =
                    items(extra, group).iter().filter(|p| js::get_str(p, "sendIn") == Some(part)).collect();
                if rows.is_empty() {
                    continue;
                }
                let lines: Vec<_> = rows
                    .iter()
                    .filter(|r| non_empty(r, "name").is_some())
                    .map(|r| row(r, if is(r, "enabled") { "" } else { "~" }, true))
                    .collect();
                out += &block(&format!("auth:oauth2:additional_params:{name}:{part}"), &lines.join("\n"));
            }
        }
    }
    out
}

fn camel(s: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in s.chars() {
        if c == '_' {
            up = true;
        } else {
            out.push(if up { c.to_ascii_uppercase() } else { c });
            up = false;
        }
    }
    out
}

const AWS: [&str; 6] = ["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"];
const EDGEGRID: [&str; 7] =
    ["accessToken", "clientToken", "clientSecret", "nonce", "timestamp", "baseURL", "headersToSign"];

fn edgegrid(a: &Value) -> String {
    let mut out = credentials("akamai-edgegrid", a, &EDGEGRID, or_empty);
    out.truncate(out.len() - 3);
    let size = a.get("maxBodySize").filter(|v| !v.is_null()).map(js::to_string).unwrap_or_default();
    out + &format!("{}\n}}\n\n", indent(&format!("maxBodySize: {size}"), 1))
}

/// Drops one of the two newlines a file ends with.
fn strip_last_line(s: &mut String) {
    if s.ends_with('\n') {
        s.pop();
        if s.ends_with('\r') {
            s.pop();
        }
    }
}

fn meta_block(meta: &Value) -> String {
    let mut out = String::from("meta {\n");
    for (k, v) in meta.as_object().into_iter().flatten().filter(|(k, _)| *k != "tags") {
        out += &format!("  {k}: {}\n", js::to_string(v));
    }
    // A tag list that did not parse as one is a string, written letter by letter.
    let tags: Vec<String> = match meta.get("tags") {
        Some(Value::String(s)) => s.chars().map(String::from).collect(),
        _ => items(meta, "tags").iter().map(js::to_string).collect(),
    };
    out += &list_field("tags", tags.into_iter());
    out + "}\n\n"
}

fn list_field(name: &str, values: impl Iterator<Item = String>) -> String {
    let lines: String = values.map(|v| format!("    {v}\n")).collect();
    if lines.is_empty() {
        lines
    } else {
        format!("  {name}: [\n{lines}  ]\n")
    }
}

fn content_type(item: &Value) -> String {
    non_empty(item, "contentType").map(|c| format!(" @contentType({c})")).unwrap_or_default()
}

/// The value of a multipart row, or None when its type is unknown.
fn multipart_value(item: &Value, skip_empty: bool) -> Option<String> {
    match js::get_str(item, "type")? {
        "text" => Some(value_string(item.get("value"))),
        "file" => {
            let paths = items(item, "value").iter().filter(|p| !skip_empty || truthy(p)).map(js::to_string);
            Some(format!("@file({})", paths.collect::<Vec<_>>().join("|")))
        }
        _ => None,
    }
}

fn body_blocks(body: &Value) -> String {
    let mut out = text_blocks(
        body,
        &[("json", "body:json"), ("text", "body:text"), ("xml", "body:xml"), ("sparql", "body:sparql")],
    );
    let form = items(body, "formUrlEncoded");
    if !form.is_empty() {
        out += &dict("body:form-urlencoded", &toggled(form, true, true));
    }
    let ordered = |rows: &'_ [Value], key: &str| -> Vec<Value> {
        let (on, off): (Vec<_>, Vec<_>) = rows.iter().cloned().partition(|r| is(r, key));
        on.into_iter().chain(off).collect()
    };
    let form = items(body, "multipartForm");
    if !form.is_empty() {
        let lines: Vec<_> = ordered(form, "enabled")
            .iter()
            .map(|i| {
                let Some(value) = multipart_value(i, true) else { return String::new() };
                let off = if is(i, "enabled") { "" } else { "~" };
                let head = serialize_annotations(&annotations_of(i));
                format!("{head}{off}{}: {value}{}", key_string(&plain(i, "name")), content_type(i))
            })
            .collect();
        out += &dict("body:multipart-form", &[lines.join("\n")]);
    }
    let files = items(body, "file");
    if !files.is_empty() {
        let lines: Vec<_> = ordered(files, "selected")
            .iter()
            .map(|i| {
                let off = if is(i, "selected") { "" } else { "~" };
                let head = serialize_annotations(&annotations_of(i));
                let value = format!("@file({})", or_empty(i, "filePath"));
                format!("{head}{off}file: {value}{}", content_type(i))
            })
            .collect();
        out += &dict("body:file", &lines);
    }
    out += &text_blocks(body, &[("graphql.query", "body:graphql"), ("graphql.variables", "body:graphql:vars")]);
    let content = |m: &Value, default: &str| match m.get("content") {
        Some(v @ (Value::Object(_) | Value::Array(_) | Value::Null)) => js::json_stringify(v, 2),
        Some(v) if truthy(v) => js::to_string(v),
        _ => default.into(),
    };
    let quoted = |text: &str| indent(&format!("content: '''\n{}\n'''", indent(text, 1)), 1);
    for m in items(body, "grpc") {
        let name = indent(&format!("name: {}", value_string(m.get("name"))), 1);
        out += &format!("body:grpc {{\n{name}\n{}\n}}\n\n", quoted(&content(m, "{}")));
    }
    for m in items(body, "ws") {
        out += &format!("body:ws {{\n{}\n", indent(&format!("name: {}", value_string(m.get("name"))), 1));
        if let Some(t) = m.get("type").filter(|t| non_empty(m, "type").is_some() || t.is_number()) {
            out += &format!("{}\n", indent(&format!("type: {}", value_string(Some(t))), 1));
        }
        if is(m, "selected") {
            out += "  selected: true\n";
        }
        out += &format!("{}\n}}\n\n", quoted(&content(m, "")));
    }
    out
}

/// Writes a request file.
pub fn json_to_bru(json: &Value) -> String {
    let mut out = String::new();
    let section = |k: &str| json.get(k).filter(|v| truthy(v));
    if let Some(meta) = section("meta") {
        out += &meta_block(meta);
    }
    if let Some(http) = section("http").filter(|h| is(h, "method")) {
        let method = plain(http, "method");
        let standard = ["get", "post", "put", "patch", "delete", "head", "options", "trace", "connect"];
        out += &if standard.contains(&method.as_str()) {
            format!("{method} {{")
        } else {
            format!("http {{\n  method: {method}")
        };
        out += &format!("\n  url: {}", value_url(&or_empty(http, "url")));
        for k in ["body", "auth"] {
            if let Some(v) = non_empty(http, k) {
                out += &format!("\n  {k}: {v}");
            }
        }
        out += "\n}\n\n";
    }
    for (name, keys) in
        [("grpc", &["method", "body", "protoPath", "auth", "methodType"][..]), ("ws", &["body", "auth", "methodType"])]
    {
        if let Some(r) = section(name).filter(|r| is(r, "url")) {
            out += &format!("{name} {{\n  url: {}", plain(r, "url"));
            for k in keys {
                if let Some(v) = non_empty(r, k) {
                    out += &format!("\n  {k}: {v}");
                }
            }
            out += "\n}\n\n";
        }
    }
    let of_type = |t: &str| -> Vec<Value> {
        items(json, "params").iter().filter(|p| js::get_str(p, "type") == Some(t)).cloned().collect()
    };
    let query = of_type("query");
    if !query.is_empty() {
        out += &dict("params:query", &toggled(&query, true, true));
    }
    let path = of_type("path");
    if !path.is_empty() {
        out += &dict("params:path", &path.iter().map(|p| row(p, "", false)).collect::<Vec<_>>());
    }
    for (name, quoted) in [("headers", true), ("metadata", false)] {
        if !items(json, name).is_empty() {
            out += &dict(name, &toggled(items(json, name), quoted, quoted));
        }
    }
    if let Some(auth) = section("auth") {
        let part = |k: &str| auth.get(k).filter(|v| truthy(v));
        for (key, name, fields) in [
            ("awsv4", "awsv4", &AWS[..]),
            ("basic", "basic", &["username", "password"]),
            ("wsse", "wsse", &["username", "password"]),
            ("bearer", "bearer", &["token"]),
            ("digest", "digest", &["username", "password"]),
        ] {
            if let Some(a) = part(key) {
                out += &credentials(name, a, fields, or_empty);
            }
        }
        if let Some(a) = part("ntlm") {
            out += &ntlm(a, or_empty);
        }
        if let Some(a) = part("oauth1") {
            out += &oauth1(a);
        }
        if let Some(a) = part("oauth2") {
            out += &oauth2(a);
        }
        if let Some(a) = part("apikey") {
            out += &credentials("apikey", a, &["key", "value", "placement"], or_empty);
        }
        if let Some(a) = part("akamaiEdgegrid") {
            out += &edgegrid(a);
        }
    }
    if let Some(body) = section("body") {
        out += &body_blocks(body);
    }
    out += &vars("vars:pre-request", items(json, "vars.req"));
    out += &vars("vars:post-response", items(json, "vars.res"));
    if !items(json, "assertions").is_empty() {
        out += &dict("assert", &toggled(items(json, "assertions"), false, true));
    }
    out += &text_blocks(
        json,
        &[
            ("script.req", "script:pre-request"),
            ("script.res", "script:post-response"),
            ("script.beforeCallStart", "script:grpc:before-call-start"),
            ("script.beforeMessageSend", "script:grpc:before-message-send"),
            ("script.afterMessageReceive", "script:grpc:after-message-receive"),
            ("script.afterCallEnd", "script:grpc:after-call-end"),
            ("tests", "tests"),
        ],
    );
    if let Some(app) = section("app") {
        let (enabled, code) = (app.get("enabled") == Some(&json!(true)), non_empty(app, "code"));
        if enabled || code.is_some() {
            out += "app {\n";
            if enabled {
                out += "  enabled: true\n";
            }
            if let Some(code) = code {
                out += &format!("  code: '''\n{}\n  '''\n", indent(code, 2));
            }
            out += "}\n\n";
        }
    }
    if let Some(settings) = json.get("settings").and_then(Value::as_object) {
        let omit = settings.get("omitHeaders").and_then(Value::as_array).cloned().unwrap_or_default();
        let omit = omit
            .iter()
            .filter(|h| truthy(h))
            .map(|h| js::trim(&js::to_string(h)).to_string())
            .filter(|h| !h.is_empty());
        let mut body: String = settings
            .iter()
            .filter(|(k, _)| *k != "omitHeaders")
            .map(|(k, v)| format!("  {k}: {}\n", js::to_string(v)))
            .collect();
        body += &list_field("omitHeaders", omit);
        if !body.is_empty() {
            out += &format!("settings {{\n{body}}}\n\n");
        }
    }
    out += &text_blocks(json, &[("docs", "docs")]);
    for e in items(json, "examples") {
        out += &block("example", &example_to_bru(e));
    }
    strip_last_line(&mut out);
    out
}

/// Writes a folder or collection file.
pub fn json_to_collection_bru(json: &Value) -> String {
    let mut out = String::new();
    if let Some(meta) = json.get("meta").filter(|m| truthy(m)) {
        out += &meta_block(meta);
    }
    for name in ["query", "headers"] {
        if !items(json, name).is_empty() {
            out += &dict(name, &toggled(items(json, name), true, true));
        }
    }
    if let Some(auth) = json.get("auth").filter(|a| truthy(a)) {
        let part = |k: &str| auth.get(k).filter(|v| truthy(v));
        if let Some(mode) = part("mode") {
            out += &block("auth", &format!("mode: {}", js::to_string(mode)));
        }
        for (key, fields) in [
            ("awsv4", &AWS[..]),
            ("basic", &["username", "password"]),
            ("wsse", &["username", "password"]),
            ("bearer", &["token"]),
            ("digest", &["username", "password"]),
        ] {
            if let Some(a) = part(key) {
                out += &credentials(key, a, fields, plain);
            }
        }
        if let Some(a) = part("ntlm") {
            out += &ntlm(a, plain);
        }
        if let Some(a) = part("apikey") {
            // The original writes no blank line after this one block.
            let block = credentials("apikey", a, &["key", "value", "placement"], or_empty);
            out += block.strip_suffix('\n').unwrap_or(&block);
        }
        if let Some(a) = part("akamaiEdgegrid") {
            out += &edgegrid(a);
        }
        if let Some(a) = part("oauth1") {
            out += &oauth1(a);
        }
        if let Some(a) = part("oauth2") {
            out += &oauth2(a);
        }
    }
    out += &vars("vars:pre-request", items(json, "vars.req"));
    out += &vars("vars:post-response", items(json, "vars.res"));
    out += &text_blocks(
        json,
        &[
            ("script.req", "script:pre-request"),
            ("script.res", "script:post-response"),
            ("tests", "tests"),
            ("docs", "docs"),
        ],
    );
    strip_last_line(&mut out);
    out
}

fn example_to_bru(e: &Value) -> String {
    let null = Value::Null;
    let request = e.get("request").unwrap_or(&null);
    let pad = |s: &str, n: usize| {
        let pad = " ".repeat(n);
        js::split_lines(s).iter().map(|l| format!("{pad}{l}")).collect::<Vec<_>>().join("\n")
    };
    let simple = |name: &str, rows: &[&Value], toggle: bool| {
        let lines: Vec<_> = rows
            .iter()
            .map(|r| {
                let off = if toggle && !is(r, "enabled") { "~" } else { "" };
                format!("{off}{}: {}", key_string(&plain(r, "name")), plain(r, "value"))
            })
            .collect();
        format!("  {name}: {{\n{}\n  }}\n\n", pad(&lines.join("\n"), 4))
    };
    let mut out = String::new();
    if is(e, "name") {
        out += &format!("name: {}\n", plain(e, "name"));
    }
    if is(e, "description") {
        out += &format!("description: {}\n", value_string(e.get("description")));
    }
    out += &format!("\nrequest: {{\n  url: {}\n  method: {}\n", plain(request, "url"), plain(request, "method"));
    if let Some(mode) = non_empty(request, "body.mode") {
        out += &format!("  mode: {mode}\n");
    }
    for t in ["query", "path"] {
        let rows: Vec<&Value> = items(request, "params").iter().filter(|p| js::get_str(p, "type") == Some(t)).collect();
        if !rows.is_empty() {
            out += &simple(&format!("params:{t}"), &rows, true);
        }
    }
    let headers: Vec<&Value> = items(request, "headers").iter().collect();
    if !headers.is_empty() {
        out += &simple("headers", &headers, true);
    }
    for (path, name) in [
        ("body.json", "body:json"),
        ("body.text", "body:text"),
        ("body.xml", "body:xml"),
        ("body.sparql", "body:sparql"),
        ("body.graphql.query", "body:graphql"),
        ("body.graphql.variables", "body:graphql:vars"),
    ] {
        if let Some(t) = non_empty(request, path) {
            out += &format!("  {name}: {{\n{}\n  }}\n\n", pad(t, 4));
        }
    }
    let form = items(request, "body.formUrlEncoded");
    if !form.is_empty() {
        let (on, off): (Vec<&Value>, Vec<&Value>) = form.iter().partition(|r| is(r, "enabled"));
        out += &simple("body:form-urlencoded", &on.into_iter().chain(off).collect::<Vec<_>>(), true);
    }
    let form = items(request, "body.multipartForm");
    if !form.is_empty() {
        let lines: Vec<_> = form
            .iter()
            .map(|i| {
                let Some(value) = multipart_value(i, false) else { return String::new() };
                let off = if is(i, "enabled") { "" } else { "~" };
                format!("{off}{}: {value}{}", key_string(&plain(i, "name")), content_type(i))
            })
            .collect();
        out += &format!("  body:multipart-form: {{\n{}\n  }}\n\n", pad(&lines.join("\n"), 4));
    }
    let files = items(request, "body.file");
    if !files.is_empty() {
        let lines: Vec<_> = files
            .iter()
            .map(|i| {
                let off = if is(i, "selected") { "" } else { "~" };
                let value = format!("@file({})", or_empty(i, "filePath"));
                format!("{off}file: {value}{}", content_type(i))
            })
            .collect();
        out += &format!("  body:file: {{\n{}\n  }}\n\n", pad(&lines.join("\n"), 4));
    }
    if out.ends_with("\n\n") {
        strip_last_line(&mut out);
    }
    out += "}\n\n";

    if let Some(response) = e.get("response").filter(|r| truthy(r)) {
        out += "response: {\n";
        let headers: Vec<&Value> = items(response, "headers").iter().collect();
        if !headers.is_empty() {
            out += &simple("headers", &headers, false);
        }
        if is(response, "status") || is(response, "statusText") {
            out += "  status: {\n";
            for (key, label) in [("status", "code"), ("statusText", "text")] {
                if let Some(v) = response.get(key) {
                    out += &format!("    {label}: {}\n", js::to_string(v));
                }
            }
            out += "  }\n\n";
        }
        if let Some(body) = response.get("body").filter(|b| truthy(b)) {
            out += "  body: {\n";
            if is(body, "type") {
                out += &format!("    type: {}\n", plain(body, "type"));
            }
            if let Some(content) = body.get("content") {
                let text = content.as_str().map_or_else(|| js::json_stringify(content, 2), str::to_string);
                let text = if text.is_empty() { text } else { pad(&text, 6) };
                out += &format!("    content: '''\n{text}\n    '''\n");
            }
            out += "  }\n\n";
        }
        strip_last_line(&mut out);
        out += "}";
    }
    while out.ends_with('\n') {
        strip_last_line(&mut out);
    }
    out
}
