//! JS bindings for `parity/adapters/core.ts`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use napi_derive::napi;

pub mod js;
pub mod port;
pub mod wire;

#[allow(unused_imports)]
use serde_json::Value;

/// mimalloc: faster than the system allocator per call, and batches on all cores do not
/// serialize on it.
#[cfg(feature = "global-allocator")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[allow(dead_code)]
fn run<T>(f: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

#[allow(dead_code)]
async fn run_async<T>(f: impl std::future::Future<Output = Result<T, String>>) -> napi::Result<T> {
    use futures::FutureExt as _;
    match std::panic::AssertUnwindSafe(f).catch_unwind().await {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

/// `readYaml`.
#[napi(js_name = "readYaml")]
pub fn read_yaml(text: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::read_yaml(text)?;
        crate::js::to_json(&out)
    })
}

/// `readRequest`.
#[napi(js_name = "readRequest")]
pub fn read_request(text: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::read_request(text)?;
        crate::js::to_json(&out)
    })
}

/// `readFolder`.
#[napi(js_name = "readFolder")]
pub fn read_folder(text: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::read_folder(text)?;
        crate::js::to_json(&out)
    })
}

/// `readCollection`.
#[napi(js_name = "readCollection")]
pub fn read_collection(text: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::read_collection(text)?;
        crate::js::to_json(&out)
    })
}

/// `readEnvironment`.
#[napi(js_name = "readEnvironment")]
pub fn read_environment(text: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::read_environment(text)?;
        crate::js::to_json(&out)
    })
}

/// `writeEnvironment`.
#[napi(js_name = "writeEnvironment")]
pub fn write_environment(environment: String) -> napi::Result<String> {
    crate::run(move || {
        let environment = crate::js::from_json(&environment)?;
        let out = port::write_environment(environment)?;
        Ok(out)
    })
}

/// `writeRequest`.
#[napi(js_name = "writeRequest")]
pub fn write_request(item: String, format: String) -> napi::Result<String> {
    crate::run(move || {
        let item = crate::js::from_json(&item)?;
        let out = port::write_request(item, format)?;
        Ok(out)
    })
}

/// `writeFolder`.
#[napi(js_name = "writeFolder")]
pub fn write_folder(root: String, format: String) -> napi::Result<String> {
    crate::run(move || {
        let root = crate::js::from_json(&root)?;
        let out = port::write_folder(root, format)?;
        Ok(out)
    })
}

/// `writeCollection`.
#[napi(js_name = "writeCollection")]
pub fn write_collection(root: String, config: String, format: String) -> napi::Result<String> {
    crate::run(move || {
        let root = crate::js::from_json(&root)?;
        let config = crate::js::from_json(&config)?;
        let out = port::write_collection(root, config, format)?;
        Ok(out)
    })
}

/// `parseJson`.
#[napi(js_name = "parseJson")]
pub fn parse_json(text: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::parse_json(text)?;
        crate::js::to_json(&out)
    })
}

/// `interpolate`.
#[napi(js_name = "interpolate")]
pub fn interpolate(text: String, variables: String) -> napi::Result<String> {
    crate::run(move || {
        let variables = crate::js::from_json(&variables)?;
        let out = port::interpolate(text, variables)?;
        Ok(out)
    })
}

/// `query`.
#[napi(js_name = "query")]
pub fn query(data: String, path: String, filters: String) -> napi::Result<String> {
    crate::run(move || {
        let data = crate::js::from_json(&data)?;
        let filters = crate::js::from_json(&filters)?;
        let out = port::query(data, path, filters)?;
        crate::js::to_json(&out)
    })
}

/// `decomment`.
#[napi(js_name = "decomment")]
pub fn decomment(body: String) -> napi::Result<String> {
    crate::run(move || {
        let out = port::decomment(body)?;
        Ok(out)
    })
}

/// `formatLog`.
#[napi(js_name = "formatLog")]
pub fn format_log(values: String, colors: bool) -> napi::Result<String> {
    crate::run(move || {
        let values = crate::js::from_json(&values)?;
        let out = port::format_log(values, colors)?;
        Ok(out)
    })
}

/// `sendCookies`.
#[napi(js_name = "sendCookies")]
pub fn send_cookies(received: String, urls: Vec<String>) -> napi::Result<Vec<String>> {
    crate::run(move || {
        let received = crate::js::from_json(&received)?;
        let out = port::send_cookies(received, urls)?;
        Ok(out)
    })
}

/// `signOAuth1`.
#[napi(js_name = "signOAuth1")]
pub fn sign_o_auth1(request: String) -> napi::Result<String> {
    crate::run(move || {
        let request = crate::js::from_json(&request)?;
        let out = port::sign_o_auth1(request)?;
        crate::js::to_json(&out)
    })
}

/// `signDigest`.
#[napi(js_name = "signDigest")]
pub async fn sign_digest(
    url: String,
    method: String,
    login: String,
    challenge: String,
) -> napi::Result<String> {
    crate::run_async(async move {
        let login = crate::js::from_json(&login)?;
        let out = port::sign_digest(url, method, login, challenge).await?;
        Ok(out)
    })
    .await
}

/// `signEdgeGrid`.
#[napi(js_name = "signEdgeGrid")]
pub async fn sign_edge_grid(config: String, request: String) -> napi::Result<String> {
    crate::run_async(async move {
        let config = crate::js::from_json(&config)?;
        let request = crate::js::from_json(&request)?;
        let out = port::sign_edge_grid(config, request).await?;
        Ok(out)
    })
    .await
}

/// `signAws`.
#[napi(js_name = "signAws")]
pub async fn sign_aws(
    config: String,
    method: String,
    url: String,
    headers: String,
    body: String,
) -> napi::Result<String> {
    crate::run_async(async move {
        let config = crate::js::from_json(&config)?;
        let headers = crate::js::from_json(&headers)?;
        let out = port::sign_aws(config, method, url, headers, body).await?;
        crate::js::to_json(&out)
    })
    .await
}

/// `signToken`.
#[napi(js_name = "signToken")]
pub fn sign_token(payload: String, secret: String, options: String) -> napi::Result<String> {
    crate::run(move || {
        let payload = crate::js::from_json(&payload)?;
        let secret = crate::js::from_json(&secret)?;
        let options = crate::js::from_json(&options)?;
        let out = port::sign_token(payload, secret, options)?;
        Ok(out)
    })
}

/// `verifyToken`.
#[napi(js_name = "verifyToken")]
pub fn verify_token(token: String, secret: String, options: String) -> napi::Result<String> {
    crate::run(move || {
        let token = crate::js::from_json(&token)?;
        let secret = crate::js::from_json(&secret)?;
        let options = crate::js::from_json(&options)?;
        let out = port::verify_token(token, secret, options)?;
        crate::js::to_json(&out)
    })
}

/// `decodeToken`.
#[napi(js_name = "decodeToken")]
pub fn decode_token(token: String, options: String) -> napi::Result<String> {
    crate::run(move || {
        let token = crate::js::from_json(&token)?;
        let options = crate::js::from_json(&options)?;
        let out = port::decode_token(token, options)?;
        crate::js::to_json(&out)
    })
}

// ---- the binary wire ------------------------------------------------------------------------

type WireBuffers = (
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint32Array,
);

thread_local! {
    static WIRE: std::cell::RefCell<Option<WireBuffers>> = const { std::cell::RefCell::new(None) };
    static PENDING: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers the argument, result and argument-length buffers `index.cjs` uses.
#[napi(js_name = "rustAnythingWireInit")]
pub fn rust_anything_wire_init(
    input: napi::bindgen_prelude::Uint8Array,
    output: napi::bindgen_prelude::Uint8Array,
    mut len: napi::bindgen_prelude::Uint32Array,
) {
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        if let Some((_, _, old)) = w.as_mut() {
            // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
            let old = unsafe { old.as_mut() };
            if let Some(owner) = old.get_mut(1) {
                *owner = 0;
            }
        }
        // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
        if let Some(owner) = unsafe { len.as_mut() }.get_mut(1) {
            *owner = 1;
        }
        *w = Some((input, output, len));
    });
}

/// Copies a result that did not fit into the (now larger) result buffer.
#[napi(js_name = "rustAnythingWireFlush")]
pub fn rust_anything_wire_flush() -> f64 {
    let bytes = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let Some((_, output, _)) = w.as_mut() else {
            return -1.0;
        };
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n as f64
    })
}

/// Reads the argument bytes (`wLen[0]` of them), runs `f`, and writes its result; a negative
/// return is the size of a result that did not fit, kept for `rustAnythingWireFlush`.
fn wire_io(
    f: impl FnOnce(&mut wire::Reader, &mut wire::Writer) -> Result<(), String>,
) -> napi::Result<f64> {
    WIRE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some((input, output, len)) = guard.as_mut() else {
            return Err(napi::Error::from_reason(
                "rust-anything: the wire buffers are not registered",
            ));
        };
        let len = (len.first().copied().unwrap_or(0) as usize).min(input.len());
        let mut w = wire::Writer(SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut())));
        w.0.clear();
        let result = run(|| f(&mut wire::Reader::new(&input[..len]), &mut w));
        let keep = |w: wire::Writer| SCRATCH.with(|s| *s.borrow_mut() = w.0);
        match result {
            // A result of another shape than the TS type: JS runs the call through JSON.
            Err(e) if e.reason.starts_with(wire::MISMATCH) => {
                keep(w);
                return Ok(f64::NAN);
            }
            Err(e) => {
                keep(w);
                let mut m = wire::Writer::default();
                m.string16(&e.reason);
                // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
                let out = unsafe { output.as_mut() };
                if m.0.len() > out.len() {
                    return Err(e);
                }
                out[..m.0.len()].copy_from_slice(&m.0);
                return Ok(f64::INFINITY);
            }
            Ok(()) => {}
        }
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = w.0.len();
        if n > out.len() {
            PENDING.with(|p| *p.borrow_mut() = w.0);
            return Ok(-(n as f64));
        }
        out[..n].copy_from_slice(&w.0);
        keep(w);
        Ok(n as f64)
    })
}

static S_READ_YAML_OUT: wire::Schema = wire::Schema::Dyn;

/// `readYaml` over the binary wire.
#[napi(js_name = "readYamlWire")]
pub fn read_yaml_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let out = &port::read_yaml(text)?;
        wire::write_value(w, out, &S_READ_YAML_OUT)?;
        Ok(())
    })
}

static S_READ_REQUEST_OUT: wire::Schema = wire::Schema::Dyn;

/// `readRequest` over the binary wire.
#[napi(js_name = "readRequestWire")]
pub fn read_request_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let out = &port::read_request(text)?;
        wire::write_value(w, out, &S_READ_REQUEST_OUT)?;
        Ok(())
    })
}

static S_READ_FOLDER_OUT: wire::Schema = wire::Schema::Dyn;

/// `readFolder` over the binary wire.
#[napi(js_name = "readFolderWire")]
pub fn read_folder_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let out = &port::read_folder(text)?;
        wire::write_value(w, out, &S_READ_FOLDER_OUT)?;
        Ok(())
    })
}

static S_READ_COLLECTION_OUT: wire::Schema = wire::Schema::Dyn;

/// `readCollection` over the binary wire.
#[napi(js_name = "readCollectionWire")]
pub fn read_collection_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let out = &port::read_collection(text)?;
        wire::write_value(w, out, &S_READ_COLLECTION_OUT)?;
        Ok(())
    })
}

static S_READ_ENVIRONMENT_OUT: wire::Schema = wire::Schema::Dyn;

/// `readEnvironment` over the binary wire.
#[napi(js_name = "readEnvironmentWire")]
pub fn read_environment_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let out = &port::read_environment(text)?;
        wire::write_value(w, out, &S_READ_ENVIRONMENT_OUT)?;
        Ok(())
    })
}

static S_WRITE_ENVIRONMENT_0: wire::Schema = wire::Schema::Dyn;

/// `writeEnvironment` over the binary wire.
#[napi(js_name = "writeEnvironmentWire")]
pub fn write_environment_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let environment: serde_json::Value = wire::read_value(r, &S_WRITE_ENVIRONMENT_0)?;
        let out = &port::write_environment(environment)?;
        w.string16(out);
        Ok(())
    })
}

static S_WRITE_REQUEST_0: wire::Schema = wire::Schema::Dyn;

/// `writeRequest` over the binary wire.
#[napi(js_name = "writeRequestWire")]
pub fn write_request_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let item: serde_json::Value = wire::read_value(r, &S_WRITE_REQUEST_0)?;
        let format: String = r.string16()?;
        let out = &port::write_request(item, format)?;
        w.string16(out);
        Ok(())
    })
}

static S_WRITE_FOLDER_0: wire::Schema = wire::Schema::Dyn;

/// `writeFolder` over the binary wire.
#[napi(js_name = "writeFolderWire")]
pub fn write_folder_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let root: serde_json::Value = wire::read_value(r, &S_WRITE_FOLDER_0)?;
        let format: String = r.string16()?;
        let out = &port::write_folder(root, format)?;
        w.string16(out);
        Ok(())
    })
}

static S_WRITE_COLLECTION_0: wire::Schema = wire::Schema::Dyn;
static S_WRITE_COLLECTION_1: wire::Schema = wire::Schema::Dyn;

/// `writeCollection` over the binary wire.
#[napi(js_name = "writeCollectionWire")]
pub fn write_collection_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let root: serde_json::Value = wire::read_value(r, &S_WRITE_COLLECTION_0)?;
        let config: serde_json::Value = wire::read_value(r, &S_WRITE_COLLECTION_1)?;
        let format: String = r.string16()?;
        let out = &port::write_collection(root, config, format)?;
        w.string16(out);
        Ok(())
    })
}

static S_PARSE_JSON_OUT: wire::Schema = wire::Schema::Dyn;

/// `parseJson` over the binary wire.
#[napi(js_name = "parseJsonWire")]
pub fn parse_json_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let out = &port::parse_json(text)?;
        wire::write_value(w, out, &S_PARSE_JSON_OUT)?;
        Ok(())
    })
}

static S_INTERPOLATE_1: wire::Schema = wire::Schema::Dyn;

/// `interpolate` over the binary wire.
#[napi(js_name = "interpolateWire")]
pub fn interpolate_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let text: String = r.string16()?;
        let variables: serde_json::Value = wire::read_value(r, &S_INTERPOLATE_1)?;
        let out = &port::interpolate(text, variables)?;
        w.string16(out);
        Ok(())
    })
}

static S_QUERY_0: wire::Schema = wire::Schema::Dyn;
static S_QUERY_2: wire::Schema = wire::Schema::List(&wire::Schema::Dyn);
static S_QUERY_OUT: wire::Schema = wire::Schema::List(&wire::Schema::Dyn);

/// `query` over the binary wire.
#[napi(js_name = "queryWire")]
pub fn query_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let data: serde_json::Value = wire::read_value(r, &S_QUERY_0)?;
        let path: String = r.string16()?;
        let filters: Vec<serde_json::Value> = r.list(|r| wire::read_value(r, S_QUERY_2.inner()))?;
        let out = &port::query(data, path, filters)?;
        w.tag(1);
        w.count(out.len());
        for x0 in out.iter() {
            wire::write_value(w, x0, S_QUERY_OUT.inner())?;
        }
        Ok(())
    })
}

/// `decomment` over the binary wire.
#[napi(js_name = "decommentWire")]
pub fn decomment_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let body: String = r.string16()?;
        let out = &port::decomment(body)?;
        w.string16(out);
        Ok(())
    })
}

static S_FORMAT_LOG_0: wire::Schema = wire::Schema::List(&wire::Schema::Dyn);

/// `formatLog` over the binary wire.
#[napi(js_name = "formatLogWire")]
pub fn format_log_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let values: Vec<serde_json::Value> =
            r.list(|r| wire::read_value(r, S_FORMAT_LOG_0.inner()))?;
        let colors: bool = r.bool()?;
        let out = &port::format_log(values, colors)?;
        w.string16(out);
        Ok(())
    })
}

static S_SEND_COOKIES_0: wire::Schema = wire::Schema::List(&wire::Schema::Dyn);

/// `sendCookies` over the binary wire.
#[napi(js_name = "sendCookiesWire")]
pub fn send_cookies_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let received: Vec<serde_json::Value> =
            r.list(|r| wire::read_value(r, S_SEND_COOKIES_0.inner()))?;
        let urls: Vec<String> = r.list(|r| r.string16())?;
        let out = &port::send_cookies(received, urls)?;
        w.tag(1);
        w.count(out.len());
        for x0 in out.iter() {
            w.string16(x0);
        }
        Ok(())
    })
}

static S_SIGN_O_AUTH1_0: wire::Schema = wire::Schema::Dyn;
static S_SIGN_O_AUTH1_OUT: wire::Schema = wire::Schema::Dyn;

/// `signOAuth1` over the binary wire.
#[napi(js_name = "signOAuth1Wire")]
pub fn sign_o_auth1_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let request: serde_json::Value = wire::read_value(r, &S_SIGN_O_AUTH1_0)?;
        let out = &port::sign_o_auth1(request)?;
        wire::write_value(w, out, &S_SIGN_O_AUTH1_OUT)?;
        Ok(())
    })
}

static S_SIGN_TOKEN_0: wire::Schema = wire::Schema::Dyn;
static S_SIGN_TOKEN_1: wire::Schema = wire::Schema::Dyn;
static S_SIGN_TOKEN_2: wire::Schema = wire::Schema::Dyn;

/// `signToken` over the binary wire.
#[napi(js_name = "signTokenWire")]
pub fn sign_token_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let payload: serde_json::Value = wire::read_value(r, &S_SIGN_TOKEN_0)?;
        let secret: serde_json::Value = wire::read_value(r, &S_SIGN_TOKEN_1)?;
        let options: serde_json::Value = wire::read_value(r, &S_SIGN_TOKEN_2)?;
        let out = &port::sign_token(payload, secret, options)?;
        w.string16(out);
        Ok(())
    })
}

static S_VERIFY_TOKEN_0: wire::Schema = wire::Schema::Dyn;
static S_VERIFY_TOKEN_1: wire::Schema = wire::Schema::Dyn;
static S_VERIFY_TOKEN_2: wire::Schema = wire::Schema::Dyn;
static S_VERIFY_TOKEN_OUT: wire::Schema = wire::Schema::Dyn;

/// `verifyToken` over the binary wire.
#[napi(js_name = "verifyTokenWire")]
pub fn verify_token_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let token: serde_json::Value = wire::read_value(r, &S_VERIFY_TOKEN_0)?;
        let secret: serde_json::Value = wire::read_value(r, &S_VERIFY_TOKEN_1)?;
        let options: serde_json::Value = wire::read_value(r, &S_VERIFY_TOKEN_2)?;
        let out = &port::verify_token(token, secret, options)?;
        wire::write_value(w, out, &S_VERIFY_TOKEN_OUT)?;
        Ok(())
    })
}

static S_DECODE_TOKEN_0: wire::Schema = wire::Schema::Dyn;
static S_DECODE_TOKEN_1: wire::Schema = wire::Schema::Dyn;
static S_DECODE_TOKEN_OUT: wire::Schema = wire::Schema::Dyn;

/// `decodeToken` over the binary wire.
#[napi(js_name = "decodeTokenWire")]
pub fn decode_token_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let token: serde_json::Value = wire::read_value(r, &S_DECODE_TOKEN_0)?;
        let options: serde_json::Value = wire::read_value(r, &S_DECODE_TOKEN_1)?;
        let out = &port::decode_token(token, options)?;
        wire::write_value(w, out, &S_DECODE_TOKEN_OUT)?;
        Ok(())
    })
}
