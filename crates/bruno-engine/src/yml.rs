//! Reads OpenCollection (`.yml`) files into the same shape as `.bru` files.

use bruno_lang::js;
use serde_json::{json, Map, Value};

use crate::filestore::normalize_tags;
use crate::interpolate::regex;
use crate::mock::nanoid;

fn parse(text: &str) -> Result<Value, String> {
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    Ok(js::normalize(convert(doc)))
}

fn convert(v: serde_yaml_ng::Value) -> Value {
    use serde_yaml_ng::Value as Y;
    match v {
        Y::Null => Value::Null,
        Y::Bool(b) => b.into(),
        Y::Number(n) => match n.as_i64() {
            Some(i) => i.into(),
            None => js::num(n.as_f64().unwrap_or(f64::NAN)),
        },
        Y::String(s) => s.into(),
        Y::Sequence(s) => s.into_iter().map(convert).collect(),
        Y::Mapping(m) => Value::Object(
            m.into_iter().map(|(k, v)| (js::to_string(&convert(k)), convert(v))).collect(),
        ),
        Y::Tagged(t) => convert(t.value),
    }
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

/// Descriptions are plain text or `{content}`. Blank ones are dropped unless `keep_blank`.
fn describe(from: &Value, to: &mut Value, keep_blank: bool) {
    let Some(d) = from.get("description").filter(|d| js::truthy(d)) else { return };
    let words = match d {
        Value::String(s) => s.as_str(),
        d => d.get("content").and_then(Value::as_str).unwrap_or_default(),
    };
    if keep_blank || !js::trim(words).is_empty() {
        to["description"] = words.into();
    }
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

fn variables(v: &Value, path: &str) -> Value {
    list(v, path)
        .map(|v| {
            let mut out = json!({"uid": uid(), "name": text(v.get("name"), ""), "value": "", "enabled": enabled(v), "local": false});
            typed_value(v.get("value"), &mut out);
            describe(v, &mut out, true);
            out
        })
        .collect()
}

/// `set-variable` actions of the after-response phase are post-response variables.
fn response_variables(v: &Value, path: &str) -> Value {
    list(v, path)
        .filter(|a| js::get_str(a, "type") == Some("set-variable") && js::get_str(a, "phase") == Some("after-response"))
        .map(|a| {
            let mut out = json!({
                "uid": uid(),
                "name": text(at(a, "variable.name"), ""),
                "value": text(at(a, "selector.expression"), ""),
                "enabled": enabled(a),
                "local": false,
            });
            describe(a, &mut out, true);
            out
        })
        .collect()
}

fn headers(v: &Value, path: &str) -> Value {
    list(v, path)
        .map(|h| {
            let mut out = json!({"uid": uid(), "name": text(h.get("name"), ""), "value": text(h.get("value"), ""), "enabled": enabled(h)});
            describe(h, &mut out, true);
            out
        })
        .collect()
}

fn params(v: &Value, path: &str) -> Value {
    list(v, path)
        .map(|p| {
            let mut out = json!({"uid": uid(), "name": text(p.get("name"), ""), "value": text(p.get("value"), "")});
            if let Some(kind) = p.get("type") {
                out["type"] = kind.clone();
            }
            out["enabled"] = enabled(p).into();
            describe(p, &mut out, false);
            out
        })
        .collect()
}

fn assertions(v: &Value, path: &str) -> Value {
    list(v, path)
        .map(|a| {
            let operator = a.get("operator");
            let value = match a.get("value").filter(|v| !v.is_null()) {
                Some(v) => format!("{} {}", operator.map_or("undefined".into(), js::to_string), js::to_string(v)).into(),
                None => text(operator, ""),
            };
            let mut out = json!({"uid": uid(), "name": text(a.get("expression"), ""), "value": value, "enabled": enabled(a)});
            describe(a, &mut out, false);
            out
        })
        .collect()
}

/// Copies scripts into `request.script` and `request.tests`.
fn scripts(v: &Value, path: &str, request: &mut Value) {
    for s in list(v, path) {
        let Some(code) = s.get("code").filter(|c| js::truthy(c)) else { continue };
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
}

fn body(v: Option<&Value>) -> Value {
    let mut out = json!({
        "mode": "none", "json": null, "text": null, "xml": null, "sparql": null,
        "formUrlEncoded": [], "multipartForm": [], "graphql": null, "file": [],
    });
    let Some(v) = v.filter(|v| js::truthy(v)) else { return out };
    let mode = match js::get_str(v, "type") {
        Some(raw @ ("json" | "text" | "xml" | "sparql")) => {
            out[raw] = either(v.get("data"), "".into());
            raw
        }
        Some("form-urlencoded") => {
            let rows = list(v, "data").map(|e| {
                let mut row = json!({"uid": uid(), "name": text(e.get("name"), ""), "value": text(e.get("value"), ""), "enabled": enabled(e)});
                describe(e, &mut row, false);
                row
            });
            out["formUrlEncoded"] = rows.collect();
            "formUrlEncoded"
        }
        Some("multipart-form") => {
            let rows = list(v, "data").map(|e| {
                let mut row = json!({"uid": uid()});
                if let Some(kind) = e.get("type") {
                    row["type"] = kind.clone();
                }
                row["name"] = text(e.get("name"), "");
                row["value"] = match js::get_str(e, "type") {
                    Some("file") => either(e.get("value"), json!([])),
                    _ => text(e.get("value"), ""),
                };
                row["contentType"] = either(e.get("contentType"), Value::Null);
                row["enabled"] = enabled(e).into();
                describe(e, &mut row, false);
                row
            });
            out["multipartForm"] = rows.collect();
            "multipartForm"
        }
        Some("file") => {
            let rows = list(v, "data").map(|f| {
                let mut row = json!({
                    "uid": uid(),
                    "filePath": either(f.get("filePath"), "".into()),
                    "contentType": either(f.get("contentType"), "".into()),
                    "selected": f.get("selected").filter(|s| !s.is_null()).cloned().unwrap_or(false.into()),
                });
                describe(f, &mut row, false);
                row
            });
            out["file"] = rows.collect();
            "file"
        }
        _ => "none",
    };
    out["mode"] = mode.into();
    out
}

fn auth(v: Option<&Value>) -> Value {
    let mut out = json!({
        "mode": "none", "awsv4": null, "basic": null, "bearer": null, "digest": null, "ntlm": null,
        "oauth2": null, "wsse": null, "apikey": null, "akamaiEdgegrid": null,
    });
    let Some(v) = v.filter(|v| js::truthy(v)) else { return out };
    if v == "inherit" {
        out["mode"] = "inherit".into();
        return out;
    }
    let pick = |fields: &[&str], empty: Value| -> Value {
        Value::Object(fields.iter().map(|f| (f.to_string(), either(v.get(f), empty.clone()))).collect())
    };
    let Some(kind) = js::get_str(v, "type") else {
        eprintln!("toBrunoAuth failed: Unsupported auth type");
        return out;
    };
    let (key, value) = match kind {
        "akamai-edgegrid" => {
            let mut a = pick(&["accessToken", "clientToken", "clientSecret", "nonce", "timestamp", "baseURL", "headersToSign"], "".into());
            a["maxBodySize"] = v.get("maxBodySize").filter(|m| m.is_number()).cloned().unwrap_or(Value::Null);
            ("akamaiEdgegrid", a)
        }
        "awsv4" => (kind, pick(&["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"], Value::Null)),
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
                &["consumerKey", "consumerSecret", "accessToken", "accessTokenSecret", "callbackUrl", "verifier", "signatureMethod",
                  "privateKey", "privateKeyType", "timestamp", "nonce", "version", "realm", "placement", "includeBodyHash"],
                Value::Null,
            );
            for (f, d) in [("signatureMethod", json!("HMAC-SHA1")), ("version", json!("1.0")), ("placement", json!("header")), ("includeBodyHash", json!(false))] {
                a[f] = either(v.get(f), d);
            }
            let key = v.get("privateKey").filter(|k| js::truthy(k));
            let file = key.filter(|k| k.is_object());
            a["privateKey"] = either(file.map_or(key, |f| f.get("value")), Value::Null);
            a["privateKeyType"] = file.map_or(json!("text"), |f| f.get("type").cloned().unwrap_or_default());
            (kind, a)
        }
        "oauth2" => (kind, oauth2(v)),
        _ => {
            eprintln!("toBrunoAuth failed: Unsupported auth type");
            return out;
        }
    };
    out["mode"] = kind.into();
    out[key] = value;
    out
}

fn oauth2(v: &Value) -> Value {
    let grant = match js::get_str(v, "flow") {
        Some("client_credentials") => "client_credentials",
        Some("resource_owner_password_credentials") => "password",
        Some("authorization_code") => "authorization_code",
        Some("implicit") => "implicit",
        _ => return Value::Null,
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
    if let Some(prefix) = at(v, "tokenConfig.placement.header") {
        out["tokenPlacement"] = "header".into();
        out["tokenHeaderPrefix"] = either(Some(prefix), "".into());
    } else if let Some(key) = at(v, "tokenConfig.placement.query") {
        out["tokenPlacement"] = "url".into();
        out["tokenQueryKey"] = either(Some(key), "".into());
    }
    if let Some(pkce) = v.get("pkce").filter(|_| code) {
        out["pkce"] = (!pkce.get("disabled").is_some_and(js::truthy)).into();
    }
    let mut extra = Map::new();
    for (from, to, allowed) in [
        ("authorizationRequest", "authorization", code || implicit),
        ("accessTokenRequest", "token", !implicit),
        ("refreshTokenRequest", "refresh", !implicit),
    ] {
        let rows: Vec<Value> = list(v, &format!("additionalParameters.{from}"))
            .map(|p| {
                let send_in = match js::get_str(p, "placement") {
                    Some("query") => "queryparams",
                    Some("body") => "body",
                    _ => "headers",
                };
                json!({"name": text(p.get("name"), ""), "value": text(p.get("value"), ""), "sendIn": send_in, "enabled": true})
            })
            .collect();
        if allowed && !rows.is_empty() {
            extra.insert(to.into(), rows.into());
        }
    }
    if !extra.is_empty() {
        out["additionalParameters"] = extra.into();
    }
    out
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
    let names: Vec<_> = list(s, "omitHeaders").filter_map(Value::as_str).map(js::trim).filter(|n| !n.is_empty()).collect();
    if omit && !names.is_empty() {
        out["omitHeaders"] = names.into();
    }
    out
}

pub fn parse_item(source: &str) -> Result<Value, String> {
    let mut v = parse(source)?;
    let kind = at(&v, "info.type").or_else(|| v.get("type")).and_then(Value::as_str).unwrap_or_default().to_string();
    let section = match kind.as_str() {
        "http" | "graphql" | "grpc" | "websocket" => kind.as_str(),
        "script" => {
            return Ok(item("js", json!({"name": "Script", "seq": 1}), Value::Null, Value::Null, json!({"fileContent": either(v.get("script"), "".into())})));
        }
        "app" => {
            let info = json!({
                "name": either(at(&v, "info.name"), "App".into()),
                "seq": at(&v, "info.seq").filter(|s| s.is_number()).cloned().unwrap_or(1.into()),
                "tags": at(&v, "info.tags").filter(|t| t.is_array()).cloned().unwrap_or(json!([])),
            });
            return Ok(item("app", info, Value::Null, Value::Null, json!({"app": {"code": either(v.get("code"), "".into())}})));
        }
        "" => return Err("Invalid item: missing type".into()),
        "folder" => return Err("Folder items should be handled separately using parseFolder".into()),
        other => return Err(format!("Unsupported item type: {other}")),
    };
    // Early previews kept auth under `runtime`.
    if let Some(old) = at(&v, "runtime.auth").filter(|a| js::truthy(a)).cloned() {
        if let Some(target) = v.get_mut(section).and_then(Value::as_object_mut) {
            if !target.get("auth").is_some_and(js::truthy) {
                target.insert("auth".into(), old);
            }
        }
    }
    let part = v.get(section).cloned().unwrap_or(Value::Null);
    let grpc = section == "grpc";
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
    request["headers"] = headers(&part, if grpc { "metadata" } else { "headers" });
    if matches!(section, "http" | "graphql") {
        request["params"] = params(&part, "params");
    }
    request["auth"] = auth(part.get("auth"));
    request["body"] = match section {
        "http" => body(part.get("body")),
        "graphql" => {
            let mut b = body(None);
            b["mode"] = "graphql".into();
            b["graphql"] = json!({
                "query": either(at(&part, "body.query"), "".into()),
                "variables": either(at(&part, "body.variables"), "".into()),
            });
            b
        }
        _ => json!({"mode": if grpc { "grpc" } else { "ws" }, "unsupported": true}),
    };
    request["script"] = if grpc {
        json!({"beforeCallStart": null, "beforeMessageSend": null, "afterMessageReceive": null, "afterCallEnd": null})
    } else {
        json!({"req": null, "res": null})
    };
    request["vars"] = json!({
        "req": variables(&v, "runtime.variables"),
        "res": if matches!(section, "http" | "graphql") { response_variables(&v, "runtime.actions") } else { json!([]) },
    });
    request["assertions"] = if section == "websocket" { json!([]) } else { assertions(&v, "runtime.assertions") };
    request["tests"] = Value::Null;
    request["docs"] = either(v.get("docs"), Value::Null);
    scripts(&v, "runtime.scripts", &mut request);

    let info = json!({
        "name": text(at(&v, "info.name"), "Untitled Request"),
        "seq": either(at(&v, "info.seq"), 1.into()),
        "tags": either(at(&v, "info.tags"), json!([])),
    });
    let (kind, item_settings) = match section {
        "http" => ("http-request", settings(&v, true)),
        "graphql" => ("graphql-request", settings(&v, false)),
        "grpc" => ("grpc-request", json!({})),
        _ => ("ws-request", json!({"timeout": 0, "keepAliveInterval": 0})),
    };
    let mut out = item(kind, info, request, item_settings, json!({}));
    if let Some(info) = v.get("info") {
        describe(info, &mut out, false);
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

fn root_request(v: &Value) -> Value {
    let mut request = json!({
        "headers": headers(v, "request.headers"),
        "auth": auth(at(v, "request.auth")),
        "script": {"req": null, "res": null},
        "vars": {"req": variables(v, "request.variables"), "res": response_variables(v, "request.actions")},
        "tests": null,
    });
    scripts(v, "request.scripts", &mut request);
    request
}

fn docs(v: &Value) -> Value {
    match v.get("docs") {
        Some(Value::String(s)) if !js::trim(s).is_empty() => s.clone().into(),
        Some(d) => either(d.get("content"), Value::Null),
        None => Value::Null,
    }
}

pub fn parse_folder(source: &str) -> Result<Value, String> {
    let v = parse(source)?;
    let mut meta = json!({"name": text(at(&v, "info.name"), "Untitled Folder")});
    if let Some(seq) = at(&v, "info.seq").filter(|s| s.is_number()) {
        meta["seq"] = seq.clone();
    }
    let tags = normalize_tags(at(&v, "info.tags"));
    if !tags.is_empty() {
        meta["tags"] = tags.into();
    }
    Ok(json!({"meta": meta, "request": root_request(&v), "docs": docs(&v)}))
}

/// Returns the collection's configuration and its root.
pub fn parse_collection(source: &str) -> Result<(Value, Value), String> {
    let v = parse(source)?;
    let mut config = json!({
        "opencollection": either(v.get("opencollection"), "1.0.0".into()),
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
    }
    let proxy = at(&v, "config.proxy").filter(|p| p.get("inherit").is_some_and(Value::is_boolean) && p.get("config").is_some_and(Value::is_object));
    let field = |path: &str, fallback: &str| either(proxy.and_then(|p| at(p, path)), fallback.into());
    config["proxy"] = json!({
        "inherit": proxy.map_or(json!(true), |p| p["inherit"].clone()),
        "config": {
            "protocol": field("config.protocol", "http"),
            "hostname": field("config.hostname", ""),
            "port": field("config.port", ""),
            "auth": {"username": field("config.auth.username", ""), "password": field("config.auth.password", "")},
            "bypassProxy": field("config.bypassProxy", ""),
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
        let version = at(&v, &format!("request.settings.{kind}.httpVersion")).map(js::to_string);
        if let Some(version) = version.filter(|x| !x.is_empty() && x != "inherit" && x != "null") {
            config["requestSettings"][kind] = json!({"httpVersion": version});
        }
    }
    let certs: Vec<Value> = list(&v, "config.clientCertificates")
        .filter_map(|c| {
            let get = |k: &str| c.get(k).cloned().unwrap_or(Value::Null);
            let mut out = match js::get_str(c, "type")? {
                "pem" => json!({"domain": get("domain"), "type": "cert", "certFilePath": get("certificateFilePath"), "keyFilePath": get("privateKeyFilePath")}),
                "pkcs12" => json!({"domain": get("domain"), "type": "pfx", "pfxFilePath": get("pkcs12FilePath")}),
                _ => return None,
            };
            out["passphrase"] = either(c.get("passphrase"), "".into());
            if c.get("disabled") == on {
                out["disabled"] = true.into();
            }
            Some(out)
        })
        .collect();
    if !certs.is_empty() {
        config["clientCertificates"] = json!({"certs": certs});
    }
    let request = v.get("request").filter(|r| js::truthy(r)).map_or(Value::Null, |_| root_request(&v));
    Ok((config, json!({"meta": null, "request": request, "docs": docs(&v)})))
}

pub fn parse_environment(source: &str) -> Result<Value, String> {
    let v = parse(source)?;
    let variables: Value = list(&v, "variables")
        .map(|x| {
            let secret = x.get("secret") == Some(&Value::Bool(true));
            let mut out = json!({"uid": uid(), "name": text(x.get("name"), ""), "value": "", "type": "text", "enabled": enabled(x), "secret": secret});
            if !secret {
                typed_value(x.get("value"), &mut out);
            } else if let Some(kind) = x.get("type").filter(|k| js::truthy(k) && *k != "string" && *k != "null") {
                out["dataType"] = kind.clone();
            }
            describe(x, &mut out, true);
            out
        })
        .collect();
    let mut out = json!({
        "uid": uid(),
        "name": text(v.get("name"), "Untitled Environment"),
        "variables": variables,
        "color": either(v.get("color"), Value::Null),
    });
    if let Some(parent) = v.get("extends").and_then(bruno_lang::environment_extends) {
        out["extends"] = parent;
    }
    Ok(out)
}

/// A string as a YAML value, quoted only where it has to be.
fn scalar(s: &str, indent: usize) -> String {
    if s.contains('\n') && !s.chars().any(|c| c.is_control() && c != '\n') && !s.trim_start_matches('\n').starts_with(' ') && !s.trim().is_empty() {
        let end = if !s.ends_with('\n') { "-" } else if s.ends_with("\n\n") { "+" } else { "" };
        let pad = " ".repeat(indent);
        let body = s.strip_suffix('\n').unwrap_or(s).split('\n');
        let body: Vec<_> = body.map(|l| if l.is_empty() { String::new() } else { format!("{pad}{l}") }).collect();
        return format!("|{end}\n{}", body.join("\n"));
    }
    let special = regex!(r"^(?i:~|null|true|false|[-+]?(?:0x[0-9a-f]+|0o[0-7]+|\d[\d_]*(?:\.\d*)?(?:e[-+]?\d+)?|\.\d+(?:e[-+]?\d+)?|\.inf)|\.nan)$");
    let unsafe_plain = s.is_empty()
        || s != s.trim()
        || special.is_match(s)
        || regex!(r"^[-?:](?:\s|$)|^[,\[\]{}#&*!|>'%@`\x22]|: |:$| #|^---|^\.\.\.|[\x00-\x1f\x7f]").is_match(s);
    if !unsafe_plain {
        s.into()
    } else if s.contains('"') && !s.contains(['\'', '\\']) && !s.chars().any(char::is_control) {
        format!("'{s}'")
    } else {
        js::quote(s)
    }
}

/// Writes an environment in OpenCollection form.
pub fn write_environment(env: &Value) -> String {
    let get = |k: &str| js::get_str(env, k).filter(|s| !s.is_empty());
    let mut out = format!("name: {}\n", scalar(get("name").unwrap_or("Untitled Environment"), 2));
    match env.get("extends") {
        Some(Value::String(s)) if !s.trim().is_empty() => out += &format!("extends: {}\n", scalar(s, 2)),
        Some(Value::Array(a)) if !a.is_empty() => {
            out += "extends:\n";
            a.iter().filter_map(Value::as_str).for_each(|s| out += &format!("  - {}\n", scalar(s, 4)));
        }
        _ => {}
    }
    if let Some(color) = get("color") {
        out += &format!("color: {}\n", scalar(color, 2));
    }
    let rows: Vec<&Value> = list(env, "variables").collect();
    if !rows.is_empty() {
        out += "variables:\n";
    }
    for row in rows {
        let secret = row.get("secret").is_some_and(js::truthy);
        let kind = js::get_str(row, "dataType").filter(|k| *k != "string");
        let mut fields: Vec<String> = Vec::new();
        if secret {
            fields.push("secret: true".into());
        }
        fields.push(format!("name: {}", scalar(js::get_str(row, "name").unwrap_or_default(), 6)));
        let value = row.get("value").unwrap_or(&Value::Null);
        match kind {
            Some(kind) if secret => fields.push(format!("type: {kind}")),
            Some(kind) => {
                let data = match value {
                    Value::String(s) => s.clone(),
                    Value::Object(_) | Value::Array(_) => js::json_stringify(value, 2),
                    v => js::to_string(v),
                };
                fields.push(format!("value:\n      type: {kind}\n      data: {}", scalar(&data, 8)));
            }
            None if !secret => {
                let value = if value.is_null() { String::new() } else { js::to_string(value) };
                fields.push(format!("value: {}", scalar(&value, 6)));
            }
            None => {}
        }
        if row.get("enabled") == Some(&Value::Bool(false)) {
            fields.push("disabled: true".into());
        }
        if let Some(d) = js::get_str(row, "description").filter(|d| !d.trim().is_empty()) {
            fields.push(format!("description: {}", scalar(d, 6)));
        }
        out += &format!("  - {}\n", fields.join("\n    "));
    }
    out
}
