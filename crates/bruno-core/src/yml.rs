//! Reads OpenCollection (`.yml`) files into the same shape as `.bru` files, and writes them.

mod write;

use bruno_lang::js;
use serde_json::{json, Map, Value};

use crate::filestore::normalize_tags;
use crate::mock::nanoid;
use crate::regex;
use crate::yaml::parse;

pub use write::{write_collection, write_environment, write_folder, write_item};

type Read<T = Value> = Result<T, String>;

/// The original prints every failure before it deals with it.
fn told<T>(what: &str, result: Read<T>) -> Read<T> {
    result.inspect_err(|e| {
        let kind = match e.as_str() {
            e if e.starts_with("Cannot ") || e.ends_with(" is not a function") => "TypeError",
            e if e.starts_with("Unresolved alias ") || e.starts_with("Excessive alias ") => "ReferenceError",
            e if regex!(r" at line [0-9]+, column [0-9]+(?::\n|$)").is_match(e) => "YAMLParseError",
            _ => "Error",
        };
        eprintln!("Error parsing {what}: {kind}: {e}");
    })
}

fn uid() -> Value {
    nanoid(21).into()
}

/// The text of a value, or `fallback` for null and missing ones.
fn text(v: Option<&Value>, fallback: &str) -> Value {
    match v {
        None | Some(Value::Null) => fallback.into(),
        Some(v) => js::to_string(v).into(),
    }
}

/// `v || fallback`.
fn either(v: Option<&Value>, fallback: Value) -> Value {
    v.filter(|v| js::truthy(v)).cloned().unwrap_or(fallback)
}

fn at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    js::get(v, path)
}

fn list<'a>(v: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> {
    js::get(v, path).and_then(Value::as_array).into_iter().flatten()
}

fn enabled(v: &Value) -> bool {
    v.get("disabled") != Some(&Value::Bool(true))
}

/// `v.name`, which fails for null.
fn field<'a>(v: &'a Value, name: &str) -> Read<Option<&'a Value>> {
    if v.is_null() {
        Err(format!("Cannot read properties of null (reading '{name}')"))
    } else {
        Ok(v.get(name))
    }
}

/// `name in v`, which fails for everything but maps and lists.
fn has(v: &Value, name: &str) -> Read<bool> {
    match v {
        Value::Object(o) => Ok(o.contains_key(name)),
        Value::Array(_) => Ok(false),
        v => Err(format!("Cannot use 'in' operator to search for '{name}' in {}", js::to_string(v))),
    }
}

/// Converts the rows of a list. A text has a length too, but not the method `call` of a list.
fn each(rows: Option<&Value>, call: &str, row: impl FnMut(&Value) -> Read) -> Read {
    match rows {
        Some(Value::Array(rows)) => rows.iter().map(row).collect(),
        Some(Value::String(s)) if !s.is_empty() => Err(format!("{call} is not a function")),
        _ => Ok(json!([])),
    }
}

/// Descriptions are plain text or `{content}`.
fn describe(from: &Value, to: &mut Value) {
    if let Some(d) = from.get("description").filter(|d| js::truthy(d)) {
        to["description"] = if d.is_string() { d.clone() } else { either(d.get("content"), "".into()) };
    }
}

/// Leaves blank descriptions out. `call` is what fails when `content` is not a text, named as in the
/// original's bundle; with `?.` it is made for every value but null.
fn describe_unless_blank(from: &Value, to: &mut Value, call: &str) -> Read<()> {
    let Some(d) = from.get("description").filter(|d| js::truthy(d)) else { return Ok(()) };
    match if d.is_string() { Some(d) } else { d.get("content") } {
        Some(Value::String(s)) if js::trim(s).is_empty() => {}
        Some(Value::String(s)) => to["description"] = s.clone().into(),
        Some(v) if !v.is_null() && (js::truthy(v) || call.contains("?.")) => {
            return Err(format!("{call} is not a function"))
        }
        _ => {}
    }
    Ok(())
}

fn typed_value(value: Option<&Value>, into: &mut Value) {
    if let Some((kind, data)) = value.and_then(|v| Some((v.get("type")?, v.get("data")?))) {
        let kind = kind.as_str().filter(|k| matches!(*k, "number" | "boolean" | "object"));
        into["value"] = bruno_lang::parse_value_by_data_type(text(Some(data), ""), Some(kind.unwrap_or("string")));
        if let Some(k) = kind {
            into["dataType"] = k.into();
        }
    } else {
        into["value"] = text(value, "");
    }
}

fn variables(rows: Option<&Value>) -> Read {
    each(rows, "e.forEach", |v| {
        let mut out = json!({"uid": uid(), "name": text(field(v, "name")?, ""), "value": "", "enabled": enabled(v), "local": false});
        typed_value(v.get("value"), &mut out);
        describe(v, &mut out);
        Ok(out)
    })
}

/// `set-variable` actions of the after-response phase are post-response variables.
fn response_variables(rows: Option<&Value>) -> Read {
    let mut all = each(rows, "e.forEach", |a| {
        field(a, "type")?;
        if js::get_str(a, "type") != Some("set-variable") || js::get_str(a, "phase") != Some("after-response") {
            return Ok(Value::Null);
        }
        let mut out = json!({
            "uid": uid(),
            "name": text(at(a, "variable.name"), ""),
            "value": text(at(a, "selector.expression"), ""),
            "enabled": enabled(a),
            "local": false,
        });
        describe(a, &mut out);
        Ok(out)
    })?;
    if let Some(all) = all.as_array_mut() {
        all.retain(|v| !v.is_null());
    }
    Ok(all)
}

fn headers(rows: Option<&Value>) -> Read {
    each(rows, "e.map", |h| {
        let (name, value) = (text(field(h, "name")?, ""), text(h.get("value"), ""));
        has(h, "disabled")?;
        let mut out = json!({"uid": uid(), "name": name, "value": value, "enabled": enabled(h)});
        describe(h, &mut out);
        Ok(out)
    })
}

/// The headers of a gRPC request.
fn metadata(rows: Option<&Value>) -> Read {
    each(rows, "e.map", |m| {
        let mut out = json!({"uid": uid(), "name": text(field(m, "name")?, ""), "value": text(m.get("value"), ""), "enabled": enabled(m)});
        describe_unless_blank(m, &mut out, "r.trim")?;
        Ok(out)
    })
}

fn params(rows: Option<&Value>) -> Read {
    each(rows, "e.map", |p| {
        let mut out = json!({"uid": uid(), "name": text(field(p, "name")?, ""), "value": text(p.get("value"), "")});
        if let Some(kind) = p.get("type") {
            out["type"] = kind.clone();
        }
        out["enabled"] = enabled(p).into();
        describe_unless_blank(p, &mut out, "e.description.content?.trim")?;
        Ok(out)
    })
}

fn assertions(rows: Option<&Value>) -> Read {
    each(rows, "e.map", |a| {
        let operator = field(a, "operator")?;
        let value = match a.get("value").filter(|v| !v.is_null()) {
            Some(v) => format!("{} {}", operator.map_or("undefined".into(), js::to_string), js::to_string(v)).into(),
            None => text(operator, ""),
        };
        let mut out =
            json!({"uid": uid(), "name": text(a.get("expression"), ""), "value": value, "enabled": enabled(a)});
        describe_unless_blank(a, &mut out, "e.description.content?.trim")?;
        Ok(out)
    })
}

/// Copies scripts into `request.script` and `request.tests`.
fn scripts(v: &Value, path: &str, request: &mut Value) -> Read<()> {
    for s in list(v, path) {
        let Some(code) = field(s, "code")?.filter(|c| js::truthy(c)) else { continue };
        let key = match js::get_str(s, "type") {
            Some("before-request") => "req",
            Some("after-response") => "res",
            Some("grpc:before-call-start") => "beforeCallStart",
            Some("grpc:before-message-send") => "beforeMessageSend",
            Some("grpc:after-message-receive") => "afterMessageReceive",
            Some("grpc:after-call-end") => "afterCallEnd",
            Some("tests") => {
                request["tests"] = code.clone();
                continue;
            }
            _ => continue,
        };
        if request["script"].get(key).is_some() {
            request["script"][key] = code.clone();
        }
    }
    Ok(())
}

fn body(v: Option<&Value>) -> Read {
    let mut out = json!({
        "mode": "none", "json": null, "text": null, "xml": null, "sparql": null,
        "formUrlEncoded": [], "multipartForm": [], "graphql": null, "file": [],
    });
    let Some(v) = v.filter(|v| js::truthy(v)) else { return Ok(out) };
    let rows = |row: fn(&Value) -> Read| match v.get("data").filter(|d| !d.is_null()) {
        Some(d) if !d.is_array() => Err("e.data?.map is not a function".into()),
        rows => each(rows, "", row),
    };
    let mode = match js::get_str(v, "type") {
        Some(raw @ ("json" | "text" | "xml" | "sparql")) => {
            out[raw] = either(v.get("data"), "".into());
            raw
        }
        Some("form-urlencoded") => {
            out["formUrlEncoded"] = rows(|e| {
                let mut row = json!({"uid": uid(), "name": text(field(e, "name")?, ""), "value": text(e.get("value"), ""), "enabled": enabled(e)});
                describe_unless_blank(e, &mut row, "e.description.content?.trim")?;
                Ok(row)
            })?;
            "formUrlEncoded"
        }
        Some("multipart-form") => {
            out["multipartForm"] = rows(|e| {
                let mut row = json!({"uid": uid()});
                if let Some(kind) = field(e, "type")? {
                    row["type"] = kind.clone();
                }
                row["name"] = text(e.get("name"), "");
                row["value"] = match js::get_str(e, "type") {
                    Some("file") => either(e.get("value"), json!([])),
                    _ => text(e.get("value"), ""),
                };
                row["contentType"] = either(e.get("contentType"), Value::Null);
                row["enabled"] = enabled(e).into();
                describe_unless_blank(e, &mut row, "e.description.content?.trim")?;
                Ok(row)
            })?;
            "multipartForm"
        }
        Some("file") => {
            out["file"] = rows(|f| {
                let mut row = json!({
                    "uid": uid(),
                    "filePath": either(field(f, "filePath")?, "".into()),
                    "contentType": either(f.get("contentType"), "".into()),
                    "selected": f.get("selected").filter(|s| !s.is_null()).cloned().unwrap_or(false.into()),
                });
                describe_unless_blank(f, &mut row, "r.trim")?;
                Ok(row)
            })?;
            "file"
        }
        _ => "none",
    };
    out["mode"] = mode.into();
    Ok(out)
}

fn auth(v: Option<&Value>) -> Read {
    let mut out = json!({
        "mode": "none", "awsv4": null, "basic": null, "bearer": null, "digest": null, "ntlm": null,
        "oauth2": null, "wsse": null, "apikey": null, "akamaiEdgegrid": null,
    });
    let Some(v) = v.filter(|v| js::truthy(v)) else { return Ok(out) };
    if v == "inherit" {
        out["mode"] = "inherit".into();
        return Ok(out);
    }
    let pick = |fields: &[&str], empty: Value| -> Value {
        Value::Object(fields.iter().map(|f| (f.to_string(), either(v.get(f), empty.clone()))).collect())
    };
    let kind = js::get_str(v, "type").unwrap_or_default();
    let (key, value) = match kind {
        "akamai-edgegrid" => {
            let mut a = pick(
                &["accessToken", "clientToken", "clientSecret", "nonce", "timestamp", "baseURL", "headersToSign"],
                "".into(),
            );
            a["maxBodySize"] = v.get("maxBodySize").filter(|m| m.is_number()).cloned().unwrap_or(Value::Null);
            ("akamaiEdgegrid", a)
        }
        "awsv4" => (
            kind,
            pick(&["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"], Value::Null),
        ),
        "basic" | "digest" | "wsse" => (kind, pick(&["username", "password"], Value::Null)),
        "bearer" => (kind, pick(&["token"], "".into())),
        "ntlm" => (kind, pick(&["username", "password", "domain"], Value::Null)),
        "apikey" => {
            let mut a = pick(&["key", "value"], Value::Null);
            a["placement"] = match js::get_str(v, "placement") {
                Some("query") => "queryparams".into(),
                Some("header") => "header".into(),
                _ => Value::Null,
            };
            (kind, a)
        }
        "oauth1" => {
            let mut a = pick(
                &[
                    "consumerKey",
                    "consumerSecret",
                    "accessToken",
                    "accessTokenSecret",
                    "callbackUrl",
                    "verifier",
                    "signatureMethod",
                    "privateKey",
                    "privateKeyType",
                    "timestamp",
                    "nonce",
                    "version",
                    "realm",
                    "placement",
                    "includeBodyHash",
                ],
                Value::Null,
            );
            for (f, d) in [
                ("signatureMethod", json!("HMAC-SHA1")),
                ("version", json!("1.0")),
                ("placement", json!("header")),
                ("includeBodyHash", json!(false)),
            ] {
                a[f] = either(v.get(f), d);
            }
            let key = v.get("privateKey").filter(|k| js::truthy(k));
            let file = key.filter(|k| k.is_object() || k.is_array());
            a["privateKey"] = either(file.map_or(key, |f| f.get("value")), Value::Null);
            a["privateKeyType"] = file.map_or(json!("text"), |f| f.get("type").cloned().unwrap_or_default());
            (kind, a)
        }
        "oauth2" => (kind, oauth2(v)?),
        _ => {
            eprintln!("toBrunoAuth failed: Unsupported auth type");
            return Ok(out);
        }
    };
    out["mode"] = kind.into();
    out[key] = value;
    Ok(out)
}

fn oauth2(v: &Value) -> Read {
    let grant = match js::get_str(v, "flow") {
        Some("client_credentials") => "client_credentials",
        Some("resource_owner_password_credentials") => "password",
        Some("authorization_code") => "authorization_code",
        Some("implicit") => "implicit",
        _ => return Ok(Value::Null),
    };
    let (code, implicit) = (grant == "authorization_code", grant == "implicit");
    let get = |allowed: bool, path: &str| either(at(v, path).filter(|_| allowed), Value::Null);
    let mut out = json!({
        "grantType": grant,
        "username": get(grant == "password", "resourceOwner.username"),
        "password": get(grant == "password", "resourceOwner.password"),
        "callbackUrl": get(code || implicit, "callbackUrl"),
        "authorizationUrl": get(code || implicit, "authorizationUrl"),
        "accessTokenUrl": get(!implicit, "accessTokenUrl"),
        "clientId": get(true, "credentials.clientId"),
        "clientSecret": get(!implicit, "credentials.clientSecret"),
        "scope": get(true, "scope"),
        "state": get(code || implicit, "state"),
        "pkce": false,
        "credentialsPlacement": get(!implicit, "credentials.placement"),
        "credentialsId": get(true, "tokenConfig.id"),
        "tokenPlacement": null,
        "tokenHeaderPrefix": null,
        "tokenQueryKey": null,
        "tokenSource": either(at(v, "tokenConfig.source"), "access_token".into()),
        "refreshTokenUrl": get(!implicit, "refreshTokenUrl"),
        "autoRefreshToken": at(v, "settings.autoRefreshToken").cloned().unwrap_or(false.into()),
        "autoFetchToken": at(v, "settings.autoFetchToken").cloned().unwrap_or(true.into()),
    });
    if let Some(placement) = at(v, "tokenConfig.placement").filter(|p| js::truthy(p)) {
        if has(placement, "header")? {
            out["tokenPlacement"] = "header".into();
            out["tokenHeaderPrefix"] = either(placement.get("header"), "".into());
        } else if has(placement, "query")? {
            out["tokenPlacement"] = "url".into();
            out["tokenQueryKey"] = either(placement.get("query"), "".into());
        }
    }
    let mut extra = Map::new();
    for (from, to, allowed) in [
        ("authorizationRequest", "authorization", code || implicit),
        ("accessTokenRequest", "token", !implicit),
        ("refreshTokenRequest", "refresh", !implicit),
    ] {
        let rows = at(v, &format!("additionalParameters.{from}")).filter(|rows| allowed && rows.is_array());
        let rows = each(rows, "", |p| {
            field(p, "placement")?;
            let send_in = match js::get_str(p, "placement") {
                Some("query") => "queryparams",
                Some("body") => "body",
                _ => "headers",
            };
            Ok(
                json!({"name": text(p.get("name"), ""), "value": text(p.get("value"), ""), "sendIn": send_in, "enabled": true}),
            )
        })?;
        if rows != json!([]) {
            extra.insert(to.into(), rows);
        }
    }
    if let Some(pkce) = v.get("pkce").filter(|_| code) {
        out["pkce"] = (!field(pkce, "disabled")?.is_some_and(js::truthy)).into();
    }
    if !extra.is_empty() {
        out["additionalParameters"] = extra.into();
    }
    Ok(out)
}

fn to_bool(v: Option<&Value>) -> bool {
    !matches!(v, Some(Value::Bool(false))) && v.and_then(Value::as_str) != Some("false")
}

fn settings(v: &Value, omit: bool) -> Value {
    let Some(s) = v.get("settings").filter(|s| js::truthy(s)) else { return Value::Null };
    let timeout = match s.get("timeout") {
        Some(t) if t.is_number() || t == "inherit" => t.clone(),
        _ => 0.into(),
    };
    let redirects = s.get("maxRedirects").and_then(Value::as_f64).filter(|n| *n >= 0.0);
    let mut out = json!({
        "encodeUrl": to_bool(s.get("encodeUrl")),
        "timeout": timeout,
        "followRedirects": to_bool(s.get("followRedirects")),
        "maxRedirects": js::num(redirects.unwrap_or(5.0).trunc()),
        "forwardAuthorizationHeader": to_bool(s.get("forwardAuthorizationHeader")),
    });
    let names: Vec<_> =
        list(s, "omitHeaders").filter_map(Value::as_str).map(js::trim).filter(|n| !n.is_empty()).collect();
    if omit && !names.is_empty() {
        out["omitHeaders"] = names.into();
    }
    out
}

pub fn parse_item(source: &str) -> Read {
    told("item", read_item(source))
}

/// Early previews kept the authentication under `runtime`.
fn move_auth(v: &mut Value) -> Read<()> {
    let kind = at(v, "info.type").and_then(Value::as_str).unwrap_or_default().to_string();
    let old = at(v, "runtime.auth").filter(|a| js::truthy(a)).cloned();
    let (Some(old), "http" | "graphql" | "grpc" | "websocket") = (old, kind.as_str()) else { return Ok(()) };
    match v.get_mut(&kind) {
        Some(Value::Object(part)) => {
            if !part.get("auth").is_some_and(js::truthy) {
                part.insert("auth".into(), old);
            }
            Ok(())
        }
        // A list takes the field too, and has none of the others.
        Some(rows @ Value::Array(_)) => {
            *rows = json!({"auth": old});
            Ok(())
        }
        None => Err("Cannot set properties of undefined (setting 'auth')".into()),
        Some(Value::Null) => Err("Cannot set properties of null (setting 'auth')".into()),
        Some(v) => {
            let kind = if v.is_string() {
                "string"
            } else if v.is_number() {
                "number"
            } else {
                "boolean"
            };
            Err(format!("Cannot create property 'auth' on {kind} '{}'", js::to_string(v)))
        }
    }
}

fn item_type(v: &Value) -> Read<Option<&Value>> {
    if has(v, "info")? {
        if let Some(info) = v.get("info").filter(|i| js::truthy(i)) {
            if has(info, "type")? {
                return Ok(info.get("type"));
            }
        }
    }
    Ok(v.get("type"))
}

fn numbered(title: Option<&Value>, i: usize) -> Value {
    either(title, format!("message {}", i + 1).into())
}

fn grpc_messages(messages: Option<&Value>) -> Read {
    let named = |(i, v): (usize, &Value)| match v {
        Value::Null => Err("Cannot destructure property 'title' of 'object null' as it is null.".into()),
        v => Ok(json!({"name": numbered(v.get("title"), i), "content": text(v.get("message"), "")})),
    };
    match messages {
        Some(Value::Array(all)) => all.iter().enumerate().map(named).collect(),
        Some(Value::String(one)) if !js::trim(one).is_empty() => Ok(json!([{"name": "", "content": one}])),
        _ => Ok(json!([])),
    }
}

fn socket_messages(messages: Option<&Value>) -> Read {
    let kind = |v: &Value| either(v.get("type"), "text".into());
    let named = |(i, v): (usize, &Value)| {
        let message = |name: &str| v.get("message").and_then(|m| m.get(name));
        Ok(json!({
            "name": numbered(field(v, "title")?, i),
            "type": either(message("type"), "text".into()),
            "content": text(message("data"), ""),
            "selected": either(v.get("selected"), false.into()),
        }))
    };
    match messages {
        Some(Value::Array(all)) => all.iter().enumerate().map(named).collect(),
        Some(one) => {
            let content = text(one.get("data"), "");
            let is_blank = js::trim(content.as_str().unwrap_or_default()).is_empty();
            Ok(if is_blank { json!([]) } else { json!([{"name": "", "type": kind(one), "content": content}]) })
        }
        None => Ok(json!([])),
    }
}

fn read_item(source: &str) -> Read {
    let mut v = parse(source)?;
    move_auth(&mut v)?;
    let kind = item_type(&v)?.filter(|k| js::truthy(k)).ok_or("Invalid item: missing type")?;
    let section = match kind.as_str() {
        Some("http") => "http",
        Some("graphql") => "graphql",
        Some("grpc") => "grpc",
        Some("websocket") => "websocket",
        Some("script") => {
            return Ok(item(
                "js",
                json!({"name": "Script", "seq": 1}),
                Value::Null,
                Value::Null,
                json!({"fileContent": either(v.get("script"), "".into())}),
            ));
        }
        Some("app") => {
            let info = json!({
                "name": either(at(&v, "info.name"), "App".into()),
                "seq": at(&v, "info.seq").filter(|s| s.is_number()).cloned().unwrap_or(1.into()),
                "tags": at(&v, "info.tags").filter(|t| t.is_array()).cloned().unwrap_or(json!([])),
            });
            return Ok(item(
                "app",
                info,
                Value::Null,
                Value::Null,
                json!({"app": {"code": either(v.get("code"), "".into())}}),
            ));
        }
        Some("folder") => return Err("Folder items should be handled separately using parseFolder".into()),
        _ => return Err(format!("Unsupported item type: {}", js::to_string(kind))),
    };
    let part = v.get(section).cloned().unwrap_or(Value::Null);
    let mut request = json!({"url": text(part.get("url"), "")});
    match section {
        "http" => request["method"] = text(part.get("method"), "GET"),
        "graphql" => request["method"] = text(part.get("method"), "POST"),
        "grpc" => {
            request["method"] = text(part.get("method"), "");
            request["methodType"] = either(part.get("methodType"), "".into());
            request["protoPath"] = either(part.get("protoFilePath"), Value::Null);
        }
        _ => {}
    }
    let web = matches!(section, "http" | "graphql");
    request["headers"] =
        if section == "grpc" { metadata(part.get("metadata"))? } else { headers(part.get("headers"))? };
    if web {
        request["params"] = params(part.get("params"))?;
    }
    request["auth"] = auth(part.get("auth"))?;
    request["body"] = match section {
        "http" => body(part.get("body"))?,
        "graphql" => {
            let mut b = body(None)?;
            b["mode"] = "graphql".into();
            b["graphql"] = json!({
                "query": either(at(&part, "body.query"), "".into()),
                "variables": either(at(&part, "body.variables"), "".into()),
            });
            b
        }
        "grpc" => json!({"mode": "grpc", "grpc": grpc_messages(part.get("message"))?}),
        _ => json!({"mode": "ws", "ws": socket_messages(part.get("message"))?}),
    };
    request["script"] = if section == "grpc" {
        json!({"beforeCallStart": null, "beforeMessageSend": null, "afterMessageReceive": null, "afterCallEnd": null})
    } else {
        json!({"req": null, "res": null})
    };
    request["tests"] = Value::Null;
    scripts(&v, "runtime.scripts", &mut request)?;
    request["vars"] = json!({"req": variables(at(&v, "runtime.variables"))?, "res": []});
    if web {
        request["vars"]["res"] = response_variables(at(&v, "runtime.actions"))?;
    }
    request["assertions"] = if section == "websocket" { json!([]) } else { assertions(at(&v, "runtime.assertions"))? };
    request["docs"] = either(v.get("docs"), Value::Null);

    let info = json!({
        "name": text(at(&v, "info.name"), "Untitled Request"),
        "seq": either(at(&v, "info.seq"), 1.into()),
        "tags": either(at(&v, "info.tags"), json!([])),
    });
    let number = |path: &str| at(&v, path).filter(|n| n.is_number()).cloned().unwrap_or(0.into());
    let (kind, item_settings) = match section {
        "http" => ("http-request", settings(&v, true)),
        "graphql" => ("graphql-request", settings(&v, false)),
        "grpc" => ("grpc-request", json!({})),
        _ => (
            "ws-request",
            json!({"timeout": number("settings.timeout"), "keepAliveInterval": number("settings.keepAliveInterval")}),
        ),
    };
    let mut out = item(kind, info, request, item_settings, json!({}));
    if let Some(info) = v.get("info") {
        describe_unless_blank(info, &mut out, "e.trim")?;
    }
    if section == "http" {
        out["app"] = v.get("app").filter(|a| js::truthy(a)).map_or(Value::Null, |a| {
            json!({"enabled": a.get("enabled") == Some(&Value::Bool(true)), "code": either(a.get("code"), Value::Null)})
        });
        out["examples"] = each(v.get("examples"), "e.examples.map", example)?;
    }
    Ok(out)
}

/// A request that was saved together with its response.
fn example(e: &Value) -> Read {
    let mut out = json!({
        "uid": uid(), "itemUid": uid(), "name": text(field(e, "name")?, "Untitled Example"),
        "type": "http-request", "request": null, "response": null,
    });
    describe_unless_blank(e, &mut out, "e.description.content?.trim")?;
    if let Some(request) = e.get("request").filter(|r| js::truthy(r)) {
        out["request"] = json!({
            "url": text(request.get("url"), ""),
            "method": text(request.get("method"), "GET"),
            "headers": headers(request.get("headers"))?,
            "params": params(request.get("params"))?,
            "body": body(request.get("body"))?,
        });
    }
    if let Some(response) = e.get("response").filter(|r| js::truthy(r)) {
        let status = match response.get("status") {
            Some(n) if n.is_number() => n.clone(),
            Some(status) => js::num(js::to_number(&js::to_string(status))),
            None => Value::Null,
        };
        let body = response.get("body").filter(|b| js::truthy(b)).map(
            |b| json!({"type": either(b.get("type"), "text".into()), "content": either(b.get("data"), "".into())}),
        );
        out["response"] = json!({
            "status": status,
            "statusText": either(response.get("statusText"), Value::Null),
            "headers": headers(response.get("headers"))?,
            "body": body,
        });
    }
    Ok(out)
}

fn item(kind: &str, info: Value, request: Value, settings: Value, extra: Value) -> Value {
    let mut out = json!({
        "uid": uid(), "type": kind, "seq": info["seq"], "name": info["name"],
        "tags": info.get("tags").cloned().unwrap_or(json!([])),
        "request": request, "settings": settings,
    });
    for (k, v) in extra.as_object().into_iter().flatten() {
        out[k] = v.clone();
    }
    out
}

fn root_request(v: &Value, auth: Value) -> Read {
    let mut request = json!({
        "headers": headers(at(v, "request.headers"))?,
        "auth": auth,
        "script": {"req": null, "res": null},
        "vars": {"req": variables(at(v, "request.variables"))?, "res": response_variables(at(v, "request.actions"))?},
        "tests": null,
    });
    scripts(v, "request.scripts", &mut request)?;
    Ok(request)
}

pub fn parse_folder(source: &str) -> Read {
    told("folder", read_folder(source))
}

fn read_folder(source: &str) -> Read {
    let v = parse(source)?;
    let info = field(&v, "info")?.unwrap_or(&Value::Null);
    let mut meta = json!({"name": text(info.get("name"), "Untitled Folder")});
    if let Some(seq) = info.get("seq").filter(|s| s.is_number()) {
        meta["seq"] = seq.clone();
    }
    let tags = normalize_tags(info.get("tags"));
    if !tags.is_empty() {
        meta["tags"] = tags.into();
    }
    let request = root_request(&v, auth(at(&v, "request.auth"))?)?;
    let docs = match v.get("docs").map(|d| if d.is_string() { d } else { d.get("content").unwrap_or(&Value::Null) }) {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s)) => Some(s.as_str()).filter(|s| !js::trim(s).is_empty()).into(),
        Some(_) => return Err("t.docs.content?.trim is not a function".into()),
    };
    Ok(json!({"meta": meta, "request": request, "docs": docs}))
}

/// Returns the collection's configuration and its root.
pub fn parse_collection(source: &str) -> Read<(Value, Value)> {
    told("collection", read_collection(source))
}

fn read_collection(source: &str) -> Read<(Value, Value)> {
    let v = parse(source)?;
    let mut config = json!({
        "opencollection": either(field(&v, "opencollection")?, "1.0.0".into()),
        "name": text(at(&v, "info.name"), "Untitled Collection"),
        "type": "collection",
        "ignore": [],
    });
    if let Some(version) = at(&v, "info.version").filter(|x| !x.is_null() && *x != "") {
        config["version"] = js::to_string(version).into();
    }
    if let Some(ext) = at(&v, "extensions.bruno") {
        if let Some(ignore) = ext.get("ignore").filter(|i| i.is_array()) {
            config["ignore"] = ignore.clone();
        }
        let default = at(ext, "presets.defaultEnvironment").filter(|d| js::truthy(d));
        if default.is_some() || at(ext, "presets.request").is_some_and(js::truthy) {
            config["presets"] = json!({
                "requestType": either(at(ext, "presets.request.type"), "".into()),
                "requestUrl": either(at(ext, "presets.request.url"), "".into()),
            });
            if let Some(d) = default {
                config["presets"]["defaultEnvironment"] = d.clone();
            }
        }
        let roots: Vec<_> = list(ext, "scripts.additionalContextRoots").filter(|r| r.is_string()).cloned().collect();
        if !roots.is_empty() {
            config["scripts"]["additionalContextRoots"] = roots.into();
        }
        if let Some(flow @ ("sandwich" | "sequential")) = js::get_str(ext, "scripts.flow") {
            config["scripts"]["flow"] = flow.into();
        }
        let entries = open_api_entries(ext.get("openapi"));
        if !entries.is_empty() {
            config["openapi"] = entries.into();
        }
    }
    if let Some(protobuf) = at(&v, "config.protobuf").filter(|p| js::truthy(p)) {
        let files = |kind: &str| match protobuf.get(kind) {
            None | Some(Value::Null) => Ok(json!([])),
            Some(Value::Array(files)) => {
                let row = |file: &Value| -> Read {
                    let path = field(file, "path")?.cloned();
                    let mut row: Map<String, Value> = path.map(|path| ("path".to_string(), path)).into_iter().collect();
                    if kind == "importPaths" {
                        row.insert("enabled".into(), enabled(file).into());
                    }
                    Ok(Value::Object(row))
                };
                files.iter().map(row).collect()
            }
            Some(_) => Err(format!("t.config.protobuf.{kind}?.map is not a function")),
        };
        config["protobuf"] = json!({"protoFiles": files("protoFiles")?, "importPaths": files("importPaths")?});
    }
    let nested = |v: &Value| v.is_object() || v.is_array();
    let proxy = at(&v, "config.proxy")
        .filter(|p| p.get("inherit").is_some_and(Value::is_boolean) && p.get("config").is_some_and(nested));
    let field_or = |path: &str, fallback: &str| either(proxy.and_then(|p| at(p, path)), fallback.into());
    config["proxy"] = json!({
        "inherit": proxy.map_or(json!(true), |p| p["inherit"].clone()),
        "config": {
            "protocol": field_or("config.protocol", "http"),
            "hostname": field_or("config.hostname", ""),
            "port": field_or("config.port", ""),
            "auth": {"username": field_or("config.auth.username", ""), "password": field_or("config.auth.password", "")},
            "bypassProxy": field_or("config.bypassProxy", ""),
        },
    });
    let on = Some(&Value::Bool(true));
    if proxy.and_then(|p| p.get("disabled")) == on {
        config["proxy"]["disabled"] = true.into();
    }
    if proxy.and_then(|p| at(p, "config.auth.disabled")) == on {
        config["proxy"]["config"]["auth"]["disabled"] = true.into();
    }
    for kind in ["http", "graphql"] {
        let version = match at(&v, &format!("request.settings.{kind}.httpVersion")) {
            Some(Value::String(s)) if !s.is_empty() && s != "inherit" => s.clone(),
            Some(n @ Value::Number(_)) if matches!(js::to_string(n).as_str(), "1.1" | "2") => js::to_string(n),
            _ => continue,
        };
        config["requestSettings"][kind] = json!({"httpVersion": version});
    }
    let certs = at(&v, "config.clientCertificates");
    let mut certs = each(certs, "t.config.clientCertificates.map", |c| {
        field(c, "type")?;
        let get = |k: &str| c.get(k).cloned().unwrap_or(Value::Null);
        let mut out = match js::get_str(c, "type") {
            Some("pem") => {
                json!({"domain": get("domain"), "type": "cert", "certFilePath": get("certificateFilePath"), "keyFilePath": get("privateKeyFilePath")})
            }
            Some("pkcs12") => json!({"domain": get("domain"), "type": "pfx", "pfxFilePath": get("pkcs12FilePath")}),
            _ => return Ok(Value::Null),
        };
        out["passphrase"] = either(c.get("passphrase"), "".into());
        if c.get("disabled") == on {
            out["disabled"] = true.into();
        }
        Ok(out)
    })?;
    if let Some(certs) = certs.as_array_mut().filter(|c| !c.is_empty()) {
        certs.retain(|c| !c.is_null());
        config["clientCertificates"] = json!({"certs": certs});
    }
    let request = match v.get("request").filter(|r| js::truthy(r)) {
        Some(_) => {
            headers(at(&v, "request.headers"))?;
            root_request(&v, auth(at(&v, "request.auth"))?)?
        }
        None => Value::Null,
    };
    let docs = v.get("docs").map(|d| if d.is_string() { Some(d) } else { d.get("content") });
    Ok((config, json!({"meta": null, "request": request, "docs": either(docs.flatten(), Value::Null)})))
}

/// The usable entries of the collection's links to OpenAPI documents.
fn open_api_entries(v: Option<&Value>) -> Vec<Value> {
    let entry = |e: &Value| {
        let mut out = json!({"sourceUrl": js::get_str(e, "sourceUrl").filter(|url| !url.is_empty())?});
        for (name, known) in [
            ("groupBy", &["tags", "path"][..]),
            ("authPlacement", &["request", "collection"]),
            ("requestNameSource", &["summary", "operationId", "description", "path"]),
        ] {
            if let Some(value) = js::get_str(e, name).filter(|value| known.contains(value)) {
                out[name] = value.into();
            }
        }
        for name in ["lastSyncDate", "specHash", "autoCheck", "autoCheckInterval"] {
            let is_kept = |value: &&Value| match name {
                "autoCheck" => value.is_boolean(),
                "autoCheckInterval" => value.is_number(),
                _ => js::truthy(value),
            };
            if let Some(value) = e.get(name).filter(is_kept) {
                out[name] = value.clone();
            }
        }
        Some(out)
    };
    v.and_then(Value::as_array).into_iter().flatten().filter_map(entry).collect()
}

pub fn parse_environment(source: &str) -> Read {
    told("environment", read_environment(source))
}

fn read_environment(source: &str) -> Read {
    let v = parse(source)?;
    let name = text(field(&v, "name")?, "Untitled Environment");
    let variables = each(v.get("variables"), "t.map", |x| {
        let secret = has(x, "secret")? && x.get("secret") == Some(&Value::Bool(true));
        let mut out = json!({"uid": uid(), "name": text(x.get("name"), ""), "value": "", "type": "text", "enabled": enabled(x), "secret": secret});
        if !secret {
            typed_value(x.get("value"), &mut out);
        } else if let Some(kind) = x.get("type").filter(|k| js::truthy(k) && *k != "string" && *k != "null") {
            out["dataType"] = kind.clone();
        }
        describe(x, &mut out);
        Ok(out)
    })?;
    let mut out =
        json!({"uid": uid(), "name": name, "variables": variables, "color": either(v.get("color"), Value::Null)});
    if let Some(parent) = v.get("extends").and_then(bruno_lang::environment_extends) {
        out["extends"] = parent;
    }
    if let Some(secrets) = v.get("externalSecrets").filter(|s| s.is_object() || s.is_array()) {
        let variables = list(secrets, "variables").map(|x| {
            // Lists and texts have their positions as keys.
            let own: Vec<(String, Value)> = match x {
                Value::Object(o) => o.clone().into_iter().collect(),
                Value::Array(rows) => rows.iter().cloned().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
                Value::String(s) => s.chars().enumerate().map(|(i, c)| (i.to_string(), c.to_string().into())).collect(),
                _ => Vec::new(),
            };
            let rest = own.into_iter().filter(|(k, _)| k != "name").map(|(k, v)| (k, text(Some(&v), "")));
            js::order_keys(std::iter::once(("name".to_string(), text(x.get("name"), ""))).chain(rest).collect()).into()
        });
        out["externalSecrets"] =
            json!({"type": text(secrets.get("type"), ""), "variables": variables.collect::<Vec<Value>>()});
    }
    Ok(out)
}
