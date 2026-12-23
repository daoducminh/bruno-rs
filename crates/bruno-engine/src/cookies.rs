//! The cookie jar shared by requests and scripts.

use bruno_lang::js;
use chrono::DateTime;
use serde_json::{json, Map, Value};
use url::{Host, Url};

use crate::{address::is_trustworthy, time};

#[derive(Clone, Debug)]
struct Cookie {
    key: String,
    value: String,
    domain: String,
    path: String,
    host_only: bool,
    secure: bool,
    http_only: bool,
    same_site: Option<String>,
    expires: Option<i64>,
    max_age: Option<i64>,
    created: i64,
    order: u64,
    extensions: Vec<String>,
    path_is_default: bool,
    accessed: i64,
    /// Made from an object without an expiry, which scripts see as `Infinity`.
    endless: bool,
}

#[derive(Default)]
pub struct Jar {
    cookies: Vec<Cookie>,
    counter: u64,
}

fn parse_date(s: &str) -> Option<i64> {
    let iso = DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp_millis());
    let s = s.replace('-', " ");
    httpdate::parse_http_date(&s)
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .or_else(|| DateTime::parse_from_rfc2822(&s).ok().map(|d| d.timestamp_millis()))
        .or(iso)
}

fn default_path(url: &Url) -> String {
    match url.path().rfind('/') {
        Some(i) if i > 0 => url.path()[..i].into(),
        _ => "/".into(),
    }
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || (host.strip_suffix(domain).is_some_and(|h| h.ends_with('.')) && host.parse::<std::net::IpAddr>().is_err())
}

fn path_matches(path: &str, prefix: &str) -> bool {
    path == prefix || path.strip_prefix(prefix).is_some_and(|rest| prefix.ends_with('/') || rest.starts_with('/'))
}

/// Suffixes under which anyone can register, where cookies must not be shared.
fn is_public_suffix(domain: &str) -> bool {
    !domain.contains('.') && domain != "localhost"
        || matches!(
            domain,
            "co.uk" | "org.uk" | "ac.uk" | "gov.uk" | "com.au" | "net.au" | "org.au" | "co.jp" | "co.nz" | "co.in" | "com.br"
                | "com.cn" | "com.mx" | "com.tr" | "com.vn" | "co.za" | "co.kr" | "com.sg" | "com.hk" | "github.io" | "herokuapp.com"
        )
}

impl Cookie {
    fn new(key: &str, value: &str) -> Self {
        Cookie {
            key: key.into(), value: value.into(), domain: String::new(), path: "/".into(), host_only: false, secure: false,
            http_only: false, same_site: None, expires: None, max_age: None, created: time::now_ms(), order: 0, extensions: Vec::new(),
            path_is_default: true, accessed: time::now_ms(), endless: false,
        }
    }

    fn parse(header: &str) -> Option<Self> {
        let mut parts = header.split(';');
        let pair = parts.next()?.trim();
        let (key, value) = pair.split_once('=').unwrap_or(("", pair));
        if key.trim().is_empty() && value.trim().is_empty() {
            return None;
        }
        let mut c = Cookie::new(key.trim(), value.trim());
        for part in parts.map(str::trim).filter(|p| !p.is_empty()) {
            let (name, value) = part.split_once('=').map_or((part, ""), |(n, v)| (n.trim(), v.trim()));
            match name.to_lowercase().as_str() {
                "expires" => c.expires = parse_date(value).or(c.expires),
                "max-age" => c.max_age = value.parse().ok().or(c.max_age),
                "domain" => c.domain = value.trim_start_matches('.').to_lowercase(),
                "path" if value.starts_with('/') => (c.path, c.path_is_default) = (value.into(), false),
                "path" => {}
                "secure" => c.secure = true,
                "httponly" => c.http_only = true,
                "samesite" => {
                    let v = value.to_lowercase();
                    c.same_site = matches!(v.as_str(), "strict" | "lax" | "none").then_some(v);
                }
                _ => c.extensions.push(part.into()),
            }
        }
        Some(c)
    }

    fn from_json(v: &Value) -> Self {
        let get = |k: &str| v.get(k).filter(|v| !v.is_null()).map(js::to_string);
        let mut c = Cookie::new(&get("key").unwrap_or_default(), &get("value").unwrap_or_default());
        c.domain = get("domain").unwrap_or_default().trim_start_matches('.').to_lowercase();
        if let Some(p) = get("path").filter(|p| p.starts_with('/')) {
            (c.path, c.path_is_default) = (p, false);
        }
        c.secure = v.get("secure").is_some_and(js::truthy);
        c.http_only = v.get("httpOnly").is_some_and(js::truthy);
        c.same_site = get("sameSite").map(|s| s.to_lowercase());
        c.max_age = v.get("maxAge").and_then(Value::as_f64).map(|n| n as i64);
        c.expires = match v.get("expires") {
            Some(Value::Number(n)) => n.as_f64().map(|n| n as i64),
            Some(Value::String(s)) => parse_date(s),
            _ => None,
        };
        c.endless = c.expires.is_none();
        c
    }

    fn expiry(&self) -> Option<i64> {
        match self.max_age {
            Some(age) if age <= 0 => Some(i64::MIN),
            Some(age) => Some(self.created + age * 1000),
            None => self.expires,
        }
    }

    fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("key".into(), self.key.clone().into());
        out.insert("value".into(), self.value.clone().into());
        if let Some(at) = self.expires {
            out.insert("expires".into(), time::iso(at).into());
        } else if self.endless {
            out.insert("expires".into(), "Infinity".into());
        }
        if let Some(age) = self.max_age {
            out.insert("maxAge".into(), age.into());
        }
        out.insert("domain".into(), self.domain.clone().into());
        out.insert("path".into(), self.path.clone().into());
        for (name, on) in [("secure", self.secure), ("httpOnly", self.http_only)] {
            if on {
                out.insert(name.into(), true.into());
            }
        }
        if !self.extensions.is_empty() {
            out.insert("extensions".into(), self.extensions.clone().into());
        }
        out.insert("hostOnly".into(), self.host_only.into());
        if self.path_is_default {
            out.insert("pathIsDefault".into(), true.into());
        }
        out.insert("creation".into(), time::iso(self.created).into());
        out.insert("lastAccessed".into(), time::iso(self.accessed).into());
        if let Some(s) = &self.same_site {
            out.insert("sameSite".into(), s.clone().into());
        }
        out.into()
    }
}

impl Jar {
    fn store(&mut self, mut c: Cookie, url: &str) {
        let Ok(u) = Url::parse(url) else { return };
        let Some(host) = u.host().map(|h: Host<&str>| h.to_string()) else { return };
        if c.domain.is_empty() {
            (c.domain, c.host_only) = (host, true);
        } else if !domain_matches(&host, &c.domain) || (c.domain != host && is_public_suffix(&c.domain)) {
            return;
        }
        if c.path_is_default {
            c.path = default_path(&u);
        }
        let secure_prefix = c.key.starts_with("__Secure-") && !c.secure;
        let host_prefix = c.key.starts_with("__Host-") && !(c.secure && c.host_only && c.path == "/");
        if secure_prefix || host_prefix {
            return;
        }
        self.counter += 1;
        c.order = self.counter;
        match self.cookies.iter_mut().find(|o| o.key == c.key && o.domain == c.domain && o.path == c.path) {
            Some(old) => {
                (c.created, c.order) = (old.created, old.order);
                // A new lifetime counts from now even for a known cookie.
                if c.max_age.is_some() {
                    c.created = time::now_ms();
                }
                *old = c;
            }
            None => self.cookies.push(c),
        }
    }

    pub fn save(&mut self, url: &str, header: &str) {
        if let Some(c) = Cookie::parse(header) {
            self.store(c, url);
        }
    }

    fn matching(&mut self, url: &str, secure: bool) -> Vec<Cookie> {
        let Ok(u) = Url::parse(url) else { return Vec::new() };
        let host = u.host().map_or(String::new(), |h| h.to_string());
        let now = time::now_ms();
        self.cookies.retain(|c| c.expiry().is_none_or(|at| at > now));
        let mut found: Vec<Cookie> = self
            .cookies
            .iter_mut()
            .filter(|c| if c.host_only { c.domain == host } else { domain_matches(&host, &c.domain) })
            .filter(|c| path_matches(u.path(), &c.path) && (!c.secure || secure))
            .map(|c| {
                c.accessed = now;
                c.clone()
            })
            .collect();
        found.sort_by_key(|c| (std::cmp::Reverse(c.path.len()), c.created, c.order));
        found
    }

    pub fn list(&mut self, url: &str) -> Vec<Value> {
        self.matching(url, is_trustworthy(url)).iter().map(Cookie::to_json).collect()
    }

    /// The value of the `Cookie` header for a URL.
    pub fn header(&mut self, url: &str) -> String {
        let cookies = self.matching(url, is_trustworthy(url));
        let text = |c: &Cookie| if c.key.is_empty() { c.value.clone() } else { format!("{}={}", c.key, c.value) };
        cookies.iter().map(text).collect::<Vec<_>>().join("; ")
    }

    /// Runs one operation of the script-facing jar.
    pub fn call(&mut self, op: &str, url: &str, arg: &Value) -> Result<Value, String> {
        let need_url = if url.is_empty() { Err("URL is required".to_string()) } else { Ok(()) };
        let name = arg.as_str().unwrap_or_default();
        if matches!(op, "getCookie" | "hasCookie" | "deleteCookie") && (url.is_empty() || name.is_empty()) {
            return Err("URL and cookie name are required".into());
        }
        // Reading through the jar goes by the URL's own scheme.
        let secure = is_trustworthy(url);
        match op {
            "getCookies" => {
                need_url?;
                Url::parse(url).map_err(|_| "Invalid URL")?;
                Ok(self.matching(url, secure).iter().map(Cookie::to_json).collect())
            }
            "getCookie" => Ok(self.matching(url, secure).iter().find(|c| c.key == name).map_or(Value::Null, Cookie::to_json)),
            "hasCookie" => Ok(self.matching(url, secure).iter().any(|c| c.key == name).into()),
            "setCookies" => {
                need_url?;
                let list = arg.as_array().ok_or("setCookies expects an array of cookie objects")?;
                list.iter().try_for_each(|c| self.set(url, c))?;
                Ok(Value::Null)
            }
            "setCookie" => {
                need_url?;
                self.set(url, arg)?;
                Ok(Value::Null)
            }
            "clear" => {
                self.cookies.clear();
                Ok(Value::Null)
            }
            "deleteCookies" => {
                need_url?;
                for c in self.matching(url, secure) {
                    self.cookies.retain(|o| o.order != c.order);
                }
                Ok(Value::Null)
            }
            "deleteCookie" => {
                let found: Vec<_> = self.matching(url, secure).into_iter().filter(|c| c.key == name).collect();
                let path = Url::parse(url).map_or(String::new(), |u| u.path().to_string());
                if let Some(c) = found.iter().find(|c| c.path == path).or(found.first()) {
                    self.cookies.retain(|o| o.order != c.order);
                }
                Ok(Value::Null)
            }
            other => Err(format!("Unknown cookie operation {other}")),
        }
    }

    fn set(&mut self, url: &str, cookie: &Value) -> Result<(), String> {
        let mut fields = cookie.as_object().cloned().ok_or("Invalid arguments passed to setCookie")?;
        if !fields.get("key").is_some_and(js::truthy) {
            let name = fields.get("name").filter(|n| js::truthy(n)).cloned();
            fields.insert("key".into(), name.ok_or("cookieObject.key (name) is required")?);
        }
        let host = Url::parse(url).ok().and_then(|u| u.host().map(|h| h.to_string())).ok_or("Invalid URL")?;
        if !js::to_string(&fields["key"]).starts_with("__Host-") {
            fields.entry("domain").or_insert(json!(host));
        }
        self.store(Cookie::from_json(&Value::Object(fields)), url);
        Ok(())
    }
}
