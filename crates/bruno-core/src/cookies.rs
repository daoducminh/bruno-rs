//! The cookie jar shared by requests and scripts.

use std::cmp::Reverse;

use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::{Host, Url};

use crate::regex;
use crate::{
    address::{is_trustworthy, parsed},
    time,
};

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
    /// What scripts see where an object had no date: `Infinity`, or `{}` for an invalid one.
    no_date: Option<Value>,
}

#[derive(Default)]
pub struct Jar {
    cookies: Vec<Cookie>,
    /// The domains and paths that ever had a cookie, oldest first.
    places: Vec<(String, String)>,
    counter: u64,
}

/// Reads a cookie date by RFC 6265's lenient token rules.
fn parse_date(s: &str) -> Option<i64> {
    let delimiter = |c: char| matches!(c, '\t' | ' '..='/' | ';'..='@' | '['..='`' | '{'..='~');
    let (mut clock, mut day, mut month, mut year) = (None, None, None, None);
    let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    for token in s.split(delimiter).filter(|t| !t.is_empty()) {
        if let (None, Some(t)) = (clock, regex!(r"^(\d{1,2}):(\d{1,2}):(\d{1,2})(?:\D|$)").captures(token)) {
            let part = |i: usize| t[i].parse::<u32>().unwrap_or(0);
            clock = Some((part(1), part(2), part(3)));
        } else if let (None, Some(d)) = (day, regex!(r"^(\d{1,2})(?:\D|$)").captures(token)) {
            day = d[1].parse::<u32>().ok();
        } else if let (None, Some(m)) = (month, months.iter().position(|m| token.to_lowercase().starts_with(m))) {
            month = Some(m as u32 + 1);
        } else if let (None, Some(y)) = (year, regex!(r"^(\d{2,4})(?:\D|$)").captures(token)) {
            year = y[1].parse::<i32>().ok();
        }
    }
    let year = match year? {
        y @ 70..=99 => y + 1900,
        y @ 0..=69 => y + 2000,
        y => y,
    };
    let (hours, minutes, seconds) = clock?;
    let at = chrono::NaiveDate::from_ymd_opt(year, month?, day?)?.and_hms_opt(hours, minutes, seconds)?;
    (year >= 1601).then(|| at.and_utc().timestamp_millis())
}

fn default_path(url: &Url) -> String {
    match url.path().rfind('/') {
        Some(i) if i > 0 => url.path()[..i].into(),
        _ => "/".into(),
    }
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain
        || (host.strip_suffix(domain).is_some_and(|h| h.ends_with('.')) && host.parse::<std::net::IpAddr>().is_err())
}

fn path_matches(path: &str, prefix: &str) -> bool {
    path == prefix || path.strip_prefix(prefix).is_some_and(|rest| prefix.ends_with('/') || rest.starts_with('/'))
}

/// The part of a host name that one owner can register, below which cookies may be shared.
fn registrable(host: &str) -> Option<String> {
    let labels: Vec<&str> = host.split('.').collect();
    let top = *labels.last()?;
    if matches!(top, "local" | "example" | "invalid" | "localhost" | "test") {
        if labels.len() > 1 {
            return Some(labels[labels.len() - 2..].join("."));
        }
        if matches!(top, "localhost" | "invalid") {
            return Some(top.into());
        }
    }
    let is_address = host.contains(':') || host.parse::<std::net::Ipv4Addr>().is_ok();
    if is_address {
        None
    } else {
        psl::domain_str(host).map(String::from)
    }
}

impl Cookie {
    fn new(key: &str, value: &str) -> Self {
        Cookie {
            key: key.into(),
            value: value.into(),
            domain: String::new(),
            path: String::new(),
            host_only: false,
            secure: false,
            http_only: false,
            same_site: None,
            expires: None,
            max_age: None,
            created: time::now_ms(),
            order: 0,
            extensions: Vec::new(),
            path_is_default: false,
            accessed: time::now_ms(),
            no_date: None,
        }
    }

    fn parse(header: &str) -> Option<Self> {
        let mut parts = header.split(';');
        let pair = parts.next()?.trim().split(['\n', '\r', '\0']).next()?;
        let pair = pair.strip_prefix('=').unwrap_or(pair);
        let (key, value) = pair.split_once('=').filter(|(key, _)| !key.is_empty()).unwrap_or(("", pair));
        if header.trim().is_empty() || pair.trim().contains(char::is_control) {
            return None;
        }
        let mut c = Cookie::new(key.trim(), value.trim());
        for part in parts.map(str::trim).filter(|p| !p.is_empty()) {
            let (name, value) = part.split_once('=').map_or((part, ""), |(n, v)| (n.trim(), v.trim()));
            match name.to_lowercase().as_str() {
                "expires" => c.expires = parse_date(value).or(c.expires),
                "max-age" if !value.starts_with('+') => c.max_age = value.parse().ok().or(c.max_age),
                "domain" if !value.is_empty() => c.domain = value.strip_prefix('.').unwrap_or(value).to_lowercase(),
                "path" => c.path = if value.starts_with('/') { value.into() } else { String::new() },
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
        c.path = get("path").filter(|p| p.starts_with('/')).unwrap_or_default();
        c.secure = v.get("secure").is_some_and(js::truthy);
        c.http_only = v.get("httpOnly").is_some_and(js::truthy);
        c.same_site = get("sameSite").map(|s| s.to_lowercase());
        c.max_age = v.get("maxAge").and_then(Value::as_f64).map(|n| n as i64);
        c.expires = v.get("expires").and_then(Value::as_f64).map(|n| n as i64);
        let is_invalid = v.get("expires").is_some_and(Value::is_object);
        c.no_date = c.expires.is_none().then(|| if is_invalid { json!({}) } else { "Infinity".into() });
        c
    }

    fn expiry(&self) -> Option<i64> {
        match self.max_age {
            Some(age) if age <= 0 => Some(i64::MIN),
            // Every use of the cookie starts its lifetime again.
            Some(age) => Some(self.accessed + age * 1000),
            None => self.expires,
        }
    }

    fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("key".into(), self.key.clone().into());
        out.insert("value".into(), self.value.clone().into());
        if let Some(at) = self.expires {
            out.insert("expires".into(), time::iso(at).into());
        } else if let Some(shown) = &self.no_date {
            out.insert("expires".into(), shown.clone());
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
    fn store(&mut self, mut c: Cookie, url: &str) -> Result<(), String> {
        let u = parsed(url)?;
        let Some(host) = u.host().map(|h: Host<&str>| h.to_string()) else { return Ok(()) };
        if c.domain.is_empty() {
            (c.domain, c.host_only) = (host, true);
        } else if !domain_matches(&host, &c.domain) || (registrable(&c.domain).is_none() && !c.domain.contains(':')) {
            return Ok(());
        }
        if c.path.is_empty() {
            (c.path, c.path_is_default) = (default_path(&u), true);
        }
        let secure_prefix = c.key.starts_with("__Secure-") && !c.secure;
        let host_prefix = c.key.starts_with("__Host-") && !(c.secure && c.host_only && c.path == "/");
        if secure_prefix || host_prefix {
            return Ok(());
        }
        self.counter += 1;
        c.order = self.counter;
        match self.cookies.iter_mut().find(|o| o.key == c.key && o.domain == c.domain && o.path == c.path) {
            Some(old) => {
                (c.created, c.order) = (old.created, old.order);
                *old = c;
            }
            None => {
                let place = (c.domain.clone(), c.path.clone());
                if !self.places.contains(&place) {
                    self.places.push(place);
                }
                self.cookies.push(c);
            }
        }
        Ok(())
    }

    pub fn save(&mut self, url: &str, header: &str) -> Result<(), String> {
        Cookie::parse(header).map_or(Ok(()), |c| self.store(c, url))
    }

    fn matching(&mut self, url: &str) -> Result<Vec<Cookie>, String> {
        let u = parsed(url)?;
        let secure = is_trustworthy(&u);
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
        // The way the original's store is laid out: short domains first, then paths and names as they came.
        let place = |c: &Cookie| self.places.iter().position(|(d, p)| *d == c.domain && *p == c.path);
        found.sort_by_key(|c| (c.domain.len(), place(c), js::array_index_key(&c.key).unwrap_or(u32::MAX), c.order));
        Ok(found)
    }

    pub fn list(&mut self, url: &str) -> Result<Value, String> {
        Ok(self.matching(url)?.iter().map(Cookie::to_json).collect())
    }

    /// The cookies as the script-facing jar returns them: the longest path first, then the oldest.
    fn sorted(&mut self, url: &str) -> Result<Vec<Cookie>, String> {
        let mut found = self.matching(url)?;
        found.sort_by_key(|c| (Reverse(c.path.len()), c.created, c.order));
        Ok(found)
    }

    /// The value of the `Cookie` header for a URL.
    pub fn header(&mut self, url: &str) -> Result<String, String> {
        let mut cookies = self.matching(url)?;
        // Here a date in the past counts even when `Max-Age` says something else.
        cookies.retain(|c| c.expires.is_none_or(|at| at > time::now_ms()));
        let text = |c: &Cookie| if c.key.is_empty() { c.value.clone() } else { format!("{}={}", c.key, c.value) };
        Ok(cookies.iter().map(text).collect::<Vec<_>>().join("; "))
    }

    /// Runs one operation of the script-facing jar.
    pub fn call(&mut self, op: &str, url: &str, arg: &Value) -> Result<Value, String> {
        let need_url = if url.is_empty() { Err("URL is required".to_string()) } else { Ok(()) };
        let is_named = |c: &Cookie| arg.as_str() == Some(&c.key);
        if matches!(op, "getCookie" | "hasCookie" | "deleteCookie") && (url.is_empty() || !js::truthy(arg)) {
            return Err("URL and cookie name are required".into());
        }
        match op {
            "getCookies" => {
                need_url?;
                Ok(self.sorted(url)?.iter().map(Cookie::to_json).collect())
            }
            "getCookie" => Ok(self.sorted(url)?.iter().find(|c| is_named(c)).map_or(Value::Null, Cookie::to_json)),
            "hasCookie" => Ok(self.sorted(url)?.iter().any(is_named).into()),
            "setCookies" => {
                need_url?;
                let list = arg.as_array().ok_or("setCookies expects an array of cookie objects")?;
                list.iter().try_for_each(|c| self.set(url, c, true))?;
                Ok(Value::Null)
            }
            "setCookie" => {
                need_url?;
                self.set(url, arg, true)?;
                Ok(Value::Null)
            }
            "setCookiePair" => {
                need_url?;
                match arg.get(0) {
                    Some(Value::String(key)) if !key.is_empty() => {
                        self.set(url, &json!({"key": key, "value": arg.get(1)}), false)?
                    }
                    Some(Value::String(_)) => return Err("Cookie name is required".into()),
                    _ => return Err("Invalid arguments passed to setCookie".into()),
                }
                Ok(Value::Null)
            }
            "clear" => {
                (self.cookies, self.places) = Default::default();
                Ok(Value::Null)
            }
            "deleteCookies" => {
                need_url?;
                for c in self.sorted(url)? {
                    self.cookies.retain(|o| o.order != c.order);
                }
                Ok(Value::Null)
            }
            "deleteCookie" => {
                let found: Vec<_> = self.sorted(url)?.into_iter().filter(is_named).collect();
                let path = Url::parse(url).map_or(String::new(), |u| u.path().to_string());
                if let Some(c) = found.iter().find(|c| c.path == path).or(found.first()) {
                    self.cookies.retain(|o| o.order != c.order);
                }
                Ok(Value::Null)
            }
            other => Err(format!("Unknown cookie operation {other}")),
        }
    }

    /// `shown`: whether scripts see something where the cookie has no date.
    fn set(&mut self, url: &str, cookie: &Value, shown: bool) -> Result<(), String> {
        let mut fields = cookie.as_object().cloned().ok_or("Invalid arguments passed to setCookie")?;
        if !fields.get("key").is_some_and(js::truthy) {
            let name = fields.get("name").filter(|n| js::truthy(n)).cloned();
            fields.insert("key".into(), name.ok_or("cookieObject.key (name) is required")?);
        }
        let host = parsed(url)?.host().map(|h| h.to_string());
        if !js::to_string(&fields["key"]).starts_with("__Host-") {
            fields.entry("domain").or_insert(json!(host));
        }
        let mut cookie = Cookie::from_json(&Value::Object(fields));
        cookie.no_date = cookie.no_date.filter(|_| shown);
        self.store(cookie, url)
    }
}
