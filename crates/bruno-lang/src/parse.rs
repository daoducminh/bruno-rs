//! `.bru` request, folder and collection files to JSON.

use crate::js::{self, merge, trim};
use crate::ohm::{Grammar, Match, Node};
use crate::util::*;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

/// Which file is being read. The dialects differ in a few conversions.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Dialect {
    Request,
    Collection,
    Example,
}

/// One `key: value` line of a dictionary block.
pub(crate) struct Pair {
    pub key: String,
    pub value: Value,
    pub annotations: Vec<Value>,
}

pub(crate) struct Reader<'g> {
    pub m: Match<'g>,
    pub dialect: Dialect,
}

impl Reader<'_> {
    fn annotation(&self, n: &Node) -> Value {
        let m = &self.m;
        let mut a = Map::new();
        a.insert("name".into(), json!(m.find(n, "annotationname").map(|n| m.text(n)).unwrap_or_default()));
        if let Some(args) = m.find(n, "annotationargs").and_then(|n| m.find(n, "annotationargscontents")) {
            let value = match m.only(args) {
                Some(b) if m.name(b) == "annotationmultilinetextblock" => annotation_text_block(&m.nth_text(b, 1)),
                Some(v) => match m.only(v) {
                    Some(q) if m.name(q) == "annotationsinglequotedarg" => m.nth_text(q, 1),
                    Some(q) if m.name(q) == "annotationdoublequotedarg" => unescape_double_quoted(&m.nth_text(q, 1)),
                    Some(q) => m.text(q),
                    None => String::new(),
                },
                None => String::new(),
            };
            a.insert("value".into(), json!(value));
        }
        Value::Object(a)
    }

    pub fn annotations(&self, n: &Node) -> Vec<Value> {
        let m = &self.m;
        m.find(n, "pairannotations")
            .map(|p| m.all(p, "annotationentry"))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|e| m.find(e, "annotation"))
            .map(|a| self.annotation(a))
            .collect()
    }

    fn key(&self, n: &Node) -> String {
        let m = &self.m;
        if let Some(q) = m.find(n, "quoted_key") {
            let disabled = if m.find(q, "disable_char").is_some() { "~" } else { "" };
            let chars: String = m
                .rules(q)
                .iter()
                .filter_map(|c| match m.name(c) {
                    "esc_quote_char" => Some("\"".to_string()),
                    "quoted_key_char" => Some(m.text(c)),
                    _ => None,
                })
                .collect();
            return format!("{disabled}{chars}");
        }
        let key = m.find(n, "key").or_else(|| m.find(n, "assertkey"));
        key.map(|k| trim(&m.text(k)).to_string()).unwrap_or_default()
    }

    fn value(&self, n: &Node) -> Value {
        let m = &self.m;
        let Some(v) = m.find(n, "value").and_then(|v| m.only(v)) else { return json!("") };
        if m.name(v) == "list" {
            let items = m.find(v, "listitems").map(|l| m.all(l, "listitem")).unwrap_or_default();
            return items.iter().map(|i| json!(m.nth_text(i, 1))).collect();
        }
        let cut = |s: &str| s.split('\n').map(|l| js::skip_chars(l, 4)).collect::<Vec<_>>().join("\n");
        let text = if self.dialect == Dialect::Collection {
            let s = m.text(v);
            if s.starts_with("'''") && s.ends_with("'''") {
                let s = &s[3..];
                cut(s.strip_suffix("'''").unwrap_or(s))
            } else {
                s
            }
        } else if m.name(v) == "multilinetextblock" {
            let body = cut(&m.nth_text(v, 1));
            match m.find(v, "contenttypeannotation") {
                Some(c) => format!("{body} {}", m.text(c)),
                None => body,
            }
        } else {
            m.text(v)
        };
        json!(trim(&text))
    }

    pub fn pairs(&self, block: &Node) -> Vec<Pair> {
        let m = &self.m;
        let assert = m.find(block, "assertdictionary");
        let Some(dict) = assert.or_else(|| m.find(block, "dictionary")) else { return Vec::new() };
        let (list, pair) = if assert.is_some() { ("assertpairlist", "assertpair") } else { ("pairlist", "pair") };
        let Some(list) = m.find(dict, list) else { return Vec::new() };
        m.all(list, pair)
            .into_iter()
            .map(|p| Pair { key: self.key(p), value: self.value(p), annotations: self.annotations(p) })
            .collect()
    }

    /// The block as one object; a repeated key keeps its last value.
    pub fn object(&self, block: &Node) -> Value {
        let mut out = json!({});
        for p in self.pairs(block) {
            let mut one = Map::new();
            one.insert(p.key, p.value);
            merge(&mut out, Value::Object(one), false);
        }
        match out {
            Value::Object(m) => Value::Object(js::order_keys(m)),
            v => v,
        }
    }

    /// The block as `{name, value, enabled}` rows.
    pub fn rows(&self, block: &Node, param: Option<&str>, typed: bool) -> Vec<Map<String, Value>> {
        self.pairs(block)
            .into_iter()
            .map(|p| {
                let (name, enabled) = match p.key.strip_prefix('~') {
                    Some(rest) => (rest.to_string(), false),
                    None => (p.key, true),
                };
                let mut row = Map::new();
                row.insert("name".into(), json!(name));
                row.insert("value".into(), p.value);
                row.insert("enabled".into(), json!(enabled));
                if let Some(t) = param {
                    row.insert("type".into(), json!(t));
                }
                if !p.annotations.is_empty() {
                    row.insert("annotations".into(), json!(p.annotations));
                    apply_description(&p.annotations, &mut row);
                }
                if typed {
                    apply_data_type(&p.annotations, &mut row);
                }
                row
            })
            .collect()
    }

    /// Looks up a value by its literal key (the first one wins).
    fn field(&self, pairs: &[Pair], name: &str) -> Value {
        pairs.iter().find(|p| p.key == name).map_or(json!(""), |p| p.value.clone())
    }

    fn fields(&self, block: &Node, names: &[(&str, &str)]) -> Value {
        let pairs = self.pairs(block);
        Value::Object(names.iter().map(|(out, key)| (out.to_string(), self.field(&pairs, key))).collect())
    }

    /// The text between the braces, without the two-space indentation.
    pub fn text_block(&self, block: &Node) -> Value {
        let m = &self.m;
        json!(m.find(block, "textblock").map(|t| outdent(&m.text(t), 2)).unwrap_or_default())
    }

    fn vars(&self, block: &Node, typed: bool) -> Value {
        self.rows(block, None, typed)
            .into_iter()
            .map(|mut v| {
                let local = v["name"].as_str().and_then(|n| n.strip_prefix('@')).map(str::to_string);
                v.insert("local".into(), json!(local.is_some()));
                if let Some(n) = local {
                    v.insert("name".into(), json!(n));
                }
                Value::Object(v)
            })
            .collect()
    }

    fn oauth1(&self, block: &Node) -> Value {
        let mut o = self.fields(
            block,
            &[
                ("consumerKey", "consumer_key"),
                ("consumerSecret", "consumer_secret"),
                ("accessToken", "access_token"),
                ("accessTokenSecret", "token_secret"),
                ("callbackUrl", "callback_url"),
                ("verifier", "verifier"),
                ("signatureMethod", "signature_method"),
                ("privateKey", "private_key"),
                ("privateKeyType", "private_key"),
                ("timestamp", "timestamp"),
                ("nonce", "nonce"),
                ("version", "version"),
                ("realm", "realm"),
                ("placement", "placement"),
                ("includeBodyHash", "include_body_hash"),
            ],
        );
        let key = js::get_str(&o, "privateKey").unwrap_or("").to_string();
        let file = key.strip_prefix("@file(").and_then(|k| k.strip_suffix(')'));
        o["privateKeyType"] = json!(if file.is_some() { "file" } else { "text" });
        o["privateKey"] = json!(file.unwrap_or(&key));
        o["includeBodyHash"] = json!(o["includeBodyHash"] == "true");
        o
    }

    fn oauth2(&self, block: &Node) -> Value {
        let pairs = self.pairs(block);
        let raw = |k: &str| self.field(&pairs, k);
        let or = |k: &str, default: &str| {
            let v = raw(k);
            if js::truthy(&v) {
                v
            } else {
                json!(default)
            }
        };
        // JSON booleans; anything unreadable (or null) falls back.
        let flag = |k: &str, default: bool| match raw(k) {
            Value::String(s) => js::json_parse(&s).filter(|v| !v.is_null()).unwrap_or(json!(default)),
            v => v,
        };
        let grant = raw("grant_type");
        let fields: &[&str] = match grant.as_str() {
            Some("password") => &[
                "accessTokenUrl",
                "refreshTokenUrl",
                "username",
                "password",
                "clientId",
                "clientSecret",
                "scope",
                "credentialsPlacement",
            ],
            Some("authorization_code") => &[
                "callbackUrl",
                "authorizationUrl",
                "accessTokenUrl",
                "refreshTokenUrl",
                "clientId",
                "clientSecret",
                "scope",
                "state",
                "pkce",
                "credentialsPlacement",
            ],
            Some("client_credentials") => {
                &["accessTokenUrl", "refreshTokenUrl", "clientId", "clientSecret", "scope", "credentialsPlacement"]
            }
            Some("implicit") => &["callbackUrl", "authorizationUrl", "clientId", "scope", "state"],
            _ => return json!({}),
        };
        let mut o = Map::new();
        o.insert("grantType".into(), grant.clone());
        for f in fields {
            let v = match *f {
                "credentialsPlacement" => or("credentials_placement", "body"),
                "pkce" => flag("pkce", false),
                "accessTokenUrl" => raw("access_token_url"),
                "refreshTokenUrl" => raw("refresh_token_url"),
                "clientId" => raw("client_id"),
                "clientSecret" => raw("client_secret"),
                "callbackUrl" => raw("callback_url"),
                "authorizationUrl" => raw("authorization_url"),
                same => raw(same),
            };
            o.insert(f.to_string(), v);
        }
        o.insert("credentialsId".into(), or("credentials_id", "credentials"));
        o.insert("tokenSource".into(), or("token_source", "access_token"));
        o.insert("tokenPlacement".into(), or("token_placement", "header"));
        o.insert("tokenHeaderPrefix".into(), or("token_header_prefix", ""));
        o.insert("tokenQueryKey".into(), or("token_query_key", "access_token"));
        o.insert("autoFetchToken".into(), flag("auto_fetch_token", true));
        if grant != "implicit" {
            o.insert("autoRefreshToken".into(), flag("auto_refresh_token", false));
        }
        Value::Object(o)
    }

    fn edgegrid(&self, block: &Node) -> Value {
        let keys = [
            "accessToken",
            "clientToken",
            "clientSecret",
            "nonce",
            "timestamp",
            "baseURL",
            "headersToSign",
            "maxBodySize",
        ];
        let mut o = self.fields(block, &keys.map(|k| (k, k)));
        let raw = js::get_str(&o, "maxBodySize").unwrap_or("").to_string();
        let n = js::to_number(&raw);
        o["maxBodySize"] = if raw.is_empty() || n.is_nan() { Value::Null } else { js::num(n) };
        o
    }

    fn settings(&self, block: &Node) -> Value {
        let s = self.object(block);
        let is_true = |k: &str| s.get(k).map(|v| v == "true");
        let mut out = Map::new();
        out.insert("encodeUrl".into(), json!(is_true("encodeUrl") == Some(true)));
        let timeout = match js::get_str(&s, "timeout") {
            Some("inherit") => json!("inherit"),
            Some(t) => js::parse_int(t).map_or(json!(0), js::num),
            None => json!(0),
        };
        out.insert("timeout".into(), timeout);
        if let Some(b) = is_true("followRedirects") {
            out.insert("followRedirects".into(), json!(b));
        }
        if let Some(t) = js::get_str(&s, "maxRedirects").filter(|t| !t.is_empty()) {
            let n = js::to_number(t);
            if n.is_finite() && n >= 0.0 {
                out.insert("maxRedirects".into(), js::num(n.trunc()));
            }
        }
        if let Some(b) = is_true("forwardAuthorizationHeader") {
            out.insert("forwardAuthorizationHeader".into(), json!(b));
        }
        if let Some(n) = js::get_str(&s, "keepAliveInterval").map(js::to_number) {
            if n != 0.0 && !n.is_nan() {
                out.insert("keepAliveInterval".into(), js::num(n));
            }
        }
        if let Some(list) = s.get("omitHeaders").and_then(Value::as_array).filter(|l| !l.is_empty()) {
            out.insert("omitHeaders".into(), json!(list));
        }
        Value::Object(out)
    }

    fn multipart(&self, block: &Node) -> Value {
        let mut out = Vec::new();
        for mut row in self.rows(block, None, false) {
            row.insert("type".into(), json!("text"));
            if let Some(text) = row["value"].as_str().map(str::to_string) {
                let (value, content_type) = split_content_type(&text);
                row.insert("value".into(), json!(value));
                row.insert("contentType".into(), json!(content_type));
                if let Some(files) = value.strip_prefix("@file(").and_then(|v| v.strip_suffix(')')) {
                    let keep_empty = self.dialect == Dialect::Example;
                    let files: Vec<&str> = files.split('|').filter(|f| keep_empty || !f.is_empty()).collect();
                    row.insert("type".into(), json!("file"));
                    row.insert("value".into(), json!(files));
                }
            }
            out.push(Value::Object(row));
        }
        Value::Array(out)
    }

    fn files(&self, block: &Node) -> Value {
        let mut out = Vec::new();
        for mut row in self.rows(block, None, false) {
            let text = row["value"].as_str().unwrap_or("").to_string();
            let (value, content_type) = split_content_type(&text);
            let value = trim(value);
            row.insert("contentType".into(), json!(trim(content_type)));
            if let Some(path) = value.strip_prefix("@file(").and_then(|v| v.strip_suffix(')')) {
                row.insert("filePath".into(), json!(path));
                let enabled = row.shift_remove("enabled").unwrap_or_default();
                row.insert("selected".into(), enabled);
                row.shift_remove("value");
                row.shift_remove("name");
            } else {
                row.insert("value".into(), json!(value));
            }
            out.push(Value::Object(row));
        }
        Value::Array(out)
    }

    fn text_message(&self, block: &Node, ws: bool) -> Value {
        let p = self.pairs(block);
        let f = |k: &str| self.field(&p, k);
        if ws {
            json!([{"name": f("name"), "type": f("type"), "content": f("content"), "selected": f("selected") == "true"}])
        } else {
            json!([{"name": f("name"), "content": f("content")}])
        }
    }

    /// Converts one block to the fragment it contributes to the document.
    pub fn block(&self, n: &Node) -> Value {
        let m = &self.m;
        let name = m.name(n);
        let same = |keys: &[&str]| self.fields(n, &keys.iter().map(|k| (*k, *k)).collect::<Vec<_>>());
        let text = |outer: &str, inner: &str| json!({ outer: { inner: self.text_block(n) } });
        // An example body also says which mode it is.
        let body = |key: &str, value: Value| {
            if self.dialect == Dialect::Example {
                let mode = key.split('.').next().unwrap_or(key);
                json!({"body": {"mode": mode, mode: value}})
            } else {
                json!({"body": {key: value}})
            }
        };
        match name {
            "meta" => {
                let mut meta = self.object(n);
                if self.dialect == Dialect::Collection {
                    meta["type"] = json!("collection");
                } else {
                    if !meta.get("seq").is_some_and(js::truthy) {
                        meta["seq"] = json!(1);
                    }
                    if !meta.get("type").is_some_and(js::truthy) {
                        meta["type"] = json!("http");
                    }
                }
                json!({ "meta": meta })
            }
            "app" => {
                let a = self.object(n);
                let code = a.get("code").filter(|c| js::truthy(c)).cloned().unwrap_or(Value::Null);
                json!({"app": {"code": code, "enabled": a.get("enabled").is_some_and(|v| v == "true")}})
            }
            "settings" => json!({ "settings": self.settings(n) }),
            "grpc" => json!({ "grpc": self.object(n) }),
            "ws" => json!({ "ws": self.object(n) }),
            "get" | "post" | "put" | "delete" | "patch" | "options" | "head" | "connect" | "trace" => {
                let mut http = json!({ "method": name });
                merge(&mut http, self.object(n), false);
                json!({ "http": http })
            }
            "httpcustom" => {
                let mut dict = self.object(n);
                let method = dict.as_object_mut().and_then(|d| d.shift_remove("method"));
                let mut http = Map::new();
                if let Some(v) = method {
                    http.insert("method".into(), v);
                }
                if let Value::Object(d) = dict {
                    http.extend(d);
                }
                json!({ "http": http })
            }
            "query" if self.dialect == Dialect::Collection => json!({ "query": self.rows(n, None, false) }),
            "query" | "paramsquery" | "requestparamsquery" => json!({ "params": self.rows(n, Some("query"), false) }),
            "paramspath" | "requestparamspath" => json!({ "params": self.rows(n, Some("path"), false) }),
            "headers" | "requestheaders" => json!({ "headers": self.rows(n, None, false) }),
            "metadata" => json!({ "metadata": self.rows(n, None, false) }),
            "auth" => {
                let mode = self.object(n).get("mode").filter(|m| js::truthy(m)).cloned();
                json!({"auth": {"mode": mode.unwrap_or(json!("none"))}})
            }
            "authawsv4" => json!({"auth": {"awsv4":
                same(&["accessKeyId", "secretAccessKey", "sessionToken", "service", "region", "profileName"])}}),
            "authbasic" => json!({"auth": {"basic": same(&["username", "password"])}}),
            "authbearer" => json!({"auth": {"bearer": same(&["token"])}}),
            "authdigest" => json!({"auth": {"digest": same(&["username", "password"])}}),
            "authNTLM" => json!({"auth": {"ntlm": same(&["username", "password", "domain"])}}),
            "authwsse" => json!({"auth": {"wsse": same(&["username", "password"])}}),
            "authapikey" => json!({"auth": {"apikey": same(&["key", "value", "placement"])}}),
            "authOAuth1" => json!({"auth": {"oauth1": self.oauth1(n)}}),
            "authOAuth2" => json!({"auth": {"oauth2": self.oauth2(n)}}),
            "authedgegrid" => json!({"auth": {"akamaiEdgegrid": self.edgegrid(n)}}),
            "oauth2AuthReqHeaders" => self.oauth2_extra(n, "auth_req_headers"),
            "oauth2AuthReqQueryParams" => self.oauth2_extra(n, "auth_req_queryparams"),
            "oauth2AccessTokenReqHeaders" => self.oauth2_extra(n, "access_token_req_headers"),
            "oauth2AccessTokenReqQueryParams" => self.oauth2_extra(n, "access_token_req_queryparams"),
            "oauth2AccessTokenReqBody" => self.oauth2_extra(n, "access_token_req_bodyvalues"),
            "oauth2RefreshTokenReqHeaders" => self.oauth2_extra(n, "refresh_token_req_headers"),
            "oauth2RefreshTokenReqQueryParams" => self.oauth2_extra(n, "refresh_token_req_queryparams"),
            "oauth2RefreshTokenReqBody" => self.oauth2_extra(n, "refresh_token_req_bodyvalues"),
            "body" => json!({"http": {"body": "json"}, "body": {"json": self.text_block(n)}}),
            "bodyjson" => body("json", self.text_block(n)),
            "bodytext" => body("text", self.text_block(n)),
            "bodyxml" => body("xml", self.text_block(n)),
            "bodysparql" => body("sparql", self.text_block(n)),
            "bodygraphql" => body("graphql", json!({ "query": self.text_block(n) })),
            "bodygraphqlvars" => body("graphql", json!({ "variables": self.text_block(n) })),
            "bodyformurlencoded" => body("formUrlEncoded", json!(self.rows(n, None, false))),
            "bodymultipart" => body("multipartForm", self.multipart(n)),
            "bodyfile" => body("file", self.files(n)),
            "bodygrpc" => json!({"body": {"mode": "grpc", "grpc": self.text_message(n, false)}}),
            "bodyws" => json!({"body": {"mode": "ws", "ws": self.text_message(n, true)}}),
            "varsreq" => json!({"vars": {"req": self.vars(n, true)}}),
            "varsres" => json!({"vars": {"res": self.vars(n, false)}}),
            "assert" => json!({ "assertions": self.rows(n, None, false) }),
            "scriptreq" => text("script", "req"),
            "scriptres" => text("script", "res"),
            "scriptbeforecallstart" => text("script", "beforeCallStart"),
            "scriptbeforemessagesend" => text("script", "beforeMessageSend"),
            "scriptaftermessagereceive" => text("script", "afterMessageReceive"),
            "scriptaftercallend" => text("script", "afterCallEnd"),
            "tests" => json!({ "tests": self.text_block(n) }),
            "docs" => json!({ "docs": self.text_block(n) }),
            "example" => {
                let content = m.find(n, "examplecontent").map(|c| m.text(c)).unwrap_or_default();
                let example = crate::example::parse_example(&dedent(&content)).unwrap_or_else(|message| {
                    eprintln!("Error parsing example content: Error: {message}");
                    json!({ "error": message })
                });
                json!({ "examples": [example] })
            }
            // Wrapper rules such as `auths = authbasic | ...`
            _ => m.only(n).map_or(json!({}), |inner| self.block(inner)),
        }
    }

    fn oauth2_extra(&self, n: &Node, part: &str) -> Value {
        json!({ format!("oauth2_additional_parameters_{part}"): self.rows(n, None, false) })
    }

    pub fn document(&self) -> Value {
        let m = &self.m;
        let mut out = json!({});
        for block in m.rules(&m.root) {
            merge(&mut out, self.block(block), true);
        }
        out
    }
}

/// `value @contentType(type)` into its two parts.
fn split_content_type(s: &str) -> (&str, &str) {
    let end = s.trim_end_matches(js::is_js_space);
    // The first `@contentType(` whose argument runs to the first `)` ending the text.
    let mut from = 0;
    while let Some(i) = s[from..].find("@contentType(").map(|i| i + from) {
        let arg = i + "@contentType(".len();
        if end.len() > arg && end.ends_with(')') {
            return (s[..i].trim_end_matches(js::is_js_space), &s[arg..end.len() - 1]);
        }
        from = arg;
    }
    (s, "")
}

static REQUEST: LazyLock<Grammar> = LazyLock::new(|| Grammar::new(include_str!("../grammars/request.ohm")));
static COLLECTION: LazyLock<Grammar> = LazyLock::new(|| Grammar::new(include_str!("../grammars/collection.ohm")));

/// Parses a request file.
pub fn bru_to_json(input: &str) -> Result<Value, String> {
    Ok(Reader { m: REQUEST.parse(input)?, dialect: Dialect::Request }.document())
}

/// Parses a `collection.bru` or `folder.bru` file.
pub fn collection_bru_to_json(input: &str) -> Result<Value, String> {
    Ok(Reader { m: COLLECTION.parse(input)?, dialect: Dialect::Collection }.document())
}
