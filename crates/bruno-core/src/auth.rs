//! Request signing: OAuth 1 and 2, AWS, digest, NTLM and Akamai EdgeGrid.

use std::collections::BTreeMap;
use std::path::Path;

use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::prelude::{Engine, BASE64_STANDARD as B64};
use bruno_lang::js;
use hmac::{Hmac, Mac};
use md5::Md5;
use percent_encoding::percent_decode_str;
use rand::Rng;
use serde_json::{json, Map, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use url::Url;

use crate::address::{self, form_encode, invalid_url, media_type, rfc3986, set_query};
use crate::files::{self, read_text, resolve};
use crate::inspect::Thrown;
use crate::regex;
use crate::request::{as_binary, content_type, header, header_name};
use crate::{date, mock, time};

fn mac<M: Mac + hmac::digest::KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
    // INFALLIBLE: HMAC takes keys of any length.
    let mut m = <M as Mac>::new_from_slice(key).expect("any key length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).filter(|v| !v.is_null()).map_or(String::new(), js::to_string)
}

fn present(s: &str) -> bool {
    !matches!(js::trim(s), "" | "undefined")
}

/// The request body as text, for signatures over it.
fn body_text(request: &Value) -> String {
    match request.get("data") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => match as_binary(v) {
            Some(bytes) => js::json_stringify(&json!({"type": "Buffer", "data": bytes}), 0),
            None => js::json_stringify(v, 0),
        },
    }
}

pub fn oauth1(request: &mut Value, collection: &Path) -> Result<(), String> {
    let Some(config) = request.as_object_mut().and_then(|r| r.shift_remove("oauth1config")) else { return Ok(()) };
    let get = |k: &str| text(&config, k);
    let or = |k: &str, d: &str| Some(get(k)).filter(|v| !v.is_empty()).unwrap_or_else(|| d.into());
    let mut key = get("privateKey").replace("\\n", "\n");
    if !key.is_empty() && get("privateKeyType") == "file" {
        let path = resolve(collection, &get("privateKey"));
        std::fs::metadata(&path).map_err(|e| files::error(&e, "stat", &path).message)?;
        key = read_text(&path).map_err(|e| e.message)?;
    }
    let signature_method = or("signatureMethod", "HMAC-SHA1");
    let mut oauth: Vec<(String, String)> = vec![
        ("oauth_consumer_key".into(), get("consumerKey")),
        ("oauth_nonce".into(), or("nonce", &random_text(32))),
        ("oauth_signature_method".into(), signature_method.clone()),
        ("oauth_timestamp".into(), or("timestamp", &(time::now_ms() / 1000).to_string())),
        ("oauth_version".into(), or("version", "1.0")),
    ];
    for (name, key) in
        [("oauth_token", "accessToken"), ("oauth_callback", "callbackUrl"), ("oauth_verifier", "verifier")]
    {
        if !get(key).is_empty() {
            oauth.push((name.into(), get(key)));
        }
    }
    let method = js::get_str(request, "method").unwrap_or("GET").to_uppercase();
    let form = media_type(&content_type(request)) == "application/x-www-form-urlencoded";
    let placement = or("placement", "header");
    let data = body_text(request);
    let mut extra: Vec<(String, String)> = Vec::new();
    let raw_url = js::get_str(request, "url").unwrap_or_default().to_string();
    let url = Url::parse(&raw_url).ok();
    if let Some(q) = url.as_ref().and_then(Url::query) {
        extra.extend(address::search_params(&q.replace('+', "%2B")));
    }
    if form && (placement == "body" || !matches!(method.as_str(), "GET" | "HEAD")) {
        for (k, v) in address::search_params(&data) {
            if k.starts_with("oauth_") {
                set_pair(&mut oauth, &k, v)
            } else {
                extra.push((k, v))
            }
        }
    }
    if config.get("includeBodyHash").is_some_and(js::truthy) && !form {
        let hash = match signature_method.as_str() {
            "HMAC-SHA512" | "RSA-SHA512" => Sha512::digest(&data).to_vec(),
            "HMAC-SHA256" | "RSA-SHA256" => Sha256::digest(&data).to_vec(),
            _ => Sha1::digest(&data).to_vec(),
        };
        set_pair(&mut oauth, "oauth_body_hash", B64.encode(hash));
    }

    let mut all: Vec<_> = oauth.iter().chain(&extra).map(|(k, v)| (rfc3986(k), rfc3986(v))).collect();
    all.sort();
    let parameters = all.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let base_url = match &url {
        Some(u) => format!("{}://{}{}", u.scheme(), address::host_with_port(u).to_lowercase(), u.path()),
        None => raw_url.split(['?', '#']).next().unwrap_or_default().into(),
    };
    let base = format!("{method}&{}&{}", rfc3986(&base_url), rfc3986(&parameters));
    let secrets = format!(
        "{}&{}",
        rfc3986(&get("consumerSecret")),
        rfc3986(&if get("accessToken").is_empty() { String::new() } else { get("accessTokenSecret") })
    );
    let signature = match signature_method.as_str() {
        "PLAINTEXT" => secrets,
        "HMAC-SHA1" => B64.encode(mac::<Hmac<Sha1>>(secrets.as_bytes(), base.as_bytes())),
        "HMAC-SHA256" => B64.encode(mac::<Hmac<Sha256>>(secrets.as_bytes(), base.as_bytes())),
        "HMAC-SHA512" => B64.encode(mac::<Hmac<Sha512>>(secrets.as_bytes(), base.as_bytes())),
        "RSA-SHA1" | "RSA-SHA256" | "RSA-SHA512" => {
            if key.is_empty() {
                return Err(format!("Private key is required for {signature_method} signature method"));
            }
            B64.encode(rsa_sign(&key, &signature_method[4..], base.as_bytes())?)
        }
        other => return Err(format!("Unsupported OAuth1 signature method: {other}")),
    };
    oauth.push(("oauth_signature".into(), signature));

    match placement.as_str() {
        "header" => {
            oauth.sort();
            let realm = get("realm");
            let realm = if realm.is_empty() {
                realm
            } else {
                format!("realm=\"{}\", ", realm.replace('\\', "\\\\").replace('"', "\\\""))
            };
            let parts: Vec<_> = oauth.iter().map(|(k, v)| format!("{}=\"{}\"", rfc3986(k), rfc3986(v))).collect();
            request["headers"]["Authorization"] = format!("OAuth {realm}{}", parts.join(", ")).into();
        }
        "query" => {
            let mut u = url.ok_or("Invalid URL")?;
            for (k, v) in oauth.iter().filter(|(_, v)| !v.is_empty()) {
                set_query(&mut u, k, v);
            }
            request["url"] = u.to_string().into();
        }
        "body" => {
            let mut fields = if form { address::search_params(&data) } else { Vec::new() };
            for (k, v) in &oauth {
                set_pair(&mut fields, k, v.clone());
            }
            request["data"] = form_encode(fields.iter().map(|(k, v)| (k.as_str(), v.clone()))).into();
            if !form {
                let headers = request["headers"].as_object_mut().ok_or("Missing headers")?;
                let name = header_name(headers, "content-type").cloned().unwrap_or_else(|| "Content-Type".into());
                headers.insert(name, "application/x-www-form-urlencoded".into());
            }
        }
        _ => {}
    }
    Ok(())
}

/// `URLSearchParams.set`: replaces the first pair with this name and drops the others.
fn set_pair(pairs: &mut Vec<(String, String)>, key: &str, value: String) {
    let at = pairs.iter().position(|(k, _)| k == key).unwrap_or(pairs.len());
    pairs.retain(|(k, _)| k != key);
    pairs.insert(at, (key.into(), value));
}

fn random_text(len: usize) -> String {
    rand::rng().sample_iter(rand::distr::Alphanumeric).take(len).map(char::from).collect()
}

/// PKCS#1 v1.5 signature with a PEM key.
pub fn rsa_sign(pem: &str, hash: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    use rsa::pkcs1::DecodeRsaPrivateKey;
    use rsa::pkcs8::DecodePrivateKey;
    let key = rsa::RsaPrivateKey::from_pkcs8_pem(pem.trim())
        .or_else(|_| rsa::RsaPrivateKey::from_pkcs1_pem(pem.trim()))
        .map_err(|_| "error:1E08010C:DECODER routines::unsupported")?;
    use rsa::Pkcs1v15Sign as Sign;
    match hash {
        "SHA1" => key.sign(Sign::new::<Sha1>(), &Sha1::digest(data)),
        "SHA256" => key.sign(Sign::new::<Sha256>(), &Sha256::digest(data)),
        "SHA384" => key.sign(Sign::new::<sha2::Sha384>(), &sha2::Sha384::digest(data)),
        _ => key.sign(Sign::new::<Sha512>(), &Sha512::digest(data)),
    }
    .map_err(|e| e.to_string())
}

/// Reads a named profile from the AWS credential files.
pub fn aws_profile(profile: &str) -> Option<(String, String, Option<String>)> {
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    let file = |var: &str, name: &str| std::env::var(var).unwrap_or_else(|_| format!("{home}/.aws/{name}"));
    for path in [file("AWS_SHARED_CREDENTIALS_FILE", "credentials"), file("AWS_CONFIG_FILE", "config")] {
        let Ok(content) = std::fs::read_to_string(path) else { continue };
        let mut values = std::collections::HashMap::new();
        let mut inside = false;
        for line in content.lines().map(str::trim) {
            if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                inside = section.trim_start_matches("profile ").trim() == profile;
            } else if let (true, Some((k, v))) = (inside, line.split_once('=')) {
                values.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
        if let (Some(id), Some(secret)) = (values.remove("aws_access_key_id"), values.remove("aws_secret_access_key")) {
            return Some((id, secret, values.remove("aws_session_token")));
        }
    }
    None
}

/// Signs a request like the package `aws4`: AWS Signature Version 4 over the headers that will be
/// sent. Returns the headers to set, or why there is no signature.
pub fn aws(
    config: &Value,
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    now_ms: i64,
) -> Result<Vec<(String, String)>, String> {
    if url.is_empty() {
        return Err("No URL present in request config, unable to sign request".into());
    }
    address::check_slashes(url)?;
    let url = &address::parsed(url)?;
    let get = |k: &str| text(config, k);
    // A name counts in these two spellings only.
    let own = |name: &str| {
        let find = |name: &str| headers.iter().find(|(k, v)| k == name && !v.is_empty()).map(|(_, v)| v.clone());
        find(name).or_else(|| find(&name.to_lowercase()))
    };
    let host = address::host_with_port(url);
    let (host_service, host_region) = aws_host(&host);
    let or = |given: String, guessed: Option<String>| {
        Some(given).filter(|s| !s.is_empty()).or(guessed.filter(|s| !s.is_empty()))
    };
    let service = or(get("service"), host_service).unwrap_or_default();
    // Mail goes to another host name than the service has.
    let service = if service == "email" { "ses".into() } else { service };
    let region = or(get("region"), host_region).unwrap_or_else(|| "us-east-1".into());
    let is_s3 = service == "s3";
    let mut target = address::path_and_query(url);
    if !regex!(r"^[0-9A-Za-z;,/?:@&=+$\-_.!~*'()#%]*$").is_match(&target) {
        target = address::encode_uri(&address::strictly_decoded(&target, ";/?:@&=+$,#").ok_or("URI malformed")?);
    }

    let stamp = match own("X-Amz-Date") {
        Some(stamp) => stamp,
        None => {
            let at = own("Date").map_or(Some(now_ms), |date| date::parse(&date)).ok_or("Invalid time value")?;
            regex!(r"[:-]|\.\d{3}").replace_all(&time::iso(at), "").into_owned()
        }
    };
    let hash = own("X-Amz-Content-Sha256").unwrap_or_else(|| hex::encode(Sha256::digest(body)));
    let mut add: Vec<(String, String)> = Vec::new();
    let mut put = |name: &str, value: String| {
        if own(name).is_none() && !value.is_empty() {
            add.push((name.into(), value));
        }
    };
    put("Host", host);
    if !body.is_empty() {
        put("Content-Type", "application/x-www-form-urlencoded; charset=utf-8".into());
        put("Content-Length", body.len().to_string());
    }
    put("X-Amz-Security-Token", get("sessionToken"));
    if is_s3 {
        put("X-Amz-Content-Sha256", hash.clone());
    }
    put("X-Amz-Date", stamp.clone());

    const UNSIGNED: [&str; 7] =
        ["authorization", "connection", "x-amzn-trace-id", "user-agent", "expect", "presigned-expires", "range"];
    let mut signed: Vec<(String, String)> = headers
        .iter()
        .filter(|(k, _)| !add.iter().any(|(name, _)| name == k))
        .chain(&add)
        .map(|(k, v)| {
            (k.to_lowercase(), v.split(js::is_js_space).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" "))
        })
        .filter(|(k, _)| !UNSIGNED.contains(&k.as_str()))
        .collect();
    signed.sort_by(|a, b| a.0.cmp(&b.0));
    let canonical: String = signed.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let names = signed.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");

    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let mut fields: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // Node.js reads no more than 1000.
    for pair in query.split('&').take(1000) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let decode = |s: &str| rfc3986(&percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy());
        if !name.is_empty() {
            fields.entry(decode(name)).or_default().push(decode(value));
        }
    }
    for values in fields.values_mut() {
        // S3 looks at the first one only.
        values.truncate(if is_s3 { 1 } else { usize::MAX });
        values.sort();
    }
    let query =
        fields.iter().flat_map(|(k, all)| all.iter().map(move |v| format!("{k}={v}"))).collect::<Vec<_>>().join("&");
    let path = if path.is_empty() { "/" } else { path };
    let path = if is_s3 {
        address::strictly_decoded(&path.replace('+', " "), "")
            .ok_or("URI malformed")?
            .split('/')
            .map(rfc3986)
            .collect::<Vec<_>>()
            .join("/")
    } else {
        regex!("/{2,}").replace_all(path, "/").split('/').map(rfc3986).collect::<Vec<_>>().join("/")
    };

    let request = format!("{}\n{path}\n{query}\n{canonical}\n{names}\n{hash}", method.to_uppercase());
    let date = String::from_utf16_lossy(&stamp.encode_utf16().take(8).collect::<Vec<_>>());
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hex::encode(Sha256::digest(request)));
    let mut key = format!("AWS4{}", get("secretAccessKey")).into_bytes();
    for part in [&date, &region, &service, "aws4_request", &to_sign] {
        key = mac::<Hmac<Sha256>>(&key, part.as_bytes());
    }
    let credential = get("accessKeyId");
    add.push((
        "Authorization".into(),
        format!(
            "AWS4-HMAC-SHA256 Credential={credential}/{scope}, SignedHeaders={names}, Signature={}",
            hex::encode(key)
        ),
    ));
    Ok(add)
}

/// Service and region as an AWS host name spells them.
fn aws_host(host: &str) -> (Option<String>, Option<String>) {
    let Some(c) = regex!(r"([^.]{1,63})\.(?:([^.]{0,63})\.)?amazonaws\.com(?:\.cn)?$").captures(host) else {
        return (None, None);
    };
    let part = |i: usize| c.get(i).map(|m| m.as_str().to_string());
    let (mut service, mut region) = (part(1), part(2));
    if matches!(region.as_deref(), Some("es" | "aoss")) {
        std::mem::swap(&mut service, &mut region);
    }
    if region.as_deref() == Some("s3") {
        return (region, Some("us-east-1".into()));
    }
    let bucket = [&service, &region].into_iter().flatten().find_map(|p| p.strip_prefix("s3-").map(str::to_string));
    match bucket {
        Some(r) => (Some("s3".into()), Some(r)),
        None => (service, region),
    }
}

/// Whether there are a user name and a password to answer a digest challenge with.
pub fn has_login(config: &Value) -> bool {
    ["username", "password"].iter().all(|key| present(&text(config, key)))
}

/// Answers a digest challenge; to any other there is no answer. `log` receives what Bruno prints while it works.
pub fn digest(
    config: &Value,
    method: &str,
    url: &str,
    challenge: &str,
    cnonce: Option<&str>,
    log: &mut dyn FnMut(&[Value]),
) -> Result<Option<String>, String> {
    if !js::trim(challenge).to_lowercase().starts_with("digest") {
        return Ok(None);
    }
    log(&[format!("Processing Digest Authentication Challenge\n{challenge}").into()]);
    let mut fields = Map::new();
    for pair in challenge.split(',') {
        let at = pair.find('=');
        let key = at.map_or("", |i| &pair[..i]).trim().replace('"', "").to_lowercase().replacen("digest ", "", 1);
        let value = at.map_or(pair, |i| &pair[i + 1..]).trim().replace('"', "");
        if !key.is_empty() {
            fields.insert(key, value.into());
        }
    }
    let mut fields = Value::Object(fields);
    let field = |f: &Value, k: &str| text(f, k);
    if field(&fields, "realm").is_empty() || field(&fields, "nonce").is_empty() {
        eprintln!("Missing required auth details (realm or nonce)");
        return Ok(None);
    }
    log(&["Auth Details: \n".into(), fields.clone()]);
    let algorithm = field(&fields, "algorithm");
    if !algorithm.is_empty() && !algorithm.eq_ignore_ascii_case("md5") {
        eprintln!("Unsupported Digest algorithm: {algorithm}");
        return Ok(None);
    }
    fields["algorithm"] = "MD5".into();
    let md5 = |s: String| hex::encode(Md5::digest(s));
    let (user, realm, nonce) = (text(config, "username"), field(&fields, "realm"), field(&fields, "nonce"));
    let url = address::parsed("http://localhost")?.join(url).map_err(|_| "Invalid URL")?;
    let uri = address::path_and_query(&url);
    let ha1 = md5(format!("{user}:{realm}:{}", text(config, "password")));
    let ha2 = md5(format!("{}:{uri}", method.to_uppercase()));
    let cnonce = cnonce.map_or_else(|| hex::encode(rand::random::<[u8; 24]>()), str::to_string);
    let qop = field(&fields, "qop").split(',').any(|q| q.trim().eq_ignore_ascii_case("auth"));
    let response = if qop {
        log(&["Using QOP 'auth' for Digest Authentication".into()]);
        md5(format!("{ha1}:{nonce}:00000001:{cnonce}:auth:{ha2}"))
    } else {
        log(&["No QOP specified, using simple digest".into()]);
        md5(format!("{ha1}:{nonce}:{ha2}"))
    };
    let quoted = |name: &str, value: &str| format!("{name}=\"{value}\"");
    let mut parts = vec![
        quoted("username", &user),
        quoted("realm", &realm),
        quoted("nonce", &nonce),
        quoted("uri", &uri),
        quoted("response", &response),
    ];
    if qop {
        parts.extend(["qop=auth", "algorithm=MD5", "nc=00000001"].map(String::from));
        parts.push(quoted("cnonce", &cnonce));
    }
    let opaque = field(&fields, "opaque");
    if !opaque.is_empty() {
        parts.push(quoted("opaque", &opaque));
    }
    let out = format!("Digest {}", parts.join(", "));
    log(&[format!("Authorization: {out}").into()]);
    Ok(Some(out))
}

/// The `Authorization` header of Akamai EdgeGrid.
pub fn edgegrid(config: &Value, request: &Value) -> Result<String, Thrown> {
    let get = |k: &str| text(config, k);
    let parse = |address: &str| Url::parse(address).map_err(|_| invalid_url(address));
    for field in ["accessToken", "clientToken", "clientSecret"] {
        if !present(&get(field)) {
            return Err(Thrown::new(format!("EdgeGrid: {field} is required")));
        }
    }
    let nonce = Some(get("nonce")).filter(|n| present(n)).unwrap_or_else(mock::uuid);
    let timestamp = Some(get("timestamp")).filter(|t| present(t)).unwrap_or_else(|| {
        let now = time::iso(time::now_ms());
        format!("{}+0000", &now[..19]).replace('-', "")
    });
    let mut url = parse(js::get_str(request, "url").unwrap_or_default())?;
    let base = get("baseURL");
    let base = js::trim(&base);
    if present(base) {
        let full = if address::has_scheme(base) { base.to_string() } else { format!("{}://{base}", url.scheme()) };
        let base = parse(&full)?;
        url =
            parse(&format!("{}://{}{}", base.scheme(), address::host_with_port(&base), address::path_and_query(&url)))?;
    }
    let method = js::get_str(request, "method").unwrap_or("GET").to_uppercase();
    // A size that is not a number sets no limit.
    let limit = match config.get("maxBodySize").filter(|size| js::truthy(size)) {
        Some(size) => js::parse_int(&js::to_string(size)).unwrap_or(f64::INFINITY),
        None => 131_072.0,
    };
    let body: String = body_text(request);
    let hash = if method == "POST" && !body.is_empty() {
        let units: Vec<u16> = body.encode_utf16().take(limit as usize).collect();
        B64.encode(Sha256::digest(String::from_utf16_lossy(&units)))
    } else {
        String::new()
    };
    let signed: Vec<String> = get("headersToSign")
        .split(',')
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .filter_map(|n| {
            let value = js::to_string(header(request, &n)?);
            Some(format!("{n}:{}", regex!(r"\s+").replace_all(value.trim(), " ")))
        })
        .collect();
    let head = format!(
        "EG1-HMAC-SHA256 client_token={};access_token={};timestamp={timestamp};nonce={nonce};",
        get("clientToken"),
        get("accessToken")
    );
    let host = address::host_with_port(&url);
    let data =
        [&method, url.scheme(), &host, &address::path_and_query(&url), &signed.join("\t"), &hash, &head].join("\t");
    let sign = |data: &str, key: &str| B64.encode(mac::<Hmac<Sha256>>(key.as_bytes(), data.as_bytes()));
    Ok(format!("{head}signature={}", sign(&data, &sign(&timestamp, &get("clientSecret")))))
}

const NTLM: &[u8] = b"NTLMSSP\0";

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::RequireNone),
);

/// Appends a length and an offset, which is how NTLM points at its fields.
fn ntlm_field(out: &mut Vec<u8>, len: usize, at: usize) {
    out.extend((len as u16).to_le_bytes());
    out.extend((len as u16).to_le_bytes());
    out.extend((at as u32).to_le_bytes());
}

fn ntlm_text(s: &str, wide: bool) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| if wide { u.to_le_bytes().to_vec() } else { vec![u as u8] }).collect()
}

/// The first NTLM message, which names the domain and this machine.
pub fn ntlm_hello(config: &Value, machine: &str) -> String {
    let (domain, machine) = (ntlm_text(&text(config, "domain"), false), ntlm_text(machine, false));
    let mut m = NTLM.to_vec();
    m.extend(1u32.to_le_bytes());
    m.extend(0x0008_8206u32.to_le_bytes());
    ntlm_field(&mut m, domain.len(), if domain.is_empty() { 0 } else { 32 });
    ntlm_field(&mut m, machine.len(), if machine.is_empty() { 0 } else { 32 + domain.len() });
    m.extend([domain, machine].concat());
    format!("NTLM {}", B64.encode(m))
}

/// Answers the server's NTLM challenge with an NTLMv2 response.
pub fn ntlm_answer(
    config: &Value,
    challenge: &str,
    machine: &str,
    client: Option<[u8; 8]>,
    now_ms: i64,
) -> Result<String, String> {
    let token = challenge.split(',').map(str::trim).find_map(|c| c.strip_prefix("NTLM")).unwrap_or_default().trim();
    let token = token.split_whitespace().next().unwrap_or_default();
    // Node.js skips what is not base64 and stops at the padding.
    let clean: String = token.split('=').next().unwrap_or_default().replace('-', "+").replace('_', "/");
    let clean: String = clean.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/')).collect();
    let usable = clean.len() - usize::from(clean.len() % 4 == 1);
    let m = LENIENT.decode(&clean[..usable]).unwrap_or_default();
    if !m.starts_with(NTLM) {
        return Err(format!("Invalid message signature: {token}"));
    }
    let read = |at: usize, len: usize| match m.get(at..at + len) {
        Some(bytes) => Ok(bytes.iter().rev().fold(0, |n, b| n << 8 | usize::from(*b))),
        None => Err(format!(
            "The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {at}",
            m.len() - len
        )),
    };
    if read(8, 4)? != 2 {
        return Err("Invalid message type (no type 2)".into());
    }
    let flags = read(20, 4)?;
    let field = |at: usize| -> Result<std::ops::Range<usize>, String> {
        let (len, start) = (read(at, 2)?, read(at + 4, 4)?);
        match start + len {
            _ if len == 0 => Ok(0..0),
            end if end <= m.len() && start >= 32 => Ok(start..end),
            _ => Err("Bad type 2 message".into()),
        }
    };
    field(12)?;
    let undefined = |name: &str| Err(format!("Cannot read properties of undefined (reading '{name}')"));
    let informed = flags & (1 << 23) != 0;
    let info = if informed { field(40)? } else { 0..0 };
    let mut at = info.start;
    while at < info.end {
        let (kind, len) = (read(at, 2)?, read(at + 2, 2)?);
        at = if kind == 0 { info.end } else { at + 4 + len };
    }
    // The library that Bruno uses crashes on the older protocol and on an answer without target information.
    match (flags & (1 << 19) != 0, informed) {
        (false, _) => return undefined("DES"),
        (_, false) => return undefined("buffer"),
        _ if info.is_empty() => return undefined("length"),
        _ => {}
    }
    let info = &m[info];
    let wide = flags & 2 == 0;
    let (user, domain) = (text(config, "username"), text(config, "domain"));
    let key = mac::<Hmac<Md5>>(
        &md4::Md4::digest(ntlm_text(&text(config, "password"), true)),
        &ntlm_text(&format!("{}{domain}", user.to_uppercase()), true),
    );
    let nonce = client.unwrap_or_else(rand::random);
    let mut blob = vec![1, 1, 0, 0, 0, 0, 0, 0];
    blob.extend(((now_ms + 11_644_473_600_000) as u64 * 10_000).to_le_bytes());
    blob.extend(nonce);
    blob.extend([0; 4]);
    blob.extend(info);
    blob.extend([0; 4]);
    let server = &m[24..32];
    let mut nt = mac::<Hmac<Md5>>(&key, &[server, &blob].concat());
    nt.extend(&blob);
    let mut lm = mac::<Hmac<Md5>>(&key, &[server, &nonce[..]].concat());
    lm.extend(nonce);

    let mut out = NTLM.to_vec();
    out.extend(3u32.to_le_bytes());
    let mut payload = Vec::new();
    for part in [lm, nt, ntlm_text(&domain, wide), ntlm_text(&user, wide), ntlm_text(machine, wide)] {
        ntlm_field(&mut out, part.len(), 64 + payload.len());
        payload.extend(part);
    }
    ntlm_field(&mut out, 0, 0);
    out.extend((flags as u32).to_le_bytes());
    out.extend(payload);
    // The library writes into a buffer of this size and stops when a field starts beyond it.
    let start = 64 + 24 + 48 + info.len();
    if start > 1024 {
        return Err(format!("The value of \"offset\" is out of range. It must be >= 0 && <= 1024. Received {start}"));
    }
    out.truncate(1024);
    Ok(format!("NTLM {}", B64.encode(out)))
}

/// Tokens fetched during this run, by credentials id and token URL.
#[derive(Clone, Default)]
pub struct TokenStore(Map<String, Value>);

impl TokenStore {
    pub fn remove(&mut self, id: &str) {
        self.0.shift_remove(id);
    }

    /// What a server gave for a name and the address that it was fetched from.
    pub fn get(&self, id: &str, url: &str) -> Option<&Value> {
        self.0.get(id)?.get(url)
    }

    /// Takes over what has changed in a copy of this store, which was like `before` once.
    pub fn merge(&mut self, before: &TokenStore, after: &TokenStore) {
        for (id, urls) in after.0.iter().filter(|(id, urls)| before.0.get(*id) != Some(urls)) {
            self.0.insert(id.clone(), urls.clone());
        }
        before.0.keys().filter(|id| !after.0.contains_key(*id)).for_each(|id| self.remove(id));
    }

    /// The `$oauth2.<id>.<field>` variables.
    pub fn variables(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for (id, urls) in &self.0 {
            for credentials in urls.as_object().into_iter().flat_map(Map::values) {
                for (k, v) in credentials.as_object().into_iter().flatten() {
                    out.insert(format!("$oauth2.{id}.{k}"), v.clone());
                }
            }
        }
        out
    }

    /// The token for a request. `post` sends the form and returns the reply body.
    pub fn token(
        &mut self,
        config: &Value,
        post: &mut dyn FnMut(String, Map<String, Value>, String) -> Result<Vec<u8>, String>,
    ) -> Result<Option<String>, String> {
        let get = |k: &str| text(config, k);
        let (grant, url) = (get("grantType"), get("accessTokenUrl"));
        if url.is_empty() {
            return Err("Access token URL is required for OAuth2".into());
        }
        let id = config.get("credentialsId").map_or("default".into(), js::to_string);
        let auto = config.get("autoFetchToken").is_none_or(js::truthy);
        let source = if get("tokenSource") == "id_token" { "id_token" } else { "access_token" };
        let pick = |c: &Value| c.get(source).filter(|t| !t.is_null()).map(js::to_string);
        match self.0.get(&id).and_then(|u| u.get(&url)) {
            Some(stored) => {
                let expired = !stored.get("access_token").is_some_and(js::truthy)
                    || match (
                        stored.get("expires_in").and_then(Value::as_f64),
                        stored.get("created_at").and_then(Value::as_f64),
                    ) {
                        (Some(life), Some(made)) if life != 0.0 => time::now_ms() as f64 > made + life * 1000.0,
                        _ => false,
                    };
                if !expired || !auto {
                    return Ok(pick(stored));
                }
            }
            None if !auto => return Ok(None),
            None => {}
        }

        let flow = if grant == "password" { "password credentials" } else { "client credentials" };
        let mut fields: Vec<(String, String)> = vec![("grant_type".into(), grant.clone())];
        if grant == "password" {
            for (key, label) in [("username", "Username"), ("password", "Password")] {
                if get(key).is_empty() {
                    return Err(format!("{label} is required for OAuth2 {flow} flow"));
                }
                fields.push((key.into(), get(key)));
            }
        }
        if get("clientId").is_empty() {
            return Err(format!("Client ID is required for OAuth2 {flow} flow"));
        }
        if !js::trim(&get("scope")).is_empty() {
            fields.push(("scope".into(), get("scope")));
        }
        let mut headers = Map::from_iter([
            ("Content-Type".to_string(), json!("application/x-www-form-urlencoded")),
            ("Accept".to_string(), json!("application/json")),
        ]);
        let placement = config.get("credentialsPlacement").map_or("basic_auth_header".into(), js::to_string);
        if placement == "basic_auth_header" {
            let pair = format!("{}:{}", get("clientId"), get("clientSecret"));
            headers.insert("Authorization".into(), format!("Basic {}", B64.encode(pair)).into());
        } else {
            fields.push(("client_id".into(), get("clientId")));
            if !js::trim(&get("clientSecret")).is_empty() {
                fields.push(("client_secret".into(), get("clientSecret")));
            }
        }
        let mut target = url.clone();
        for p in js::get(config, "additionalParameters.token").and_then(Value::as_array).into_iter().flatten() {
            let (name, value) = (text(p, "name"), text(p, "value"));
            if name.is_empty() || !p.get("enabled").is_some_and(js::truthy) {
                continue;
            }
            match js::get_str(p, "sendIn") {
                Some("headers") => {
                    headers.insert(name, value.into());
                }
                Some("queryparams") => {
                    let mut u = Url::parse(&target).map_err(|_| format!("Invalid token URL: {target}"))?;
                    u.query_pairs_mut().append_pair(&name, &value);
                    target = u.to_string();
                }
                Some("body") => set_pair(&mut fields, &name, value),
                _ => {}
            }
        }
        let body = fields.iter().map(|(k, v)| format!("{}={}", rfc3986(k), rfc3986(v))).collect::<Vec<_>>().join("&");
        let reply = post(target, headers, body)?;
        let mut token = js::json_parse(&String::from_utf8_lossy(&reply))
            .filter(Value::is_object)
            .ok_or("No access token received from server")?;
        let now = time::now_ms();
        token["created_at"] = now.into();
        if token.get("error").is_some_and(js::truthy) {
            return Err(js::json_stringify(&token, 0));
        }
        if !token.get("access_token").is_some_and(js::truthy) {
            return Err("No access token received from server".into());
        }
        if let Some(life) = token.get("expires_in").and_then(Value::as_f64).filter(|l| *l != 0.0) {
            token["expires_at"] = js::num(now as f64 + life * 1000.0);
        }
        let result = pick(&token);
        self.0.entry(id).or_insert_with(|| json!({}))[url] = token;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_take_over_changes() {
        let store = |value: Value| TokenStore(value.as_object().cloned().unwrap());
        let before = store(json!({"old": {"u": 1}, "same": {"u": 1}}));
        let after = store(json!({"same": {"u": 1}, "new": {"u": 2}}));
        let mut now = store(json!({"old": {"u": 1}, "same": {"u": 3}, "other": {"u": 4}}));
        now.merge(&before, &after);
        assert_eq!(Value::Object(now.0), json!({"same": {"u": 3}, "other": {"u": 4}, "new": {"u": 2}}));
    }

    /// Expected values come from `axios-ntlm` with a fixed clock and nonce.
    #[test]
    fn ntlm_messages_match_the_original() {
        let config = serde_json::json!({"username": "User", "password": "pässword", "domain": "PARITY"});
        assert_eq!(ntlm_hello(&config, "box"), "NTLM TlRMTVNTUAABAAAABoIIAAYABgAgAAAAAwADACYAAABQQVJJVFlib3g=");
        assert_eq!(ntlm_hello(&serde_json::json!({}), "box"), "NTLM TlRMTVNTUAABAAAABoIIAAAAAAAAAAAAAwADACAAAABib3g=");
        let answer = |message: &str| {
            ntlm_answer(&config, &format!("Negotiate, NTLM {message}"), "box", Some([0x88; 8]), 1_700_000_000_000)
        };
        let cases = [
            ("TlRMTVNTUAACAAAADAAMADgAAAAFgogAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA==", "NTLM TlRMTVNTUAADAAAAGAAYAEAAAABEAEQAWAAAAAwADACcAAAACAAIAKgAAAAGAAYAsAAAAAAAAAAAAAAABYKIAE47cVeLUxnRws5VKV2Sh5+IiIiIiIiIiN/99OXgNuBrS2u4AdYyd+oBAQAAAAAAAAAAbcZHF9oBiIiIiIiIiIgAAAAAAgAMAFAAQQBSAEkAVABZAAAAAAAAAAAAUABBAFIASQBUAFkAVQBzAGUAcgBiAG8AeAA="),
            ("TlRMTVNTUAACAAAABgAGADgAAAAGgogAASNFZ4mrze8AAAAAAAAAABQAFAA+AAAAAAAAAAAAAABQQVJJVFkCAAwAUABBAFIASQBUAFkAAAAAAA==", "NTLM TlRMTVNTUAADAAAAGAAYAEAAAABEAEQAWAAAAAYABgCcAAAABAAEAKIAAAADAAMApgAAAAAAAAAAAAAABoKIAE47cVeLUxnRws5VKV2Sh5+IiIiIiIiIiN/99OXgNuBrS2u4AdYyd+oBAQAAAAAAAAAAbcZHF9oBiIiIiIiIiIgAAAAAAgAMAFAAQQBSAEkAVABZAAAAAAAAAAAAUEFSSVRZVXNlcmJveA=="),
            ("TlRMTVNTUAACAAAADAAMADgAAAAFgggAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA==", "Cannot read properties of undefined (reading 'buffer')"),
            ("TlRMTVNTUAACAAAADAAMADgAAAAFgogAASNFZ4mrze8AAAAAAAAAAAAAAABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQA=", "Cannot read properties of undefined (reading 'length')"),
            ("TlRMTVNTUAACAAAADAAMADgAAAAFgoAAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA==", "Cannot read properties of undefined (reading 'DES')"),
            ("TlRMTVNTUAACAAAADAAMAKAPAAAFgogAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA==", "Bad type 2 message"),
            ("TlRMTVNTUAADAAAADAAMADgAAAAFgogAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA==", "Invalid message type (no type 2)"),
            ("TlRMTVNTUFgCAAAADAAMADgAAAAFgogAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA==", "Invalid message signature: TlRMTVNTUFgCAAAADAAMADgAAAAFgogAASNFZ4mrze8AAAAAAAAAABQAFABEAAAAAAAAAAAAAABQAEEAUgBJAFQAWQACAAwAUABBAFIASQBUAFkAAAAAAA=="),
            ("TlRMTVNTUAA=", "The value of \"offset\" is out of range. It must be >= 0 and <= 4. Received 8"),
        ];
        for (message, expected) in cases {
            assert_eq!(answer(message).unwrap_or_else(|e| e), expected);
        }
    }
}
