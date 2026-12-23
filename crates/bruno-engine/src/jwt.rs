//! JSON Web Tokens as the `jsonwebtoken` package makes, reads and checks them.

use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD as B64URL};
use bruno_lang::js;
use hmac::{Hmac, Mac};
use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::rand_core::OsRng;
use rsa::traits::PublicKeyParts;
use rsa::{Pkcs1v15Sign, Pss, RsaPrivateKey, RsaPublicKey};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::interpolate::regex;

const ALGORITHMS: [&str; 13] = [
    "HS256", "HS384", "HS512", "RS256", "RS384", "RS512", "PS256", "PS384", "PS512", "ES256", "ES384", "ES512", "none",
];

const UNSUPPORTED: &str = "bruno-rs cannot use this kind of key for tokens";

enum Key {
    Secret(Vec<u8>),
    Rsa { public: RsaPublicKey, private: Option<RsaPrivateKey> },
    /// The size of the curve, the public point and the private number. Curves without an algorithm have size 0.
    Ec { bits: usize, public: Vec<u8>, private: Option<Vec<u8>> },
    /// A key that no algorithm here goes with.
    Other { kind: &'static str, private: bool },
}

impl Key {
    /// Reads a script's idea of a key: a PEM document, or any text as a secret.
    fn read(v: &Value) -> Option<Key> {
        let (text, passphrase) = match v {
            Value::String(s) => (s.as_str(), None),
            _ => (js::get_str(v, "key")?, js::get_str(v, "passphrase")),
        };
        let pem = unlock(text, passphrase).or_else(|| certificate_key(text));
        let pem = pem.as_deref().unwrap_or(text).trim_end();
        // Any text can come first, such as a block with the parameters of an elliptic curve.
        let block = |label: &str| pem.match_indices(label).map(|(i, _)| i).find(|&i| i == 0 || pem.as_bytes()[i - 1] == b'\n');
        let pem = block("-----BEGIN EC PRIVATE KEY").or_else(|| block("-----BEGIN ")).map_or("", |i| &pem[i..]);
        if let Some(key) = (!pem.is_empty()).then(|| rsa_key(pem).or_else(|| elliptic_key(pem)).or_else(|| other_key(pem))).flatten() {
            return Some(key);
        }
        v.is_string().then(|| Key::Secret(text.as_bytes().to_vec()))
    }

    fn is_private(&self) -> bool {
        matches!(self, Key::Rsa { private: Some(_), .. } | Key::Ec { private: Some(_), .. } | Key::Other { private: true, .. })
    }

    /// Whether this kind of key goes with an algorithm.
    fn check(&self, algorithm: &str) -> Result<(), String> {
        let (kind, allowed) = match self {
            Key::Secret(_) => return Ok(()),
            Key::Rsa { .. } => ("rsa", &["RS256", "PS256", "RS384", "PS384", "RS512", "PS512"][..]),
            Key::Ec { .. } => ("ec", &["ES256", "ES384", "ES512"][..]),
            Key::Other { kind: "rsa-pss", .. } => ("rsa-pss", &["PS256", "PS384", "PS512"][..]),
            Key::Other { kind, .. } => return Err(format!(r#"Unknown key type "{kind}"."#)),
        };
        if !allowed.contains(&algorithm) {
            return Err(format!(r#""alg" parameter for "{kind}" key type must be one of: {}."#, allowed.join(", ")));
        }
        let (size, curve) = match algorithm {
            "ES256" => (256, "prime256v1"),
            "ES384" => (384, "secp384r1"),
            _ => (521, "secp521r1"),
        };
        match self {
            Key::Ec { bits, .. } if *bits != size => Err(format!(r#""alg" parameter "{algorithm}" requires curve "{curve}"."#)),
            _ => Ok(()),
        }
    }
}

fn rsa_key(pem: &str) -> Option<Key> {
    let private = RsaPrivateKey::from_pkcs8_pem(pem).ok().or_else(|| RsaPrivateKey::from_pkcs1_pem(pem).ok());
    let public = private.as_ref().map(RsaPublicKey::from);
    let public = public.or_else(|| RsaPublicKey::from_public_key_pem(pem).ok()).or_else(|| RsaPublicKey::from_pkcs1_pem(pem).ok())?;
    Some(Key::Rsa { public, private })
}

fn elliptic_key(pem: &str) -> Option<Key> {
    macro_rules! read {
        ($($curve:ident $bits:literal)*) => {$({
            let private = $curve::SecretKey::from_pkcs8_pem(pem).ok().or_else(|| $curve::SecretKey::from_sec1_pem(pem).ok());
            let public = private.as_ref().map(|k| k.public_key()).or_else(|| $curve::PublicKey::from_public_key_pem(pem).ok());
            if let Some(public) = public {
                let private = private.map(|k| k.to_bytes().to_vec());
                return Some(Key::Ec { bits: $bits, public: public.to_sec1_bytes().into(), private });
            }
        })*};
    }
    read!(p256 256 p384 384 p521 521);
    None
}

fn other_key(pem: &str) -> Option<Key> {
    let (label, document) = pkcs8::Document::from_pem(pem).ok()?;
    let der = document.as_bytes();
    let elliptic = |private: bool| Some(Key::Ec { bits: 0, public: Vec::new(), private: private.then(Vec::new) });
    let (id, private) = match label {
        "EC PRIVATE KEY" => return elliptic(true),
        "PRIVATE KEY" => (pkcs8::PrivateKeyInfo::try_from(der).ok()?.algorithm.oid, true),
        "PUBLIC KEY" => (pkcs8::spki::SubjectPublicKeyInfoRef::try_from(der).ok()?.algorithm.oid, false),
        _ => return None,
    };
    let kind = match id.to_string().as_str() {
        "1.2.840.10045.2.1" => return elliptic(private),
        "1.2.840.113549.1.1.10" => "rsa-pss",
        "1.2.840.10040.4.1" => "dsa",
        "1.3.101.110" => "x25519",
        "1.3.101.111" => "x448",
        "1.3.101.112" => "ed25519",
        "1.3.101.113" => "ed448",
        _ => return None,
    };
    Some(Key::Other { kind, private })
}

/// Opens a private key that is locked with a passphrase.
fn unlock(pem: &str, passphrase: Option<&str>) -> Option<String> {
    let (_, document) = pkcs8::Document::from_pem(pem.trim()).ok()?;
    let locked = pkcs8::EncryptedPrivateKeyInfo::try_from(document.as_bytes()).ok()?;
    let open = locked.decrypt(passphrase?).ok()?;
    Some(open.to_pem("PRIVATE KEY", pkcs8::LineEnding::LF).ok()?.to_string())
}

/// The public key inside a certificate.
fn certificate_key(pem: &str) -> Option<String> {
    // One DER element: its content and what follows it.
    fn split(der: &[u8]) -> Option<(&[u8], &[u8])> {
        let first = *der.get(1)? as usize;
        let extra = if first < 0x80 { 0 } else { first & 0x7f };
        let size = if extra == 0 { first } else { der.get(2..2 + extra)?.iter().fold(0usize, |n, b| n << 8 | *b as usize) };
        let start = 2 + extra;
        Some((der.get(start..start.checked_add(size)?)?, &der[start + size..]))
    }
    let certificate = rustls_pemfile::certs(&mut pem.as_bytes()).next()?.ok()?;
    let mut rest = split(split(&certificate)?.0)?.0;
    // Version, serial number, algorithm, issuer, validity and subject come first; the version may be missing.
    for _ in 0..if rest.first() == Some(&0xa0) { 6 } else { 5 } {
        rest = split(rest)?.1;
    }
    let key = &rest[..rest.len() - split(rest)?.1.len()];
    Some(pkcs8::Document::try_from(key).ok()?.to_pem("PUBLIC KEY", pkcs8::LineEnding::LF).ok()?.to_string())
}

fn digest(algorithm: &str, data: &[u8]) -> Vec<u8> {
    match &algorithm[algorithm.len() - 3..] {
        "256" => Sha256::digest(data).to_vec(),
        "384" => Sha384::digest(data).to_vec(),
        _ => Sha512::digest(data).to_vec(),
    }
}

fn mac<M: Mac + hmac::digest::KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
    // INFALLIBLE: HMAC takes keys of any length.
    let mut m = <M as Mac>::new_from_slice(key).expect("any key length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

fn hmac_of(algorithm: &str, key: &[u8], data: &[u8]) -> Vec<u8> {
    match algorithm {
        "HS256" => mac::<Hmac<Sha256>>(key, data),
        "HS384" => mac::<Hmac<Sha384>>(key, data),
        _ => mac::<Hmac<Sha512>>(key, data),
    }
}

/// Runs the same code with the types of the digest an algorithm uses.
macro_rules! with_digest {
    ($algorithm:expr, $kind:ident) => {
        match &$algorithm[2..] {
            "256" => $kind::new::<Sha256>(),
            "384" => $kind::new::<Sha384>(),
            _ => $kind::new::<Sha512>(),
        }
    };
}

fn signature(algorithm: &str, key: &Key, data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(match key {
        Key::Secret(secret) => hmac_of(algorithm, secret, data),
        Key::Rsa { private: Some(key), .. } => {
            let hashed = digest(algorithm, data);
            if algorithm.starts_with("PS") {
                key.sign_with_rng(&mut OsRng, with_digest!(algorithm, Pss), &hashed)
            } else {
                key.sign(with_digest!(algorithm, Pkcs1v15Sign), &hashed)
            }
            .map_err(|e| e.to_string())?
        }
        Key::Ec { bits, private: Some(key), .. } => {
            let hashed = digest(algorithm, data);
            macro_rules! sign {
                ($curve:ident) => {{
                    use $curve::ecdsa::signature::hazmat::PrehashSigner;
                    let key = $curve::ecdsa::SigningKey::from_slice(key).map_err(|e| e.to_string())?;
                    let made: $curve::ecdsa::Signature = key.sign_prehash(&hashed).map_err(|e| e.to_string())?;
                    made.to_bytes().to_vec()
                }};
            }
            match bits {
                256 => sign!(p256),
                384 => sign!(p384),
                521 => sign!(p521),
                _ => return Err(UNSUPPORTED.into()),
            }
        }
        _ => return Err(UNSUPPORTED.into()),
    })
}

fn is_valid(algorithm: &str, key: &Key, data: &[u8], signature: &str) -> Result<bool, String> {
    let bytes = lenient(signature);
    Ok(match key {
        Key::Secret(secret) => B64URL.encode(hmac_of(algorithm, secret, data)) == signature,
        Key::Rsa { public, .. } => {
            let hashed = digest(algorithm, data);
            if algorithm.starts_with("PS") {
                public.verify(with_digest!(algorithm, Pss), &hashed, &bytes)
            } else {
                public.verify(with_digest!(algorithm, Pkcs1v15Sign), &hashed, &bytes)
            }
            .is_ok()
        }
        Key::Ec { bits, public, .. } => {
            let wanted = bits.div_ceil(8) * 2;
            if bytes.len() != wanted {
                return Err(format!(r#""{algorithm}" signatures must be "{wanted}" bytes, saw "{}""#, bytes.len()));
            }
            let hashed = digest(algorithm, data);
            macro_rules! verify {
                ($curve:ident) => {{
                    use $curve::ecdsa::signature::hazmat::PrehashVerifier;
                    let key = $curve::ecdsa::VerifyingKey::from_sec1_bytes(public).map_err(|e| e.to_string())?;
                    $curve::ecdsa::Signature::from_slice(&bytes).is_ok_and(|s| key.verify_prehash(&hashed, &s).is_ok())
                }};
            }
            match bits {
                256 => verify!(p256),
                384 => verify!(p384),
                521 => verify!(p521),
                _ => return Err(UNSUPPORTED.into()),
            }
        }
        Key::Other { .. } => return Err(UNSUPPORTED.into()),
    })
}

/// Reads base64 the way Node.js does, which makes the best of what it gets.
fn lenient(text: &str) -> Vec<u8> {
    let config = GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent);
    let whole = if text.len() % 4 == 1 { &text[..text.len() - 1] } else { text };
    GeneralPurpose::new(&URL_SAFE, config).decode(whole).unwrap_or_default()
}

/// `Buffer.from(text, encoding)`.
fn encoded(text: &str, encoding: &str) -> Result<Vec<u8>, String> {
    let units = text.encode_utf16();
    Ok(match encoding.to_ascii_lowercase().as_str() {
        "" | "utf8" | "utf-8" => text.as_bytes().to_vec(),
        "latin1" | "binary" | "ascii" => units.map(|unit| unit as u8).collect(),
        "ucs2" | "ucs-2" | "utf16le" | "utf-16le" => units.flat_map(u16::to_le_bytes).collect(),
        "hex" => {
            let digits: Vec<u8> = text.chars().map_while(|c| c.to_digit(16)).map(|d| d as u8).collect();
            digits.chunks_exact(2).map(|pair| pair[0] << 4 | pair[1]).collect()
        }
        "base64" | "base64url" => {
            let digits = text.chars().take_while(|c| *c != '=').filter(|c| c.is_ascii_alphanumeric() || "+/-_".contains(*c));
            lenient(&digits.collect::<String>().replace('+', "-").replace('/', "_"))
        }
        _ => return Err(format!("Unknown encoding: {encoding}")),
    })
}

/// `n + slack` in JavaScript, where a text is appended to the digits.
fn plus(n: f64, slack: Option<&Value>) -> f64 {
    match slack {
        None => n,
        Some(Value::Bool(on)) => n + f64::from(*on),
        Some(v) => v.as_f64().map_or_else(|| js::to_number(&format!("{}{}", js::number_to_string(n), js::to_string(v))), |s| n + s),
    }
}

/// `now + time`, where text such as `2 days` counts in seconds.
fn timespan(time: &Value, from: f64) -> Option<f64> {
    let Value::String(text) = time else { return time.as_f64().map(|t| from + t) };
    let m = regex!(r"(?i)^(-?(?:[0-9]+)?\.?[0-9]+) *(milliseconds?|msecs?|ms|seconds?|secs?|s|minutes?|mins?|m|hours?|hrs?|h|days?|d|weeks?|w|years?|yrs?|y)?$")
        .captures(text)
        .filter(|_| text.encode_utf16().count() <= 100)?;
    let unit = m.get(2).map_or("ms".into(), |u| u.as_str().to_lowercase());
    let scale = match unit.as_bytes() {
        [b'm', b's', ..] | [b'm', b'i', b'l', ..] => 1.0,
        [b's', ..] => 1000.0,
        [b'm', ..] => 60_000.0,
        [b'h', ..] => 3_600_000.0,
        [b'd', ..] => 86_400_000.0,
        [b'w', ..] => 604_800_000.0,
        _ => 31_557_600_000.0,
    };
    Some((from + js::parse_float(&m[1]) * scale / 1000.0).floor())
}

fn timespan_error(name: &str) -> String {
    format!(r#""{name}" should be a number of seconds or string representing a timespan eg: "1d", "20h", 60"#)
}

/// The name JavaScript has for the type of a value.
fn type_of(v: &Value) -> &'static str {
    match v {
        Value::String(_) => "string",
        Value::Number(_) => "number",
        Value::Bool(_) => "boolean",
        _ => "object",
    }
}

fn check_options(options: &Value) -> Result<(), String> {
    let Value::Object(options) = options else { return Err(r#"Expected "options" to be a plain object."#.into()) };
    for (name, v) in options {
        let whole = |v: &Value| v.as_f64().is_some_and(|n| n.fract() == 0.0);
        let (fits, wanted) = match name.as_str() {
            "expiresIn" | "notBefore" => {
                (whole(v) || v.as_str().is_some_and(|s| !s.is_empty()), "should be a number of seconds or string representing a timespan")
            }
            "audience" => (v.is_string() || v.is_array(), "must be a string or array"),
            "algorithm" => (v.as_str().is_some_and(|a| ALGORITHMS.contains(&a)), "must be a valid string enum value"),
            "header" => (v.is_object(), "must be an object"),
            "encoding" | "issuer" | "subject" | "jwtid" | "keyid" => (v.is_string(), "must be a string"),
            "noTimestamp" | "mutatePayload" | "allowInsecureKeySizes" | "allowInvalidAsymmetricKeyTypes" => (v.is_boolean(), "must be a boolean"),
            _ => return Err(format!(r#""{name}" is not allowed in "options""#)),
        };
        if !fits {
            return Err(format!(r#""{name}" {wanted}"#));
        }
    }
    Ok(())
}

/// `jwt.sign(payload, secret, options)`; `None` stands for `undefined` and `now` counts seconds.
pub fn sign(payload: Option<&Value>, secret: Option<&Value>, options: &Value, now: f64) -> Result<String, String> {
    let option = |k: &str| options.get(k);
    let given = option("algorithm").filter(|v| js::truthy(v));
    let is_object = payload.is_some_and(|p| type_of(p) == "object");
    let mut header = Map::from_iter([("alg".to_string(), given.cloned().unwrap_or("HS256".into()))]);
    if is_object {
        header.insert("typ".into(), "JWT".into());
    }
    if let Some(id) = option("keyid") {
        header.insert("kid".into(), id.clone());
    }
    if let Some(Value::Object(more)) = option("header") {
        header.extend(more.clone());
    }
    let secret = secret.filter(|s| !s.is_null());
    if !secret.is_some_and(js::truthy) && given.is_none_or(|a| a != "none") {
        return Err("secretOrPrivateKey must have a value".into());
    }
    let key = match secret {
        Some(secret) => Some(Key::read(secret).filter(|k| k.is_private() || secret.is_string()).ok_or("secretOrPrivateKey is not valid key material")?),
        None => None,
    };
    // Only a private key counts as one here; other documents are secrets like any text.
    let key = match (key, secret.and_then(Value::as_str)) {
        (Some(key), Some(text)) if !key.is_private() => Some(Key::Secret(text.as_bytes().to_vec())),
        (key, _) => key,
    };
    let algorithm = header["alg"].as_str().ok_or("header.alg.startsWith is not a function")?.to_string();
    let family = algorithm.get(..2).unwrap_or_default();
    match &key {
        Some(Key::Secret(_)) | None if matches!(family, "RS" | "PS" | "ES") => {
            return Err(format!("secretOrPrivateKey must be an asymmetric key when using {algorithm}"));
        }
        Some(Key::Rsa { .. } | Key::Ec { .. } | Key::Other { .. }) if family == "HS" => {
            return Err(format!("secretOrPrivateKey must be a symmetric key when using {algorithm}"));
        }
        Some(Key::Rsa { public, .. }) if matches!(family, "RS" | "PS") && public.n().bits() < 2048 && !option("allowInsecureKeySizes").is_some_and(js::truthy) => {
            return Err(format!("secretOrPrivateKey has a minimum key size of 2048 bits for {algorithm}"));
        }
        _ => {}
    }
    let mut payload = payload.ok_or("payload is required")?.clone();
    if is_object {
        let Value::Object(claims) = &payload else { return Err(r#"Expected "payload" to be a plain object."#.into()) };
        if let Some((name, _)) = claims.iter().find(|(k, v)| matches!(k.as_str(), "iat" | "exp" | "nbf") && !v.is_number()) {
            return Err(format!(r#""{name}" should be a number of seconds"#));
        }
    } else {
        let names = ["expiresIn", "notBefore", "noTimestamp", "audience", "issuer", "subject", "jwtid"];
        let wrong: Vec<_> = names.into_iter().filter(|n| option(n).is_some()).collect();
        if !wrong.is_empty() {
            return Err(format!("invalid {} option for {} payload", wrong.join(","), type_of(&payload)));
        }
    }
    for (name, claim) in [("expiresIn", "exp"), ("notBefore", "nbf")] {
        if option(name).is_some() && payload.get(claim).is_some() {
            return Err(format!(r#"Bad "options.{name}" option the payload already has an "{claim}" property."#));
        }
    }
    check_options(options)?;
    if let Some(key) = key.as_ref().filter(|_| option("allowInvalidAsymmetricKeyTypes").is_none_or(|v| v == false)) {
        key.check(&algorithm)?;
    }
    if let Value::Object(claims) = &mut payload {
        let issued = claims.get("iat").and_then(Value::as_f64).filter(|n| *n != 0.0).unwrap_or(now);
        if option("noTimestamp").is_some_and(js::truthy) {
            claims.shift_remove("iat");
        } else {
            claims.insert("iat".into(), js::num(issued));
        }
        for (name, claim) in [("notBefore", "nbf"), ("expiresIn", "exp")] {
            if let Some(time) = option(name) {
                claims.insert(claim.into(), js::num(timespan(time, issued).ok_or_else(|| timespan_error(name))?));
            }
        }
        for (name, claim) in [("audience", "aud"), ("issuer", "iss"), ("subject", "sub"), ("jwtid", "jti")] {
            let Some(v) = option(name) else { continue };
            if claims.contains_key(claim) {
                return Err(format!(r#"Bad "options.{name}" option. The payload already has an "{claim}" property."#));
            }
            claims.insert(claim.into(), v.clone());
        }
    }
    if !ALGORITHMS.contains(&algorithm.as_str()) {
        let (last, others) = ALGORITHMS.split_last().unwrap_or((&"", &[]));
        let others: Vec<_> = others.iter().map(|a| format!("\"{a}\"")).collect();
        return Err(format!("\"{algorithm}\" is not a valid algorithm.\n  Supported algorithms are:\n  {} and \"{last}\".", others.join(", ")));
    }
    // The header is written with one byte a character.
    let head: Vec<u8> = js::json_stringify(&header.into(), 0).encode_utf16().map(|unit| unit as u8).collect();
    let body = if let Value::String(s) = &payload { s.clone() } else { js::json_stringify(&payload, 0) };
    let body = encoded(&body, option("encoding").and_then(Value::as_str).unwrap_or_default())?;
    let input = format!("{}.{}", B64URL.encode(head), B64URL.encode(body));
    let signature = match &key {
        Some(key) if algorithm != "none" => B64URL.encode(signature(&algorithm, key, input.as_bytes())?),
        _ => String::new(),
    };
    Ok(format!("{input}.{signature}"))
}

struct Decoded {
    header: Value,
    payload: Value,
    signature: String,
}

fn read(token: &str, as_json: bool) -> Result<Option<Decoded>, String> {
    if !regex!(r"^[a-zA-Z0-9_-]+\.[a-zA-Z0-9_-]+\.[a-zA-Z0-9_-]*$").is_match(token) {
        return Ok(None);
    }
    let mut parts = token.split('.').map(str::to_string);
    let mut next = || parts.next().unwrap_or_default();
    let (head, body, signature) = (next(), next(), next());
    let head: String = lenient(&head).into_iter().map(char::from).collect();
    let Some(header) = js::json_parse(&head).filter(js::truthy) else { return Ok(None) };
    let body = String::from_utf8_lossy(&lenient(&body)).into_owned();
    let mut payload = if as_json || js::get_str(&header, "typ") == Some("JWT") { bruno_lang::json::parse(&body)? } else { body.into() };
    if let Some(inner) = payload.as_str().and_then(js::json_parse).filter(|v| v.is_object() || v.is_array()) {
        payload = inner;
    }
    Ok(Some(Decoded { header, payload, signature }))
}

impl Decoded {
    fn into_value(self, complete: bool) -> Value {
        if !complete {
            return self.payload;
        }
        json!({"header": self.header, "payload": self.payload, "signature": self.signature})
    }
}

fn is_complete(options: &Value) -> bool {
    options.get("complete") == Some(&Value::Bool(true))
}

/// `jwt.decode(token, options)`: reads a token without checking it.
pub fn decode(token: Option<&Value>, options: &Value) -> Result<Value, String> {
    let token = match token {
        Some(Value::String(s)) => s.clone(),
        Some(v) => js::json_stringify(v, 0),
        None => return Ok(Value::Null),
    };
    let decoded = read(&token, options.get("json").is_some_and(js::truthy))?;
    Ok(decoded.map_or(Value::Null, |d| d.into_value(is_complete(options))))
}

/// `jwt.verify(token, secret, options)`.
pub fn verify(token: Option<&Value>, secret: Option<&Value>, options: &Value, now: f64) -> Result<Value, String> {
    let option = |k: &str| options.get(k).filter(|v| js::truthy(v));
    let refuse = |message: &str| Err(message.to_string());
    if option("clockTimestamp").is_some_and(|v| !v.is_number()) {
        return refuse("clockTimestamp must be a number");
    }
    if options.get("nonce").is_some_and(|n| n.as_str().is_none_or(|n| js::trim(n).is_empty())) {
        return refuse("nonce must be a non-empty string");
    }
    if options.get("allowInvalidAsymmetricKeyTypes").is_some_and(|v| !v.is_boolean()) {
        return refuse("allowInvalidAsymmetricKeyTypes must be a boolean");
    }
    let now = option("clockTimestamp").and_then(Value::as_f64).unwrap_or(now);
    let Some(token) = token.filter(|t| js::truthy(t)) else { return refuse("jwt must be provided") };
    let Some(token) = token.as_str() else { return refuse("jwt must be a string") };
    if token.split('.').count() != 3 {
        return refuse("jwt malformed");
    }
    let Some(decoded) = read(token, false)? else { return refuse("invalid token") };
    let secret = secret.filter(|s| js::truthy(s));
    let algorithms = options.get("algorithms").filter(|v| js::truthy(v));
    match (decoded.signature.is_empty(), secret) {
        (true, Some(_)) => return refuse("jwt signature is required"),
        (false, None) => return refuse("secret or public key must be provided"),
        (true, None) if algorithms.is_none() => return refuse(r#"please specify "none" in "algorithms" to verify unsigned tokens"#),
        _ => {}
    }
    let key = match secret {
        Some(secret) => Some(Key::read(secret).ok_or("secretOrPublicKey is not valid key material")?),
        None => None,
    };
    let algorithm = js::get_str(&decoded.header, "alg").unwrap_or_default();
    let allowed = match (algorithms, &key) {
        (Some(Value::Array(a)), _) => a.iter().any(|a| Some(a) == decoded.header.get("alg")),
        (Some(Value::String(a)), _) => a.contains(algorithm),
        (Some(_), _) => return refuse("options.algorithms.indexOf is not a function"),
        (None, Some(Key::Ec { .. })) => algorithm.starts_with("ES"),
        (None, Some(Key::Rsa { .. } | Key::Other { .. })) => algorithm.starts_with("RS") || algorithm.starts_with("PS"),
        (None, _) => algorithm.starts_with("HS"),
    };
    if !allowed || !ALGORITHMS.contains(&algorithm) {
        return refuse("invalid algorithm");
    }
    match (&key, &algorithm[..2]) {
        (Some(Key::Rsa { .. } | Key::Ec { .. } | Key::Other { .. }), "HS") => {
            return Err(format!("secretOrPublicKey must be a symmetric key when using {algorithm}"));
        }
        (Some(Key::Secret(_)), "RS" | "PS" | "ES") => {
            return Err(format!("secretOrPublicKey must be an asymmetric key when using {algorithm}"));
        }
        _ => {}
    }
    if let Some(key) = key.as_ref().filter(|_| option("allowInvalidAsymmetricKeyTypes").is_none()) {
        key.check(algorithm)?;
    }
    let input = &token[..token.len() - decoded.signature.len() - 1];
    let valid = match &key {
        Some(key) if algorithm != "none" => is_valid(algorithm, key, input.as_bytes(), &decoded.signature)?,
        _ => algorithm == "none" && decoded.signature.is_empty(),
    };
    if !valid {
        return refuse("invalid signature");
    }

    if decoded.payload.is_null() {
        return refuse("Cannot read properties of null (reading 'nbf')");
    }
    let claim = |k: &str| decoded.payload.get(k);
    let slack = option("clockTolerance");
    if let Some(from) = claim("nbf").filter(|_| option("ignoreNotBefore").is_none()) {
        if from.as_f64().ok_or("invalid nbf value")? > plus(now, slack) {
            return refuse("jwt not active");
        }
    }
    if let Some(end) = claim("exp").filter(|_| option("ignoreExpiration").is_none()) {
        if now >= plus(end.as_f64().ok_or("invalid exp value")?, slack) {
            return refuse("jwt expired");
        }
    }
    if let Some(wanted) = option("audience") {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
        let (wanted, target) = (list(wanted), claim("aud").map(list).unwrap_or_default());
        if !target.iter().any(|t| !t.is_object() && !t.is_array() && wanted.contains(t)) {
            return Err(format!("jwt audience invalid. expected: {}", wanted.iter().map(js::to_string).collect::<Vec<_>>().join(" or ")));
        }
    }
    if let Some(wanted) = option("issuer") {
        let fits = match wanted {
            Value::String(_) => claim("iss") == Some(wanted),
            Value::Array(list) => claim("iss").is_some_and(|i| list.contains(i)),
            _ => true,
        };
        if !fits {
            return Err(format!("jwt issuer invalid. expected: {}", js::to_string(wanted)));
        }
    }
    for (name, key) in [("subject", "sub"), ("jwtid", "jti"), ("nonce", "nonce")] {
        if let Some(wanted) = option(name).filter(|w| claim(key) != Some(w)) {
            return Err(format!("jwt {name} invalid. expected: {}", js::to_string(wanted)));
        }
    }
    if let Some(age) = option("maxAge") {
        let issued = claim("iat").and_then(Value::as_f64).ok_or("iat required when maxAge is specified")?;
        // A token issued at 0 counts from now.
        let end = timespan(age, if issued == 0.0 { now } else { issued }).ok_or_else(|| timespan_error("maxAge"))?;
        if now >= plus(end, slack) {
            return refuse("maxAge exceeded");
        }
    }
    Ok(decoded.into_value(is_complete(options)))
}
