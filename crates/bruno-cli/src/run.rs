//! `bru run`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use bruno_engine::collection::{detect, tags_included, Collection, Item, Unreadable};
use bruno_engine::environment;
use bruno_engine::files::FileError;
use bruno_engine::filestore::Format;
use bruno_engine::interpolate::Vars;
use bruno_engine::network::{SystemProxies, Trust};
use bruno_engine::persist::{EnvFile, EnvFormat};
use bruno_engine::prepare::Scopes;
use bruno_engine::report::{self, Hide};
use bruno_engine::runner::{strip_extension, unsupported, Options, Runner};
use bruno_engine::{script, style, time};
use bruno_lang::js;
use regex::Regex;
use serde_json::{json, Value};

use crate::args::Args;

/// Why a run could not start, and the exit code that says so.
pub struct Stop {
    code: i32,
    message: String,
    detail: String,
}

impl Stop {
    pub fn show(self) -> i32 {
        if self.code == 255 {
            println!("Something went wrong");
        }
        eprintln!("{}{}", style::red(self.message), style::dim(self.detail));
        self.code
    }
}

fn stop<T>(code: i32, message: impl Into<String>, detail: impl Into<String>) -> Result<T, Stop> {
    Err(Stop { code, message: message.into(), detail: detail.into() })
}

/// The original crashes on settings and environments in the `.bru` format that do not parse.
fn crash(message: String) -> Stop {
    Stop { code: 1, message: format!("Error: {message}"), detail: String::new() }
}

fn unloadable(e: String, path: &Path, what: &str) -> Stop {
    match environment::format_of(path) {
        EnvFormat::Store(Format::Bru) => crash(e),
        _ => Stop { code: 10, message: format!("Failed to parse {what}: {e}"), detail: String::new() },
    }
}

fn general(message: String) -> Stop {
    Stop { code: 255, message, detail: String::new() }
}

fn warn(message: impl AsRef<str>) {
    eprintln!("{}", style::yellow(message));
}

fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

/// `name=value` pairs from the command line.
fn overrides(rows: &[String], kind: &str) -> Result<Vec<(String, String)>, Stop> {
    rows.iter()
        .map(|row| {
            match row
                .split_once('=')
                .filter(|(k, v)| !k.is_empty() && !v.contains(['\n', '\r', '\u{2028}', '\u{2029}']))
            {
                Some((k, v)) => Ok((k.into(), v.into())),
                None => stop(
                    8,
                    format!("Overridable {kind}environment variable not correct: use name=value - presented: "),
                    row,
                ),
            }
        })
        .collect()
}

struct Environments {
    env: Vars,
    global: Vars,
    env_file: Option<EnvFile>,
    global_file: Option<EnvFile>,
}

fn environments(args: &Args, collection: &Collection) -> Result<Environments, Stop> {
    let mut on_warning = |m: String| warn(m);
    let ext = collection.format.extension();
    let mut out = Environments { env: Vars::new(), global: Vars::new(), env_file: None, global_file: None };
    let file = |path: PathBuf, format, foreign| Some(EnvFile { path, format, foreign, overrides: Default::default() });
    let mut from_file = Vec::new();
    if let Some(given) = args.get("env-file") {
        let path = script::resolve_path(&collection.path, given);
        if !path.exists() {
            return stop(6, "Environment file not found: ", given);
        }
        let loaded = environment::load(&path, None, false, &mut on_warning)
            .map_err(|e| unloadable(e, &path, "environment file"))?;
        out.env = loaded.variables;
        from_file = loaded.own;
        out.env_file = file(path.clone(), environment::format_of(&path), Vec::new());
    }
    let default = js::get_str(&collection.config, "presets.defaultEnvironment").filter(|d| !d.is_empty());
    let default = default.filter(|_| args.get("env").is_none() && args.get("env-file").is_none());
    let mut chosen = args.get("env").map(|e| (e, "Environment file"));
    if let Some(name) = default {
        if !safe_name(name) {
            eprintln!("{}{}", style::yellow("Ignoring invalid default environment name: "), style::dim(name));
        } else if !collection.path.join("environments").join(format!("{name}.{ext}")).exists() {
            let shown = format!("environments/{name}.{ext}");
            eprintln!("{}{}", style::yellow("Configured default environment not found: "), style::dim(shown));
        } else {
            chosen = Some((name, "default environment file"));
        }
    }
    if let Some((name, label)) = chosen {
        let path = collection.path.join("environments").join(format!("{name}.{ext}"));
        if !path.exists() {
            return stop(6, "Environment file not found: ", format!("environments/{name}.{ext}"));
        }
        let loaded = environment::load(&path, Some(name), true, &mut on_warning);
        if default.is_some() && (loaded.is_ok() || collection.format == Format::Bru) {
            println!("{}", style::dim(format!("Using default environment: {name}")));
        }
        let loaded = loaded.map_err(|e| unloadable(e, &path, label))?;
        out.env.extend(loaded.variables);
        from_file.extend(loaded.inherited);
        out.env_file = file(path, EnvFormat::Store(collection.format), from_file);
    }
    if let Some(name) = args.get("global-env") {
        let found = collection.path.ancestors().find(|p| p.join("workspace.yml").exists()).map(Path::to_path_buf);
        let Some(workspace) = args.get("workspace-path").map(PathBuf::from).or(found) else {
            let message = "Workspace not found. Please specify a workspace path using --workspace-path or ensure the collection is inside a workspace directory.";
            return stop(12, message, "");
        };
        let shown = workspace.to_string_lossy().into_owned();
        if !workspace.exists() {
            return stop(11, "Workspace path not found: ", shown);
        }
        if !workspace.join("workspace.yml").exists() {
            return stop(11, "Invalid workspace: workspace.yml not found in ", shown);
        }
        let path = workspace.join("environments").join(format!("{name}.yml"));
        if !path.exists() {
            return stop(13, "Global environment not found: ", format!("environments/{name}.yml\nWorkspace: {shown}"));
        }
        let loaded = environment::load(&path, Some(name), true, &mut on_warning)
            .map_err(|e| unloadable(e, &path, "global environment"))?;
        out.global = loaded.variables;
        out.global_file = file(path, EnvFormat::Store(Format::Yml), loaded.inherited);
    }
    for (option, kind, vars, file) in [
        ("env-var", "", &mut out.env, &mut out.env_file),
        ("global-env-var", "global ", &mut out.global, &mut out.global_file),
    ] {
        for (k, v) in overrides(args.all(option), kind)? {
            vars.insert(k.clone(), v.clone().into());
            if let Some(file) = file {
                file.overrides.insert(k, v);
            }
        }
    }
    Ok(out)
}

fn client_certificates(path: &str, config: &mut Value) -> Result<(), Stop> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return stop(5, format!("Client Certificate Config file \"{path}\" does not exist."), "");
    };
    let given = match bruno_lang::json::parse(&text) {
        Ok(v) => v,
        Err(e) => return stop(10, format!("Failed to parse Client Certificate Config JSON: {e}"), ""),
    };
    match given.get("certs").and_then(Value::as_array).filter(|_| given.get("enabled").is_some_and(js::truthy)) {
        Some(certs) => {
            let mut all = js::get(config, "clientCertificates.certs").and_then(Value::as_array).cloned().unwrap_or_default();
            all.extend(certs.iter().cloned());
            config["clientCertificates"] = json!({"certs": all});
            println!("{}", style::green("Client certificates has been added"));
        }
        None => warn(
            "Client certificate configuration is enabled, but it either contains no valid \"certs\" array or the added configuration has been set to false",
        ),
    }
    Ok(())
}

/// Proxies from the environment; lowercase names win.
fn system_proxy() -> Option<SystemProxies> {
    let var = |name: &str| {
        [name.to_string(), name.to_uppercase()].iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()))
    };
    let proxy = |name: &str| {
        let uri = var(name).or_else(|| var("all_proxy"))?;
        Some(if uri.contains("://") { uri } else { format!("http://{uri}") })
    };
    let (http, https) = (proxy("http_proxy"), proxy("https_proxy"));
    (http.is_some() || https.is_some()).then(|| (http, https, var("no_proxy").unwrap_or_default()))
}

/// Whether a script calls `test(…)` outside comments and strings.
fn calls_test(script: &str) -> bool {
    // INFALLIBLE: constant patterns.
    let drop = |text: String, pattern: &str, with: &str| {
        Regex::new(pattern).expect("valid pattern").replace_all(&text, with).into_owned()
    };
    let mut text = drop(script.into(), r"(?m)//.*$", "");
    text = drop(text, r"(?s)/\*.*?\*/", "");
    text = drop(text, r#"(?s)"(?:[^"\\]|\\.)*""#, "\"\"");
    text = drop(text, r"(?s)'(?:[^'\\]|\\.)*'", "''");
    text = drop(text, r"(?s)`(?:[^`\\]|\\.)*`", "``");
    let found = text
        .match_indices("test")
        .any(|(at, word)| text[at + word.len()..].trim_start().starts_with('(') && !text[..at].ends_with('.'));
    found
}

fn has_tests(item: &Item) -> bool {
    let request = |path: &str| js::get(&item.data, &format!("request.{path}"));
    let scripts = ["tests", "script.req", "script.res"];
    scripts.iter().any(|p| request(p).and_then(Value::as_str).is_some_and(calls_test))
        || request("assertions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .any(|a| a.get("enabled").is_some_and(js::truthy))
}

fn reports(args: &Args) -> Result<Vec<(&'static str, String)>, Stop> {
    let format = args.get("format").unwrap_or("json");
    let Some(format) = ["json", "junit", "html"].into_iter().find(|f| *f == format) else {
        return stop(9, "Format must be one of \"json\", \"junit or \"html\"", "");
    };
    let mut out: Vec<(&str, String)> = Vec::new();
    let given = [(format, "output"), ("html", "reporter-html"), ("json", "reporter-json"), ("junit", "reporter-junit")];
    for (kind, option) in given {
        if let Some(path) = args.get(option) {
            match out.iter_mut().find(|(k, _)| *k == kind) {
                Some(slot) => slot.1 = path.into(),
                None => out.push((kind, path.into())),
            }
        }
    }
    Ok(out)
}

fn not_run(runner: &Runner, item: &Item, reason: &str) -> Value {
    let shown = runner.collection.relative(&item.path);
    let request = |k: &str| js::get(&item.data, &format!("request.{k}")).filter(|v| js::truthy(v)).cloned();
    json!({
        "test": {"filename": shown},
        "request": {"method": request("method"), "url": request("url"), "headers": null, "data": null},
        "response": {"status": "skipped", "statusText": null, "data": null, "responseTime": 0},
        "status": "skipped", "skipped": true, "skipReason": reason,
        "assertionResults": [], "testResults": [], "preRequestTestResults": [], "postResponseTestResults": [],
        "runDuration": 0, "suitename": strip_extension(&item.path.to_string_lossy()), "name": item.name(), "path": shown,
    })
}

fn unreadable(shown: &str, error: &str) -> Value {
    let name = Path::new(shown).file_name().unwrap_or_default().to_string_lossy();
    json!({
        "test": {"filename": shown},
        "request": {"method": null, "url": null, "headers": null, "data": null},
        "response": {"status": "skipped", "statusText": error, "data": null, "responseTime": 0},
        "error": error, "status": "skipped", "skipped": true,
        "assertionResults": [], "testResults": [], "preRequestTestResults": [], "postResponseTestResults": [],
        "runDuration": 0, "suitename": strip_extension(shown), "name": name, "path": shown,
    })
}

/// Runs the requests in order, following jumps, and returns the entries for the reports.
fn run_all(runner: &mut Runner, items: &[Rc<Item>], args: &Args) -> Result<Vec<Value>, Stop> {
    let hide = Hide {
        all_headers: args.flag("reporter-skip-all-headers"),
        headers: args.all("reporter-skip-headers").to_vec(),
        request_body: args.flag("reporter-skip-request-body") || args.flag("reporter-skip-body"),
        response_body: args.flag("reporter-skip-response-body") || args.flag("reporter-skip-body"),
    };
    let delay = args.get("delay").map(js::to_number);
    let mut results = Vec::new();
    let (mut at, mut jumps) = (0, 0);
    while let Some(item) = items.get(at) {
        match delay.filter(|_| !results.is_empty()) {
            Some(ms) if ms.is_nan() => println!("{}", style::red("Ignoring delay because it's not a valid number.")),
            Some(ms) if ms > 0.0 => {
                let seconds = ms / 1000.0;
                let shown = js::number_to_string(ms);
                println!("{}", style::yellow(format!("Waiting for {shown}ms or {seconds:.3}s before next request.")));
                std::thread::sleep(Duration::from_secs_f64(seconds));
            }
            _ => {}
        }
        let start = Instant::now();
        let mut result = runner.run(item);
        result["runDuration"] = js::num(start.elapsed().as_secs_f64());
        result["suitename"] = strip_extension(&item.path.to_string_lossy()).into();
        result["name"] = item.name().into();
        result["path"] = runner.collection.relative(&item.path).into();
        report::sanitize(&mut result, &hide);
        let failure = report::failure_reason(&result).filter(|_| args.flag("bail"));
        let stopped = result.get("shouldStopRunnerExecution").is_some_and(js::truthy);
        let next = result.get("nextRequestName").cloned();
        results.push(result);
        if failure.is_some() || stopped {
            let rest = &items[at + 1..];
            let reason = if failure.is_some() { "bail" } else { "stopExecution" };
            results.extend(rest.iter().map(|i| not_run(runner, i, reason)));
            if let Some(why) = failure {
                let line = format!(
                    "Bail: Stopping run, {why} in \"{}\". Remaining {} request(s) skipped.",
                    item.name(),
                    rest.len()
                );
                println!("\n{}", style::orange(line));
            }
            break;
        }
        at += 1;
        let Some(next) = next else { continue };
        jumps += 1;
        if jumps > 10_000 {
            return stop(3, "Too many jumps, possible infinite loop", "");
        }
        if next.is_null() {
            break;
        }
        match items.iter().position(|i| next.as_str() == Some(i.name())) {
            Some(i) => at = i,
            None => eprintln!("Could not find request with name '{}'", js::to_string(&next)),
        }
    }
    Ok(results)
}

pub fn run(args: &Args) -> Result<i32, Stop> {
    let cwd = std::env::current_dir().map_err(|e| general(e.to_string()))?;
    let Some(format) = detect(&cwd) else {
        return stop(4, "You can run only at the root of a collection", "");
    };
    let mut skip = |path: &Path, error: &str| {
        if format == Format::Bru {
            println!("parseBruRequest error Error: {error}");
        }
        warn(format!("Warning: Skipping invalid file {}\nError: {error}", path.display()));
    };
    let mut collection = Collection::load(&cwd, format, &mut skip).map_err(|e| match e {
        Unreadable::Config(message) => general(message),
        Unreadable::Settings(message) => crash(message),
    })?;
    if let Some(path) = args.get("client-cert-config") {
        client_certificates(path, &mut collection.config)?;
    }
    let envs = environments(args, &collection)?;

    if args.get("http-version") == Some("2") {
        return stop(1, "bruno-rs does not support HTTP/2. Leave out --http-version or use --http-version auto.", "");
    }
    let developer = args.get("sandbox").is_some_and(|s| s != "safe");
    if developer {
        warn("bruno-rs runs scripts in the safe sandbox only: Node.js modules and npm packages are not available.");
    }
    if args.flag("experimental-cache-modules") {
        warn("--experimental-cache-modules is deprecated and will be removed in a future release; use --cache-modules instead");
    }
    if (args.flag("cache-modules") || args.flag("experimental-cache-modules")) && !developer {
        warn("--cache-modules requires --sandbox developer; ignoring flag");
    }
    let insecure = args.flag("insecure");
    let ca_file = args.get("cacert").filter(|path| {
        let problem = if insecure {
            "Ignoring the cacert option since insecure connections are enabled".to_string()
        } else if !Path::new(path).exists() {
            format!("Cacert File {path} does not exist")
        } else {
            return true;
        };
        eprintln!("{}", style::red(problem));
        false
    });
    let outputs = reports(args)?;

    let mut process: Vars =
        std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into(), v.to_string_lossy().into())).collect();
    if let Ok(text) = std::fs::read(cwd.join(".env")) {
        process.extend(bruno_lang::dotenv_to_json(&String::from_utf8_lossy(&text)));
    }

    let paths: Vec<PathBuf> = args.paths.iter().map(|p| script::resolve_path(&cwd, p)).collect();
    if let Some(missing) = paths.iter().find(|p| !p.exists()) {
        return stop(5, format!("Path not found: {}", missing.display()), "");
    }
    let (paths, recursive) = if paths.is_empty() { (vec![cwd.clone()], true) } else { (paths, args.flag("r")) };
    let mut items = collection.requests(&paths, recursive);
    if args.flag("tests-only") {
        items.retain(|i| has_tests(i));
    }
    let list = |name: &str| -> Vec<String> {
        args.get(name).map_or(Vec::new(), |v| v.split(',').map(str::to_string).collect())
    };
    let (include, exclude) = (list("tags"), list("exclude-tags"));
    if !include.is_empty() || !exclude.is_empty() {
        items.retain(|i| tags_included(&collection.effective_tags(i), &include, &exclude));
    }
    let before = items.len();
    items.retain(|i| !unsupported(i));
    let ignored = before - items.len();

    let options = Options {
        insecure,
        trust: match ca_file.map(PathBuf::from) {
            Some(file) if args.flag("ignore-truststore") => Trust::File(file),
            file => Trust::System(file),
        },
        disable_cookies: args.flag("disable-cookies"),
        no_proxy: args.flag("noproxy"),
        system_proxy: if args.flag("noproxy") { None } else { system_proxy() },
        safe: !developer,
    };
    let environment = js::get_str(&json!(envs.env), "__name__").filter(|n| !n.is_empty()).map(str::to_string);
    let scopes = Scopes { env: envs.env, runtime: Vars::new(), global: envs.global, process };
    let mut runner = Runner::new(collection, scopes, options);
    runner.env_file = envs.env_file;
    runner.global_env_file = envs.global_file;

    let started = time::iso(time::now_ms());
    let mut results = run_all(&mut runner, &items, args)?;
    let skipped = &runner.collection.skipped;
    results.extend(skipped.iter().map(|(path, error)| unreadable(&runner.collection.relative(path), error)));
    let summary = report::print_summary(&results, ignored);
    let finished = time::iso(time::now_ms());
    if !results.is_empty() {
        let total: f64 = results.iter().filter_map(|r| js::get(r, "response.responseTime")?.as_f64()).sum();
        println!("{}", style::dim(style::grey(format!("Ran all requests - {total} ms"))));
    }
    for (kind, path) in outputs {
        let folder = Path::new(&path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if !folder.exists() {
            return stop(2, format!("Output directory {} does not exist", folder.display()), "");
        }
        let text = match kind {
            "json" => report::json_report(&summary, &results),
            "junit" => report::junit_report(&results, &hostname::get().unwrap_or_default().to_string_lossy())
                .or_else(|why| stop(1, why, ""))?,
            _ => report::html_report(&summary, &results, &started, &finished, environment.as_deref()),
        };
        std::fs::write(&path, text).map_err(|e| general(FileError::new(&e, "open", Path::new(&path)).message))?;
        println!("{}", style::dim(style::grey(format!("Wrote {kind} results to {path}"))));
    }
    Ok(i32::from(report::has_failures(&summary)))
}
