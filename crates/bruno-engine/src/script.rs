//! Runs scripts, expressions and assertions inside QuickJS.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::prelude::{Engine, BASE64_STANDARD as B64};
use bruno_core::date;
use bruno_lang::js;
use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, Context, Ctx, Function, IntoJs, Runtime, Value as JsValue};
use serde_json::{json, Map, Value};
use sha2::Digest;

use crate::compiled::BuiltIn;
use crate::cookies::SharedJar;
use crate::files::{normalize, read_text};
use crate::inspect::{self, Look};
use crate::interpolate::{interpolate, odd_number, Vars};
use crate::network::Network;
use crate::watch::{Event, Watch};
use crate::{axios, jwt, mock, query, time};

macro_rules! built_in {
    ($path:literal, $file:literal) => {
        match CStr::from_bytes_with_nul(concat!(include_str!($path), "\0").as_bytes()) {
            Ok(code) => BuiltIn::new(code, $file),
            Err(_) => panic!("a zero byte in the code"),
        }
    };
}

static PRELUDE: BuiltIn = built_in!("../js/prelude.js", c"bruno.js");
/// By the names that the prelude asks for.
static LIBS: [(&str, BuiltIn); 6] = [
    ("ajv", built_in!("../js/libs/ajv.js", c"libs.js")),
    ("buffer", built_in!("../js/libs/buffer.js", c"libs.js")),
    ("chai", built_in!("../js/libs/chai.js", c"libs.js")),
    ("crypto-js", built_in!("../js/libs/crypto-js.js", c"libs.js")),
    ("moment", built_in!("../js/libs/moment.js", c"libs.js")),
    ("tv4", built_in!("../js/libs/tv4.js", c"libs.js")),
];

const BEFORE: &str = "
      (async () => {
        const setTimeout = async(fn, timer) => {
          v = await bru.sleep(timer);
          fn.apply();
        }

        await bru.sleep(0);
        try {
          ";
const AFTER: &str = "
        }
        catch(error) {
          throw error;
        }
        return 'done';
      })()
    ";
/// How long a script that somebody follows waits at most before it looks whether it is stopped.
const PATIENCE: Duration = Duration::from_millis(50);
/// How many lines come before the user's own code.
pub const WRAPPER_LINES: usize = 9;

#[derive(Debug, Clone, Default)]
pub struct ScriptError {
    pub name: String,
    pub message: String,
    pub stack: String,
}

/// What a script left behind.
pub struct Outcome {
    pub state: Value,
    pub error: Option<ScriptError>,
}

/// Runs another request of the collection: path and current state in, response and new state out.
pub type RunRequest<'a> = dyn FnMut(&str, &Value) -> Result<(Value, Value), String> + 'a;

/// What scripts can reach outside the sandbox.
pub struct Host<'a> {
    pub cwd: PathBuf,
    pub cookies: SharedJar,
    pub network: Network,
    pub run_request: &'a mut RunRequest<'a>,
}

type Started = Rc<RefCell<VecDeque<(u32, String, Vec<Value>)>>>;

/// `path.resolve(base, path)`.
pub fn resolve_path(base: &Path, path: &str) -> PathBuf {
    if Path::new(path).is_absolute() {
        normalize(Path::new(""), &[path])
    } else {
        normalize(base, &[path])
    }
}

fn read_module(cwd: &Path, name: &str) -> Result<String, String> {
    let file = if Path::new(name).extension().is_some() { name.to_string() } else { format!("{name}.js") };
    let missing = |_| format!("Cannot find module {name}");
    let root = cwd.canonicalize().map_err(missing)?;
    let path = root.join(file).canonicalize().map_err(missing)?;
    if !path.starts_with(&root) {
        return Err("Access to files outside of the collectionPath is not allowed.".into());
    }
    read_text(&path).map_err(|e| e.message)
}

/// `jwt.sign`, `jwt.verify` and `jwt.decode`; what a script left out is missing from `args`.
fn tokens(op: &str, args: &Value) -> Result<Value, String> {
    let now = (crate::time::now_ms() / 1000) as f64;
    let (value, secret, options) = (args.get("value"), args.get("secret"), args.get("options").unwrap_or(&Value::Null));
    match op {
        "sign" => jwt::sign(value, secret, options, now).map(Value::from),
        "verify" => jwt::verify(value, secret, options, now),
        _ => jwt::decode(value, options),
    }
}

/// Answers the prelude's immediate questions.
fn answer(op: &str, args: &[Value], cwd: &Path, cookies: &SharedJar) -> Result<Value, String> {
    let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
    let bytes = |i: usize| -> Vec<u8> {
        let list = args.get(i).and_then(Value::as_array).into_iter().flatten();
        list.filter_map(Value::as_u64).map(|n| n as u8).collect()
    };
    Ok(match op {
        "interpolate" => {
            let empty = Map::new();
            interpolate(text(0), args.get(1).and_then(Value::as_object).unwrap_or(&empty), false).into()
        }
        "parseUrl" => {
            let (host, path, query) = crate::address::split_for_script(text(0)).ok_or("URL is empty")?;
            json!({"host": host, "pathname": path, "queryString": query})
        }
        "parseJson" => bruno_lang::json::parse(text(0))?,
        "date" => date::parse(text(0)).into(),
        "cookies" => cookies.lock().list(text(0))?,
        "jar" => {
            let (op, url, arg) = (text(0), args.get(1).filter(|u| js::truthy(u)), args.get(2).unwrap_or(&Value::Null));
            let is_read = matches!(op, "getCookies" | "deleteCookies") || (op.ends_with("Cookie") && js::truthy(arg));
            if is_read && op != "setCookie" && url.is_some_and(|u| !u.is_string()) {
                return Err("`url` argument is not a string or URL.".into());
            }
            cookies.lock().call(op, &url.map_or(String::new(), js::to_string), arg)?
        }
        "randomBytes" => {
            let mut b = vec![0u8; args.first().and_then(Value::as_u64).unwrap_or(0) as usize];
            rand::fill(&mut b[..]);
            b.into()
        }
        "utf8" => text(0).as_bytes().into(),
        "hash" if text(0) == "md5" => md5::Md5::digest(bytes(1)).to_vec().into(),
        "hash" => sha1::Sha1::digest(bytes(1)).to_vec().into(),
        "nanoid" => mock::nanoid(21).into(),
        "hexToBinary" => json!({"$binary": B64.encode(hex::decode(text(0)).unwrap_or_default())}),
        "jwt" => return tokens(text(0), args.get(1).unwrap_or(&Value::Null)),
        "byteLength" => text(0).len().into(),
        "resolvePath" => {
            let parts: Vec<&str> = match args.first() {
                Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
                _ => vec![text(0)],
            };
            // An absolute part starts over, as in Node.js.
            let from = parts.iter().rposition(|p| Path::new(p).is_absolute());
            let base = if from.is_some() { PathBuf::new() } else { std::env::current_dir().unwrap_or_default() };
            normalize(&base, &parts[from.unwrap_or(0)..]).to_string_lossy().into()
        }
        "readModule" => read_module(cwd, text(0))?.into(),
        _ => return Err(format!("Unknown host call {op}")),
    })
}

/// A value on its way into the engine, with a negative zero as it is.
fn json_text(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// Reads what the engine wrote; nothing stands for `undefined`.
fn read(json: &str) -> Option<Value> {
    bruno_lang::json::parse(json).ok()
}

fn parse_args(json: &str) -> Vec<Value> {
    match read(json) {
        Some(Value::Array(a)) => a,
        _ => Vec::new(),
    }
}

fn failure(op: &str, message: &str) -> String {
    let name = match message {
        _ if op == "parseJson" => "SyntaxError",
        "Invalid URL" | "e.startsWith is not a function" | inspect::NO_BIG_INTEGERS | inspect::NO_SYMBOLS => {
            "TypeError"
        }
        _ => "Error",
    };
    format!("!{}", json_text(&json!({"name": name, "message": message})))
}

/// Prints the arguments of a `console` function. They follow its name, and the word whether they are
/// what the script gave, or what JSON makes of that.
fn console(mut args: Vec<Value>, watch: &Watch) -> Result<(), &'static str> {
    let is_error = matches!(args[0].as_str(), Some("warn" | "error"));
    let raw = args[2] == true;
    let mut values = args[1].take();
    if !raw {
        tidy(&mut values);
    }
    let look = if is_error { watch.errors() } else { watch.output() };
    let line = inspect::format(values.as_array().map_or(&[], Vec::as_slice), Look { raw, ..look })?;
    if watch.is_on() {
        watch.tell(|| Event::Console {
            level: args[0].as_str().unwrap_or("log").into(),
            values: values.as_array_mut().map(std::mem::take).unwrap_or_default(),
            text: line,
        });
    } else if is_error {
        eprintln!("{line}");
    } else {
        println!("{line}");
    }
    Ok(())
}

/// Bruno copies much of what leaves a script. The copy of anything that looks like an error begins with
/// its name and message.
fn tidy(v: &mut Value) {
    match v {
        Value::Array(items) => items.iter_mut().for_each(tidy),
        Value::Object(fields) => tidy_fields(fields),
        _ => {}
    }
}

fn tidy_fields(fields: &mut Map<String, Value>) {
    if ["message", "stack"].iter().all(|k| fields.get(*k).is_some_and(Value::is_string)) {
        let place = |(k, _): &(String, Value)| match k.as_str() {
            k if js::array_index_key(k).is_some() => 0,
            "name" => 1,
            "message" => 2,
            _ => 3,
        };
        let mut all: Vec<_> = std::mem::take(fields).into_iter().collect();
        all.sort_by_key(place);
        fields.extend(all);
    }
    fields.values_mut().for_each(tidy);
}

/// Bruno also copies variables that were changed, through JSON. It gives up on that when one is a big
/// integer.
pub fn tidy_vars(vars: &mut Vars) {
    if vars.values().filter_map(odd_number).any(|name| name.ends_with('n')) {
        return;
    }
    for v in vars.values_mut() {
        match odd_number(v) {
            Some(_) => *v = Value::Null,
            None if v.as_f64() == Some(0.0) => *v = 0.into(),
            None => {}
        }
    }
    tidy_fields(vars);
}

/// How a promise stands: its state, and what it holds.
fn promise_state<'js>(ctx: Ctx<'js>, v: JsValue<'js>) -> rquickjs::Result<Option<Vec<JsValue<'js>>>> {
    let Some(promise) = v.as_promise() else { return Ok(None) };
    let state = |name: &str| name.into_js(&ctx);
    Ok(Some(match promise.result::<JsValue>() {
        None => vec![state("pending")?],
        Some(Ok(value)) => vec![state("fulfilled")?, value],
        Some(Err(_)) => vec![state("rejected")?, ctx.catch()],
    }))
}

fn install(ctx: &Ctx, cwd: &Path, cookies: &SharedJar, started: &Started, watch: &Watch) -> rquickjs::Result<()> {
    let globals = ctx.globals();
    let (dir, jar, watch) = (cwd.to_path_buf(), cookies.clone(), watch.clone());
    let host = Function::new(ctx.clone(), move |op: String, args: String| -> String {
        let args = parse_args(&args);
        if op == "console" {
            return console(args, &watch).map_or_else(|e| failure(&op, e), |()| "=".into());
        }
        match answer(&op, &args, &dir, &jar) {
            Ok(v) => format!("={}", json_text(&v)),
            // These errors have no name of their own.
            Err(e) if op == "jwt" => format!("!{}", json_text(&e.into())),
            Err(e) => failure(&op, &e),
        }
    })?;
    globals.set("__host", host)?;
    let queue = started.clone();
    let start = Function::new(ctx.clone(), move |id: u32, op: String, args: String| {
        queue.borrow_mut().push_back((id, op, parse_args(&args)));
    })?;
    globals.set("__start", start)?;
    globals.set("__loadLib", Function::new(ctx.clone(), load_lib)?)?;
    globals.set("__promise", Function::new(ctx.clone(), promise_state)?)?;
    let find = Function::new(ctx.clone(), |data: String, path: String, args: Vec<String>, call: Function| -> String {
        let args: Vec<_> = args
            .iter()
            .map(|a| if a == "function" { query::Arg::Function } else { query::Arg::Value(read(a)) })
            .collect();
        let mut filter = |i: usize, item: &Value| -> Result<Option<Value>, Value> {
            let out: String = call.call((i, json_text(item))).map_err(|e| json!(e.to_string()))?;
            match out.strip_prefix('=') {
                Some(value) => Ok(read(value)),
                None => Err(read(&out[1..]).unwrap_or(Value::Null)),
            }
        };
        match query::get(read(&data), read(&path).as_ref(), &args, &mut filter) {
            Ok(Some(v)) => format!("={}", json_text(&v)),
            Ok(None) => "=".into(),
            Err(e) => format!("!{}", json_text(&e)),
        }
    })?;
    globals.set("__query", find)?;
    PRELUDE.run(ctx).map(|_| ())
}

fn load_lib(ctx: Ctx<'_>, name: String) -> rquickjs::Result<Option<JsValue<'_>>> {
    LIBS.iter().find(|(known, _)| *known == name).map(|(_, lib)| lib.run(&ctx)).transpose()
}

fn eval<'js, V: rquickjs::FromJs<'js>>(ctx: &Ctx<'js>, code: &str, file: &str) -> rquickjs::Result<V> {
    let mut options = EvalOptions::default();
    options.strict = false;
    options.filename = Some(file.into());
    ctx.eval_with_options(code, options)
}

fn call<'js, A: rquickjs::function::IntoArgs<'js>>(ctx: &Ctx<'js>, name: &str, args: A) -> rquickjs::Result<String> {
    ctx.globals().get::<_, Function>(name)?.call(args)
}

/// Makes `bru`, `req` and `res` for this code.
fn prepare(ctx: &Ctx, state: &Value, mode: &str, file: &str, code: &str) -> rquickjs::Result<()> {
    let state = json_text(state);
    let any_odd = state.contains("-0.0") || state.contains(r"\u0000");
    ctx.globals().get::<_, Function>("__prepare")?.call((state, mode, any_odd, file, code))
}

/// Turns the pending exception into plain data.
fn thrown(ctx: &Ctx) -> Value {
    let error: JsValue = ctx.catch();
    let text: rquickjs::Result<String> = ctx
        .globals()
        .get::<_, Function>("__describe")
        .and_then(|f| f.call((error,)))
        .and_then(|v: JsValue| Ok(ctx.json_stringify(v)?.map(|s| s.to_string()).transpose()?.unwrap_or_default()));
    text.ok()
        .and_then(|t| read(&t))
        .unwrap_or_else(|| json!({"name": "Error", "message": "Script failed", "stack": ""}))
}

fn as_error(v: &Value) -> ScriptError {
    let get = |k: &str| js::get_str(v, k).unwrap_or_default().to_string();
    ScriptError { name: get("name"), message: get("message"), stack: get("stack").trim_end_matches('\n').into() }
}

fn new_runtime(watch: &Watch) -> Result<Runtime, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_max_stack_size(4 << 20);
    if watch.is_on() {
        // Ends even a script that does nothing but loop.
        let watch = watch.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || watch.is_stopped())));
    }
    Ok(runtime)
}

/// Runs a script to completion, including everything it started but did not wait for.
pub fn run(code: &str, file: &str, state: &Value, host: Host) -> Outcome {
    match run_inner(code, file, state, host) {
        Ok(o) => o,
        Err(message) => Outcome {
            state: state.clone(),
            error: Some(ScriptError { name: "Error".into(), message, stack: String::new() }),
        },
    }
}

fn run_inner(code: &str, file: &str, state: &Value, host: Host) -> Result<Outcome, String> {
    let watch = host.network.watch.clone();
    let runtime = new_runtime(&watch)?;
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let started: Started = Rc::default();
    let wrapped = format!("{BEFORE}{}{AFTER}", js::trim(code));
    let mut early = None;
    context.with(|ctx| -> Result<(), String> {
        install(&ctx, &host.cwd, &host.cookies, &started, &watch).catch(&ctx).map_err(|e| e.to_string())?;
        prepare(&ctx, state, "script", file, &wrapped).catch(&ctx).map_err(|e| e.to_string())?;
        match eval::<JsValue>(&ctx, &wrapped, file) {
            Ok(promise) => ctx
                .globals()
                .get::<_, Function>("__watch")
                .and_then(|f| f.call::<_, ()>((promise,)))
                .catch(&ctx)
                .map_err(|e| e.to_string())?,
            Err(_) => early = Some(thrown(&ctx)),
        }
        Ok(())
    })?;

    let (send, receive) = mpsc::channel::<(u32, Result<Value, Value>)>();
    let mut timers: Vec<(Instant, u32)> = Vec::new();
    let mut in_flight = 0;
    let settle = |id: u32, result: Result<Value, Value>| -> Result<(), String> {
        let (ok, value) = match result {
            Ok(v) => (true, v),
            Err(v) => (false, v),
        };
        context.with(|ctx| {
            let f: Function = ctx.globals().get("__settle").map_err(|e| e.to_string())?;
            f.call::<_, ()>((id, ok, json_text(&value))).catch(&ctx).map_err(|e| e.to_string())
        })
    };
    loop {
        watch.check().map_err(|e| e.message)?;
        // Errors inside jobs reject their own promises.
        context.with(|ctx| while ctx.drain_jobs().is_err() {});
        let next = started.borrow_mut().pop_front();
        if let Some((id, op, args)) = next {
            let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
            match op.as_str() {
                "sleep" => {
                    timers.push((Instant::now() + time::timer(js::to_number(text(0))), id));
                }
                "http" => {
                    let (send, network) = (send.clone(), host.network.clone());
                    let (kind, config) = (text(0).to_string(), args.get(1).cloned().unwrap_or(Value::Null));
                    in_flight += 1;
                    std::thread::spawn(move || {
                        let mut result = axios::send(&config, &network, kind != "axios");
                        match &mut result {
                            Ok(reply) if kind == "axios" => tidy(reply),
                            Ok(_) => {}
                            Err(error) => tidy(error),
                        }
                        let _ = send.send((id, result));
                    });
                }
                "runRequest" => {
                    let state = args.get(1).cloned().unwrap_or(Value::Null);
                    let result = match (host.run_request)(text(0), &state) {
                        Ok((response, state)) => json!({"response": response, "state": state}),
                        Err(message) => json!({"response": {"message": message}, "state": state}),
                    };
                    settle(id, Ok(result))?;
                }
                "now" => settle(id, Ok(Value::Null))?,
                other => settle(id, Err(json!({"message": format!("Unknown operation {other}")})))?,
            }
            continue;
        }
        timers.sort_by_key(|t| t.0);
        let due = timers.first().map(|t| t.0.saturating_duration_since(Instant::now()));
        if due.is_some_and(|d| d.is_zero()) {
            let (_, id) = timers.remove(0);
            settle(id, Ok("slept".into()))?;
            continue;
        }
        if in_flight == 0 && due.is_none() {
            break;
        }
        let wait = if watch.is_on() { Some(due.map_or(PATIENCE, |d| d.min(PATIENCE))) } else { due };
        let arrived = match wait {
            Some(d) if in_flight == 0 => {
                std::thread::sleep(d);
                None
            }
            Some(d) => receive.recv_timeout(d).ok(),
            None => receive.recv().ok(),
        };
        if let Some((id, result)) = arrived {
            in_flight -= 1;
            settle(id, result)?;
        }
    }

    context.with(|ctx| {
        let state = call(&ctx, "__state", ()).catch(&ctx).map_err(|e| e.to_string())?;
        let ended: Option<String> = ctx.globals().get("__outcome").map_err(|e| e.to_string())?;
        let ended = ended.and_then(|t| read(&t));
        let error = early.or_else(|| ended?.get("error").cloned());
        let mut state = bruno_lang::json::parse(&state)?;
        for scope in ["env", "global", "collection", "runtime"] {
            let is_changed = js::get(&state, &format!("dirty.{scope}")).is_some_and(js::truthy);
            state[scope].as_object_mut().filter(|_| is_changed).map(tidy_vars);
        }
        Ok(Outcome { state, error: error.as_ref().map(as_error) })
    })
}

/// Values of an expression, including the ones JSON has no form for.
#[derive(Clone, Debug)]
pub struct Tagged(pub Value);

impl Tagged {
    pub fn json(v: impl Into<Value>) -> Self {
        Tagged(json!({"kind": "json", "value": v.into()}))
    }
    pub fn undefined() -> Self {
        Tagged(json!({"kind": "undefined"}))
    }
    /// `None` when the value is `undefined` or cannot be stored.
    pub fn value(&self) -> Option<Value> {
        match js::get_str(&self.0, "kind") {
            Some("json") => self.0.get("value").cloned(),
            Some("undefined") => None,
            Some("number") if self.0["value"] == "-0" => Some((-0.0).into()),
            Some("number" | "bigint") => Some(format!("\0{}", js::to_string(&self.0["value"])).into()),
            _ => Some(Value::Null),
        }
    }
}

/// Evaluates expressions, each in a fresh context, as Bruno does.
pub struct Evaluator {
    runtime: Runtime,
    cwd: PathBuf,
    cookies: SharedJar,
    watch: Watch,
}

impl Evaluator {
    pub fn new(cwd: &Path, cookies: SharedJar, watch: Watch) -> Result<Self, String> {
        Ok(Evaluator { runtime: new_runtime(&watch)?, cwd: cwd.into(), cookies, watch })
    }

    pub fn expression(&self, code: &str, state: &Value) -> Result<Tagged, String> {
        if code.is_empty() {
            return Ok(Tagged::json(code));
        }
        let context = Context::full(&self.runtime).map_err(|e| e.to_string())?;
        context.with(|ctx| {
            install(&ctx, &self.cwd, &self.cookies, &Rc::default(), &self.watch)
                .catch(&ctx)
                .map_err(|e| e.to_string())?;
            let (code, file) = (js::trim(code), "eval.js");
            prepare(&ctx, state, "expression", file, code).catch(&ctx).map_err(|e| e.to_string())?;
            // A failed expression has its error as its value.
            let v = eval::<JsValue>(&ctx, code, file).unwrap_or_else(|_| ctx.catch());
            if v.is_promise() {
                // Bruno's own bookkeeping stumbles over these.
                self.watch.warn("Error executing the script! QuickJSUseAfterFree: Lifetime not alive");
                return Ok(Tagged::undefined());
            }
            let tag = call(&ctx, "__tag", (v,)).catch(&ctx).map_err(|e| e.to_string())?;
            Ok(Tagged(bruno_lang::json::parse(&tag)?))
        })
    }

    /// Reads the right-hand side of an assertion: a literal, or a template.
    pub fn literal(&self, code: &str, state: &Value) -> Result<Tagged, String> {
        if code.is_empty() {
            return Ok(Tagged::json(code));
        }
        let code = js::trim(code);
        let number = js::to_number(code);
        if !number.is_nan() {
            const MAX_SAFE: f64 = 9_007_199_254_740_991.0;
            return Ok(match number {
                n if n > MAX_SAFE => Tagged::json(code),
                n if n.is_infinite() => Tagged(json!({"kind": "number", "value": "-Infinity"})),
                _ if code.is_empty() => Tagged(json!({"kind": "number", "value": "NaN"})),
                // Whole numbers go through parseInt, which stops at `0x` and `e`.
                n if n.fract() == 0.0 => match js::parse_int(code) {
                    Some(n) => Tagged::json(js::num(n)),
                    None => Tagged(json!({"kind": "number", "value": "NaN"})),
                },
                n => Tagged::json(js::num(n)),
            });
        }
        match code {
            "true" => return Ok(Tagged::json(true)),
            "false" => return Ok(Tagged::json(false)),
            "null" => return Ok(Tagged::json(Value::Null)),
            "undefined" => return Ok(Tagged::undefined()),
            _ => {}
        }
        let quoted = |q: char| code.len() > 1 && code.starts_with(q) && code.ends_with(q);
        let inner = if quoted('"') || quoted('\'') { &code[1..code.len() - 1] } else { code };
        if !inner.contains(['`', '\\', '$']) {
            return Ok(Tagged::json(inner));
        }
        self.expression(&format!("`{inner}`"), state)
    }
}

/// Compares values with chai and keeps the library loaded between checks.
pub struct Checker {
    context: Context,
    _runtime: Runtime,
}

impl Checker {
    pub fn new(cwd: &Path, cookies: &SharedJar, watch: &Watch) -> Result<Self, String> {
        let runtime = new_runtime(watch)?;
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        let ready =
            |ctx: Ctx| install(&ctx, cwd, cookies, &Rc::default(), watch).catch(&ctx).map_err(|e| e.to_string());
        context.with(ready)?;
        Ok(Checker { context, _runtime: runtime })
    }

    /// `None` when the check holds, otherwise chai's explanation.
    pub fn check(&self, operator: &str, lhs: &Tagged, rhs: &[Tagged]) -> Result<Option<String>, String> {
        let rhs: Value = rhs.iter().map(|t| t.0.clone()).collect();
        let out = self.context.with(|ctx| {
            call(&ctx, "__check", (operator, json_text(&lhs.0), json_text(&rhs))).catch(&ctx).map_err(|e| e.to_string())
        })?;
        Ok(out.strip_prefix('!').map(str::to_string))
    }
}
