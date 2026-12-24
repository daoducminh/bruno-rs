//! Builds the outgoing request from a merged item and fills in variables.

use std::path::Path;

use base64::prelude::{Engine, BASE64_STANDARD as B64};
use bruno_core::regex;
use bruno_lang::js;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use url::Url;

use crate::address::{invalid_url, media_type, set_query};
use crate::files::{self, resolve};
use crate::filestore::or;
use crate::interpolate::{interpolate, Vars};
use crate::request::{as_binary, binary, content_type, header_name};
use crate::{decomment, style, time};

/// The variable scopes a request can see.
#[derive(Clone, Default)]
pub struct Scopes {
    pub env: Vars,
    pub runtime: Vars,
    pub global: Vars,
    pub process: Vars,
    /// What somebody typed in for `{{?name}}`, with the question mark in the names.
    pub prompt: Vars,
}

impl Scopes {
    /// Environment values may themselves use `{{process.env.NAME}}`.
    fn env_resolved(&self) -> Vars {
        let process = Vars::from_iter([("process".to_string(), json!({"env": self.process}))]);
        self.env
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.clone(), |s| interpolate(s, &process, false).into())))
            .collect()
    }

    /// All variables in one map, later scopes winning.
    pub fn combined(&self, request: &Value) -> Vars {
        let of = |name: &str| request.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
        self.merged([
            of("collectionVariables"),
            self.env_resolved(),
            of("folderVariables"),
            of("requestVariables"),
            of("oauth2CredentialVariables"),
        ])
    }

    /// The same as the original puts it together to look for prompts: the collection wins over the environment.
    pub fn for_prompts(&self, request: &Value) -> Vars {
        let of = |name: &str| request.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
        js::order_keys(self.merged([
            self.env.clone(),
            of("collectionVariables"),
            of("folderVariables"),
            of("requestVariables"),
        ]))
    }

    fn merged(&self, between: impl IntoIterator<Item = Vars>) -> Vars {
        let mut all = self.global.clone();
        between.into_iter().for_each(|vars| all.extend(vars));
        all.extend(self.runtime.clone());
        all.extend(self.prompt.clone());
        all.insert("process".into(), json!({"env": self.process}));
        all
    }
}

/// `item` must already hold what it inherits. `warn` receives stderr lines.
pub fn prepare(
    item: &Value,
    path: &Path,
    collection: &Path,
    tags: Vec<String>,
    warn: &mut dyn FnMut(String),
) -> Result<Value, String> {
    let request = &item["request"];
    let (mut headers, mut entries) = (Map::new(), Vec::<Value>::new());
    for row in request.get("headers").and_then(Value::as_array).into_iter().flatten() {
        let Some(name) = js::get_str(row, "name").filter(|n| !n.is_empty()) else { continue };
        let value = or(row, "value", Value::Null);
        if !row.get("enabled").is_some_and(js::truthy) {
            entries.push(json!({"key": name, "value": value, "disabled": true}));
            continue;
        }
        entries.push(json!({"key": name, "value": value}));
        headers.insert(name.into(), value);
    }
    // Prompts are listed in the order of these keys.
    let mut out = json!({
        "method": or(request, "method", Value::Null),
        "url": or(request, "url", Value::Null),
        "headers": {},
        "headerEntries": entries,
        "name": or(item, "name", Value::Null),
        "pathname": path.to_string_lossy(),
        "tags": tags,
    });
    // Scripts see what a request lacks as `undefined`.
    for key in ["method", "url", "name"] {
        if out[key].is_null() {
            out.as_object_mut().and_then(|o| o.shift_remove(key));
        }
    }
    if let Some(params) = request.get("params").and_then(Value::as_array) {
        out["pathParams"] = params.iter().filter(|p| js::get_str(p, "type") == Some("path")).cloned().collect();
    }
    out["settings"] = or(item, "settings", Value::Null);
    out["mode"] = or(request, "body.mode", Value::Null);
    let has_type = header_name(&headers, "content-type").is_some();
    add_auth(request, &mut out, &mut headers, warn);
    add_body(request, collection, has_type, &mut out, &mut headers, warn)?;

    for (from, to) in [
        ("script", "script"),
        ("tests", "tests"),
        ("testsMetadata", "testsMetadata"),
        ("vars", "vars"),
        ("collectionVariables", "collectionVariables"),
        ("folderVariables", "folderVariables"),
        ("requestVariables", "requestVariables"),
    ] {
        if let Some(v) = request.get(from) {
            out[to] = v.clone();
        }
    }
    out["headers"] = js::order_keys(headers).into();
    Ok(out)
}

fn wsse(username: &str, password: &str) -> String {
    let ts = time::iso(time::now_ms());
    let nonce = hex::encode(rand::random::<[u8; 16]>());
    let digest = B64.encode(hex::encode(Sha1::digest(format!("{nonce}{ts}{password}"))));
    format!(r#"UsernameToken Username="{username}", PasswordDigest="{digest}", Nonce="{nonce}", Created="{ts}""#)
}

fn add_auth(request: &Value, out: &mut Value, headers: &mut Map<String, Value>, warn: &mut dyn FnMut(String)) {
    let Some(auth) = request.get("auth") else { return };
    let mode = js::get_str(auth, "mode").unwrap_or_default();
    let of = |section: &str, fields: &[&str]| -> Value {
        Value::Object(
            fields
                .iter()
                .filter_map(|f| Some((f.to_string(), js::get(auth, &format!("{section}.{f}"))?.clone())))
                .collect(),
        )
    };
    let text = |path: &str| js::get(auth, path).map_or(String::new(), js::to_string);
    match mode {
        "basic" => out["basicAuth"] = of("basic", &["username", "password"]),
        "bearer" => {
            headers.insert("Authorization".into(), format!("Bearer {}", text("bearer.token")).into());
        }
        "digest" => out["digestConfig"] = of("digest", &["username", "password"]),
        "ntlm" => out["ntlmConfig"] = of("ntlm", &["username", "password", "domain"]),
        "wsse" => {
            headers.insert("X-WSSE".into(), wsse(&text("wsse.username"), &text("wsse.password")).into());
        }
        "awsv4" => {
            out["awsv4config"] =
                of("awsv4", &["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"]);
        }
        "akamai-edgegrid" => {
            out["edgeGridConfig"] = of(
                "akamaiEdgegrid",
                &[
                    "accessToken",
                    "clientToken",
                    "clientSecret",
                    "nonce",
                    "timestamp",
                    "baseURL",
                    "headersToSign",
                    "maxBodySize",
                ],
            );
        }
        "oauth1" => {
            out["oauth1config"] = of(
                "oauth1",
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
            );
        }
        "oauth2" => {
            // Grants that need a browser are left alone. The original's CLI forgets `tokenSource`,
            // so the token is always the access token.
            let user: &[&str] = match js::get_str(auth, "oauth2.grantType") {
                Some("client_credentials") => &[],
                Some("password") => &["username", "password"],
                _ => return,
            };
            let rest = [
                "clientId",
                "clientSecret",
                "scope",
                "credentialsPlacement",
                "credentialsId",
                "tokenPlacement",
                "tokenHeaderPrefix",
                "tokenQueryKey",
                "autoFetchToken",
                "autoRefreshToken",
                "additionalParameters",
            ];
            let fields = [&["grantType", "accessTokenUrl", "refreshTokenUrl"], user, &rest].concat();
            out["oauth2"] = of("oauth2", &fields);
        }
        "apikey" => {
            let key = js::get(auth, "apikey.key").cloned().unwrap_or(Value::Null);
            let value = js::get(auth, "apikey.value").cloned().unwrap_or(Value::Null);
            match js::get_str(auth, "apikey.placement") {
                Some("header") => {
                    headers.insert(js::to_string(&key), value);
                    out["apiKeyHeaderName"] = key;
                }
                Some("queryparams") if js::truthy(&key) && js::truthy(&out["url"]) => {
                    let url = js::to_string(&out["url"]);
                    match Url::parse(&url) {
                        Ok(mut u) => {
                            set_query(&mut u, &js::to_string(&key), &js::to_string(&value));
                            out["url"] = u.to_string().into();
                        }
                        Err(_) => warn(format!("Invalid URL: {url} {}", invalid_url(&url).show(style::errors()))),
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn add_body(
    request: &Value,
    collection: &Path,
    has_type: bool,
    out: &mut Value,
    headers: &mut Map<String, Value>,
    warn: &mut dyn FnMut(String),
) -> Result<(), String> {
    let body = or(request, "body", json!({}));
    let mode = js::get_str(&body, "mode").unwrap_or_default();
    let mut default = |value: Value| {
        if !has_type {
            headers.insert("content-type".into(), value);
        }
    };
    let rows = |key: &str| -> Value {
        let rows = body.get(key).and_then(Value::as_array).into_iter().flatten();
        rows.filter(|r| r.get("enabled").is_some_and(js::truthy)).cloned().collect()
    };
    match mode {
        "json" => {
            if let Some(text) = js::get_str(&body, "json").filter(|t| !t.is_empty()) {
                default("application/json".into());
                out["data"] = decomment(text).unwrap_or_else(|_| text.into()).into();
            }
        }
        "text" | "xml" | "sparql" => {
            default(match mode {
                "text" => "text/plain".into(),
                "xml" => "application/xml".into(),
                _ => "application/sparql-query".into(),
            });
            if let Some(v) = body.get(mode) {
                out["data"] = v.clone();
            }
        }
        "file" => {
            default("application/octet-stream".into());
            let files = body.get("file").and_then(Value::as_array).into_iter().flatten();
            if let Some(file) = files.into_iter().find(|f| f.get("selected").is_some_and(js::truthy)) {
                headers.insert("content-type".into(), or(file, "contentType", Value::Null));
                if let Some(name) = js::get_str(file, "filePath").filter(|p| !p.is_empty()) {
                    let path = resolve(collection, name);
                    match files::read(&path) {
                        Ok(bytes) => out["data"] = binary(&bytes),
                        Err(_) if !path.is_file() => {
                            warn(format!("Error reading file: Error: File {} is not a file", path.display()))
                        }
                        Err(e) => warn(format!("Error reading file: {}", e.show(style::errors()))),
                    }
                }
            }
        }
        "formUrlEncoded" => {
            default("application/x-www-form-urlencoded".into());
            out["data"] = rows("formUrlEncoded");
        }
        "multipartForm" => {
            default("multipart/form-data".into());
            out["data"] = rows("multipartForm");
        }
        "graphql" => {
            let variables = js::get_str(&body, "graphql.variables").filter(|v| !v.is_empty()).unwrap_or("{}");
            default("application/json".into());
            let mut data = Map::new();
            if let Some(q) = js::get(&body, "graphql.query") {
                data.insert("query".into(), q.clone());
            }
            data.insert("variables".into(), decomment(variables)?.into());
            out["data"] = data.into();
        }
        "none" if js::get_str(request, "auth.mode") != Some("awsv4") => default(Value::Null),
        _ => {}
    }
    Ok(())
}

fn text_in(v: &mut Value, fill: &dyn Fn(&str) -> String) {
    if let Value::String(s) = v {
        *s = fill(s);
    }
}

fn usable(param: Option<&Value>) -> Option<String> {
    let param = param.filter(|p| p.get("enabled") != Some(&Value::Bool(false)))?;
    let value = param.get("value").filter(|v| !v.is_null())?;
    Some(js::to_string(value)).filter(|v| !value.is_string() || !js::trim(v).is_empty())
}

/// Resolves every `{{variable}}` in the request.
pub fn fill_variables(request: &mut Value, scopes: &Scopes) -> Result<(), String> {
    let vars = scopes.combined(request);
    let fill = |s: &str| interpolate(s, &vars, false);
    let fill_json = |s: &str| interpolate(s, &vars, true);

    if let Some(url) = request.get_mut("url") {
        text_in(url, &fill);
    }
    if let Some(headers) = request["headers"].as_object_mut() {
        let filled = std::mem::take(headers).into_iter().map(|(k, mut v)| {
            text_in(&mut v, &fill);
            (fill(&k), v)
        });
        *headers = js::order_keys(filled.collect());
    }
    if request.get("apiKeyHeaderName").is_some() {
        text_in(&mut request["apiKeyHeaderName"], &fill);
    }

    let media = media_type(&content_type(request));
    let graphql = js::get_str(request, "mode") == Some("graphql");
    let is_binary = request.get("data").is_some_and(|d| as_binary(d).is_some());
    if let Some(data) = request.get_mut("data") {
        if graphql {
            for key in ["query", "variables"] {
                if let Some(v) = data.get_mut(key) {
                    text_in(v, &fill_json);
                }
            }
        } else if is_binary {
        } else if media.contains("json") {
            if data.is_object() || data.is_array() {
                if let Some(v) = js::json_parse(&fill_json(&js::json_stringify(data, 0))) {
                    *data = v;
                }
            } else {
                text_in(data, &fill_json);
            }
        } else if media == "application/x-www-form-urlencoded" || media.starts_with("multipart/") {
            text_in(data, &fill);
            for row in data.as_array_mut().into_iter().flatten() {
                match row.get_mut("value") {
                    Some(Value::Array(values)) if media.starts_with("multipart/") => {
                        values.iter_mut().for_each(|v| text_in(v, &fill))
                    }
                    Some(v) => text_in(v, &fill),
                    None => {}
                }
            }
        } else {
            text_in(data, &fill);
        }
    }

    for param in request.get_mut("pathParams").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(v) = param.get_mut("value") {
            text_in(v, &fill);
        }
    }
    if let Some(params) = request.get("pathParams").and_then(Value::as_array).filter(|p| !p.is_empty()) {
        request["url"] =
            fill_path(js::get_str(request, "url").ok_or_else(|| no_address("startsWith"))?, params)?.into();
    }

    if let Some(basic) = request.as_object_mut().and_then(|r| r.shift_remove("basicAuth")) {
        let part = |k: &str| js::get_str(&basic, k).map(&fill).unwrap_or_default();
        let pair = format!("{}:{}", part("username"), part("password"));
        request["headers"]["Authorization"] = format!("Basic {}", B64.encode(pair)).into();
    }
    for (section, fields) in [
        (
            "oauth2",
            &[
                "accessTokenUrl",
                "refreshTokenUrl",
                "username",
                "password",
                "clientId",
                "clientSecret",
                "scope",
                "credentialsPlacement",
                "credentialsId",
                "tokenPlacement",
                "tokenHeaderPrefix",
                "tokenQueryKey",
            ][..],
        ),
        ("awsv4config", &["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"]),
        ("digestConfig", &["username", "password"]),
        ("ntlmConfig", &["username", "password", "domain"]),
        (
            "edgeGridConfig",
            &["accessToken", "clientToken", "clientSecret", "nonce", "timestamp", "baseURL", "headersToSign"],
        ),
        (
            "oauth1config",
            &[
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
            ],
        ),
    ] {
        let Some(config) = request.get_mut(section).filter(|c| c.is_object()) else { continue };
        for field in fields {
            let value = js::get_str(config, field).map(&fill).unwrap_or_default();
            config[*field] =
                if value.is_empty() && *field == "signatureMethod" { "HMAC-SHA1".into() } else { value.into() };
        }
        for list in ["authorization", "token", "refresh"] {
            let rows =
                config.get_mut("additionalParameters").and_then(|a| a.get_mut(list)).and_then(Value::as_array_mut);
            for row in rows.into_iter().flatten().filter(|r| r.get("enabled") != Some(&Value::Bool(false))) {
                for key in ["name", "value"] {
                    row[key] = js::get_str(row, key).map(&fill).unwrap_or_default().into();
                }
            }
        }
    }
    Ok(())
}

/// What the original says about a request without a `url`, by what it does with it first.
pub fn no_address(step: &str) -> String {
    format!("Cannot read properties of undefined (reading '{step}')")
}

/// Puts path parameters into `/:name` and OData-style `/Items(:id)` segments.
fn fill_path(url: &str, params: &[Value]) -> Result<String, String> {
    let url = if url.starts_with("http://") || url.starts_with("https://") {
        url.to_string()
    } else {
        format!("http://{url}")
    };
    let u = Url::parse(&url).map_err(|_| "Invalid URL format")?;
    let find = |name: &str| usable(params.iter().find(|p| js::get_str(p, "name") == Some(name)));
    let mut path = String::new();
    for segment in u.path().split('/').filter(|s| !s.is_empty()) {
        path.push('/');
        if let Some(name) = segment.strip_prefix(':') {
            path += &find(name).unwrap_or_else(|| segment.into());
        } else if regex!(r"^[A-Za-z0-9_.-]+\([^)]*\)$").is_match(segment) {
            let mut filled = segment.to_string();
            for c in regex!(r":([a-zA-Z_][A-Za-z0-9_]*)").captures_iter(segment) {
                if let Some(value) = find(&c[1]) {
                    filled = filled.replacen(&c[0], &value, 1);
                }
            }
            path += &filled;
        } else {
            path += segment;
        }
    }
    let slash = if u.path().ends_with('/') { "/" } else { "" };
    let query = u.query().filter(|q| !q.is_empty()).map_or(String::new(), |q| format!("?{q}"));
    Ok(format!("{}{path}{slash}{query}", u.origin().ascii_serialization()))
}
