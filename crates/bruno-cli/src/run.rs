//! `bru run`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use bruno_engine::collection::{detect, tags_included, Collection, Item, Unreadable};
use bruno_engine::environment;
use bruno_engine::files::{self, read_text};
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

use crate::args::{Arg, Args};

/// Why a run could not start or end.
pub enum Stop {
    /// A usual mistake: its exit code, what is wrong, and with what.
    Known(i32, String, String),
    /// Something that the original does not expect, but catches.
    Odd(String),
    /// Settings and environments in the `.bru` format that do not parse. The original crashes on them.
    Crash(String),
}

impl Stop {
    /// Prints the reason and gives the exit code.
    pub fn show(self) -> i32 {
        match self {
            Stop::Known(code, message, detail) => {
                eprintln!("{}{}", style::red(message), style::dim(detail));
                code
            }
            Stop::Odd(message) => {
                println!("Something went wrong");
                eprintln!("{}", style::red(message));
                255
            }
            Stop::Crash(message) => {
                eprintln!("Error: {message}");
                1
            }
        }
    }
}

fn stop<T>(code: i32, message: impl Into<String>, detail: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Known(code, message.into(), detail.into()))
}

fn unloadable(e: String, path: &Path, what: &str) -> Stop {
    match environment::format_of(path) {
        EnvFormat::Store(Format::Bru) => Stop::Crash(e),
        _ => Stop::Known(10, format!("Failed to parse {what}: {e}"), String::new()),
    }
}

fn general(message: impl Into<String>) -> Stop {
    Stop::Odd(message.into())
}

fn warn(message: impl AsRef<str>) {
    eprintln!("{}", style::yellow(message));
}

fn safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

/// `name=value` pairs from the command line.
fn overrides(given: Option<&Arg>, kind: &str) -> Result<Vec<(String, String)>, Stop> {
    let rows = match given {
        None => &[],
        Some(Arg::List(rows)) => rows.as_slice(),
        Some(row @ Arg::Text(_)) => std::slice::from_ref(row),
        Some(_) => return stop(7, format!("overridable {kind}environment variables not parsable: use name=value"), ""),
    };
    rows.iter()
        .map(|row| {
            let Arg::Text(row) = row else { return Err(general("value.match is not a function")) };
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
    if let Some(given) = args.get("envFile") {
        let given = given.text("paths[1]").map_err(general)?;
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
    let default = default.filter(|_| args.get("env").is_none() && args.get("envFile").is_none());
    let given = args.get("env").map(Arg::to_string);
    let mut chosen = given.as_deref().map(|e| (e, "Environment file"));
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
    if let Some(name) = args.get("globalEnv").map(Arg::to_string) {
        let found = collection.path.ancestors().find(|p| p.join("workspace.yml").exists()).map(Path::to_path_buf);
        let given = args.get("workspacePath");
        let Some(workspace) = given.map(|path| path.to_string().into()).or(found) else {
            let message = "Workspace not found. Please specify a workspace path using --workspace-path or ensure the collection is inside a workspace directory.";
            return stop(12, message, "");
        };
        let shown = workspace.to_string_lossy().into_owned();
        if !workspace.exists() || !given.is_none_or(|path| matches!(path, Arg::Text(_))) {
            return stop(11, "Workspace path not found: ", shown);
        }
        if !workspace.join("workspace.yml").exists() {
            return stop(11, "Invalid workspace: workspace.yml not found in ", shown);
        }
        let path = workspace.join("environments").join(format!("{name}.yml"));
        if !path.exists() {
            return stop(13, "Global environment not found: ", format!("environments/{name}.yml\nWorkspace: {shown}"));
        }
        let loaded = environment::load(&path, Some(&name), true, &mut on_warning)
            .map_err(|e| unloadable(e, &path, "global environment"))?;
        out.global = loaded.variables;
        out.global_file = file(path, EnvFormat::Store(Format::Yml), loaded.inherited);
    }
    for (option, kind, vars, file) in [
        ("envVar", "", &mut out.env, &mut out.env_file),
        ("globalEnvVar", "global ", &mut out.global, &mut out.global_file),
    ] {
        for (k, v) in overrides(args.get(option), kind)? {
            vars.insert(k.clone(), v.clone().into());
            if let Some(file) = file {
                file.overrides.insert(k, v);
            }
        }
    }
    Ok(out)
}

fn client_certificates(path: &Arg, config: &mut Value) -> Result<(), Stop> {
    let Some(file) = path.text("path").ok().map(Path::new).filter(|file| file.exists()) else {
        return stop(5, format!("Client Certificate Config file \"{path}\" does not exist."), "");
    };
    let unexpected = |message: &str| stop(255, format!("Unexpected error: {message}"), "");
    let text = match read_text(file) {
        Ok(text) => text,
        Err(e) => return unexpected(&e.message),
    };
    let given = match bruno_lang::json::parse(&text) {
        Ok(v) => v,
        Err(e) => return stop(10, format!("Failed to parse Client Certificate Config JSON: {e}"), ""),
    };
    match given.get("certs").and_then(Value::as_array).filter(|_| given.get("enabled").is_some_and(js::truthy)) {
        Some(certs) => {
            match config.get_mut("clientCertificates").filter(|own| js::truthy(own)).map(|own| own.get_mut("certs")) {
                None => config["clientCertificates"] = json!({"certs": certs}),
                Some(Some(Value::Array(all))) => all.extend(certs.iter().cloned()),
                Some(None) => return unexpected("Cannot read properties of undefined (reading 'push')"),
                Some(Some(Value::Null)) => return unexpected("Cannot read properties of null (reading 'push')"),
                Some(_) => return unexpected("brunoConfig.clientCertificates.certs.push is not a function"),
            }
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

/// `toFixed(3)`
fn with_thousandths(n: f64) -> String {
    if n >= 1e21 {
        return js::number_to_string(n);
    }
    let sixteenths = n * 16.0;
    if sixteenths.fract() != 0.0 {
        return format!("{n:.3}");
    }
    // Only among these are exact halves, which are rounded up.
    let thousandths = (sixteenths as u128 * 1000 + 8) / 16;
    format!("{}.{:03}", thousandths / 1000, thousandths % 1000)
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

fn reports(args: &Args) -> Result<Vec<(&'static str, Arg)>, Stop> {
    let is_chosen = |format: &&str| matches!(args.any("format"), Some(Arg::Text(given)) if given == format);
    let Some(format) = ["json", "junit", "html"].into_iter().find(is_chosen) else {
        return stop(9, "Format must be one of \"json\", \"junit or \"html\"", "");
    };
    let mut out: Vec<(&str, Arg)> = Vec::new();
    let given = [(format, "output"), ("html", "reporterHtml"), ("json", "reporterJson"), ("junit", "reporterJunit")];
    for (kind, option) in given {
        if let Some(path) = args.get(option).filter(|path| !matches!(path, Arg::Group(_))) {
            match out.iter_mut().find(|(k, _)| *k == kind) {
                Some(slot) => slot.1 = path.clone(),
                None => out.push((kind, path.clone())),
            }
        }
    }
    Ok(out)
}

fn not_run(runner: &Runner, item: &Item, reason: &str) -> Value {
    let shown = runner.collection.relative(&item.path);
    let request = |k: &str| js::get(&item.data, &format!("request.{k}")).filter(|v| js::truthy(v)).cloned();
    let mut result = json!({
        "test": {"filename": shown},
        "request": {"method": request("method"), "url": request("url"), "headers": null, "data": null},
        "response": {"status": "skipped", "statusText": null, "data": null, "responseTime": 0},
        "status": "skipped", "skipped": true, "skipReason": reason,
        "assertionResults": [], "testResults": [], "preRequestTestResults": [], "postResponseTestResults": [],
        "runDuration": 0, "suitename": strip_extension(&item.path.to_string_lossy()),
    });
    if let Some(name) = item.name() {
        result["name"] = name.into();
    }
    result["path"] = shown.into();
    result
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
    let headers = match args.any("reporterSkipHeaders") {
        Some(Arg::List(names)) => names.as_slice(),
        _ => &[],
    };
    let is_name = |name: &Arg| matches!(name, Arg::Text(_));
    let hide = Hide {
        all_headers: args.flag("reporterSkipAllHeaders"),
        headers: headers.iter().filter(|name| is_name(name)).map(Arg::to_string).collect(),
        request_body: args.flag("reporterSkipRequestBody") || args.flag("reporterSkipBody"),
        response_body: args.flag("reporterSkipResponseBody") || args.flag("reporterSkipBody"),
    };
    let delay = match args.any("delay") {
        Some(Arg::Number(delay)) => *delay,
        _ => 0.0,
    };
    let mut results = Vec::new();
    let (mut at, mut jumps) = (0, 0);
    while let Some(item) = items.get(at) {
        if !results.is_empty() && delay > 0.0 {
            let (shown, seconds) = (js::number_to_string(delay), with_thousandths(delay / 1000.0));
            println!("{}", style::yellow(format!("Waiting for {shown}ms or {seconds}s before next request.")));
            std::thread::sleep(time::timer(delay));
        } else if !results.is_empty() && delay.is_nan() {
            println!("{}", style::red("Ignoring delay because it's not a valid number."));
        }
        let start = Instant::now();
        let mut result = runner.run(item);
        result["runDuration"] = js::num(start.elapsed().as_secs_f64());
        result["suitename"] = strip_extension(&item.path.to_string_lossy()).into();
        if let Some(name) = item.name() {
            result["name"] = name.into();
        }
        result["path"] = runner.collection.relative(&item.path).into();
        report::sanitize(&mut result, &hide);
        let has_headers = |part: &str| js::get(&result, part).and_then(Value::as_object).is_some_and(|h| !h.is_empty());
        if !headers.iter().all(is_name) && (has_headers("request.headers") || has_headers("response.headers")) {
            return Err(general("header.toLowerCase is not a function"));
        }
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
                    item.name().unwrap_or("undefined"),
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
        match items.iter().position(|i| next.is_string() && next.as_str() == i.name()) {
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
        Unreadable::Settings(message) => Stop::Crash(message),
    })?;
    if let Some(path) = args.get("clientCertConfig") {
        client_certificates(path, &mut collection.config)?;
    }
    let envs = environments(args, &collection)?;

    let is = |name: &str, value: &str| matches!(args.any(name), Some(Arg::Text(given)) if given == value);
    if is("httpVersion", "2") {
        return stop(1, "bruno-rs does not support HTTP/2. Leave out --http-version or use --http-version auto.", "");
    }
    let wants_http2 =
        |kind: &str| js::get_str(&collection.config, &format!("requestSettings.{kind}.httpVersion")) == Some("2");
    if !args.flag("httpVersion") && (wants_http2("http") || wants_http2("graphql")) {
        warn("The collection asks for HTTP/2, which bruno-rs does not support. Its requests are sent over HTTP/1.1.");
    }
    let developer = !is("sandbox", "safe");
    if developer {
        warn("bruno-rs runs scripts in the safe sandbox only: Node.js modules and npm packages are not available.");
    }
    if args.flag("experimentalCacheModules") {
        warn("--experimental-cache-modules is deprecated and will be removed in a future release; use --cache-modules instead");
    }
    let on = Some(&Arg::Flag(true));
    let cache = args.any("cacheModules") == on || args.any("experimentalCacheModules") == on;
    if cache && !is("sandbox", "developer") {
        warn("--cache-modules requires --sandbox developer; ignoring flag");
    }
    let insecure = args.flag("insecure");
    let ca_file = args.get("cacert").filter(|path| !matches!(path, Arg::Group(_))).and_then(|path| {
        let file = path.text("path").ok().map(PathBuf::from).filter(|file| file.exists());
        let problem = match file {
            _ if insecure => "Ignoring the cacert option since insecure connections are enabled".to_string(),
            None => format!("Cacert File {path} does not exist"),
            file => return file,
        };
        eprintln!("{}", style::red(problem));
        None
    });
    let list = |name: &str, variable: &str| match args.get(name) {
        None => Ok(Vec::new()),
        Some(Arg::Text(tags)) => Ok(tags.split(',').map(str::to_string).collect::<Vec<_>>()),
        Some(_) => Err(general(format!("{variable}.split is not a function"))),
    };
    let (include, exclude) = (list("tags", "includeTags")?, list("excludeTags", "excludeTags")?);
    let outputs = reports(args)?;

    let mut process: Vars =
        std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into(), v.to_string_lossy().into())).collect();
    if cwd.join(".env").exists() {
        let text = read_text(&cwd.join(".env")).map_err(|e| general(e.message))?;
        process.extend(bruno_lang::dotenv_to_json(&text));
    }

    let resolve = |path: &Arg| Ok(script::resolve_path(&cwd, path.text("paths[1]")?));
    let paths: Vec<PathBuf> = match args.get("paths") {
        Some(Arg::Text(_)) => return Err(general("paths.map is not a function")),
        Some(Arg::List(paths)) => {
            paths.iter().map(resolve).collect::<Result<_, _>>().map_err(|e: String| general(e))?
        }
        _ => Vec::new(),
    };
    if let Some(missing) = paths.iter().find(|p| !p.exists()) {
        return stop(5, format!("Path not found: {}", missing.display()), "");
    }
    let (paths, recursive) = if paths.is_empty() { (vec![cwd.clone()], true) } else { (paths, args.flag("r")) };
    let mut items = collection.requests(&paths, recursive);
    if args.flag("testsOnly") {
        items.retain(|i| has_tests(i));
    }
    if !include.is_empty() || !exclude.is_empty() {
        items.retain(|i| tags_included(&collection.effective_tags(i), &include, &exclude));
    }
    let before = items.len();
    items.retain(|i| !unsupported(i));
    let ignored = before - items.len();

    let options = Options {
        insecure,
        trust: match ca_file {
            Some(file) if args.flag("ignoreTruststore") => Trust::File(file),
            file => Trust::System(file),
        },
        disable_cookies: args.flag("disableCookies"),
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
        let path = path.text("path").map_err(general)?;
        let folder = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if !folder.exists() {
            return stop(2, format!("Output directory {} does not exist", folder.display()), "");
        }
        let text = match kind {
            "json" => report::json_report(&summary, &results),
            "junit" => report::junit_report(&results, &hostname::get().unwrap_or_default().to_string_lossy())
                .or_else(|why| stop(1, why, ""))?,
            _ => report::html_report(&summary, &results, &started, &finished, environment.as_deref()),
        };
        std::fs::write(path, text).map_err(|e| general(files::error(&e, "open", Path::new(path)).message))?;
        println!("{}", style::dim(style::grey(format!("Wrote {kind} results to {path}"))));
    }
    Ok(i32::from(report::has_failures(&summary)))
}
