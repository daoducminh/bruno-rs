//! Writes a request as code in other languages, so that it can be used without this app.

use std::fmt::Write;

use base64::prelude::{Engine, BASE64_STANDARD};
use bruno_engine::address::{encode_component, form_encode};
use bruno_lang::js;
use serde_json::Value;
use url::Url;

use super::json::{is_on, rows, shown, text};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub enum Target {
    #[default]
    Curl,
    Http,
    JavaScript,
    Python,
    Go,
    Rust,
    Java,
    CSharp,
    Php,
    Ruby,
    PowerShell,
}

impl Target {
    /// Every language with its name for people and the one for the settings.
    pub const ALL: [(Target, &'static str, &'static str); 11] = [
        (Target::Curl, "cURL", "curl"),
        (Target::Http, "HTTP", "http"),
        (Target::JavaScript, "JavaScript, fetch", "javascript"),
        (Target::Python, "Python, requests", "python"),
        (Target::Go, "Go, net/http", "go"),
        (Target::Rust, "Rust, reqwest", "rust"),
        (Target::Java, "Java, HttpClient", "java"),
        (Target::CSharp, "C#, HttpClient", "csharp"),
        (Target::Php, "PHP, cURL", "php"),
        (Target::Ruby, "Ruby, Net::HTTP", "ruby"),
        (Target::PowerShell, "PowerShell", "powershell"),
    ];

    pub fn named(name: &str) -> Target {
        Target::ALL.iter().find(|(_, _, id)| *id == name).map(|(target, ..)| *target).unwrap_or_default()
    }

    pub fn id(self) -> &'static str {
        Target::ALL.iter().find(|(target, ..)| *target == self).map_or("", |(_, _, id)| id)
    }
}

/// One field of a form with files.
#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    pub name: String,
    pub content: Content,
    pub content_type: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Content {
    Text(String),
    /// The path of a file.
    File(String),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Body {
    #[default]
    None,
    Text(String),
    Form(Vec<(String, String)>),
    Parts(Vec<Part>),
    File(String),
}

/// Ways to sign in that take more than a header. Only curl knows them.
#[derive(Clone, PartialEq, Debug)]
pub struct Login {
    /// Its option of curl, like `digest`.
    pub way: &'static str,
    pub user: String,
    pub password: String,
}

/// A request without anything that only this app understands.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Sketch {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    pub login: Option<Login>,
    pub follows: bool,
    /// What the code leaves out.
    pub notes: Vec<String>,
}

/// The line between the parts of a form.
const BOUNDARY: &str = "----bruno-rs-6f1d0a7c";

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Sketch {
    /// `prepared` is what the engine makes of `item`. `token` is the one of OAuth 2, if there is one.
    pub fn new(prepared: &Value, item: &Value, token: Option<&str>) -> Self {
        let header = |(name, value): (&String, &Value)| {
            let name = if name == "content-type" { "Content-Type" } else { name };
            (!value.is_null()).then(|| (name.to_string(), shown(value)))
        };
        let headers = prepared.get("headers").and_then(Value::as_object);
        let mut sketch = Sketch {
            method: text(prepared, "method").to_uppercase(),
            url: address(prepared),
            headers: headers.into_iter().flatten().filter_map(header).collect(),
            body: body(prepared, item),
            follows: js::get(prepared, "settings.followRedirects") != Some(&Value::Bool(false)),
            ..Sketch::default()
        };
        if sketch.method.is_empty() {
            sketch.method = "GET".into();
        }
        if matches!(sketch.body, Body::Parts(_)) {
            // Every language chooses the line between the parts itself.
            let is_own = |name: &str, value: &str| {
                name.eq_ignore_ascii_case("content-type") && value.to_lowercase().starts_with("multipart/form-data")
            };
            sketch.headers.retain(|(name, value)| !is_own(name, value));
        }
        sketch.sign_in(prepared, token);
        sketch
    }

    fn sign_in(&mut self, prepared: &Value, token: Option<&str>) {
        let pair = |section: &str| {
            let get = |name: &str| text(prepared, &format!("{section}.{name}")).to_string();
            prepared.get(section).filter(|login| login.is_object()).map(|_| (get("username"), get("password")))
        };
        if let Some((user, password)) = pair("basicAuth") {
            let value = format!("Basic {}", BASE64_STANDARD.encode(format!("{user}:{password}")));
            self.headers.push(("Authorization".into(), value));
        }
        if let Some((user, password)) = pair("digestConfig") {
            self.login = Some(Login { way: "digest", user, password });
        }
        if let Some((user, password)) = pair("ntlmConfig") {
            let domain = text(prepared, "ntlmConfig.domain");
            let user = if domain.is_empty() { user } else { format!("{domain}\\{user}") };
            self.login = Some(Login { way: "ntlm", user, password });
        }
        for (section, name) in
            [("awsv4config", "AWS Signature 4"), ("edgeGridConfig", "Akamai EdgeGrid"), ("oauth1config", "OAuth 1")]
        {
            if prepared.get(section).is_some_and(Value::is_object) {
                self.notes.push(format!("The signature of {name} is not in the code, because it changes every time."));
            }
        }
        if !prepared.get("oauth2").is_some_and(Value::is_object) {
            return;
        }
        let Some(token) = token else {
            self.notes.push("The token of OAuth 2 is missing. Get one on the page “Sign-in” first.".into());
            return;
        };
        if text(prepared, "oauth2.tokenPlacement") == "url" {
            let name = Some(text(prepared, "oauth2.tokenQueryKey")).filter(|name| !name.is_empty());
            let sign = if self.url.contains('?') { '&' } else { '?' };
            let _ = write!(self.url, "{sign}{}={}", name.unwrap_or("access_token"), encode_component(token));
        } else {
            let prefix = text(prepared, "oauth2.tokenHeaderPrefix");
            self.headers.push(("Authorization".into(), format!("{prefix} {token}").trim().into()));
        }
    }

    pub fn write(&self, target: Target) -> String {
        let code = match target {
            // No line at the end, or a terminal would run it before anybody has read it.
            Target::Curl => curl(self),
            Target::Http => http(self),
            Target::JavaScript => javascript(self),
            Target::Python => python(self),
            Target::Go => go(self),
            Target::Rust => rust(self),
            Target::Java => java(self),
            Target::CSharp => csharp(self),
            Target::Php => php(self),
            Target::Ruby => ruby(self),
            Target::PowerShell => powershell(self),
        };
        code.trim_end().to_string()
    }

    /// What somebody should know about the code in this language.
    pub fn remarks(&self, target: Target) -> Vec<String> {
        let mut remarks = self.notes.clone();
        if let Some(login) = self.login.as_ref().filter(|_| target != Target::Curl) {
            let way = if login.way == "ntlm" { "NTLM" } else { "Digest" };
            remarks.push(format!("Signing in with {way} is only in the code for cURL."));
        }
        if target == Target::Ruby && self.follows {
            remarks.push("Net::HTTP does not follow redirects.".into());
        }
        let has_body = self.body != Body::None;
        if target == Target::JavaScript && has_body && matches!(self.method.as_str(), "GET" | "HEAD") {
            remarks.push(format!("fetch cannot send a body with {}.", self.method));
        }
        let has_lines = |part: &Part| matches!(&part.content, Content::Text(text) if text.contains('\n'));
        if target == Target::JavaScript && matches!(&self.body, Body::Parts(parts) if parts.iter().any(has_lines)) {
            remarks.push("fetch ends every line in a field of a form with CR and LF.".into());
        }
        let has_kind = |part: &Part| part.content_type.is_some();
        if target == Target::PowerShell && matches!(&self.body, Body::Parts(parts) if parts.iter().any(has_kind)) {
            remarks.push("Invoke-WebRequest chooses the types of the fields itself.".into());
        }
        remarks
    }

    fn content_type(&self) -> &str {
        let found = self.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("content-type"));
        found.map_or("", |(_, value)| value)
    }

    /// The body as one text, for languages that have no better way to say it.
    fn plain_body(&self) -> Option<String> {
        match &self.body {
            Body::Text(text) => Some(text.clone()),
            Body::Form(rows) => Some(form_encode(rows.iter().map(|(name, value)| (name.as_str(), value.clone())))),
            _ => None,
        }
    }

    /// A form with files as the texts and files that come one after the other.
    fn chunks(&self) -> Option<Vec<Content>> {
        let Body::Parts(parts) = &self.body else { return None };
        let mut chunks = Vec::new();
        let mut before = String::new();
        for part in parts {
            let name = part.name.replace('"', "%22");
            let _ = write!(before, "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"");
            if let Content::File(path) = &part.content {
                let _ = write!(before, "; filename=\"{}\"", file_name(path).replace('"', "%22"));
            }
            before += "\r\n";
            let is_file = matches!(part.content, Content::File(_));
            if let Some(kind) = part.content_type.as_deref().or(is_file.then_some("application/octet-stream")) {
                let _ = write!(before, "Content-Type: {kind}\r\n");
            }
            before += "\r\n";
            match &part.content {
                Content::Text(text) => before += text,
                Content::File(path) => {
                    chunks.push(Content::Text(std::mem::take(&mut before)));
                    chunks.push(Content::File(path.clone()));
                }
            }
            before += "\r\n";
        }
        let _ = write!(before, "--{BOUNDARY}--\r\n");
        chunks.push(Content::Text(before));
        Some(chunks)
    }

    /// The headers with the one for a form that is put together by hand.
    fn all_headers(&self) -> Vec<(String, String)> {
        let mut headers = self.headers.clone();
        if matches!(self.body, Body::Parts(_)) {
            headers.push(("Content-Type".into(), format!("multipart/form-data; boundary={BOUNDARY}")));
        }
        headers
    }
}

/// The address, with the parts of the path in place if nobody has filled them in yet.
fn address(prepared: &Value) -> String {
    let mut url = text(prepared, "url").trim().to_string();
    for row in rows(prepared, "pathParams").iter().filter(|row| is_on(row)) {
        let (name, value) = (text(row, "name"), row.get("value").map(shown).unwrap_or_default());
        let (path, query) = url.split_once('?').map_or((url.as_str(), None), |(path, query)| (path, Some(query)));
        let segment = format!(":{name}");
        let fill = |part: &str| if part == segment && !value.is_empty() { value.clone() } else { part.to_string() };
        let path = path.split('/').map(fill).collect::<Vec<_>>().join("/");
        url = query.map_or(path.clone(), |query| format!("{path}?{query}"));
    }
    if url.contains("{{") {
        return url;
    }
    Url::parse(&url).map_or(url, |parsed| parsed.to_string())
}

fn body(prepared: &Value, item: &Value) -> Body {
    let filled = |text: String| if text.is_empty() { Body::None } else { Body::Text(text) };
    let data = prepared.get("data").unwrap_or(&Value::Null);
    let kind = |row: &Value| Some(text(row, "contentType").to_string()).filter(|kind| !kind.is_empty());
    match text(prepared, "mode") {
        "formUrlEncoded" => {
            let row = |row: &Value| (text(row, "name").to_string(), row.get("value").map(shown).unwrap_or_default());
            Body::Form(data.as_array().into_iter().flatten().map(row).collect())
        }
        "multipartForm" => {
            let mut parts = Vec::new();
            for row in data.as_array().into_iter().flatten() {
                let mut add =
                    |content| parts.push(Part { name: text(row, "name").into(), content, content_type: kind(row) });
                match row.get("value") {
                    Some(Value::Array(files)) if text(row, "type") == "file" => {
                        files.iter().for_each(|file| add(Content::File(shown(file))));
                    }
                    Some(file) if text(row, "type") == "file" => add(Content::File(shown(file))),
                    value => add(Content::Text(value.map(shown).unwrap_or_default())),
                }
            }
            Body::Parts(parts)
        }
        "file" => {
            let files = rows(item, "request.body.file");
            let chosen = files.iter().find(|file| file.get("selected").is_some_and(js::truthy));
            let path = chosen.map_or("", |file| text(file, "filePath"));
            if path.is_empty() {
                Body::None
            } else {
                Body::File(path.into())
            }
        }
        "graphql" => {
            let mut data = data.clone();
            if let Some(variables) = data.get("variables").and_then(Value::as_str) {
                if let Ok(variables) = serde_json::from_str::<Value>(variables) {
                    data["variables"] = variables;
                }
            }
            filled(js::json_stringify(&data, 2))
        }
        _ if data.is_null() => Body::None,
        _ => filled(shown(data)),
    }
}

/// A text in double quotes, as most languages write it.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out + "\""
}

/// A text in single quotes, in which `\` and `'` are written with another `\`.
fn single(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn shell(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn has_lines(text: &str) -> bool {
    text.trim_end().contains('\n') && !text.contains('\r')
}

fn curl(sketch: &Sketch) -> String {
    let mut options = Vec::new();
    let has_body = sketch.body != Body::None;
    // curl chooses these methods itself.
    match (sketch.method.as_str(), has_body) {
        ("GET", false) | ("POST", true) => {}
        ("HEAD", false) => options.push("--head".to_string()),
        (method, _) => options.push(format!("--request {method}")),
    }
    if sketch.follows {
        options.push("--location".into());
    }
    if sketch.url.contains(['{', '}', '[', ']']) {
        options.push("--globoff".into());
    }
    if let Some(login) = &sketch.login {
        options.push(format!("--{} --user {}", login.way, shell(&format!("{}:{}", login.user, login.password))));
    }
    for (name, value) in &sketch.headers {
        // An empty header ends with a semicolon, or curl would leave it out.
        let line = if value.is_empty() { format!("{name};") } else { format!("{name}: {value}") };
        options.push(format!("--header {}", shell(&line)));
    }
    match &sketch.body {
        Body::None => {}
        Body::Text(text) => options.push(format!("--data-raw {}", shell(text))),
        Body::Form(rows) => {
            let row = |(name, value): &(String, String)| format!("{}={value}", encode_component(name));
            options.extend(rows.iter().map(|one| format!("--data-urlencode {}", shell(&row(one)))));
        }
        Body::File(path) => options.push(format!("--data-binary {}", shell(&format!("@{path}")))),
        Body::Parts(parts) => {
            let escape = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
            for part in parts {
                let kind = part.content_type.as_ref().map(|kind| format!(";type={kind}")).unwrap_or_default();
                options.push(match &part.content {
                    Content::File(path) => {
                        format!("--form {}", shell(&format!("{}=@\"{}\"{kind}", part.name, escape(path))))
                    }
                    Content::Text(text) if kind.is_empty() => {
                        format!("--form-string {}", shell(&format!("{}={text}", part.name)))
                    }
                    Content::Text(text) => {
                        format!("--form {}", shell(&format!("{}=\"{}\"{kind}", part.name, escape(text))))
                    }
                });
            }
        }
    }
    let first = format!("curl {}", shell(&sketch.url));
    std::iter::once(first).chain(options).collect::<Vec<_>>().join(" \\\n  ")
}

fn http(sketch: &Sketch) -> String {
    let parsed = Url::parse(&sketch.url).ok();
    let mut out = String::new();
    let has = |wanted: &str| sketch.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(wanted));
    match &parsed {
        Some(url) => {
            let target = &url[url::Position::BeforePath..url::Position::AfterQuery];
            let _ = writeln!(out, "{} {target} HTTP/1.1", sketch.method);
            if !has("host") {
                let _ = writeln!(out, "Host: {}", &url[url::Position::BeforeHost..url::Position::AfterPort]);
            }
        }
        None => {
            let _ = writeln!(out, "{} {} HTTP/1.1", sketch.method, sketch.url);
        }
    }
    for (name, value) in sketch.all_headers() {
        let _ = writeln!(out, "{name}: {value}");
    }
    let body = match (sketch.plain_body(), &sketch.body) {
        (Some(body), _) => {
            let _ = writeln!(out, "Content-Length: {}", body.len());
            body
        }
        (None, Body::File(path)) => format!("(what is in {path})"),
        _ => {
            let show = |chunk: Content| match chunk {
                Content::Text(text) => text.replace("\r\n", "\n"),
                Content::File(path) => format!("(what is in {path})"),
            };
            sketch.chunks().into_iter().flatten().map(show).collect()
        }
    };
    out + "\n" + &body
}

fn javascript(sketch: &Sketch) -> String {
    let literal = |text: &str| match has_lines(text) {
        true => format!("`{}`", text.replace('\\', "\\\\").replace('`', "\\`").replace("${", "\\${")),
        false => quoted(text),
    };
    let (mut head, mut fields) = (String::new(), format!("  method: {},\n", quoted(&sketch.method)));
    if !sketch.follows {
        fields += "  redirect: \"manual\",\n";
    }
    if !sketch.headers.is_empty() {
        fields += "  headers: {\n";
        for (name, value) in &sketch.headers {
            let _ = writeln!(fields, "    {}: {},", quoted(name), quoted(value));
        }
        fields += "  },\n";
    }
    match &sketch.body {
        Body::None => {}
        Body::Text(text) => {
            let _ = writeln!(fields, "  body: {},", literal(text));
        }
        Body::Form(rows) => {
            fields += "  body: new URLSearchParams([\n";
            for (name, value) in rows {
                let _ = writeln!(fields, "    [{}, {}],", quoted(name), quoted(value));
            }
            fields += "  ]),\n";
        }
        Body::File(path) => {
            head += "import { readFile } from \"node:fs/promises\";\n\n";
            let _ = writeln!(fields, "  body: await readFile({}),", quoted(path));
        }
        Body::Parts(parts) => {
            if parts.iter().any(|part| matches!(part.content, Content::File(_))) {
                head += "import { openAsBlob } from \"node:fs\";\n\n";
            }
            head += "const form = new FormData();\n";
            for part in parts {
                let name = quoted(&part.name);
                let kind = part.content_type.as_ref().map(|kind| format!(", {{ type: {} }}", quoted(kind)));
                let _ = match (&part.content, kind) {
                    (Content::File(path), kind) => {
                        let (path, file) = (quoted(path), quoted(file_name(path)));
                        let kind = kind.unwrap_or_default();
                        writeln!(head, "form.append({name}, await openAsBlob({path}{kind}), {file});")
                    }
                    (Content::Text(text), Some(kind)) => {
                        writeln!(head, "form.append({name}, new Blob([{}]{kind}));", quoted(text))
                    }
                    (Content::Text(text), None) => writeln!(head, "form.append({name}, {});", quoted(text)),
                };
            }
            head += "\n";
            fields += "  body: form,\n";
        }
    }
    let url = quoted(&sketch.url);
    format!(
        "{head}const response = await fetch({url}, {{\n{fields}}});\n\nconsole.log(response.status, await response.text());"
    )
}

fn python(sketch: &Sketch) -> String {
    let literal = |text: &str| match has_lines(text) && !text.ends_with('"') {
        true => format!("\"\"\"{}\"\"\"", text.replace('\\', "\\\\").replace("\"\"\"", "\\\"\\\"\\\"")),
        false => quoted(text),
    };
    let mut out = format!(
        "import requests\n\nresponse = requests.request(\n    {},\n    {},\n",
        quoted(&sketch.method),
        quoted(&sketch.url)
    );
    if !sketch.headers.is_empty() {
        out += "    headers={\n";
        for (name, value) in &sketch.headers {
            let _ = writeln!(out, "        {}: {},", quoted(name), quoted(value));
        }
        out += "    },\n";
    }
    match &sketch.body {
        Body::None => {}
        Body::Text(text) => {
            let _ = writeln!(out, "    data={}.encode(),", literal(text));
        }
        Body::Form(rows) => {
            out += "    data=[\n";
            for (name, value) in rows {
                let _ = writeln!(out, "        ({}, {}),", quoted(name), quoted(value));
            }
            out += "    ],\n";
        }
        Body::File(path) => {
            let _ = writeln!(out, "    data=open({}, \"rb\"),", quoted(path));
        }
        Body::Parts(parts) => {
            out += "    files=[\n";
            for part in parts {
                let kind = part.content_type.as_ref().map(|kind| format!(", {}", quoted(kind))).unwrap_or_default();
                let content = match &part.content {
                    Content::File(path) => {
                        format!("{}, open({}, \"rb\")", quoted(file_name(path)), quoted(path))
                    }
                    Content::Text(text) => format!("None, {}", quoted(text)),
                };
                let _ = writeln!(out, "        ({}, ({content}{kind})),", quoted(&part.name));
            }
            out += "    ],\n";
        }
    }
    if !sketch.follows {
        out += "    allow_redirects=False,\n";
    }
    out + ")\n\nprint(response.status_code, response.text)"
}

fn go(sketch: &Sketch) -> String {
    let literal = |text: &str| match has_lines(text) && !text.contains('`') {
        true => format!("`{text}`"),
        false => quoted(text),
    };
    let check = "\tif err != nil {\n\t\tpanic(err)\n\t}\n";
    let (mut imports, mut body, mut name) = (vec!["fmt", "io", "net/http"], String::new(), "nil");
    match (&sketch.body, sketch.plain_body()) {
        (Body::None, _) => {}
        (_, Some(text)) => {
            imports.push("strings");
            (body, name) = (format!("\tbody := strings.NewReader({})\n", literal(&text)), "body");
        }
        (Body::File(path), _) => {
            imports.push("os");
            body = format!("\tbody, err := os.Open({})\n{check}\tdefer body.Close()\n", quoted(path));
            name = "body";
        }
        _ => {
            imports.push("bytes");
            body += "\tvar body bytes.Buffer\n";
            let mut is_first = true;
            for chunk in sketch.chunks().into_iter().flatten() {
                let _ = match chunk {
                    Content::Text(text) => writeln!(body, "\tbody.WriteString({})", quoted(&text)),
                    Content::File(path) => {
                        let sign = if is_first { ":=" } else { "=" };
                        is_first = false;
                        writeln!(body, "\tfile, err {sign} os.ReadFile({})\n{check}\tbody.Write(file)", quoted(&path))
                    }
                };
            }
            if !is_first {
                imports.push("os");
            }
            name = "&body";
        }
    }
    imports.sort_unstable();
    let imports: String = imports.iter().map(|one| format!("\t\"{one}\"\n")).collect();
    let mut out = format!("package main\n\nimport (\n{imports})\n\nfunc main() {{\n{body}");
    let (method, url) = (quoted(&sketch.method), quoted(&sketch.url));
    let _ = write!(out, "\trequest, err := http.NewRequest({method}, {url}, {name})\n{check}");
    for (name, value) in sketch.all_headers() {
        let _ = match name.eq_ignore_ascii_case("host") {
            true => writeln!(out, "\trequest.Host = {}", quoted(&value)),
            false => writeln!(out, "\trequest.Header.Set({}, {})", quoted(&name), quoted(&value)),
        };
    }
    let client = if sketch.follows {
        "http.DefaultClient"
    } else {
        out +=
            "\tclient := &http.Client{\n\t\tCheckRedirect: func(*http.Request, []*http.Request) error {\n\t\t\treturn \
                http.ErrUseLastResponse\n\t\t},\n\t}\n";
        "client"
    };
    let _ = write!(
        out,
        "\n\tresponse, err := {client}.Do(request)\n{check}\tdefer response.Body.Close()\n\tanswer, err := \
         io.ReadAll(response.Body)\n{check}\tfmt.Println(response.StatusCode, string(answer))\n}}"
    );
    out
}

fn rust(sketch: &Sketch) -> String {
    let literal = |text: &str| {
        if !has_lines(text) {
            return format!("{text:?}");
        }
        let marks = (1..).map(|count| "#".repeat(count)).find(|marks| !text.contains(&format!("\"{marks}")));
        let marks = marks.unwrap_or_default();
        format!("r{marks}\"{text}\"{marks}")
    };
    let (mut head, mut calls) = (String::new(), String::new());
    let mut feature = "";
    for (name, value) in &sketch.headers {
        let _ = writeln!(calls, "        .header({name:?}, {value:?})");
    }
    match (&sketch.body, sketch.plain_body()) {
        (Body::None, _) => {}
        (_, Some(text)) => {
            let _ = writeln!(calls, "        .body({})", literal(&text));
        }
        (Body::File(path), _) => {
            let _ = writeln!(calls, "        .body(std::fs::File::open({path:?})?)");
        }
        (Body::Parts(parts), _) => {
            feature = ", \"multipart\"";
            head += "    let form = Form::new()";
            for part in parts {
                let kind = part.content_type.as_ref().map(|kind| format!(".mime_str({kind:?})?")).unwrap_or_default();
                let content = match &part.content {
                    Content::File(path) => format!("Part::file({path:?})?"),
                    Content::Text(text) => format!("Part::text({text:?})"),
                };
                let _ = write!(head, "\n        .part({:?}, {content}{kind})", part.name);
            }
            head += ";\n";
            calls += "        .multipart(form)\n";
        }
        _ => {}
    }
    let client = if sketch.follows {
        "reqwest::blocking::Client::new()".to_string()
    } else {
        "reqwest::blocking::Client::builder()\n        .redirect(reqwest::redirect::Policy::none())\n        .build()?"
            .to_string()
    };
    let import = if feature.is_empty() { "" } else { "use reqwest::blocking::multipart::{Form, Part};\n\n" };
    format!(
        "// reqwest = {{ version = \"0.12\", features = [\"blocking\"{feature}] }}\n{import}fn main() -> Result<(), \
         Box<dyn std::error::Error>> {{\n{head}    let response = {client}\n        .request({:?}.parse()?, {:?})\n{calls}        \
         .send()?;\n\n    println!(\"{{}} {{}}\", response.status(), response.text()?);\n    Ok(())\n}}",
        sketch.method, sketch.url
    )
}

fn java(sketch: &Sketch) -> String {
    // One text for each line of the body.
    let literal = |text: &str| {
        let lines: Vec<String> = text.split_inclusive('\n').map(quoted).collect();
        if lines.is_empty() {
            "\"\"".into()
        } else {
            lines.join("\n            + ")
        }
    };
    let (mut imports, mut body) = (vec!["java.net.URI", "java.net.http.*"], String::new());
    let publisher = match (&sketch.body, sketch.plain_body()) {
        (Body::None, _) => "HttpRequest.BodyPublishers.noBody()".to_string(),
        (_, Some(text)) => {
            let _ = writeln!(body, "        var body = {};", literal(&text));
            "HttpRequest.BodyPublishers.ofString(body)".into()
        }
        (Body::File(path), _) => {
            imports.push("java.nio.file.Path");
            format!("HttpRequest.BodyPublishers.ofFile(Path.of({}))", quoted(path))
        }
        _ => {
            imports.extend(["java.io.ByteArrayOutputStream", "java.nio.charset.StandardCharsets"]);
            body += "        var body = new ByteArrayOutputStream();\n";
            for chunk in sketch.chunks().into_iter().flatten() {
                let _ = match chunk {
                    Content::Text(text) => {
                        let text = quoted(&text);
                        writeln!(body, "        body.write({text}.getBytes(StandardCharsets.UTF_8));")
                    }
                    Content::File(path) => {
                        for import in ["java.nio.file.Files", "java.nio.file.Path"] {
                            if !imports.contains(&import) {
                                imports.push(import);
                            }
                        }
                        writeln!(body, "        body.write(Files.readAllBytes(Path.of({})));", quoted(&path))
                    }
                };
            }
            "HttpRequest.BodyPublishers.ofByteArray(body.toByteArray())".into()
        }
    };
    imports.sort_unstable();
    let imports: String = imports.iter().map(|one| format!("import {one};\n")).collect();
    let mut calls = String::new();
    for (name, value) in sketch.all_headers() {
        let _ = writeln!(calls, "            .header({}, {})", quoted(&name), quoted(&value));
    }
    let redirects = if sketch.follows { "NORMAL" } else { "NEVER" };
    format!(
        "{imports}\npublic class Main {{\n    public static void main(String[] args) throws Exception {{\n{body}        var \
         request = HttpRequest.newBuilder(URI.create({}))\n{calls}            .method({}, {publisher})\n            \
         .build();\n        var client = HttpClient.newBuilder().followRedirects(HttpClient.Redirect.{redirects}).build();\n        \
         var response = client.send(request, HttpResponse.BodyHandlers.ofString());\n        \
         System.out.println(response.statusCode() + \" \" + response.body());\n    }}\n}}",
        quoted(&sketch.url),
        quoted(&sketch.method)
    )
}

fn csharp(sketch: &Sketch) -> String {
    let literal = |text: &str| match has_lines(text) {
        true => format!("@\"{}\"", text.replace('"', "\"\"")),
        false => quoted(text),
    };
    let mut out = String::from("using System.Net.Http.Headers;\n\n");
    if sketch.follows {
        out += "using var client = new HttpClient();\n";
    } else {
        out += "using var client = new HttpClient(new HttpClientHandler { AllowAutoRedirect = false });\n";
    }
    let _ = writeln!(
        out,
        "using var request = new HttpRequestMessage(new HttpMethod({}), {});",
        quoted(&sketch.method),
        quoted(&sketch.url)
    );
    // Headers about the body belong to the body here.
    let is_about_body = |name: &str| name.to_lowercase().starts_with("content-");
    for (name, value) in sketch.headers.iter().filter(|(name, _)| !is_about_body(name)) {
        let _ = writeln!(out, "request.Headers.TryAddWithoutValidation({}, {});", quoted(name), quoted(value));
    }
    match (&sketch.body, sketch.plain_body()) {
        (Body::None, _) => {}
        (_, Some(text)) => {
            let _ = writeln!(out, "request.Content = new StringContent({});", literal(&text));
        }
        (Body::File(path), _) => {
            let _ = writeln!(out, "request.Content = new StreamContent(File.OpenRead({}));", quoted(path));
        }
        (Body::Parts(parts), _) => {
            out += "var form = new MultipartFormDataContent();\n";
            for (number, part) in parts.iter().enumerate() {
                let (content, file) = match &part.content {
                    Content::File(path) => (
                        format!("new StreamContent(File.OpenRead({}))", quoted(path)),
                        format!(", {}", quoted(file_name(path))),
                    ),
                    Content::Text(text) => (format!("new StringContent({})", quoted(text)), String::new()),
                };
                let name = format!("part{}", number + 1);
                let _ = writeln!(out, "var {name} = {content};");
                let kind = match &part.content_type {
                    Some(kind) => format!("MediaTypeHeaderValue.Parse({})", quoted(kind)),
                    None => "null".into(),
                };
                let _ = writeln!(out, "{name}.Headers.ContentType = {kind};");
                let _ = writeln!(out, "form.Add({name}, {}{file});", quoted(&part.name));
            }
            out += "request.Content = form;\n";
        }
        _ => {}
    }
    if sketch.body != Body::None {
        for (name, value) in sketch.headers.iter().filter(|(name, _)| is_about_body(name)) {
            let name = quoted(name);
            let _ = writeln!(out, "request.Content.Headers.Remove({name});");
            let _ = writeln!(out, "request.Content.Headers.TryAddWithoutValidation({name}, {});", quoted(value));
        }
    }
    out + "\nusing var response = await client.SendAsync(request);\nConsole.WriteLine($\"{(int)response.StatusCode} {await \
           response.Content.ReadAsStringAsync()}\");"
}

fn php(sketch: &Sketch) -> String {
    let mut options = format!("    CURLOPT_CUSTOMREQUEST => {},\n", single(&sketch.method));
    if sketch.method == "HEAD" {
        options += "    CURLOPT_NOBODY => true,\n";
    }
    let headers = sketch.all_headers();
    if !headers.is_empty() {
        options += "    CURLOPT_HTTPHEADER => [\n";
        for (name, value) in headers {
            let line = if value.is_empty() { format!("{name};") } else { format!("{name}: {value}") };
            let _ = writeln!(options, "        {},", single(&line));
        }
        options += "    ],\n";
    }
    let chunk = |chunk: &Content| match chunk {
        Content::Text(text) => quoted_php(text),
        Content::File(path) => format!("file_get_contents({})", single(path)),
    };
    let body = match (sketch.plain_body(), &sketch.body) {
        (Some(text), _) => Some(single(&text)),
        (None, Body::File(path)) => Some(chunk(&Content::File(path.clone()))),
        _ => sketch.chunks().map(|chunks| chunks.iter().map(chunk).collect::<Vec<_>>().join("\n        . ")),
    };
    if let Some(body) = body {
        let _ = writeln!(options, "    CURLOPT_POSTFIELDS => {body},");
    }
    if sketch.follows {
        options += "    CURLOPT_FOLLOWLOCATION => true,\n";
    }
    format!(
        "<?php\n\n$curl = curl_init({});\ncurl_setopt_array($curl, [\n{options}    CURLOPT_RETURNTRANSFER => \
         true,\n]);\n$body = curl_exec($curl);\nif ($body === false) {{\n    exit(curl_error($curl));\n}}\necho \
         curl_getinfo($curl, CURLINFO_RESPONSE_CODE), ' ', $body, PHP_EOL;",
        single(&sketch.url)
    )
}

/// A text in double quotes. A dollar sign would begin a variable.
fn quoted_php(text: &str) -> String {
    quoted(text).replace('$', "\\$")
}

fn ruby(sketch: &Sketch) -> String {
    // `#{` would begin an expression.
    let escaped = |text: &str| quoted(text).replace('#', "\\#");
    let chunk = |chunk: &Content| match chunk {
        Content::Text(text) => escaped(text),
        Content::File(path) => format!("File.binread({})", single(path)),
    };
    let has_body = if sketch.body == Body::None { "false" } else { "true" };
    let has_answer = if sketch.method == "HEAD" { "false" } else { "true" };
    let mut out = format!(
        "require \"net/http\"\n\nuri = URI({})\nrequest = Net::HTTPGenericRequest.new({}, {has_body}, {has_answer}, uri)\n",
        single(&sketch.url),
        single(&sketch.method)
    );
    for (name, value) in sketch.all_headers() {
        let _ = writeln!(out, "request[{}] = {}", single(&name), single(&value));
    }
    match (sketch.plain_body(), &sketch.body) {
        (Some(text), _) => {
            // The language reads the end of a line as `\n`, whatever the file has.
            let text = if text.contains('\r') { escaped(&text) } else { single(&text) };
            let _ = writeln!(out, "request.body = {text}");
        }
        (None, Body::File(path)) => {
            let _ = writeln!(out, "request.body = {}", chunk(&Content::File(path.clone())));
        }
        _ => {
            for (number, one) in sketch.chunks().into_iter().flatten().enumerate() {
                let sign = if number == 0 { "request.body = \"\".b\nrequest.body <<" } else { "request.body <<" };
                let binary = if matches!(one, Content::Text(_)) { ".b" } else { "" };
                let _ = writeln!(out, "{sign} {}{binary}", chunk(&one));
            }
        }
    }
    out + "\nresponse = Net::HTTP.start(uri.host, uri.port, use_ssl: uri.scheme == \"https\") do |http|\n  \
           http.request(request)\nend\nputs \"#{response.code} #{response.body}\""
}

fn powershell(sketch: &Sketch) -> String {
    let literal = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let mut out = String::from("$request = @{\n");
    let _ = writeln!(out, "    Uri = {}", literal(&sketch.url));
    // The other parameter only takes the methods that everybody knows.
    let is_known = ["GET", "HEAD", "POST", "PUT", "DELETE", "TRACE", "OPTIONS", "PATCH"];
    let name = if is_known.contains(&sketch.method.as_str()) { "Method" } else { "CustomMethod" };
    let _ = writeln!(out, "    {name} = {}", literal(&sketch.method));
    let is_type = |name: &str| name.eq_ignore_ascii_case("content-type");
    let headers: Vec<_> = sketch.headers.iter().filter(|(name, _)| !is_type(name)).collect();
    if !headers.is_empty() {
        out += "    Headers = @{\n";
        for (name, value) in headers {
            let _ = writeln!(out, "        {} = {}", literal(name), literal(value));
        }
        out += "    }\n";
    }
    let kind = sketch.content_type();
    if !kind.is_empty() && sketch.body != Body::None {
        let _ = writeln!(out, "    ContentType = {}", literal(kind));
    }
    match (sketch.plain_body(), &sketch.body) {
        (Some(text), _) => {
            let _ = writeln!(out, "    Body = [Text.Encoding]::UTF8.GetBytes({})", literal(&text));
        }
        (None, Body::File(path)) => {
            let _ = writeln!(out, "    InFile = {}", literal(path));
        }
        (None, Body::Parts(parts)) => {
            // One name can have several values.
            let mut fields: Vec<(&str, Vec<String>)> = Vec::new();
            for part in parts {
                let value = match &part.content {
                    Content::Text(text) => literal(text),
                    Content::File(path) => format!("(Get-Item {})", literal(path)),
                };
                match fields.iter_mut().find(|(name, _)| *name == part.name) {
                    Some((_, values)) => values.push(value),
                    None => fields.push((&part.name, vec![value])),
                }
            }
            out += "    Form = [ordered]@{\n";
            for (name, values) in fields {
                let _ = writeln!(out, "        {} = {}", literal(name), values.join(", "));
            }
            out += "    }\n";
        }
        _ => {}
    }
    if !sketch.follows {
        out += "    MaximumRedirection = 0\n";
    }
    // `Content` is a list of numbers when the answer does not say what it is.
    out + "    SkipHttpErrorCheck = $true\n}\n$response = Invoke-WebRequest @request\n$body = \
           [Text.Encoding]::UTF8.GetString($response.RawContentStream.ToArray())\n\"$($response.StatusCode) $body\""
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sketch(body: Body) -> Sketch {
        Sketch {
            method: "POST".into(),
            url: "http://localhost/a?b=c".into(),
            headers: vec![("Accept".into(), "it's".into())],
            body,
            follows: true,
            ..Sketch::default()
        }
    }

    #[test]
    fn curl_gets_what_it_needs_and_no_more() {
        let code = sketch(Body::Text("{\"a\": 'b'}".into())).write(Target::Curl);
        assert_eq!(
            code,
            "curl 'http://localhost/a?b=c' \\\n  --location \\\n  --header 'Accept: it'\\''s' \\\n  --data-raw '{\"a\": \
             '\\''b'\\''}'"
        );
        let mut plain = Sketch { method: "GET".into(), url: "http://localhost/".into(), ..Sketch::default() };
        assert_eq!(plain.write(Target::Curl), "curl 'http://localhost/'");
        plain.login = Some(Login { way: "digest", user: "me".into(), password: "x".into() });
        assert!(plain.write(Target::Curl).contains("--digest --user 'me:x'"));
        assert_eq!(plain.remarks(Target::Curl), Vec::<String>::new());
        assert_eq!(plain.remarks(Target::Python).len(), 1);
    }

    #[test]
    fn every_language_writes_every_body() {
        let part = |content, kind: Option<&str>| Part { name: "p".into(), content, content_type: kind.map(Into::into) };
        let bodies = [
            Body::None,
            Body::Text("one\n\"two\" `three` ${four} #{five} \\ 'six' $seven".into()),
            Body::Form(vec![("a b".into(), "c&d".into())]),
            Body::File("a.bin".into()),
            Body::Parts(vec![
                part(Content::Text("x".into()), None),
                part(Content::Text("{}".into()), Some("application/json")),
                part(Content::File("dir/a.png".into()), None),
                part(Content::File("b.png".into()), Some("image/png")),
            ]),
        ];
        for body in bodies {
            for (target, name, id) in Target::ALL {
                let code = sketch(body.clone()).write(target);
                assert!(code.len() > 20 && !code.ends_with('\n'), "{name}:\n{code}");
                assert_eq!(Target::named(id), target);
                assert_eq!(target.id(), id);
            }
        }
    }

    #[test]
    fn a_prepared_request_becomes_a_sketch() {
        let prepared = json!({
            "method": "post", "url": "{{host}}/users/:id/x?a=:id", "mode": "graphql",
            "headers": {"content-type": "application/json", "X-None": null},
            "pathParams": [{"name": "id", "value": "7", "enabled": true}],
            "data": {"query": "{ a }", "variables": "{\"n\": 1}"},
            "basicAuth": {"username": "u", "password": "p"},
        });
        let sketch = Sketch::new(&prepared, &json!({}), None);
        assert_eq!((sketch.method.as_str(), sketch.url.as_str()), ("POST", "{{host}}/users/7/x?a=:id"));
        assert_eq!(
            sketch.headers,
            [("Content-Type".into(), "application/json".into()), ("Authorization".into(), "Basic dTpw".into())]
        );
        let Body::Text(text) = &sketch.body else { panic!("{:?}", sketch.body) };
        assert_eq!(serde_json::from_str::<Value>(text).unwrap(), json!({"query": "{ a }", "variables": {"n": 1}}));
    }

    #[test]
    fn a_token_goes_where_it_belongs() {
        let mut prepared = json!({
            "method": "GET", "url": "http://localhost/?a=1", "headers": {},
            "oauth2": {"tokenPlacement": "header", "tokenHeaderPrefix": "Bearer"},
        });
        let sketch = Sketch::new(&prepared, &json!({}), Some("t k"));
        assert_eq!(sketch.headers, [("Authorization".into(), "Bearer t k".into())]);
        assert_eq!(Sketch::new(&prepared, &json!({}), None).notes.len(), 1);
        prepared["oauth2"] = json!({"tokenPlacement": "url", "tokenQueryKey": "key"});
        assert_eq!(Sketch::new(&prepared, &json!({}), Some("t k")).url, "http://localhost/?a=1&key=t%20k");
    }
}
