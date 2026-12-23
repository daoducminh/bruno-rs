//! Runs scripts, expressions and assertions inside QuickJS.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::prelude::{Engine, BASE64_STANDARD as B64, BASE64_URL_SAFE_NO_PAD as B64URL};
use bruno_lang::js;
use hmac::{Hmac, Mac};
use rquickjs::context::EvalOptions;
use rquickjs::{CatchResultExt, Context, Ctx, Function, Runtime, Value as JsValue};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::cookies::Jar;
use crate::http::Transport;
use crate::interpolate::interpolate;
use crate::{axios, inspect, mock, query};

const PRELUDE: &str = include_str!("../js/prelude.js");
const LIBS: &str = include_str!("../js/libs.js");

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
/// How many lines come before the user's own code.
pub const WRAPPER_LINES: usize = 9;

/// The message Node.js gives for a failed file operation.
pub fn node_io_error(e: &io::Error, action: &str, path: &Path) -> String {
    let what = match e.kind() {
        io::ErrorKind::NotFound => "ENOENT: no such file or directory",
        io::ErrorKind::PermissionDenied => "EACCES: permission denied",
        io::ErrorKind::IsADirectory => return "EISDIR: illegal operation on a directory, read".into(),
        _ => return format!("{e}, {action} '{}'", path.display()),
    };
    format!("{what}, {action} '{}'", path.display())
}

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
    pub cookies: Rc<RefCell<Jar>>,
    pub transport: Transport,
    pub run_request: &'a mut RunRequest<'a>,
}

type Started = Rc<RefCell<VecDeque<(u32, String, Vec<Value>)>>>;

/// `path.resolve` without touching the disk.
pub fn normalize(base: &Path, parts: &[&str]) -> PathBuf {
    let mut out = PathBuf::new();
    for part in base.components().chain(parts.iter().flat_map(|p| Path::new(p).components())) {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// `path.resolve(base, path)`.
pub fn resolve_path(base: &Path, path: &str) -> PathBuf {
    if Path::new(path).is_absolute() { normalize(Path::new(""), &[path]) } else { normalize(base, &[path]) }
}

fn read_module(cwd: &Path, name: &str) -> Result<String, String> {
    let file = if Path::new(name).extension().is_some() { name.to_string() } else { format!("{name}.js") };
    let missing = |_| format!("Cannot find module {name}");
    let root = cwd.canonicalize().map_err(missing)?;
    let path = root.join(file).canonicalize().map_err(missing)?;
    if !path.starts_with(&root) {
        return Err("Access to files outside of the collectionPath is not allowed.".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| node_io_error(&e, "open", &path))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn jwt_mac<M: Mac + hmac::digest::KeyInit>(key: &str, input: &str) -> Vec<u8> {
    // INFALLIBLE: HMAC takes keys of any length.
    let mut m = <M as Mac>::new_from_slice(key.as_bytes()).expect("any key length");
    m.update(input.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn jwt_signature(algorithm: &str, key: &str, input: &str) -> Result<Vec<u8>, String> {
    Ok(match algorithm {
        "none" => Vec::new(),
        "HS256" => jwt_mac::<Hmac<Sha256>>(key, input),
        "HS384" => jwt_mac::<Hmac<Sha384>>(key, input),
        "HS512" => jwt_mac::<Hmac<Sha512>>(key, input),
        "RS256" | "RS384" | "RS512" => {
            if !key.contains("PRIVATE KEY") {
                return Err(format!("secretOrPrivateKey must be an asymmetric key when using {algorithm}"));
            }
            crate::auth::rsa_sign(key, &format!("SHA{}", &algorithm[2..]), input.as_bytes())?
        }
        "ES256" | "ES384" | "ES512" | "PS256" | "PS384" | "PS512" => {
            return Err(format!("{algorithm} tokens are not supported by bruno-rs"));
        }
        _ => return Err(r#""algorithm" must be a valid string enum value"#.into()),
    })
}

fn jwt_valid(algorithm: &str, key: &str, input: &str, signature: &str) -> Result<bool, String> {
    if !algorithm.starts_with("RS") {
        return Ok(B64URL.encode(jwt_signature(algorithm, key, input)?) == signature);
    }
    use rsa::pkcs1::DecodeRsaPublicKey;
    use rsa::pkcs8::DecodePublicKey;
    use rsa::Pkcs1v15Sign as Sign;
    let key = rsa::RsaPublicKey::from_public_key_pem(key.trim())
        .or_else(|_| rsa::RsaPublicKey::from_pkcs1_pem(key.trim()))
        .map_err(|_| "secretOrPublicKey must be an asymmetric key in PEM format")?;
    let Ok(signature) = B64URL.decode(signature) else { return Ok(false) };
    Ok(match algorithm {
        "RS256" => key.verify(Sign::new::<Sha256>(), &Sha256::digest(input), &signature),
        "RS384" => key.verify(Sign::new::<Sha384>(), &Sha384::digest(input), &signature),
        _ => key.verify(Sign::new::<Sha512>(), &Sha512::digest(input), &signature),
    }
    .is_ok())
}

/// Answers the prelude's immediate questions.
fn answer(op: &str, args: &[Value], cwd: &Path, cookies: &RefCell<Jar>) -> Result<Value, String> {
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
        "cookies" => cookies.borrow_mut().list(text(0)).into(),
        "jar" => cookies.borrow_mut().call(text(0), text(1), args.get(2).unwrap_or(&Value::Null))?,
        "randomBytes" => {
            let mut b = vec![0u8; args.first().and_then(Value::as_u64).unwrap_or(0) as usize];
            rand::fill(&mut b[..]);
            b.into()
        }
        "utf8" => text(0).as_bytes().into(),
        "hash" if text(0) == "md5" => md5::Md5::digest(bytes(1)).to_vec().into(),
        "hash" => sha1::Sha1::digest(bytes(1)).to_vec().into(),
        "nanoid" => mock::nanoid(21).into(),
        "base64url" => B64URL.encode(text(0)).into(),
        "fromBase64url" => {
            let raw = B64URL.decode(text(0).trim_end_matches('=')).map_err(|e| e.to_string())?;
            String::from_utf8(raw).map_err(|e| e.to_string())?.into()
        }
        "hexToBinary" => json!({"$binary": B64.encode(hex::decode(text(0)).unwrap_or_default())}),
        "jwtSign" => B64URL.encode(jwt_signature(text(0), text(1), text(2))?).into(),
        "jwtVerify" => jwt_valid(text(0), text(1), text(2), text(3))?.into(),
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

fn json_text(v: &Value) -> String {
    js::json_stringify(v, 0)
}

fn parse_args(json: &str) -> Vec<Value> {
    match serde_json::from_str(json) {
        Ok(Value::Array(a)) => a,
        _ => Vec::new(),
    }
}

fn failure(message: &str) -> String {
    format!("!{}", json_text(&json!({"name": "Error", "message": message})))
}

fn install(ctx: &Ctx, cwd: &Path, cookies: &Rc<RefCell<Jar>>, started: &Started) -> rquickjs::Result<()> {
    let globals = ctx.globals();
    let (dir, jar) = (cwd.to_path_buf(), cookies.clone());
    let host = Function::new(ctx.clone(), move |op: String, args: String| -> String {
        let args = parse_args(&args);
        if op == "console" {
            let level = args.first().and_then(Value::as_str).unwrap_or("log");
            let line = inspect::format(args.get(1).and_then(Value::as_array).map_or(&[][..], |a| a));
            if matches!(level, "warn" | "error") { eprintln!("{line}") } else { println!("{line}") }
            return "=".into();
        }
        match answer(&op, &args, &dir, &jar) {
            Ok(v) => format!("={}", json_text(&v)),
            Err(e) => failure(&e),
        }
    })?;
    globals.set("__host", host)?;
    let queue = started.clone();
    let start = Function::new(ctx.clone(), move |id: u32, op: String, args: String| {
        queue.borrow_mut().push_back((id, op, parse_args(&args)));
    })?;
    globals.set("__start", start)?;
    let load = Function::new(ctx.clone(), load_libs)?;
    globals.set("__loadLibs", load)?;
    let find = Function::new(ctx.clone(), |data: String, path: String, args: Vec<String>, call: Function| -> String {
        let source: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
        let mut filter = |i: usize, item: &Value| -> Result<Option<Value>, String> {
            match args.get(i).map(String::as_str) {
                Some("f") => {
                    let out: String = call.call((i, json_text(item))).map_err(|e| e.to_string())?;
                    Ok(serde_json::from_str(&out).ok())
                }
                Some(pattern) => {
                    let pattern: Value = serde_json::from_str(pattern).unwrap_or(Value::Null);
                    Ok(Some(query::matches_object(&pattern, item).into()))
                }
                None => Err(format!("missing predicate #{i}")),
            }
        };
        match query::get(&source, &path, args.len(), &mut filter) {
            Ok(Some(v)) => format!("={}", json_text(&v)),
            Ok(None) => "=".into(),
            Err(e) => failure(&e),
        }
    })?;
    globals.set("__query", find)?;
    eval::<()>(ctx, PRELUDE, "bruno.js")
}

fn load_libs(ctx: Ctx<'_>) -> rquickjs::Result<rquickjs::Object<'_>> {
    eval::<()>(&ctx, LIBS, "libs.js")?;
    ctx.globals().get("__libs")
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

/// Turns the pending exception into plain data.
fn thrown(ctx: &Ctx) -> Value {
    let error: JsValue = ctx.catch();
    let text: rquickjs::Result<String> =
        ctx.globals().get::<_, Function>("__describe").and_then(|f| f.call((error,))).and_then(|v: JsValue| {
            Ok(ctx.json_stringify(v)?.map(|s| s.to_string()).transpose()?.unwrap_or_default())
        });
    text.ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({"name": "Error", "message": "Script failed", "stack": ""}))
}

fn as_error(v: &Value) -> ScriptError {
    let get = |k: &str| js::get_str(v, k).unwrap_or_default().to_string();
    // Frames inside the scripting API mean nothing to the reader.
    let stack = get("stack");
    let stack: Vec<_> = stack.lines().filter(|l| !l.contains("(bruno.js:") && !l.contains("(libs.js:")).collect();
    ScriptError { name: get("name"), message: get("message"), stack: stack.join("\n") }
}

fn new_runtime() -> Result<Runtime, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_max_stack_size(4 << 20);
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
    let runtime = new_runtime()?;
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let started: Started = Rc::default();
    let wrapped = format!("{BEFORE}{}{AFTER}", js::trim(code));
    let mut early = None;
    context.with(|ctx| -> Result<(), String> {
        install(&ctx, &host.cwd, &host.cookies, &started).catch(&ctx).map_err(|e| e.to_string())?;
        ctx.globals()
            .get::<_, Function>("__prepare")
            .and_then(|f| f.call::<_, ()>((json_text(state), "script")))
            .catch(&ctx)
            .map_err(|e| e.to_string())?;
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
        // Errors inside jobs reject their own promises.
        context.with(|ctx| while ctx.drain_jobs().is_err() {});
        let next = started.borrow_mut().pop_front();
        if let Some((id, op, args)) = next {
            let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or_default();
            match op.as_str() {
                "sleep" => {
                    let ms = js::to_number(text(0)).max(1.0).min(i32::MAX as f64);
                    let ms = if ms.is_nan() { 1.0 } else { ms };
                    timers.push((Instant::now() + Duration::from_secs_f64(ms / 1000.0), id));
                }
                "http" => {
                    let (send, transport) = (send.clone(), host.transport.clone());
                    let (kind, config) = (text(0).to_string(), args.get(1).cloned().unwrap_or(Value::Null));
                    in_flight += 1;
                    std::thread::spawn(move || {
                        let result = if kind == "axios" {
                            axios::send(&config, &Transport { system: transport.system, ..Default::default() }, false)
                        } else {
                            axios::send(&config, &transport, true)
                        };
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
        let arrived = match (in_flight, due) {
            (0, None) => break,
            (0, Some(d)) => {
                std::thread::sleep(d);
                None
            }
            (_, Some(d)) => receive.recv_timeout(d).ok(),
            (_, None) => receive.recv().ok(),
        };
        if let Some((id, result)) = arrived {
            in_flight -= 1;
            settle(id, result)?;
        }
    }

    context.with(|ctx| {
        let state = call(&ctx, "__state", ()).catch(&ctx).map_err(|e| e.to_string())?;
        let ended: Option<String> = ctx.globals().get("__outcome").map_err(|e| e.to_string())?;
        let ended = ended.and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let error = early.or_else(|| ended?.get("error").cloned());
        Ok(Outcome { state: serde_json::from_str(&state).map_err(|e| e.to_string())?, error: error.as_ref().map(as_error) })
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
            _ => Some(Value::Null),
        }
    }
}

/// Evaluates expressions, each in a fresh context, as Bruno does.
pub struct Evaluator {
    runtime: Runtime,
    cwd: PathBuf,
    cookies: Rc<RefCell<Jar>>,
}

impl Evaluator {
    pub fn new(cwd: &Path, cookies: Rc<RefCell<Jar>>) -> Result<Self, String> {
        Ok(Evaluator { runtime: new_runtime()?, cwd: cwd.into(), cookies })
    }

    pub fn expression(&self, code: &str, state: &Value) -> Result<Tagged, String> {
        if code.is_empty() {
            return Ok(Tagged::json(code));
        }
        let context = Context::full(&self.runtime).map_err(|e| e.to_string())?;
        context.with(|ctx| {
            install(&ctx, &self.cwd, &self.cookies, &Rc::default()).catch(&ctx).map_err(|e| e.to_string())?;
            let prepare: Function = ctx.globals().get("__prepare").map_err(|e| e.to_string())?;
            prepare.call::<_, ()>((json_text(state), "expression")).catch(&ctx).map_err(|e| e.to_string())?;
            match eval::<JsValue>(&ctx, js::trim(code), "eval.js") {
                Ok(v) => {
                    let tag = call(&ctx, "__tag", (v,)).catch(&ctx).map_err(|e| e.to_string())?;
                    Ok(Tagged(serde_json::from_str(&tag).map_err(|e| e.to_string())?))
                }
                // A failed expression has its error as its value.
                Err(_) => Ok(Tagged::json(thrown(&ctx))),
            }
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
    pub fn new(cwd: &Path, cookies: &Rc<RefCell<Jar>>) -> Result<Self, String> {
        let runtime = new_runtime()?;
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        context.with(|ctx| install(&ctx, cwd, cookies, &Rc::default()).catch(&ctx).map_err(|e| e.to_string()))?;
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
