//! Writes requests, folders, collections and environments as OpenCollection (`.yml`) files.

use bruno_lang::js;
use serde_json::{json, Map, Value};

use super::{at, either, list, open_api_entries, text};
use crate::filestore::normalize_tags;
use crate::yaml;

/// Adds a field unless its value is missing.
fn put(into: &mut Value, name: &str, value: Option<Value>) {
    if let Some(value) = value {
        into[name] = value;
    }
}

/// A text with more than blanks in it.
fn filled(v: Option<&Value>) -> Option<Value> {
    v.filter(|v| v.as_str().is_some_and(|s| !js::trim(s).is_empty())).cloned()
}

/// Tags as they are, even a single one that is not in a list.
fn tags(item: &Value) -> Option<Value> {
    let has_some = |tags: &&Value| tags.as_str().is_some_and(|t| !t.is_empty()) || has_rows(item, "tags");
    item.get("tags").filter(has_some).cloned()
}

fn has_rows(v: &Value, path: &str) -> bool {
    at(v, path).and_then(Value::as_array).is_some_and(|rows| !rows.is_empty())
}

/// The rows of a list in their new form. An empty list is left out.
fn rows(from: Option<&Value>, row: impl Fn(&Value) -> Value) -> Option<Value> {
    from.and_then(Value::as_array).filter(|rows| !rows.is_empty()).map(|rows| rows.iter().map(row).collect())
}

/// Adds what most rows have in common.
fn finish(from: &Value, mut row: Value) -> Value {
    put(&mut row, "description", filled(from.get("description")));
    if from.get("enabled") == Some(&Value::Bool(false)) {
        row["disabled"] = true.into();
    }
    row
}

fn pair(v: &Value) -> Value {
    json!({"name": either(v.get("name"), "".into()), "value": either(v.get("value"), "".into())})
}

fn headers(from: Option<&Value>) -> Option<Value> {
    rows(from, |h| finish(h, pair(h)))
}

fn params(from: Option<&Value>) -> Option<Value> {
    rows(from, |p| {
        let mut row = pair(p);
        put(&mut row, "type", p.get("type").cloned());
        finish(p, row)
    })
}

/// A variable's value as text.
fn data(v: Option<&Value>) -> Value {
    match v {
        Some(v) if v.is_object() || v.is_array() => js::json_stringify(v, 2).into(),
        v => text(v, ""),
    }
}

fn data_type(v: &Value) -> Option<&Value> {
    v.get("dataType").filter(|k| js::truthy(k) && *k != "string")
}

fn typed(v: &Value) -> Value {
    let data = data(v.get("value"));
    data_type(v).map_or(data.clone(), |kind| json!({"type": kind, "data": data}))
}

fn variables(from: Option<&Value>) -> Option<Value> {
    rows(from, |v| finish(v, json!({"name": either(v.get("name"), "".into()), "value": typed(v)})))
}

/// Post-response variables are kept as actions.
fn actions(from: Option<&Value>) -> Option<Value> {
    rows(from, |v| {
        let scope = if v.get("local").is_some_and(js::truthy) { "request" } else { "runtime" };
        let action = json!({
            "type": "set-variable",
            "phase": "after-response",
            "selector": {"expression": text(v.get("value"), ""), "method": "jsonq"},
            "variable": {"name": either(v.get("name"), "".into()), "scope": scope},
        });
        finish(v, action)
    })
}

const WEB_SCRIPTS: &[(&str, &str)] = &[("req", "before-request"), ("res", "after-response")];
const GRPC_SCRIPTS: &[(&str, &str)] = &[
    ("beforeCallStart", "grpc:before-call-start"),
    ("beforeMessageSend", "grpc:before-message-send"),
    ("afterMessageReceive", "grpc:after-message-receive"),
    ("afterCallEnd", "grpc:after-call-end"),
];

fn scripts(request: &Value, kinds: &[(&str, &str)]) -> Option<Value> {
    let code = |v: Option<&Value>| v.and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let mut out: Vec<Value> = kinds
        .iter()
        .filter_map(|(key, kind)| Some(json!({"type": kind, "code": code(at(request, &format!("script.{key}")))?})))
        .collect();
    out.extend(code(request.get("tests")).map(|code| json!({"type": "tests", "code": code})));
    (!out.is_empty()).then(|| out.into())
}

/// Splits `eq 200` into its operator and value. Operators without a value have none.
fn operator(text: &str) -> (&str, Option<String>) {
    let trimmed = js::trim(text);
    let (first, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
    match first {
        "isEmpty" | "isNotEmpty" | "isNull" | "isUndefined" | "isDefined" | "isTruthy" | "isFalsy" | "isJson"
        | "isNumber" | "isString" | "isBoolean" | "isArray" => (first, None),
        "eq" | "neq" | "gt" | "gte" | "lt" | "lte" | "in" | "notIn" | "contains" | "notContains" | "length"
        | "matches" | "notMatches" | "startsWith" | "endsWith" | "between" => (first, Some(rest.into())),
        _ => ("eq", Some(text.into())),
    }
}

fn assertions(from: Option<&Value>) -> Option<Value> {
    rows(from, |a| {
        let (operator, value) = operator(a.get("value").and_then(Value::as_str).unwrap_or_default());
        let mut row = json!({"expression": either(a.get("name"), "".into()), "operator": operator});
        put(&mut row, "value", value.map(Value::from));
        finish(a, row)
    })
}

fn body(v: Option<&Value>) -> Option<Value> {
    let v = v.filter(|v| js::truthy(v))?;
    let with_rows = |kind: &str, rows: Option<Value>| {
        let mut out = json!({"type": kind});
        put(&mut out, "data", rows);
        out
    };
    Some(match js::get_str(v, "mode")? {
        raw @ ("json" | "text" | "xml" | "sparql") => json!({"type": raw, "data": either(v.get(raw), "".into())}),
        "formUrlEncoded" => with_rows("form-urlencoded", headers(v.get("formUrlEncoded"))),
        "multipartForm" => with_rows(
            "multipart-form",
            rows(v.get("multipartForm"), |e| {
                let mut row = json!({"name": either(e.get("name"), "".into())});
                put(&mut row, "type", e.get("type").cloned());
                let empty = if js::get_str(e, "type") == Some("file") { json!([]) } else { "".into() };
                row["value"] = either(e.get("value"), empty);
                put(&mut row, "contentType", filled(e.get("contentType")));
                finish(e, row)
            }),
        ),
        "file" => with_rows(
            "file",
            rows(v.get("file"), |f| {
                let mut row = json!({
                    "filePath": either(f.get("filePath"), "".into()),
                    "contentType": either(f.get("contentType"), "".into()),
                    "selected": f.get("selected").filter(|s| !s.is_null()).cloned().unwrap_or(false.into()),
                });
                put(&mut row, "description", filled(f.get("description")));
                row
            }),
        ),
        _ => return None,
    })
}

fn auth(v: Option<&Value>) -> Option<Value> {
    let v = v.filter(|v| js::truthy(v))?;
    let mode = js::get_str(v, "mode")?;
    if mode == "inherit" {
        return Some("inherit".into());
    }
    let key = if mode == "akamai-edgegrid" { "akamaiEdgegrid" } else { mode };
    let config = v.get(key).filter(|c| js::truthy(c));
    let texts: &[&str] = match mode {
        "awsv4" => &["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"],
        "basic" | "digest" | "wsse" => &["username", "password"],
        "bearer" => &["token"],
        "ntlm" => &["username", "password", "domain"],
        "apikey" => &["key", "value"],
        "akamai-edgegrid" => {
            &["accessToken", "clientToken", "clientSecret", "nonce", "timestamp", "baseURL", "headersToSign"]
        }
        "oauth1" => &[
            "consumerKey",
            "consumerSecret",
            "accessToken",
            "accessTokenSecret",
            "callbackUrl",
            "verifier",
            "signatureMethod",
            "privateKey",
            "timestamp",
            "nonce",
            "version",
            "realm",
            "placement",
        ],
        "oauth2" => return config.and_then(oauth2),
        _ => return None,
    };
    let mut out = json!({"type": mode});
    let Some(config) = config else { return Some(out) };
    for name in texts {
        put(&mut out, name, config.get(name).filter(|v| v.is_string()).cloned());
    }
    match mode {
        "apikey" => {
            let placement = match js::get_str(config, "placement") {
                Some("header") => Some("header"),
                Some("queryparams") => Some("query"),
                _ => None,
            };
            put(&mut out, "placement", placement.map(Value::from));
        }
        "akamai-edgegrid" => put(&mut out, "maxBodySize", config.get("maxBodySize").filter(|m| m.is_number()).cloned()),
        "oauth1" => {
            if let Some(key) = out.get("privateKey").cloned() {
                let kind = if js::get_str(config, "privateKeyType") == Some("file") { "file" } else { "text" };
                out["privateKey"] = json!({"type": kind, "value": key});
            }
            put(&mut out, "includeBodyHash", config.get("includeBodyHash").filter(|b| b.is_boolean()).cloned());
        }
        _ => {}
    }
    Some(out)
}

/// The parameters that are sent along. Which ones are off is not kept.
fn parameters(from: Option<&Value>) -> Option<Value> {
    let rows = from.and_then(Value::as_array).into_iter().flatten().filter_map(|p| {
        let name = p.get("name").and_then(Value::as_str).map(js::trim).filter(|n| !n.is_empty())?;
        let placement = match js::trim(js::get_str(p, "sendIn")?).to_lowercase().as_str() {
            "headers" => "header",
            "queryparams" => "query",
            "body" => "body",
            _ => return None,
        };
        let mut row = json!({"name": name, "placement": placement});
        put(&mut row, "value", filled(p.get("value")));
        Some(row)
    });
    let rows: Vec<Value> = rows.collect();
    (!rows.is_empty()).then(|| rows.into())
}

fn oauth2(v: &Value) -> Option<Value> {
    let grant = js::get_str(v, "grantType")?;
    let flow = match grant {
        "password" => "resource_owner_password_credentials",
        "client_credentials" | "authorization_code" | "implicit" => grant,
        _ => return None,
    };
    let (code, implicit) = (grant == "authorization_code", grant == "implicit");
    let mut out = json!({"type": "oauth2", "flow": flow});
    let field = |out: &mut Value, name: &str| put(out, name, filled(v.get(name)));
    let group = |names: &[(&str, &str)]| {
        let mut fields = json!({});
        names.iter().for_each(|(from, to)| put(&mut fields, to, filled(v.get(from))));
        fields.as_object().is_some_and(|f| !f.is_empty()).then_some(fields)
    };
    let extra = |names: &[(&str, &str)]| {
        let mut fields = json!({});
        for (from, to) in names {
            put(&mut fields, to, parameters(at(v, &format!("additionalParameters.{from}"))));
        }
        fields.as_object().is_some_and(|f| !f.is_empty()).then_some(fields)
    };
    let credentials =
        [("clientId", "clientId"), ("clientSecret", "clientSecret"), ("credentialsPlacement", "placement")];
    let requests = [
        ("authorization", "authorizationRequest"),
        ("token", "accessTokenRequest"),
        ("refresh", "refreshTokenRequest"),
    ];
    if implicit {
        ["authorizationUrl", "callbackUrl"].iter().for_each(|name| field(&mut out, name));
        put(&mut out, "credentials", group(&credentials[..1]));
        ["scope", "state"].iter().for_each(|name| field(&mut out, name));
        put(&mut out, "additionalParameters", extra(&requests[..1]));
    } else if code {
        ["authorizationUrl", "accessTokenUrl", "refreshTokenUrl", "callbackUrl"]
            .iter()
            .for_each(|name| field(&mut out, name));
        put(&mut out, "credentials", group(&credentials));
        put(&mut out, "additionalParameters", extra(&requests));
        ["scope", "state"].iter().for_each(|name| field(&mut out, name));
        if let Some(pkce) = v.get("pkce").filter(|p| !p.is_null()) {
            out["pkce"] = if js::truthy(pkce) { json!({}) } else { json!({"disabled": true}) };
        }
    } else {
        ["accessTokenUrl", "refreshTokenUrl"].iter().for_each(|name| field(&mut out, name));
        put(&mut out, "credentials", group(&credentials));
        if grant == "password" {
            put(&mut out, "resourceOwner", group(&[("username", "username"), ("password", "password")]));
        }
        field(&mut out, "scope");
        put(&mut out, "additionalParameters", extra(&requests[1..]));
    }

    let mut token = json!({});
    put(&mut token, "id", filled(v.get("credentialsId")));
    let copied = |to: &str, from: &str| {
        let mut place = json!({});
        put(&mut place, to, v.get(from).cloned());
        place
    };
    match js::get_str(v, "tokenPlacement") {
        Some("header") => token["placement"] = copied("header", "tokenHeaderPrefix"),
        Some("url") => token["placement"] = copied("query", "tokenQueryKey"),
        Some(other) if !js::trim(other).is_empty() => {}
        _ => token["placement"] = json!({"header": ""}),
    }
    token["source"] = either(v.get("tokenSource"), "access_token".into());
    out["tokenConfig"] = token;

    let mut settings = json!({});
    for name in ["autoFetchToken", "autoRefreshToken"] {
        put(&mut settings, name, v.get(name).filter(|b| b.is_boolean()).cloned());
    }
    if settings != json!({}) {
        out["settings"] = settings;
    }
    Some(out)
}

fn settings(v: &Value, omit: bool) -> Value {
    let on = |name: &str| v.get(name) != Some(&Value::Bool(false));
    let timeout = match v.get("timeout") {
        Some(t) if t == "inherit" || t.as_f64().is_some_and(|n| n > 0.0) => t.clone(),
        _ => 0.into(),
    };
    let redirects = v.get("maxRedirects").and_then(Value::as_f64).filter(|n| *n >= 0.0);
    let forward = v.get("forwardAuthorizationHeader").filter(|f| !f.is_null()).cloned();
    let mut out = json!({
        "encodeUrl": on("encodeUrl"),
        "timeout": timeout,
        "followRedirects": on("followRedirects"),
        "maxRedirects": js::num(redirects.unwrap_or(5.0).trunc()),
        "forwardAuthorizationHeader": forward.unwrap_or(true.into()),
    });
    let names: Vec<_> =
        list(v, "omitHeaders").filter_map(Value::as_str).map(js::trim).filter(|n| !n.is_empty()).collect();
    if omit && !names.is_empty() {
        out["omitHeaders"] = names.into();
    }
    out
}

fn example(e: &Value) -> Value {
    let mut out = json!({"name": either(e.get("name"), "Untitled Example".into())});
    put(&mut out, "description", filled(e.get("description")));
    if let Some(request) = e.get("request").filter(|r| js::truthy(r)) {
        let mut part = json!({
            "url": either(request.get("url"), "".into()),
            "method": either(request.get("method"), "GET".into()),
        });
        put(&mut part, "headers", headers(request.get("headers")));
        put(&mut part, "params", params(request.get("params")));
        put(&mut part, "body", body(request.get("body")));
        out["request"] = part;
    }
    if let Some(response) = e.get("response").filter(|r| js::truthy(r)) {
        let mut part = json!({});
        let status = response.get("status").map_or(f64::NAN, |s| match s {
            Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
            s => js::to_number(&js::to_string(s)),
        });
        if status > 0.0 && status.fract() == 0.0 {
            part["status"] = js::num(status);
        }
        put(&mut part, "statusText", filled(response.get("statusText")));
        put(&mut part, "headers", rows(response.get("headers"), pair));
        if let Some(body) = response.get("body").filter(|b| js::truthy(b)) {
            if let (Some(kind), Some(content)) = (body.get("type").filter(|t| js::truthy(t)), body.get("content")) {
                let data = if content.is_string() { content.clone() } else { js::json_stringify(content, 2).into() };
                part["body"] = json!({"type": kind, "data": data});
            }
        }
        out["response"] = part;
    }
    out
}

/// A document with an empty line before each of its main parts.
fn document(v: &Value) -> String {
    const PARTS: [&str; 12] = [
        "info",
        "http",
        "graphql",
        "grpc",
        "websocket",
        "routes",
        "runtime",
        "settings",
        "examples",
        "docs",
        "items",
        "request",
    ];
    let text = yaml::document(v);
    let mut lines: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        let is_part = PARTS.contains(&line.split(':').next().unwrap_or_default());
        if is_part && lines.last().is_some_and(|last| !js::trim(last).is_empty()) {
            lines.push("");
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// Writes a request, an app or a script file.
pub fn write_item(item: &Value) -> Result<String, String> {
    let kind = js::get_str(item, "type").unwrap_or("undefined");
    let (section, name) = match kind {
        "http-request" => ("http", "http"),
        "graphql-request" => ("graphql", "graphql"),
        "grpc-request" => ("grpc", "grpc"),
        "ws-request" => ("websocket", "websocket"),
        "js" => {
            let mut out = json!({"type": "script"});
            put(&mut out, "script", filled(item.get("fileContent")));
            return Ok(document(&out));
        }
        "app" => return Ok(write_app(item)),
        "folder" => return Err("Folder items should be handled separately using stringifyFolder".into()),
        _ => return Err(format!("Unsupported item type: {kind}")),
    };
    let null = Value::Null;
    let request = item.get("request").unwrap_or(&null);
    let web = matches!(section, "http" | "graphql");

    let mut info = json!({"name": filled(item.get("name")).unwrap_or("Untitled Request".into()), "type": name});
    put(&mut info, "seq", item.get("seq").filter(|s| js::truthy(s)).cloned());
    put(&mut info, "tags", tags(item));
    put(&mut info, "description", filled(item.get("description")));

    let url = filled(request.get("url")).unwrap_or("".into());
    let method = |fallback: &str| filled(request.get("method")).unwrap_or(fallback.into());
    let mut part = match section {
        "http" => json!({"method": method("GET"), "url": url}),
        "graphql" => json!({"method": method("POST"), "url": url}),
        "grpc" => json!({"url": url, "method": method("")}),
        _ => json!({"url": url}),
    };
    if section == "grpc" {
        put(&mut part, "methodType", request.get("methodType").filter(|m| js::truthy(m)).cloned());
        put(&mut part, "protoFilePath", filled(request.get("protoPath")));
        put(&mut part, "metadata", headers(request.get("headers")));
    } else {
        put(&mut part, "headers", headers(request.get("headers")));
    }
    if web {
        put(&mut part, "params", params(request.get("params")));
    }
    match section {
        "http" => put(&mut part, "body", body(request.get("body"))),
        "graphql" => put(&mut part, "body", graphql_body(request)),
        "grpc" => put(&mut part, "message", grpc_messages(request)),
        _ => put(&mut part, "message", socket_messages(request)),
    }
    put(&mut part, "auth", auth(request.get("auth")));

    let mut runtime = json!({});
    put(&mut runtime, "variables", variables(at(request, "vars.req")));
    put(&mut runtime, "scripts", scripts(request, if section == "grpc" { GRPC_SCRIPTS } else { WEB_SCRIPTS }));
    if section != "websocket" {
        put(&mut runtime, "assertions", assertions(request.get("assertions")));
    }
    if web {
        put(&mut runtime, "actions", actions(at(request, "vars.res")));
    }

    let mut out = json!({"info": info, section: part});
    if runtime != json!({}) {
        out["runtime"] = runtime;
    }
    let own = item.get("settings").filter(|s| js::truthy(s));
    match section {
        "http" | "graphql" => out["settings"] = settings(own.unwrap_or(&null), section == "http"),
        "websocket" => {
            if let Some(own) = own {
                let number = |name: &str| match own.get(name) {
                    Some(Value::Number(n)) => n.clone().into(),
                    Some(Value::String(s)) => js::num(Some(js::to_number(s)).filter(|n| !n.is_nan()).unwrap_or(0.0)),
                    _ => json!(0),
                };
                out["settings"] =
                    json!({"timeout": number("timeout"), "keepAliveInterval": number("keepAliveInterval")});
            }
        }
        _ => {}
    }
    if section == "http" {
        put(&mut out, "examples", rows(item.get("examples"), example));
    }
    put(&mut out, "docs", filled(request.get("docs")));
    if section == "http" {
        put(&mut out, "app", app(item.get("app")));
    }
    Ok(document(&out))
}

fn write_app(item: &Value) -> String {
    let mut info = json!({"name": filled(item.get("name")).unwrap_or("App".into()), "type": "app"});
    put(&mut info, "seq", item.get("seq").filter(|s| s.is_number()).cloned());
    put(&mut info, "tags", tags(item));
    let mut out = json!({"info": info});
    put(&mut out, "code", filled(at(item, "app.code")));
    document(&out)
}

fn app(v: Option<&Value>) -> Option<Value> {
    let v = v?;
    let code = v.get("code").filter(|c| js::truthy(c)).cloned();
    let is_on = v.get("enabled") == Some(&Value::Bool(true));
    if code.is_none() && !is_on {
        return None;
    }
    let mut out = json!({});
    put(&mut out, "enabled", is_on.then_some(true.into()));
    put(&mut out, "code", code);
    Some(out)
}

fn graphql_body(request: &Value) -> Option<Value> {
    if at(request, "body.mode").is_none_or(|mode| mode != "graphql") {
        return None;
    }
    let mut out = json!({});
    let query = at(request, "body.graphql.query").filter(|q| q.as_str().is_some_and(|q| !q.is_empty()));
    put(&mut out, "query", query.cloned());
    put(&mut out, "variables", filled(at(request, "body.graphql.variables")));
    (out != json!({})).then_some(out)
}

fn titled(v: &Value, i: usize) -> Value {
    either(v.get("name"), format!("message {}", i + 1).into())
}

fn grpc_messages(request: &Value) -> Option<Value> {
    let all = at(request, "body.grpc")?.as_array().filter(|all| !all.is_empty())?;
    let row = |(i, m): (usize, &Value)| json!({"title": titled(m, i), "message": either(m.get("content"), "".into())});
    Some(all.iter().enumerate().map(row).collect())
}

/// One message without a name of its own is written without a list.
fn socket_messages(request: &Value) -> Option<Value> {
    let all = at(request, "body.ws")?.as_array().filter(|all| !all.is_empty())?;
    let message =
        |m: &Value| json!({"type": either(m.get("type"), "text".into()), "data": either(m.get("content"), "".into())});
    if let [one] = all.as_slice() {
        if filled(one.get("name")).is_none() && filled(one.get("content")).is_some() {
            return Some(message(one));
        }
    }
    let row = |(i, m): (usize, &Value)| json!({"title": titled(m, i), "selected": either(m.get("selected"), false.into()), "message": message(m)});
    Some(all.iter().enumerate().map(row).collect())
}

/// What a folder or a collection gives to all of its requests.
fn defaults(root: &Value) -> Value {
    let null = Value::Null;
    let request = root.get("request").unwrap_or(&null);
    let mut out = json!({});
    put(&mut out, "headers", headers(request.get("headers")));
    put(&mut out, "auth", auth(request.get("auth")));
    put(&mut out, "variables", variables(at(request, "vars.req")));
    put(&mut out, "actions", actions(at(request, "vars.res")));
    put(&mut out, "scripts", scripts(request, WEB_SCRIPTS));
    out
}

fn markdown(docs: Option<&Value>) -> Option<Value> {
    filled(docs).map(|docs| json!({"content": docs, "type": "text/markdown"}))
}

pub fn write_folder(root: &Value) -> String {
    let mut info = json!({"name": either(at(root, "meta.name"), "Untitled Folder".into()), "type": "folder"});
    put(&mut info, "seq", at(root, "meta.seq").filter(|s| s.is_number()).cloned());
    let tags = normalize_tags(at(root, "meta.tags"));
    if !tags.is_empty() {
        info["tags"] = tags.into();
    }
    let mut out = json!({"info": info});
    let request = defaults(root);
    // The part is written, empty, for a folder without any mode of authentication too.
    if request != json!({}) || at(root, "request.auth.mode").is_none_or(|mode| mode != "none") {
        out["request"] = request;
    }
    put(&mut out, "docs", markdown(root.get("docs")));
    document(&out)
}

/// Writes `opencollection.yml` from the collection's root and its configuration.
pub fn write_collection(root: &Value, config: &Value) -> String {
    let mut info = json!({"name": either(config.get("name"), "Untitled Collection".into())});
    if let Some(version) = config.get("version").filter(|v| !v.is_null() && **v != "") {
        info["version"] = js::to_string(version).into();
    }
    let mut out = json!({"opencollection": "1.0.0", "info": info});
    let settings = connection(config);
    if settings != json!({}) {
        out["config"] = settings;
    }

    let mut request = defaults(root);
    let mut versions = json!({});
    for kind in ["http", "graphql"] {
        let version = at(config, &format!("requestSettings.{kind}.httpVersion")).filter(|v| js::truthy(v));
        put(&mut versions, kind, version.map(|version| json!({"httpVersion": version})));
    }
    if versions != json!({}) {
        request["settings"] = versions;
    }
    if request != json!({}) || at(root, "request.auth.mode").is_some_and(|mode| js::truthy(mode) && mode != "none") {
        out["request"] = request;
    }
    put(&mut out, "docs", markdown(root.get("docs")));
    out["bundled"] = false.into();
    let own = extensions(config);
    out["extensions"] = if own == json!({}) { own } else { json!({"bruno": own}) };
    document(&out)
}

/// Files, the proxy and the certificates of a collection.
fn connection(config: &Value) -> Value {
    let mut out = json!({});
    let mut protobuf = json!({});
    let path = |v: &Value| {
        let mut row = json!({});
        put(&mut row, "path", v.get("path").cloned());
        row
    };
    let files = rows(at(config, "protobuf.protoFiles"), |file| {
        let mut row = json!({"type": "file"});
        put(&mut row, "path", file.get("path").cloned());
        row
    });
    put(&mut protobuf, "protoFiles", files);
    put(
        &mut protobuf,
        "importPaths",
        rows(at(config, "protobuf.importPaths"), |from| {
            let mut row = path(from);
            if from.get("enabled") == Some(&Value::Bool(false)) {
                row["disabled"] = true.into();
            }
            row
        }),
    );
    if protobuf != json!({}) {
        out["protobuf"] = protobuf;
    }

    let is_collection = |v: &&Value| v.is_object() || v.is_array();
    let proxy = config
        .get("proxy")
        .filter(|p| p.get("inherit").is_some() && p.get("config").as_ref().is_some_and(is_collection));
    if let Some(proxy) = proxy {
        let get = |path: &str, fallback: &str| either(at(proxy, &format!("config.{path}")), fallback.into());
        let on = |path: &str| at(proxy, path) == Some(&Value::Bool(true));
        let mut part = json!({
            "inherit": proxy["inherit"],
            "config": {
                "protocol": get("protocol", "http"),
                "hostname": get("hostname", ""),
                "port": get("port", ""),
                "auth": {"username": get("auth.username", ""), "password": get("auth.password", "")},
                "bypassProxy": get("bypassProxy", ""),
            },
        });
        if on("disabled") {
            part["disabled"] = true.into();
        }
        if on("config.auth.disabled") {
            part["config"]["auth"]["disabled"] = true.into();
        }
        out["proxy"] = part;
    }

    if has_rows(config, "clientCertificates.certs") {
        let certs = list(config, "clientCertificates.certs").filter_map(|cert| {
            let (kind, files): (_, &[_]) = match js::get_str(cert, "type") {
                Some("cert") => {
                    ("pem", &[("certFilePath", "certificateFilePath"), ("keyFilePath", "privateKeyFilePath")])
                }
                Some("pfx") => ("pkcs12", &[("pfxFilePath", "pkcs12FilePath")]),
                _ => return None,
            };
            let mut row = json!({});
            put(&mut row, "domain", cert.get("domain").cloned());
            row["type"] = kind.into();
            files.iter().for_each(|(from, to)| put(&mut row, to, cert.get(from).cloned()));
            put(&mut row, "passphrase", cert.get("passphrase").filter(|p| js::truthy(p)).cloned());
            if cert.get("disabled") == Some(&Value::Bool(true)) {
                row["disabled"] = true.into();
            }
            Some(row)
        });
        out["clientCertificates"] = certs.collect();
    }
    out
}

/// What only Bruno knows about a collection.
fn extensions(config: &Value) -> Value {
    let mut out = json!({});
    put(&mut out, "ignore", config.get("ignore").filter(|_| has_rows(config, "ignore")).cloned());
    let preset = |name: &str| at(config, &format!("presets.{name}")).filter(|v| js::truthy(v)).cloned();
    let mut request = json!({});
    put(&mut request, "type", preset("requestType"));
    put(&mut request, "url", preset("requestUrl"));
    let mut presets = json!({});
    if request != json!({}) {
        presets["request"] = request;
    }
    put(&mut presets, "defaultEnvironment", preset("defaultEnvironment"));
    if presets != json!({}) {
        out["presets"] = presets;
    }
    let mut scripts = json!({});
    if has_rows(config, "scripts.additionalContextRoots") {
        scripts["additionalContextRoots"] = config["scripts"]["additionalContextRoots"].clone();
    }
    if let Some(flow @ ("sandwich" | "sequential")) = js::get_str(config, "scripts.flow") {
        scripts["flow"] = flow.into();
    }
    if scripts != json!({}) {
        out["scripts"] = scripts;
    }
    let entries = open_api_entries(config.get("openapi"));
    if !entries.is_empty() {
        out["openapi"] = entries.into();
    }
    out
}

pub fn write_environment(env: &Value) -> String {
    let get = |k: &str| env.get(k).filter(|v| js::truthy(v));
    let mut out = json!({"name": env["name"]});
    put(&mut out, "extends", get("extends").and_then(bruno_lang::environment_extends));
    put(&mut out, "color", get("color").cloned());
    let row = |v: &Value| {
        let name = text(v.get("name"), "");
        let mut row = if v.get("secret") == Some(&Value::Bool(true)) {
            let mut row = json!({"secret": true, "name": name});
            put(&mut row, "type", data_type(v).cloned());
            row
        } else {
            json!({"name": name, "value": typed(v)})
        };
        if v.get("enabled") == Some(&Value::Bool(false)) {
            row["disabled"] = true.into();
        }
        put(&mut row, "description", filled(v.get("description")));
        row
    };
    put(&mut out, "variables", rows(env.get("variables"), row));
    if let Some(secrets) = get("externalSecrets") {
        let variables: Vec<Map<String, Value>> =
            list(secrets, "variables").filter_map(Value::as_object).cloned().collect();
        out["externalSecrets"] = json!({"type": secrets["type"], "variables": variables});
    }
    yaml::document(&out)
}
