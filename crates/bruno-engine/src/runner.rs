//! Runs one request from start to finish: scripts, sending, variables, assertions and tests.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::Url;

use crate::address::{boundary, encode_component, encode_url, form_encode, has_scheme, media_type};
use crate::collection::{Collection, Item};
use crate::cookies::Jar;
use crate::error_format::{self, Kind};
use crate::http::{outgoing_headers, Call, Identity, Proxy, Transport};
use crate::interpolate::{interpolate, interpolate_value, prompt_variables, Vars};
use crate::persist::{self, EnvFile};
use crate::prepare::{as_binary, content_type, fill_variables, header_name, prepare, resolve, Scopes};
use crate::script::{self, Evaluator, Host, Outcome};
use crate::send::{multipart, save_cookies, Failure, Redirects, Sender, USER_AGENT};
use crate::{assertions, auth, style};

#[derive(Default)]
pub struct Options {
    pub insecure: bool,
    pub ca_file: Option<PathBuf>,
    pub ignore_truststore: bool,
    pub disable_cookies: bool,
    pub no_proxy: bool,
    /// Proxies from the environment: for http, for https, and the no_proxy list.
    pub system_proxy: Option<(Option<String>, Option<String>, String)>,
    pub safe: bool,
}

pub struct Runner {
    pub collection: Collection,
    pub scopes: Scopes,
    pub options: Options,
    pub env_file: Option<EnvFile>,
    pub global_env_file: Option<EnvFile>,
    cookies: Rc<RefCell<Jar>>,
    tokens: auth::TokenStore,
}

/// Lists of test results collected along the way.
#[derive(Default, Clone)]
struct Tests {
    before: Vec<Value>,
    after: Vec<Value>,
    own: Vec<Value>,
    assertions: Vec<Value>,
}

/// What scripts asked the run to do next.
#[derive(Default)]
struct Flow {
    next: Option<Value>,
    stop: bool,
}

pub fn strip_extension(path: &str) -> String {
    match path.rfind('.') {
        Some(at) if at + 1 < path.len() && !path[at..].contains('/') => path[..at].into(),
        _ => path.into(),
    }
}

fn is_empty_response() -> Value {
    json!({"status": "error", "statusText": null, "headers": null, "data": null, "url": null, "responseTime": 0, "duration": 0, "size": 0})
}

fn shown_request(r: &Value) -> Value {
    let mut out = json!({"method": r["method"], "url": r["url"], "headers": r["headers"]});
    if let Some(data) = r.get("data") {
        out["data"] = data.clone();
    }
    out
}

/// Requests over protocols the command line cannot run.
pub fn unsupported(item: &Item) -> bool {
    matches!(item.kind(), "ws-request" | "grpc-request")
}

fn log_results(results: &[Value], title: &str) {
    if results.is_empty() {
        return;
    }
    println!("{}", style::dim(title));
    for r in results {
        let get = |k: &str| js::get_str(r, k).filter(|s| !s.is_empty());
        let message = get("description").map_or_else(
            || format!("{}: {}", get("lhsExpr").unwrap_or("undefined"), r.get("rhsExpr").map_or("undefined".into(), js::to_string)),
            str::to_string,
        );
        if get("status") == Some("pass") {
            println!("{}{}", style::green("   ✓ "), style::dim(message));
        } else {
            println!("{}{}", style::red("   ✕ "), style::red(message));
            if let Some(error) = get("error") {
                println!("{}", style::red(format!("      {error}")));
            }
        }
    }
}

impl Runner {
    pub fn new(collection: Collection, scopes: Scopes, options: Options) -> Self {
        Runner { collection, scopes, options, env_file: None, global_env_file: None, cookies: Rc::default(), tokens: Default::default() }
    }

    /// Runs one request and prints its progress. The result is the entry for the report.
    pub fn run(&mut self, item: &Item) -> Value {
        let shown = self.collection.relative(&item.path);
        self.attempt(item, &shown).unwrap_or_else(|message| {
            println!("{}{}", style::red(strip_extension(&shown)), style::dim(format!(" ({message})")));
            json!({
                "test": {"filename": shown},
                "request": {"method": null, "url": null, "headers": null, "data": null},
                "response": is_empty_response(),
                "status": "error", "error": message,
                "assertionResults": [], "testResults": [], "preRequestTestResults": [], "postResponseTestResults": [],
            })
        })
    }

    /// `bru.runRequest`: the response of another request, run with the caller's variables.
    fn nested(&mut self, path: &str, state: &Value) -> Result<(Value, Value), String> {
        let extension = format!(".{}", self.collection.format.extension());
        let mut file = script::normalize(&self.collection.path, &[path.trim_start_matches('/')]).to_string_lossy().into_owned();
        if !file.ends_with(&extension) {
            file += &extension;
        }
        let item = self.collection.tree_path(file.as_ref()).pop().filter(|i| !i.folder);
        let Some(item) = item else { return Ok((json!({}), state.clone())) };
        if unsupported(&item) {
            return Ok((json!({"status": "skipped"}), state.clone()));
        }
        self.take_scopes(state);
        let response = self.run(&item)["response"].take();
        let mut state = state.clone();
        state["env"] = self.scopes.env.clone().into();
        state["runtime"] = self.scopes.runtime.clone().into();
        state["global"] = self.scopes.global.clone().into();
        Ok((response, state))
    }

    fn take_scopes(&mut self, state: &Value) {
        let map = |k: &str| state.get(k).and_then(Value::as_object).cloned().unwrap_or_default();
        self.scopes.env = map("env");
        self.scopes.runtime = map("runtime");
        self.scopes.global = map("global");
    }

    fn state(&self, request: &Value, response: Option<&Value>, assertions: Value) -> Value {
        let map = |k: &str| request.get(k).filter(|v| v.is_object()).cloned().unwrap_or_else(|| json!({}));
        let mut state = json!({
            "env": self.scopes.env, "runtime": self.scopes.runtime, "global": self.scopes.global,
            "collection": map("collectionVariables"), "folder": map("folderVariables"), "request": map("requestVariables"),
            "oauth2": map("oauth2CredentialVariables"), "prompt": {}, "process": self.scopes.process,
            "cwd": self.collection.path.to_string_lossy(),
            "globalName": self.scopes.global.get("__name__"),
            "collectionName": self.collection.config.get("name"),
            "safe": self.options.safe,
            "requestUrl": request.get("url"),
            "req": request,
            "assertionResults": assertions, "results": [], "resets": [],
        });
        if let Some(response) = response {
            state["res"] = response.clone();
        }
        state
    }

    /// Runs a script and takes over everything it changed.
    fn script(&mut self, code: &str, item: &Item, request: &mut Value, response: Option<&mut Value>, assertions: Value, flow: &mut Flow) -> Outcome {
        let state = self.state(request, response.as_deref(), assertions);
        let vars = self.scopes.combined(request);
        let (cwd, cookies, transport) = (self.collection.path.clone(), self.cookies.clone(), self.transport(&vars));
        let file = item.path.to_string_lossy().into_owned();
        let outcome = {
            let mut run_request = |path: &str, state: &Value| self.nested(path, state);
            script::run(code, &file, &state, Host { cwd, cookies, transport, run_request: &mut run_request })
        };
        let state = &outcome.state;
        self.take_scopes(state);
        if let Some(changed) = state.get("req") {
            *request = changed.clone();
        }
        request["collectionVariables"] = state["collection"].clone();
        if let (Some(old), Some(new)) = (response, state.get("res")) {
            *old = new.clone();
        }
        for id in state.get("resets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            self.tokens.remove(id);
        }
        if let Some(next) = state.get("nextRequest") {
            flow.next = Some(next.clone());
        }
        flow.stop |= state.get("stopExecution").is_some_and(js::truthy);
        if let Err(message) = self.persist(state) {
            eprintln!("{}", style::yellow(format!("Warning: failed to persist variable updates: {message}")));
        }
        outcome
    }

    fn persist(&mut self, state: &Value) -> Result<(), String> {
        let dirty = |k: &str| js::get(state, &format!("dirty.{k}")).is_some_and(js::truthy);
        if let Some(file) = self.env_file.as_ref().filter(|_| dirty("env")) {
            persist::save_environment(file, &self.scopes.env)?;
        }
        if let Some(file) = self.global_env_file.as_ref().filter(|_| dirty("global")) {
            persist::save_environment(file, &self.scopes.global)?;
        }
        if let Some(vars) = state["collection"].as_object().filter(|_| dirty("collection")) {
            persist::save_collection(&mut self.collection, vars)?;
        }
        Ok(())
    }

    fn report_script_error(&self, outcome: &Outcome, shown: &str, label: &str, kind: Kind, request: &Value) -> Option<String> {
        let error = outcome.error.as_ref()?;
        let meta = match kind {
            Kind::PreRequest => js::get(request, "script.reqMetadata"),
            Kind::PostResponse => js::get(request, "script.resMetadata"),
            Kind::Test => request.get("testsMetadata"),
        };
        eprintln!("{}", style::red(format!("[{shown}] {label} script error:")));
        println!("\n{}\n", error_format::format(error, shown, kind, meta.unwrap_or(&Value::Null)));
        let fallback = || format!("An error occurred while executing the {} script.", label.to_lowercase());
        Some(Some(error.message.clone()).filter(|m| !m.is_empty()).unwrap_or_else(fallback))
    }

    fn transport(&self, vars: &Vars) -> Transport {
        let config = &self.collection.config;
        let fill = |v: Option<&Value>| interpolate(v.and_then(Value::as_str).unwrap_or_default(), vars, false);
        let certs = js::get(config, "clientCertificates.certs").and_then(Value::as_array);
        let identities = certs.into_iter().flatten().filter(|c| !c.get("disabled").is_some_and(js::truthy)).filter_map(|c| {
            let domain = Some(fill(c.get("domain"))).filter(|d| !d.is_empty())?;
            let file = |k: &str| Some(resolve(&self.collection.path, &fill(c.get(k))));
            let passphrase = fill(c.get("passphrase"));
            let identity = match js::get_str(c, "type").filter(|t| !t.is_empty()).unwrap_or("cert") {
                "pfx" => Identity { pfx: file("pfxFilePath"), passphrase, ..Default::default() },
                _ => Identity { cert: file("certFilePath"), key: file("keyFilePath"), passphrase, ..Default::default() },
            };
            Some((domain, identity))
        });
        let (proxy, system) = self.proxy(vars);
        Transport {
            insecure: self.options.insecure,
            ca_file: self.options.ca_file.clone().filter(|_| !self.options.insecure),
            ignore_truststore: self.options.ignore_truststore,
            identity: None,
            identities: identities.collect(),
            proxy,
            system: if system { self.options.system_proxy.clone() } else { None },
        }
    }

    /// The collection's proxy, or whether the one from the environment applies.
    fn proxy(&self, vars: &Vars) -> (Option<Proxy>, bool) {
        let mut config = self.collection.config.get("proxy").cloned().unwrap_or_default();
        interpolate_value(&mut config, vars);
        let (disabled, inherit, data) = match config.get("enabled") {
            Some(enabled) => (*enabled == false, *enabled != true, config.clone()),
            None => (
                config.get("disabled").is_some_and(js::truthy),
                config.get("inherit").is_none_or(js::truthy),
                config.get("config").cloned().unwrap_or_default(),
            ),
        };
        if self.options.no_proxy || disabled {
            return (None, false);
        }
        if inherit {
            return (None, true);
        }
        let get = |k: &str| js::get(&data, k).filter(|v| !v.is_null()).map(js::to_string).unwrap_or_default();
        let auth_off = js::get(&data, "auth.disabled").is_some_and(js::truthy) || js::get(&data, "auth.enabled") == Some(&Value::Bool(false));
        let login = if auth_off || (get("auth.username").is_empty() && get("auth.password").is_empty()) {
            String::new()
        } else {
            format!("{}:{}@", encode_component(&get("auth.username")), encode_component(&get("auth.password")))
        };
        let protocol = Some(get("protocol")).filter(|p| !p.is_empty()).unwrap_or_else(|| "http".into());
        let port = Some(get("port")).filter(|p| !p.is_empty()).map_or(String::new(), |p| format!(":{p}"));
        (Some(Proxy { uri: format!("{protocol}://{login}{}{port}", get("hostname")), bypass: get("bypassProxy") }), false)
    }

    fn prompts(&self, request: &Value) -> Vec<String> {
        let mut found = Vec::new();
        let hidden = ["vars", "collectionVariables", "folderVariables", "requestVariables", "globalEnvironmentVariables"];
        for (_, v) in request.as_object().into_iter().flatten().filter(|(k, _)| !hidden.contains(&k.as_str())) {
            prompt_variables(v, &mut found);
        }
        prompt_variables(&self.scopes.combined(request).into(), &mut found);
        let vars = self.scopes.combined(&Value::Null);
        let url = js::get_str(request, "url").unwrap_or_default();
        for cert in js::get(&self.collection.config, "clientCertificates.certs").and_then(Value::as_array).into_iter().flatten() {
            let domain = interpolate(js::get_str(cert, "domain").unwrap_or_default(), &vars, false);
            let one = Transport { identities: vec![(domain.clone(), Identity::default())], ..Default::default() };
            if !cert.get("disabled").is_some_and(js::truthy) && !domain.is_empty() && one.identity_for(url).is_some() {
                prompt_variables(cert, &mut found);
            }
        }
        found
    }

    fn attempt(&mut self, item: &Item, shown: &str) -> Result<Value, String> {
        let mut tests = Tests::default();
        let mut flow = Flow::default();
        let data = self.collection.merged(item);
        let tags = self.collection.effective_tags(item);
        let mut request = prepare(&data, &item.path, &self.collection.path, tags, &mut |line| eprintln!("{line}"))?;
        request["oauth2CredentialVariables"] = self.tokens.variables().into();

        let skipped = |request: &Value, why: &str, before: Vec<Value>, stop: bool| {
            json!({
                "test": {"filename": shown}, "request": shown_request(request),
                "response": {"status": "skipped", "statusText": why, "data": null, "responseTime": 0, "duration": 0, "size": 0},
                "error": null, "status": "skipped", "skipped": true,
                "assertionResults": [], "testResults": [], "preRequestTestResults": before, "postResponseTestResults": [],
                "shouldStopRunnerExecution": stop,
            })
        };
        let prompts = self.prompts(&request);
        if !prompts.is_empty() {
            let why = format!(
                "Prompt variables detected in request. CLI execution is not supported for requests with prompt variables. \nPrompts: {}",
                prompts.join(", ")
            );
            println!("{}{}", style::yellow(format!("{} Skipped:", strip_extension(shown))), style::dim(format!(" ({why})")));
            return Ok(skipped(&request, &why, Vec::new(), false));
        }
        request["__bruno__executionMode"] = "cli".into();

        let failed = |request: &Value, message: String, tests: &Tests, flow: Flow| {
            let mut out = json!({
                "test": {"filename": shown}, "request": shown_request(request), "response": is_empty_response(),
                "error": message, "status": "error", "assertionResults": [], "testResults": [],
                "preRequestTestResults": tests.before, "postResponseTestResults": tests.after,
            });
            if let Some(next) = flow.next {
                out["nextRequestName"] = next;
            }
            out["shouldStopRunnerExecution"] = flow.stop.into();
            out
        };
        let code = js::get_str(&request, "script.req").unwrap_or_default().to_string();
        if !code.is_empty() {
            let outcome = self.script(&code, item, &mut request, None, json!([]), &mut flow);
            tests.before = results(&outcome);
            if let Some(message) = self.report_script_error(&outcome, shown, "Pre-request", Kind::PreRequest, &request) {
                log_results(&tests.before, "Pre-Request Tests");
                return Ok(failed(&request, message, &tests, flow));
            }
            if outcome.state.get("skipRequest").is_some_and(js::truthy) {
                return Ok(skipped(&request, "request skipped via pre-request script", tests.before, flow.stop));
            }
        }

        fill_variables(&mut request, &self.scopes)?;
        if js::get_str(&request, "mode") == Some("graphql") {
            if let Some(text) = js::get_str(&request, "data.variables") {
                let parsed = serde_json::from_str::<Value>(text).map_err(|e| format!("Failed to parse GraphQL variables: {e}"))?;
                request["data"]["variables"] = js::normalize(parsed);
            }
        }
        let mut url = js::get_str(&request, "url").unwrap_or_default().to_string();
        if !has_scheme(&url) {
            url = format!("http://{url}");
        }
        if js::get(&request, "settings.encodeUrl").is_some_and(js::truthy) {
            url = encode_url(&url);
        }
        request["url"] = url.into();

        let (response, size) = match self.exchange(&mut request)? {
            Ok(sent) => sent,
            Err(message) => {
                println!("{}{}", style::red(strip_extension(shown)), style::dim(format!(" ({message})")));
                return Ok(failed(&request, message, &tests, flow));
            }
        };
        let mut response = response;
        println!(
            "{}{}",
            style::green(strip_extension(shown)),
            style::dim(format!(" ({} {}) - {} ms", response["status"], js::to_string(&response["statusText"]), response["responseTime"]))
        );
        log_results(&tests.before, "Pre-Request Tests");
        self.response_variables(&data, &request, &response)?;

        let code = js::get_str(&request, "script.res").unwrap_or_default().to_string();
        if !code.is_empty() {
            let outcome = self.script(&code, item, &mut request, Some(&mut response), Value::Null, &mut flow);
            tests.after = results(&outcome);
            if let Some(message) = self.report_script_error(&outcome, shown, "Post-response", Kind::PostResponse, &request) {
                tests.after.push(script_failure("Post-Response Script Error", &message));
            }
            log_results(&tests.after, "Post-Response Tests");
        }

        if let Some(rows) = js::get(&data, "request.assertions").and_then(Value::as_array) {
            let vars = self.scopes.combined(&request);
            let mut state = self.state(&request, Some(&response), json!([]));
            let mut names = Vars::new();
            for scope in ["global", "collection", "env", "folder", "request", "oauth2", "runtime", "process"] {
                names.extend(state[scope].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())));
            }
            tests.assertions = assertions::run(rows, &mut state, names, &vars, &self.collection.path, &self.cookies)?;
        }

        if let Some(code) = js::get_str(&request, "tests").map(str::to_string) {
            if !code.is_empty() {
                let known = Value::Array(tests.assertions.clone());
                let outcome = self.script(&code, item, &mut request, Some(&mut response), known, &mut flow);
                tests.own = results(&outcome);
                if let Some(message) = self.report_script_error(&outcome, shown, "Test", Kind::Test, &request) {
                    tests.own.push(script_failure("Test Script Error", &message));
                }
            }
            log_results(&tests.own, "Tests");
        }
        log_results(&tests.assertions, "Assertions");

        let size = if response.get("changed").is_some_and(js::truthy) {
            match &response["data"] {
                Value::Null => 0,
                Value::String(s) => s.len(),
                v => js::json_stringify(v, 0).len(),
            }
        } else {
            size
        };
        let time = response["responseTime"].clone();
        let mut out = json!({
            "test": {"filename": shown}, "request": shown_request(&request),
            "response": {
                "status": response["status"], "statusText": response["statusText"], "httpVersion": response["httpVersion"],
                "headers": response["headers"], "data": response["data"], "url": response["url"],
                "responseTime": time, "duration": time, "size": size,
            },
            "error": null, "status": "pass",
            "assertionResults": tests.assertions, "testResults": tests.own,
            "preRequestTestResults": tests.before, "postResponseTestResults": tests.after,
        });
        if let Some(next) = flow.next {
            out["nextRequestName"] = next;
        }
        out["shouldStopRunnerExecution"] = flow.stop.into();
        Ok(out)
    }

    /// `vars:post-response`: each value is an expression over the response.
    fn response_variables(&mut self, data: &Value, request: &Value, response: &Value) -> Result<(), String> {
        let rows = js::get(data, "request.vars.res").and_then(Value::as_array).into_iter().flatten();
        let rows: Vec<&Value> = rows.filter(|r| r.get("enabled").is_some_and(js::truthy)).collect();
        if rows.is_empty() {
            return Ok(());
        }
        let mut state = self.state(request, Some(response), json!([]));
        let mut names = self.scopes.env.clone();
        names.extend(self.scopes.runtime.clone());
        state["names"] = names.into();
        let evaluator = Evaluator::new(&self.collection.path, self.cookies.clone())?;
        for row in rows {
            let name = js::get_str(row, "name").unwrap_or_default();
            let value = evaluator.expression(js::get_str(row, "value").unwrap_or_default(), &state)?.value();
            if name.is_empty() {
                return Err("Creating a variable without specifying a name is not allowed.".into());
            }
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
                return Err(format!(
                    "Variable name: \"{name}\" contains invalid characters! Names must only contain alpha-numeric characters, \"-\", \"_\", \".\""
                ));
            }
            match value {
                Some(v) => {
                    state["runtime"][name] = v.clone();
                    self.scopes.runtime.insert(name.into(), v);
                }
                None => {
                    self.scopes.runtime.shift_remove(name);
                }
            }
        }
        Ok(())
    }

    /// Turns the prepared request into bytes and sends it. The inner error is a failed exchange.
    fn exchange(&mut self, request: &mut Value) -> Result<Result<(Value, usize), String>, String> {
        let url = js::get_str(request, "url").unwrap_or_default().to_string();
        let mut transport = self.transport(&self.scopes.combined(&Value::Null));
        if let Some(identity) = transport.identity_for(&url).cloned() {
            for (label, files) in [("cert/key", [&identity.cert, &identity.key]), ("pfx", [&identity.pfx, &None])] {
                let problem = files.into_iter().flatten().find_map(|f| Some(script::node_io_error(&std::fs::read(f).err()?, "open", f)));
                if let Some(problem) = problem {
                    println!("{} {}", style::red(format!("Error reading {label} file")), style::red(problem));
                    transport.identities.clear();
                }
            }
        }
        if !request["headers"].is_object() {
            request["headers"] = json!({});
        }
        if !self.options.disable_cookies {
            let line = self.cookies.borrow_mut().header(&url);
            merge_cookies(&mut request["headers"], &line);
        }
        let rows = encode_body(request)?;
        let setting = |k: &str| js::get(request, &format!("settings.{k}")).filter(|v| !v.is_null());
        let limit = setting("maxRedirects").or(request.get("maxRedirects")).and_then(Value::as_f64).filter(|n| *n >= 0.0);
        let redirects = Redirects {
            follow: setting("followRedirects").is_none_or(js::truthy),
            limit: limit.map_or(5, |n| n.ceil() as u64),
            forward_auth: setting("forwardAuthorizationHeader").is_none_or(js::truthy),
        };
        let timeout = setting("timeout").and_then(Value::as_f64).filter(|t| *t > 0.0).or(request.get("timeout").and_then(Value::as_f64));
        let timeout = timeout.filter(|t| *t > 0.0).map(|t| Duration::from_secs_f64(t / 1000.0));
        let names = |v: Option<&Value>| -> Vec<String> {
            v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
        };
        let (omit, deleted) = (names(setting("omitHeaders")), names(request.get("__headersToDelete")));

        self.fetch_token(request, &redirects);
        let take = |request: &mut Value, k: &str| request.as_object_mut().and_then(|r| r.shift_remove(k)).filter(js::truthy);
        let ntlm = take(request, "ntlmConfig");
        if let Err(e) = auth::oauth1(request, &self.collection.path) {
            return Ok(Err(format!("OAuth1 signing failed: {e}")));
        }
        let aws = take(request, "awsv4config").and_then(aws_credentials);
        let digest = take(request, "digestConfig").filter(|c| {
            println!("Digest Auth Interceptor Initialized");
            let ready = ["username", "password"].iter().all(|k| js::get_str(c, k).is_some_and(|v| !v.is_empty()));
            if !ready {
                eprintln!("Required Digest Auth fields (username/password) are not present");
            }
            ready
        });
        let edgegrid = take(request, "edgeGridConfig");

        let sender = Sender {
            transport: &transport,
            cookies: (!self.options.disable_cookies).then_some(&self.cookies),
            redirects, timeout, omit, deleted, ntlm, aws, digest, edgegrid,
        };
        let outcome = match &rows {
            // The report keeps the rows of the form; the wire gets the encoded body.
            Some(boundary) => {
                let rows = request["data"].as_array().cloned().unwrap_or_default();
                match multipart(&rows, &self.collection.path, boundary) {
                    Ok(bytes) => {
                        let mut wire = request.clone();
                        wire["data"] = crate::prepare::binary(&bytes);
                        sender.send(&wire)
                    }
                    Err(message) => Err(Failure { message, sent: Vec::new() }),
                }
            }
            None => sender.send(request),
        };
        let done = match outcome {
            Ok(done) => done,
            Err(failure) => {
                add_sent_headers(request, &failure.sent);
                return Ok(Err(failure.message));
            }
        };
        if !self.options.disable_cookies {
            save_cookies(&self.cookies, js::get_str(request, "url").unwrap_or_default(), &done.reply);
        }
        add_sent_headers(request, &done.sent);
        let reply = &done.reply;
        let raw = request.get("__brunoDisableParsingResponseJson").is_some_and(js::truthy) && (200..300).contains(&reply.status);
        let reason = if reply.reason.is_empty() { crate::http::reason(reply.status) } else { &reply.reason };
        let u = &done.url;
        let query = u.query().map_or(String::new(), |q| format!("?{q}"));
        let response = json!({
            "status": reply.status, "statusText": reason, "httpVersion": reply.version, "headers": reply.headers,
            "data": decode_body(&reply.body, reply.header("content-type").unwrap_or_default(), raw),
            "responseTime": done.millis,
            "url": format!("{}://{}{}{query}", u.scheme(), u.host_str().unwrap_or_default(), u.path()),
            "size": reply.body.len(),
        });
        Ok(Ok((response, reply.body.len())))
    }

    fn fetch_token(&mut self, request: &mut Value, redirects: &Redirects) {
        let Some(config) = request.get("oauth2").filter(|c| js::truthy(c)).cloned() else { return };
        let text = |k: &str| js::get_str(&config, k).unwrap_or_default().to_string();
        let transport = self.transport(&self.scopes.combined(request));
        let limit = if redirects.follow { redirects.limit } else { 0 };
        let mut post = |url: String, headers: Map<String, Value>, body: String| post_form(&transport, &url, headers, body, limit);
        if !text("accessTokenUrl").is_empty() || !text("refreshTokenUrl").is_empty() {
            match self.tokens.token(&config, &mut post) {
                Ok(Some(token)) if !token.is_empty() => {
                    let placement = config.get("tokenPlacement").and_then(Value::as_str).unwrap_or("header");
                    if placement == "header" {
                        request["headers"]["Authorization"] = js::trim(&format!("{} {token}", text("tokenHeaderPrefix"))).into();
                    } else if placement == "url" {
                        let key = config.get("tokenQueryKey").and_then(Value::as_str).unwrap_or("access_token");
                        match Url::parse(js::get_str(request, "url").unwrap_or_default()) {
                            Ok(mut url) => {
                                crate::address::set_query(&mut url, key, &token);
                                request["url"] = url.as_str().into();
                            }
                            Err(_) => eprintln!("Error applying OAuth2 token to URL: Invalid URL"),
                        }
                    }
                }
                Ok(_) => {}
                Err(message) => eprintln!("OAuth2 token fetch error: {message}"),
            }
        }
        request["oauth2CredentialVariables"] = self.tokens.variables().into();
        if let Some(r) = request.as_object_mut() {
            r.shift_remove("oauth2");
        }
    }
}

fn results(outcome: &Outcome) -> Vec<Value> {
    outcome.state.get("results").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn script_failure(title: &str, message: &str) -> Value {
    json!({"status": "fail", "description": title, "error": message, "isScriptError": true})
}

/// Adds the headers that went over the wire but are not part of the request.
fn add_sent_headers(request: &mut Value, sent: &[(String, String)]) {
    let Some(own) = request["headers"].as_object_mut() else { return };
    let own = std::mem::take(own);
    let mut all: Map<String, Value> = Map::new();
    for (k, v) in sent.iter().filter(|(k, _)| header_name(&own, k).is_none()) {
        all.insert(k.clone(), v.clone().into());
    }
    all.extend(own);
    request["headers"] = all.into();
}

/// Lets cookies from the jar replace same-named ones in the `Cookie` header.
fn merge_cookies(headers: &mut Value, line: &str) {
    let Some(headers) = headers.as_object_mut().filter(|_| !line.is_empty()) else { return };
    let name = header_name(headers, "cookie").cloned();
    let mut all = Map::new();
    let own = name.as_ref().map(|n| js::to_string(&headers[n])).unwrap_or_default();
    for pair in own.split(';').chain(line.split(';')) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if !js::trim(k).is_empty() {
            all.insert(js::trim(k).into(), js::trim(v).into());
        }
    }
    let all = js::order_keys(all);
    let line = all.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default())).collect::<Vec<_>>().join("; ");
    headers.insert(name.unwrap_or_else(|| "Cookie".into()), line.into());
}

/// Encodes form bodies. Returns the boundary when the body is a multipart form.
fn encode_body(request: &mut Value) -> Result<Option<String>, String> {
    let kind = content_type(request);
    let media = media_type(&kind);
    let data = request.get("data").cloned().unwrap_or(Value::Null);
    if data.is_string() || as_binary(&data).is_some() {
        return Ok(None);
    }
    if media == "application/x-www-form-urlencoded" {
        let text = |v: &Value| if v.is_null() { String::new() } else { js::to_string(v) };
        let mut pairs: Vec<(&str, String)> = Vec::new();
        match &data {
            Value::Array(rows) => {
                pairs.extend(rows.iter().map(|r| (js::get_str(r, "name").unwrap_or_default(), r.get("value").map(text).unwrap_or_default())));
                request["data"] = form_encode(pairs).into();
            }
            Value::Object(fields) => {
                for (k, v) in fields {
                    match v {
                        Value::Array(all) => pairs.extend(all.iter().map(|v| (k.as_str(), text(v)))),
                        v => pairs.push((k, text(v))),
                    }
                }
                let join = |(k, v): (&str, String)| format!("{}={}", encode_component(k), encode_component(&v));
                request["data"] = pairs.into_iter().map(join).collect::<Vec<_>>().join("&").into();
            }
            _ => request["data"] = "".into(),
        }
    } else if media.starts_with("multipart/") {
        let own = boundary(&kind);
        let mark = own.clone().unwrap_or_else(|| format!("{}{}", "-".repeat(26), hex::encode(rand::random::<[u8; 12]>())));
        let full = if own.is_some() && kind != "multipart/form-data" { kind } else { format!("{kind}; boundary={mark}") };
        request["headers"]["content-type"] = full.into();
        return Ok(Some(mark));
    }
    Ok(None)
}

fn aws_credentials(mut config: Value) -> Option<Value> {
    let present = |v: &str| !v.is_empty() && v != "undefined";
    let get = |c: &Value, k: &str| js::get_str(c, k).unwrap_or_default().to_string();
    let profile = get(&config, "profileName");
    if present(&profile) {
        match auth::aws_profile(&profile) {
            Some((id, secret, token)) => {
                config["accessKeyId"] = id.into();
                config["secretAccessKey"] = secret.into();
                config["sessionToken"] = token.into();
            }
            None => eprintln!("Failed to fetch credentials from AWS profile."),
        }
    }
    let ready = present(&get(&config, "accessKeyId")) && present(&get(&config, "secretAccessKey"));
    if !ready {
        eprintln!("Required Auth Fields are not present");
    }
    ready.then_some(config)
}

/// The body as text, or as the value it holds when it is JSON.
fn decode_body(body: &[u8], content_type: &str, raw: bool) -> Value {
    let label = crate::interpolate::regex!(r#"(?i)charset=([^()<>@,;:"/\[\]?.=\s]*)"#).captures(content_type);
    let label = label.map_or(String::new(), |c| c[1].to_lowercase());
    let encoding = match label.replace(['-', '_'], "").as_str() {
        "utf16be" => encoding_rs::UTF_16BE,
        // Plain UTF-16 goes by its byte order mark.
        "utf16" if body.starts_with(&[0xfe, 0xff]) => encoding_rs::UTF_16BE,
        "utf16" | "utf16le" | "ucs2" => encoding_rs::UTF_16LE,
        _ => encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8),
    };
    let text = encoding.decode_without_bom_handling(body).0;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if raw { None } else { js::json_parse(text) }.unwrap_or_else(|| text.into())
}

fn post_form(transport: &Transport, url: &str, headers: Map<String, Value>, body: String, limit: u64) -> Result<Vec<u8>, String> {
    let (mut url, mut headers, mut body) = (Url::parse(url).map_err(|_| "Invalid URL")?, headers, Some(body.into_bytes()));
    let mut hops = 0;
    loop {
        let method = if body.is_some() { "POST" } else { "GET" };
        let call = Call {
            method: method.into(),
            url: url.to_string(),
            headers: outgoing_headers(method, &headers, body.as_deref(), &[], Some(USER_AGENT)),
            body: body.clone(),
            ..Default::default()
        };
        let sent = transport.connect(&url, None).map_err(|e| e.message)?.send(&call, &url);
        let (reply, _) = sent.map_err(|(e, _)| e.message)?;
        let next = matches!(reply.status, 301..=303 | 307 | 308).then(|| reply.header("location")).flatten().and_then(|l| url.join(l).ok());
        match next {
            Some(next) if hops < limit => {
                hops += 1;
                if reply.status <= 303 {
                    body = None;
                    headers.retain(|k, _| !k.eq_ignore_ascii_case("content-type"));
                }
                if url.origin() != next.origin() {
                    headers.retain(|k, _| !k.eq_ignore_ascii_case("authorization"));
                }
                url = next;
            }
            _ if (200..300).contains(&reply.status) => return Ok(reply.body),
            _ => return Err(format!("Request failed with status code {}", reply.status)),
        }
    }
}

