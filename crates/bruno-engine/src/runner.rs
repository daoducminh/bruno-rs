//! Runs one request from start to finish: scripts, sending, variables, assertions and tests.

use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::Url;

use crate::address::{boundary, encode_component, encode_url, form_encode, has_scheme, media_type, qs};
use crate::collection::{Collection, Item};
use crate::cookies::SharedJar;
use crate::error_format;
use crate::files::normalize;
use crate::identity::Setting;
use crate::interpolate::{interpolate_value, odd_number, placeholders, prompt_variables, Vars};
use crate::network::{Network, Proxy, SystemProxies, Transport, Trust};
use crate::persist::{self, EnvFile};
use crate::prepare::{fill_variables, no_address, prepare, Scopes};
use crate::request::{as_binary, content_type, header_name};
use crate::script::{self, Evaluator, Host, Outcome};
use crate::send::{multipart, new_boundary, save_cookies, Redirects, Sender};
use crate::watch::{Event, Phase, Purpose, Watch};
use crate::{assertions, auth, axios, style};

/// Who runs a request.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    /// The command line.
    #[default]
    Cli,
    /// An interface that sends one request.
    Standalone,
    /// An interface that runs several.
    Runner,
}

impl Mode {
    /// What scripts see as `req.getExecutionMode()`.
    fn name(self) -> &'static str {
        match self {
            Mode::Cli => "cli",
            Mode::Standalone => "standalone",
            Mode::Runner => "runner",
        }
    }
}

#[derive(Clone, Default)]
pub struct Options {
    pub mode: Mode,
    pub insecure: bool,
    pub trust: Trust,
    pub send_no_cookies: bool,
    pub store_no_cookies: bool,
    pub no_proxy: bool,
    /// Proxies from the environment: for http, for https, and the no_proxy list.
    pub system_proxy: Option<SystemProxies>,
    /// The proxy of collections without one of their own, in the form of their settings. Without this they use the
    /// one from the environment.
    pub proxy: Option<Value>,
    /// Client certificates that count after those of the collection, in the form of its settings.
    pub certificates: Vec<Value>,
    /// How many milliseconds a request may take that does not say so itself.
    pub timeout: Option<f64>,
    /// What the program calls itself to servers. Without it, it uses the name of the original.
    pub agent: Option<String>,
    pub safe: bool,
}

pub struct Runner {
    pub collection: Collection,
    pub scopes: Scopes,
    pub options: Options,
    pub env_file: Option<EnvFile>,
    pub global_env_file: Option<EnvFile>,
    pub cookies: SharedJar,
    pub tokens: auth::TokenStore,
    /// The variables of the collection after a script has changed them. The command line writes them to the file
    /// instead.
    pub changed_collection: Option<Vars>,
    pub watch: Watch,
}

/// Prints a line about the progress, unless an interface shows it.
macro_rules! say {
    ($watch:expr, $($text:tt)*) => {
        if !$watch.is_on() {
            println!($($text)*);
        }
    };
}

/// Gives an address its protocol, and encodes it if the request wants that.
fn finish_address(request: &mut Value) -> Result<(), String> {
    let mut url = js::get_str(request, "url").ok_or_else(|| no_address("indexOf"))?.to_string();
    if !has_scheme(&url) {
        url = format!("http://{url}");
    }
    if js::get(request, "settings.encodeUrl").is_some_and(js::truthy) {
        url = encode_url(&url);
    }
    request["url"] = url.into();
    Ok(())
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
    let part = |key: &str| Some((key.to_string(), r.get(key)?.clone()));
    Value::Object(["method", "url", "headers", "data"].into_iter().filter_map(part).collect())
}

/// Requests over protocols the command line cannot run.
pub fn unsupported(item: &Item) -> bool {
    matches!(item.kind(), "ws-request" | "grpc-request")
}

fn log_results(results: &[Value], title: &str, watch: &Watch) {
    if results.is_empty() || watch.is_on() {
        return;
    }
    println!("{}", style::dim(title));
    for r in results {
        let get = |k: &str| js::get_str(r, k).filter(|s| !s.is_empty());
        let message = get("description").map_or_else(
            || {
                format!(
                    "{}: {}",
                    get("lhsExpr").unwrap_or("undefined"),
                    r.get("rhsExpr").map_or("undefined".into(), js::to_string)
                )
            },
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
        Runner {
            collection,
            scopes,
            options,
            env_file: None,
            global_env_file: None,
            cookies: SharedJar::default(),
            tokens: Default::default(),
            changed_collection: None,
            watch: Watch::default(),
        }
    }

    /// Runs one request and prints its progress. The result is the entry for the report.
    pub fn run(&mut self, item: &Item) -> Value {
        let shown = self.collection.relative(&item.path);
        self.attempt(item, &shown).unwrap_or_else(|message| {
            say!(self.watch, "{}{}", style::red(strip_extension(&shown)), style::dim(format!(" ({message})")));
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
        let mut file = normalize(&self.collection.path, &[path.trim_start_matches('/')]).to_string_lossy().into_owned();
        if !file.ends_with(&extension) {
            file += &extension;
        }
        let item = self.collection.tree_path(file.as_ref()).pop().filter(|i| !i.folder);
        let Some(item) = item else { return Ok((json!({}), state.clone())) };
        if unsupported(&item) {
            return Ok((json!({"status": "skipped"}), state.clone()));
        }
        self.take_scopes(state);
        self.watch.tell(|| Event::Nested(Some(self.collection.relative(&item.path))));
        let response = self.run(&item)["response"].take();
        self.watch.tell(|| Event::Nested(None));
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
            "oauth2": map("oauth2CredentialVariables"), "prompt": self.scopes.prompt, "process": self.scopes.process,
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
    fn script(
        &mut self,
        code: &str,
        item: &Item,
        request: &mut Value,
        response: Option<&mut Value>,
        assertions: Value,
        flow: &mut Flow,
    ) -> Outcome {
        let state = self.state(request, response.as_deref(), assertions);
        let vars = self.scopes.combined(request);
        let (cwd, cookies, network) = (self.collection.path.clone(), self.cookies.clone(), self.network(&vars, false));
        let file = item.path.to_string_lossy().into_owned();
        let outcome = {
            let mut run_request = |path: &str, state: &Value| self.nested(path, state);
            script::run(code, &file, &state, Host { cwd, cookies, network, run_request: &mut run_request })
        };
        let state = &outcome.state;
        self.take_scopes(state);
        if let Some(changed) = state.get("req") {
            *request = changed.clone();
        }
        let mut collection = state["collection"].clone();
        if js::get(state, "dirty.collection").is_some_and(js::truthy) {
            // The place for the name of an environment. It is saved, but no later script sees it.
            collection.as_object_mut().map(|vars| vars.shift_remove("__name__"));
        }
        request["collectionVariables"] = collection;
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
            let warning = format!("Warning: failed to persist variable updates: {message}");
            self.watch.warn(&if self.watch.is_on() { warning } else { style::yellow(warning) });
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
            match self.options.mode {
                Mode::Cli => persist::save_collection(&mut self.collection, vars)?,
                _ => {
                    persist::set_collection(&mut self.collection.root, vars);
                    self.changed_collection = Some(vars.clone());
                }
            }
        }
        Ok(())
    }

    fn report_script_error(
        &self,
        outcome: &Outcome,
        shown: &str,
        label: &str,
        phase: Phase,
        request: &Value,
    ) -> Option<String> {
        let error = outcome.error.as_ref()?;
        let meta = match phase {
            Phase::PreRequest => js::get(request, "script.reqMetadata"),
            Phase::PostResponse => js::get(request, "script.resMetadata"),
            Phase::Tests => request.get("testsMetadata"),
        };
        let place = error_format::format(error, shown, phase, meta.unwrap_or(&Value::Null));
        let fallback = || format!("An error occurred while executing the {} script.", label.to_lowercase());
        let message = Some(error.message.clone()).filter(|m| !m.is_empty()).unwrap_or_else(fallback);
        if self.watch.is_on() {
            self.watch.tell(|| Event::ScriptFailed { phase, message: message.clone(), place });
        } else {
            eprintln!("{}", style::red(format!("[{shown}] {label} script error:")));
            println!("\n{place}\n");
        }
        Some(message)
    }

    /// The client certificates in the settings, with these variables, and whatever they are filled into.
    fn certificates<'a>(&'a self, vars: &'a Vars) -> impl Iterator<Item = (&'a Value, Setting)> {
        let own = js::get(&self.collection.config, "clientCertificates.certs").and_then(Value::as_array);
        let all = own.into_iter().flatten().chain(&self.options.certificates);
        let used = all.filter(|c| !c.get("disabled").is_some_and(js::truthy));
        used.map(move |c| (c, Setting(interpolate_value(c, vars))))
    }

    fn network(&self, vars: &Vars, own: bool) -> Network {
        let (proxy, system) = self.proxy(vars, own);
        let options = &self.options;
        Network {
            insecure: options.insecure,
            trust: options.trust.clone(),
            certificates: self.certificates(vars).map(|(_, setting)| setting).collect(),
            folder: self.collection.path.clone(),
            proxy,
            system: options.system_proxy.clone().filter(|_| system),
            watch: self.watch.clone(),
        }
    }

    /// The collection's proxy, or whether the one from the environment applies. `own` is for the
    /// request itself, which treats missing settings in another way than the ones around it.
    fn proxy(&self, vars: &Vars, own: bool) -> (Option<Proxy>, bool) {
        match self.proxy_in(self.collection.config.get("proxy").unwrap_or(&Value::Null), vars, own) {
            (None, true) => self.options.proxy.as_ref().map_or((None, true), |all| self.proxy_in(all, vars, own)),
            chosen => chosen,
        }
    }

    fn proxy_in(&self, raw: &Value, vars: &Vars, own: bool) -> (Option<Proxy>, bool) {
        let filled = interpolate_value(raw, vars);
        let is_old = raw.get("enabled").is_some();
        let on = |k: &str| js::get(&filled, k).is_some_and(js::truthy);
        let (disabled, inherit) = match filled.get("enabled") {
            Some(enabled) => (*enabled == false, *enabled != true),
            None => (on("disabled"), filled.get("inherit").is_none_or(js::truthy)),
        };
        if self.options.no_proxy || disabled {
            return (None, false);
        }
        if inherit {
            return (None, true);
        }
        // An old setting without a value counts as empty, a new one is the word `undefined`.
        let get = |k: &str| {
            let v = if is_old {
                js::get(&filled, k).filter(|v| js::truthy(v))
            } else {
                js::get(&filled, &format!("config.{k}"))
            };
            v.map(js::to_string)
        };
        let word = |k: &str| get(k).unwrap_or_else(|| if is_old { String::new() } else { "undefined".into() });
        let login = |k: &str| encode_component(&if own { word(k) } else { get(k).unwrap_or_default() });
        let login = match if is_old {
            js::get(&filled, "auth.enabled") == Some(&Value::Bool(false))
        } else {
            on("config.auth.disabled")
        } {
            true => String::new(),
            false => format!("{}:{}@", login("auth.username"), login("auth.password")),
        };
        let port = get("port").filter(|p| p != "null").map_or(String::new(), |p| format!(":{p}"));
        let (mut protocol, host) = (word("protocol"), word("hostname"));
        if is_old && protocol.is_empty() {
            protocol = "http".into();
        }
        let is_missing = |k: &str, v: &str| v.is_empty() || get(k).is_none_or(|v| v == "null") && !is_old;
        let uri = match !own && (is_missing("protocol", &protocol) || is_missing("hostname", &host)) {
            true => String::new(),
            false => format!("{protocol}://{login}{host}{port}"),
        };
        let bypass =
            js::get(if own { raw } else { &filled }, if is_old { "bypassProxy" } else { "config.bypassProxy" });
        let bypass = bypass.filter(|v| js::truthy(v)).map(js::to_string).unwrap_or_default();
        (Some(Proxy { uri, bypass, login: None }), false)
    }

    /// What a request asks for with `{{?name}}` before it can be sent.
    pub fn prompts_of(&self, item: &Item) -> Result<Vec<String>, String> {
        let data = self.collection.merged(item);
        self.prompts(&prepare(&data, &item.path, &self.collection.path, Vec::new(), &mut |_| {})?)
    }

    /// The request as it would be sent if no script changed it. Without `fills`, variables stay as they are written.
    pub fn outline_of(&self, item: &Item, fills: bool) -> Result<Value, String> {
        let data = self.collection.merged(item);
        let mut request = prepare(&data, &item.path, &self.collection.path, Vec::new(), &mut |_| {})?;
        if fills {
            request["oauth2CredentialVariables"] = self.tokens.variables().into();
            fill_variables(&mut request, &self.scopes)?;
            finish_address(&mut request)?;
        }
        Ok(request)
    }

    fn prompts(&self, request: &Value) -> Result<Vec<String>, String> {
        let mut found = Vec::new();
        let hidden =
            ["vars", "collectionVariables", "folderVariables", "requestVariables", "globalEnvironmentVariables"];
        for (_, v) in request.as_object().into_iter().flatten().filter(|(k, _)| !hidden.contains(&k.as_str())) {
            prompt_variables(v, &mut found);
        }
        prompt_variables(&self.scopes.for_prompts(request).into(), &mut found);
        let vars = self.scopes.combined(&Value::Null);
        let url = js::get_str(request, "url");
        for (certificate, setting) in self.certificates(&vars) {
            if setting.is_for(url.ok_or_else(|| no_address("match"))?, false) {
                prompt_variables(certificate, &mut found);
            }
        }
        Ok(found)
    }

    fn attempt(&mut self, item: &Item, shown: &str) -> Result<Value, String> {
        let mut tests = Tests::default();
        let mut flow = Flow::default();
        let data = self.collection.merged(item);
        let tags = self.collection.effective_tags(item);
        let mut request = prepare(&data, &item.path, &self.collection.path, tags, &mut |line| self.watch.warn(&line))?;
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
        let prompts = if self.options.mode == Mode::Standalone { Vec::new() } else { self.prompts(&request)? };
        if !prompts.is_empty() {
            let why = match self.options.mode {
                Mode::Cli => format!(
                    "Prompt variables detected in request. CLI execution is not supported for requests with prompt variables. \nPrompts: {}",
                    prompts.join(", ")
                ),
                _ => "Request has been skipped due to containing prompt variables".into(),
            };
            say!(
                self.watch,
                "{}{}",
                style::yellow(format!("{} Skipped:", strip_extension(shown))),
                style::dim(format!(" ({why})"))
            );
            return Ok(skipped(&request, &why, Vec::new(), false));
        }
        request["__bruno__executionMode"] = self.options.mode.name().into();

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
            self.watch.tell(|| Event::Script(Phase::PreRequest));
            let outcome = self.script(&code, item, &mut request, None, json!([]), &mut flow);
            tests.before = results(&outcome);
            if let Some(message) = self.report_script_error(&outcome, shown, "Pre-request", Phase::PreRequest, &request)
            {
                log_results(&tests.before, "Pre-Request Tests", &self.watch);
                return Ok(failed(&request, message, &tests, flow));
            }
            if outcome.state.get("skipRequest").is_some_and(js::truthy) {
                return Ok(skipped(&request, "request skipped via pre-request script", tests.before, flow.stop));
            }
        }

        fill_variables(&mut request, &self.scopes)?;
        self.tell_unknown(&request);
        if js::get_str(&request, "mode") == Some("graphql") {
            if let Some(text) = js::get_str(&request, "data.variables") {
                let parsed =
                    bruno_lang::json::parse(text).map_err(|e| format!("Failed to parse GraphQL variables: {e}"))?;
                request["data"]["variables"] = parsed;
            }
        }
        finish_address(&mut request)?;

        let (response, size) = match self.exchange(&mut request)? {
            Ok(sent) => sent,
            Err(message) => {
                say!(self.watch, "{}{}", style::red(strip_extension(shown)), style::dim(format!(" ({message})")));
                return Ok(failed(&request, message, &tests, flow));
            }
        };
        self.watch.check().map_err(|e| e.message)?;
        let mut response = response;
        say!(
            self.watch,
            "{}{}",
            style::green(strip_extension(shown)),
            style::dim(format!(
                " ({} {}) - {} ms",
                response["status"],
                js::to_string(&response["statusText"]),
                response["responseTime"]
            ))
        );
        log_results(&tests.before, "Pre-Request Tests", &self.watch);
        self.response_variables(&data, &request, &response)?;

        let code = js::get_str(&request, "script.res").unwrap_or_default().to_string();
        if !code.is_empty() {
            self.watch.tell(|| Event::Script(Phase::PostResponse));
            let outcome = self.script(&code, item, &mut request, Some(&mut response), Value::Null, &mut flow);
            tests.after = results(&outcome);
            if let Some(message) =
                self.report_script_error(&outcome, shown, "Post-response", Phase::PostResponse, &request)
            {
                tests.after.push(script_failure("Post-Response Script Error", &message));
            }
            log_results(&tests.after, "Post-Response Tests", &self.watch);
        }

        if let Some(rows) = js::get(&data, "request.assertions").and_then(Value::as_array) {
            let vars = self.scopes.combined(&request);
            let mut state = self.state(&request, Some(&response), json!([]));
            let mut names = Vars::new();
            for scope in ["global", "collection", "env", "folder", "request", "oauth2", "runtime", "prompt", "process"]
            {
                names.extend(state[scope].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())));
            }
            tests.assertions = {
                let (cwd, watch) = (&self.collection.path, &self.watch);
                assertions::run(rows, &mut state, names, &vars, cwd, &self.cookies, watch)?
            };
        }

        if let Some(code) = js::get_str(&request, "tests").map(str::to_string) {
            if !code.is_empty() {
                self.watch.tell(|| Event::Script(Phase::Tests));
                let known = Value::Array(tests.assertions.clone());
                let outcome = self.script(&code, item, &mut request, Some(&mut response), known, &mut flow);
                tests.own = results(&outcome);
                if let Some(message) = self.report_script_error(&outcome, shown, "Test", Phase::Tests, &request) {
                    tests.own.push(script_failure("Test Script Error", &message));
                }
            }
            log_results(&tests.own, "Tests", &self.watch);
        }
        log_results(&tests.assertions, "Assertions", &self.watch);

        let size = if response.get("changed").is_some_and(js::truthy) {
            self.watch.tell(|| Event::Body(response["data"].clone()));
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
        if response.get("data").is_none() {
            // A script set the body to `undefined`.
            out["response"].as_object_mut().and_then(|r| r.shift_remove("data"));
        }
        if let Some(next) = flow.next {
            out["nextRequestName"] = next;
        }
        out["shouldStopRunnerExecution"] = flow.stop.into();
        Ok(out)
    }

    /// Tells which variables of a filled request nobody knows.
    fn tell_unknown(&self, request: &Value) {
        let filled = [
            "url",
            "headers",
            "data",
            "pathParams",
            "oauth2",
            "oauth1config",
            "awsv4config",
            "digestConfig",
            "ntlmConfig",
            "edgeGridConfig",
        ];
        let mut names = Vec::new();
        if self.watch.is_on() {
            filled.iter().filter_map(|key| request.get(key)).for_each(|part| placeholders(part, &mut names));
        }
        if !names.is_empty() {
            self.watch.tell(|| Event::Unknown(names));
        }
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
        let evaluator = Evaluator::new(&self.collection.path, self.cookies.clone(), self.watch.clone())?;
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
        script::tidy_vars(&mut self.scopes.runtime);
        Ok(())
    }

    /// Turns the prepared request into bytes and sends it. The inner error is a failed exchange.
    fn exchange(&mut self, request: &mut Value) -> Result<Result<(Value, usize), String>, String> {
        let url = js::get_str(request, "url").unwrap_or_default().to_string();
        let network = self.network(&self.scopes.combined(&Value::Null), true);
        let transport = network.for_request(&url).map_err(|e| e.message)?;
        if !request["headers"].is_object() {
            request["headers"] = json!({});
        }
        if !self.options.send_no_cookies {
            let line = self.cookies.lock().header(&url)?;
            merge_cookies(&mut request["headers"], &line);
        }
        let rows = encode_body(request)?;
        let setting = |k: &str| js::get(request, &format!("settings.{k}")).filter(|v| !v.is_null());
        let limit = setting("maxRedirects").or(request.get("maxRedirects"));
        let limit = match limit.and_then(odd_number) {
            Some("NaN" | "Infinity") => Some(f64::INFINITY),
            _ => limit.and_then(Value::as_f64),
        };
        let redirects = Redirects {
            follow: setting("followRedirects").is_none_or(js::truthy),
            limit: limit.filter(|n| *n >= 0.0).map_or(5, |n| n.ceil() as u64),
            forward_auth: setting("forwardAuthorizationHeader").is_none_or(js::truthy),
        };
        let fixed = setting("timeout").filter(|t| t.is_number());
        let preferred = self.options.timeout.filter(|_| fixed.is_none()).map(js::num);
        let limit = fixed.filter(|t| t.as_f64().is_some_and(|t| t > 0.0)).or(request.get("timeout"));
        let limit = limit.or(preferred.as_ref());
        let timeout = match crate::axios::timeout(limit) {
            Ok(timeout) => timeout,
            Err(e) => return Ok(Err(e.message)),
        };
        let limit = limit.map(js::to_string).unwrap_or_default();
        let names = |v: Option<&Value>| -> Vec<String> {
            v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
        };
        let (omit, deleted) = (names(setting("omitHeaders")), names(request.get("__headersToDelete")));

        self.fetch_token(request);
        let take =
            |request: &mut Value, k: &str| request.as_object_mut().and_then(|r| r.shift_remove(k)).filter(js::truthy);
        let ntlm = take(request, "ntlmConfig");
        if let Err(e) = auth::oauth1(request, &self.collection.path) {
            return Ok(Err(format!("OAuth1 signing failed: {e}")));
        }
        let aws = take(request, "awsv4config").and_then(|config| aws_credentials(config, &self.watch));
        let digest = take(request, "digestConfig").filter(|c| {
            say!(self.watch, "Digest Auth Interceptor Initialized");
            let ready = auth::has_login(c);
            if !ready {
                self.watch.warn("Required Digest Auth fields (username/password) are not present");
            }
            ready
        });
        let edgegrid = take(request, "edgeGridConfig");

        let mut sender = Sender {
            agent: self.options.agent.as_deref().unwrap_or(crate::send::USER_AGENT),
            transport: &transport,
            sent_cookies: (!self.options.send_no_cookies).then_some(&self.cookies),
            kept_cookies: (!self.options.store_no_cookies).then_some(&self.cookies),
            redirects,
            timeout,
            omit,
            deleted,
            ntlm,
            aws,
            digest,
            edgegrid,
            is_form: rows.is_some(),
            broken: None,
        };
        let outcome = match &rows {
            // The report keeps the rows of the form; the wire gets the encoded body.
            Some(boundary) => {
                let form = request["data"].take();
                let mut wire = request.clone();
                let (bytes, broken) = multipart(&form, &self.collection.path, boundary)?;
                wire["data"] = crate::request::binary(&bytes);
                sender.broken = broken;
                let without_id = |mut row: Value| {
                    row.as_object_mut().and_then(|r| r.shift_remove("uid"));
                    row
                };
                request["data"] = match form {
                    Value::Array(rows) => rows.into_iter().map(without_id).collect(),
                    Value::Object(rows) => rows.into(),
                    _ => json!([]),
                };
                sender.send(&wire)
            }
            None => sender.send(request),
        };
        let done = match outcome {
            Ok(done) => done,
            Err(failure) if failure.message == crate::http::UNREADABLE => return Err(failure.message),
            Err(failure) => {
                add_sent_headers(request, &failure.sent);
                let is_late = failure.message == crate::http::TIMED_OUT;
                return Ok(Err(if is_late { format!("timeout of {limit}ms exceeded") } else { failure.message }));
            }
        };
        if !self.options.store_no_cookies {
            save_cookies(&self.cookies, js::get_str(request, "url").unwrap_or_default(), &done.reply)?;
        }
        add_sent_headers(request, &done.sent);
        let reply = &done.reply;
        let raw = request.get("__brunoDisableParsingResponseJson").is_some_and(js::truthy)
            && (200..300).contains(&reply.status);
        let reason = if reply.reason.is_empty() { crate::http::reason(reply.status) } else { &reply.reason };
        let u = &done.url;
        let response = json!({
            "status": reply.status, "statusText": reason, "httpVersion": reply.version, "headers": reply.headers,
            "data": decode_body(&reply.body, reply.header("content-type").unwrap_or_default(), raw),
            "responseTime": done.millis,
            "url": format!("{}://{}{}", u.scheme(), u.host_str().unwrap_or_default(), reply.target),
            "size": reply.body.len(),
        });
        Ok(Ok((response, reply.body.len())))
    }

    /// Gets the OAuth 2 token that a request needs, without sending the request.
    pub fn token_of(&mut self, item: &Item) -> Result<Option<String>, String> {
        let data = self.collection.merged(item);
        let mut request = prepare(&data, &item.path, &self.collection.path, Vec::new(), &mut |_| {})?;
        fill_variables(&mut request, &self.scopes)?;
        let config = request.get("oauth2").filter(|c| js::truthy(c)).ok_or("The request uses no OAuth 2")?;
        self.token(&request, config).unwrap_or_else(|| Err("Access token URL is required for OAuth2".into()))
    }

    /// Nothing without an address to ask.
    fn token(&mut self, request: &Value, config: &Value) -> Option<Result<Option<String>, String>> {
        let urls = ["accessTokenUrl", "refreshTokenUrl"].into_iter().filter_map(|key| js::get_str(config, key));
        let address = urls.into_iter().find(|url| !url.is_empty())?;
        let network = self.network(&self.scopes.combined(request), false);
        let transport = network.for_script(address, Purpose::Token).map_err(|e| e.to_string());
        Some(transport.and_then(|transport| {
            let mut post = |url: String, headers, body: String| post_form(&transport, &url, headers, body);
            self.tokens.token(config, &mut post)
        }))
    }

    fn fetch_token(&mut self, request: &mut Value) {
        let Some(config) = request.get("oauth2").filter(|c| js::truthy(c)).cloned() else { return };
        let text = |k: &str| js::get_str(&config, k).unwrap_or_default().to_string();
        if let Some(token) = self.token(request, &config) {
            match token {
                Ok(Some(token)) if !token.is_empty() => {
                    let placement = config.get("tokenPlacement").and_then(Value::as_str).unwrap_or("header");
                    if placement == "header" {
                        request["headers"]["Authorization"] =
                            js::trim(&format!("{} {token}", text("tokenHeaderPrefix"))).into();
                    } else if placement == "url" {
                        let key = config.get("tokenQueryKey").and_then(Value::as_str).unwrap_or("access_token");
                        match Url::parse(js::get_str(request, "url").unwrap_or_default()) {
                            Ok(mut url) => {
                                crate::address::set_query(&mut url, key, &token);
                                request["url"] = url.as_str().into();
                            }
                            Err(_) => self.watch.warn("Error applying OAuth2 token to URL: Invalid URL"),
                        }
                    }
                }
                Ok(_) => {}
                Err(message) => self.watch.warn(&format!("OAuth2 token fetch error: {message}")),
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
    let line =
        all.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or_default())).collect::<Vec<_>>().join("; ");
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
        let value = |row: &Value| row.get("value").filter(|v| !v.is_null()).map_or(String::new(), js::to_string);
        request["data"] = match &data {
            Value::Array(rows) => {
                let named: Vec<_> =
                    rows.iter().filter_map(|row| Some((js::to_string(row.get("name")?), value(row)))).collect();
                form_encode(named.iter().map(|(name, value)| (name.as_str(), value.clone()))).into()
            }
            other => qs(other).into(),
        };
    } else if media.starts_with("multipart/") {
        let own = boundary(&kind);
        let mark = own.clone().unwrap_or_else(new_boundary);
        let full =
            if own.is_some() && kind != "multipart/form-data" { kind } else { format!("{kind}; boundary={mark}") };
        request["headers"]["content-type"] = full.into();
        return Ok(Some(mark));
    }
    Ok(None)
}

fn aws_credentials(mut config: Value, watch: &Watch) -> Option<Value> {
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
            None => watch.warn("Failed to fetch credentials from AWS profile."),
        }
    }
    let ready = present(&get(&config, "accessKeyId")) && present(&get(&config, "secretAccessKey"));
    if !ready {
        watch.warn("Required Auth Fields are not present");
    }
    ready.then_some(config)
}

/// The body as text, or as the value it holds when it is JSON.
/// The text of a body, in the encoding that its content type names.
pub fn body_text(body: &[u8], content_type: &str) -> String {
    let label = bruno_core::regex!(r#"(?i)charset=([^()<>@,;:"/\[\]?.=\s]*)"#).captures(content_type);
    let label = label.map_or(String::new(), |c| c[1].to_lowercase());
    let encoding = match label.replace(['-', '_'], "").as_str() {
        "utf16be" => encoding_rs::UTF_16BE,
        // Plain UTF-16 goes by its byte order mark.
        "utf16" if body.starts_with(&[0xfe, 0xff]) => encoding_rs::UTF_16BE,
        "utf16" | "utf16le" | "ucs2" => encoding_rs::UTF_16LE,
        _ => encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8),
    };
    let text = encoding.decode_without_bom_handling(body).0;
    match text.strip_prefix('\u{feff}') {
        Some(text) => text.into(),
        None => text.into_owned(),
    }
}

fn decode_body(body: &[u8], content_type: &str, raw: bool) -> Value {
    let text = body_text(body, content_type);
    if raw { None } else { js::json_parse(&text) }.unwrap_or_else(|| text.into())
}

/// Asks a token endpoint. The answer is its body.
fn post_form(transport: &Transport, url: &str, headers: Map<String, Value>, body: String) -> Result<Vec<u8>, String> {
    let request = axios::Request {
        headers,
        body: Some(body.into_bytes()),
        ..axios::Request::new("POST".into(), axios::destination(url)?)
    };
    let reply = request.send(transport).map_err(|e| e.message)?;
    match reply.status {
        _ if reply.broken.is_some() => Err(reply.broken.map(|e| e.message).unwrap_or_default()),
        200..=299 => Ok(reply.body),
        status => Err(format!("Request failed with status code {status}")),
    }
}
