//! The cookie jar shared by requests and scripts.

use std::cmp::Reverse;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bruno_lang::js;
use serde_json::{json, Map, Value};
use url::{Host, Url};

use crate::regex;
use crate::{
    address::{is_trustworthy, parsed},
    interpolate::odd_number,
    time,
};

#[derive(Clone, Debug)]
struct Cookie {
    /// Everything but the dates, as it was given. A script can give any kind of value.
    fields: Map<String, Value>,
    expires: Option<i64>,
    /// What scripts see where an object had no date: `Infinity`, or `{}` for an invalid one.
    no_date: Option<Value>,
    created: i64,
    accessed: i64,
    order: u64,
}

/// The fields that scripts see, in order, and whether a value is worth showing.
type Shown = (&'static str, fn(&Value) -> bool);
const SHOWN: [Shown; 14] = [
    ("key", is_text),
    ("value", is_text),
    ("expires", |_| true),
    ("maxAge", |v| v.is_number() || odd_number(v).is_some_and(|n| !n.ends_with('n'))),
    ("domain", Value::is_string),
    ("path", Value::is_string),
    ("secure", |v| *v == Value::Bool(true)),
    ("httpOnly", |v| *v == Value::Bool(true)),
    ("extensions", Value::is_array),
    ("hostOnly", Value::is_boolean),
    ("pathIsDefault", Value::is_boolean),
    ("creation", |_| true),
    ("lastAccessed", |_| true),
    ("sameSite", Value::is_string),
];

fn is_text(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty()) && odd_number(v).is_none()
}

fn is_given(v: &Value) -> bool {
    js::truthy(v) && odd_number(v) != Some("NaN")
}

/// A value as it is sent.
fn text_of(v: &Value) -> String {
    match odd_number(v) {
        _ if !is_given(v) => String::new(),
        Some(number) => number.trim_end_matches('n').into(),
        None => js::to_string(v),
    }
}

#[derive(Default)]
pub struct Jar {
    cookies: Vec<Cookie>,
    /// The domains and paths that ever had a cookie, oldest first.
    places: Vec<(String, String)>,
    counter: u64,
}

/// The jar of requests that can run at the same time.
#[derive(Clone, Default)]
pub struct SharedJar(Arc<Mutex<Jar>>);

impl SharedJar {
    pub fn lock(&self) -> MutexGuard<'_, Jar> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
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
    let host = host.trim_end_matches('.');
    let is_address = host.contains(':') || host.parse::<std::net::Ipv4Addr>().is_ok();
    if is_address || !is_host_name(host) {
        None
    } else {
        psl::domain_str(host).map(String::from)
    }
}

/// Whether tldts, which knows the public suffixes, takes this for the name of a host.
fn is_host_name(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let is_known = |c: char| matches!(c, 'a'..='z' | '0'..='9' | '-' | '_') || !c.is_ascii();
    let is_label = |(at, label): (usize, &&str)| {
        let ends_well = at + 1 == labels.len() || (at == 0 || !label.is_empty()) && !label.ends_with(['-', '_']);
        label.len() <= 63 && label.chars().all(is_known) && ends_well
    };
    !host.is_empty()
        && host.len() <= 255
        && !host.starts_with('-')
        && !host.ends_with('-')
        && labels.iter().enumerate().all(is_label)
}

/// The domains under which cookies for a host are looked up.
fn domains_of(host: &str) -> Vec<String> {
    let Some(base) = registrable(host).filter(|base| base != host) else { return vec![host.into()] };
    let host = host.strip_suffix('.').unwrap_or(host);
    let below = &host[..host.len().saturating_sub(base.len() + 1)];
    let mut domains = vec![base];
    for label in below.rsplit('.') {
        domains.push(format!("{label}.{}", domains[domains.len() - 1]));
    }
    domains
}

/// The host of an address as cookies know it.
fn host_of(url: &Url) -> Option<String> {
    url.host().map(|h: Host<&str>| match h {
        Host::Ipv6(address) => address.to_string(),
        other => other.to_string().to_lowercase(),
    })
}

impl Cookie {
    fn new(fields: Map<String, Value>) -> Self {
        let now = time::now_ms();
        Cookie { fields, expires: None, no_date: None, created: now, accessed: now, order: 0 }
    }

    fn text(&self, name: &str) -> &str {
        self.fields.get(name).and_then(Value::as_str).unwrap_or_default()
    }

    fn is(&self, name: &str) -> bool {
        self.fields.get(name).is_some_and(js::truthy)
    }

    fn parse(header: &str) -> Option<Self> {
        let mut parts = header.split(';');
        let pair = parts.next()?.trim().split(['\n', '\r', '\0']).next()?;
        let pair = pair.strip_prefix('=').unwrap_or(pair);
        let (key, value) = pair.split_once('=').filter(|(key, _)| !key.is_empty()).unwrap_or(("", pair));
        if header.is_empty() || pair.trim().contains(char::is_control) {
            return None;
        }
        let (mut fields, mut expires, mut extensions) = (Map::new(), None, Vec::new());
        let mut set = |name: &str, value: Value| fields.insert(name.into(), value);
        set("key", key.trim().into());
        set("value", value.trim().into());
        for part in parts.map(str::trim).filter(|p| !p.is_empty()) {
            let (name, value) = part.split_once('=').map_or((part, ""), |(n, v)| (n.trim(), v.trim()));
            match name.to_lowercase().as_str() {
                "expires" => expires = parse_date(value).or(expires),
                "max-age" => {
                    if let Some(age) = value.parse::<i64>().ok().filter(|_| !value.starts_with('+')) {
                        set("maxAge", age.into());
                    }
                }
                "domain" if !value.is_empty() => {
                    set("domain", value.strip_prefix('.').unwrap_or(value).to_lowercase().into());
                }
                "path" => {
                    set("path", if value.starts_with('/') { value.into() } else { Value::Null });
                }
                "secure" => {
                    set("secure", true.into());
                }
                "httponly" => {
                    set("httpOnly", true.into());
                }
                "samesite" => {
                    let v = value.to_lowercase();
                    let is_known = matches!(v.as_str(), "strict" | "lax" | "none");
                    set("sameSite", if is_known { v.into() } else { Value::Null });
                }
                _ => extensions.push(Value::from(part)),
            }
        }
        if !extensions.is_empty() {
            set("extensions", extensions.into());
        }
        Some(Cookie { expires, ..Cookie::new(fields) })
    }

    /// A cookie from a script, whose date is a number, or an object when it makes no sense.
    fn from_script(fields: Map<String, Value>) -> Self {
        let date = fields.get("expires");
        let expires = date.and_then(Value::as_f64).map(|n| n as i64);
        let no_date = if date.is_some_and(Value::is_object) { json!({}) } else { "Infinity".into() };
        Cookie { expires, no_date: Some(no_date), ..Cookie::new(fields) }
    }

    fn expiry(&self) -> Option<i64> {
        match self.fields.get("maxAge").filter(|v| !v.is_null()) {
            // Every use of the cookie starts its lifetime again.
            Some(age) => Some(match (age.as_f64().filter(|n| *n > 0.0), odd_number(age)) {
                (Some(age), _) => self.accessed.saturating_add((age * 1000.0) as i64),
                (_, Some("Infinity" | "NaN")) => i64::MAX,
                _ => i64::MIN,
            }),
            None => self.expires,
        }
    }

    fn field(&self, name: &str) -> Option<Value> {
        match name {
            "expires" => self.expires.map(|at| time::iso(at).into()).or_else(|| self.no_date.clone()),
            "creation" => Some(time::iso(self.created).into()),
            "lastAccessed" => Some(time::iso(self.accessed).into()),
            _ => self.fields.get(name).cloned(),
        }
    }

    fn to_json(&self) -> Value {
        let shown = |(name, is_shown): &Shown| Some((name.to_string(), self.field(name).filter(is_shown)?));
        Value::Object(SHOWN.iter().filter_map(shown).collect())
    }
}

impl Jar {
    fn store(&mut self, mut c: Cookie, url: &str) -> Result<(), String> {
        let u = parsed(url)?;
        let Some(host) = host_of(&u) else { return Ok(()) };
        let domain = c.fields.get("domain").filter(|d| js::truthy(d)).map(js::to_string);
        if let Some(domain) = domain {
            let name = js::trim(&domain);
            let name = name.strip_prefix('.').unwrap_or(name).trim_matches(['[', ']']).to_lowercase();
            if !domain_matches(&host, &name) || (registrable(&name).is_none() && !name.contains(':')) {
                return Ok(());
            }
            if c.fields.get("hostOnly").is_none_or(Value::is_null) {
                c.fields.insert("hostOnly".into(), false.into());
            }
        } else {
            c.fields.insert("domain".into(), host.into());
            c.fields.insert("hostOnly".into(), true.into());
        }
        if !c.text("path").starts_with('/') {
            c.fields.insert("path".into(), default_path(&u).into());
            c.fields.insert("pathIsDefault".into(), true.into());
        }
        let secure_prefix = c.text("key").starts_with("__Secure-") && !c.is("secure");
        let host_prefix =
            c.text("key").starts_with("__Host-") && !(c.is("secure") && c.is("hostOnly") && c.text("path") == "/");
        if secure_prefix || host_prefix {
            return Ok(());
        }
        self.keep(c);
        Ok(())
    }

    fn keep(&mut self, mut c: Cookie) {
        self.counter += 1;
        c.order = self.counter;
        let is_same = |o: &&mut Cookie| ["key", "domain", "path"].iter().all(|name| o.text(name) == c.text(name));
        match self.cookies.iter_mut().find(is_same) {
            Some(old) => {
                (c.created, c.order) = (old.created, old.order);
                *old = c;
            }
            None => {
                let place = (c.text("domain").to_string(), c.text("path").to_string());
                if !self.places.contains(&place) {
                    self.places.push(place);
                }
                self.cookies.push(c);
            }
        }
    }

    /// Every cookie that is not out of date, oldest first, with the fields that scripts see.
    pub fn all(&self) -> Vec<Value> {
        let now = time::now_ms();
        let is_valid = |c: &&Cookie| c.expiry().is_none_or(|at| at > now) && c.expires.is_none_or(|at| at > now);
        let mut found: Vec<&Cookie> = self.cookies.iter().filter(is_valid).collect();
        found.sort_by_key(|c| c.order);
        found.into_iter().map(Cookie::to_json).collect()
    }

    /// Takes a cookie as `all` gives it, without asking who may set it. It replaces one with the same name in the
    /// same place.
    pub fn put(&mut self, cookie: &Value) {
        let Some(mut fields) = cookie.as_object().cloned() else { return };
        let time_of = |text: &str| Some(chrono::DateTime::parse_from_rfc3339(text).ok()?.timestamp_millis());
        let mut date = |name: &str| match fields.shift_remove(name) {
            Some(Value::String(text)) => time_of(&text),
            other => other.as_ref().and_then(Value::as_i64),
        };
        let (expires, created, accessed) = (date("expires"), date("creation"), date("lastAccessed"));
        let mut c = Cookie { expires, ..Cookie::new(fields) };
        c.created = created.unwrap_or(c.created);
        c.accessed = accessed.unwrap_or(c.accessed);
        if !c.text("path").starts_with('/') {
            c.fields.insert("path".into(), "/".into());
        }
        self.keep(c);
    }

    /// Removes the cookies of a domain, or only one of them, by its path and its name.
    pub fn remove(&mut self, domain: &str, one: Option<(&str, &str)>) {
        let is_meant = |c: &Cookie| one.is_none_or(|(path, key)| c.text("path") == path && c.text("key") == key);
        self.cookies.retain(|c| c.text("domain") != domain || !is_meant(c));
    }

    pub fn save(&mut self, url: &str, header: &str) -> Result<(), String> {
        Cookie::parse(header).map_or(Ok(()), |c| self.store(c, url))
    }

    fn matching(&mut self, url: &str) -> Result<Vec<Cookie>, String> {
        let u = parsed(url)?;
        let secure = is_trustworthy(&u);
        let host = host_of(&u).unwrap_or_default();
        if matches!(host.as_str(), "local" | "example" | "test") {
            // The original does not reach servers with these names, unless cookies are off.
            return Err(format!(
                "Cookie has domain set to the public suffix \"{host}\" which is a special use domain. To allow this, \
                 configure your CookieJar with {{allowSpecialUseDomain: true, rejectPublicSuffixes: false}}."
            ));
        }
        let domains = domains_of(&host);
        let now = time::now_ms();
        self.cookies.retain(|c| c.expiry().is_none_or(|at| at > now));
        let mut found: Vec<Cookie> = self
            .cookies
            .iter_mut()
            .filter(|c| {
                let domain = c.text("domain");
                let fits = if c.is("hostOnly") { domain == host } else { domain_matches(&host, domain) };
                fits && domains.iter().any(|one| one == domain)
            })
            .filter(|c| path_matches(u.path(), c.text("path")) && (!c.is("secure") || secure))
            .map(|c| {
                c.accessed = now;
                c.clone()
            })
            .collect();
        // The way the original's store is laid out: short domains first, then paths and names as they came.
        let place = |c: &Cookie| self.places.iter().position(|(d, p)| d == c.text("domain") && p == c.text("path"));
        let number = |c: &Cookie| js::array_index_key(c.text("key")).unwrap_or(u32::MAX);
        found.sort_by_key(|c| (c.text("domain").len(), place(c), number(c), c.order));
        Ok(found)
    }

    /// The cookies as `bru.cookies` lists them, with the values as they were given.
    pub fn list(&mut self, url: &str) -> Result<Value, String> {
        let shown = |c: Cookie| -> Value {
            let names = ["key", "value", "domain", "path", "secure", "httpOnly", "expires"].into_iter();
            let fields = names.filter_map(|name| Some((name.to_string(), c.field(name).filter(|v| !v.is_null())?)));
            Value::Object(fields.collect())
        };
        Ok(self.matching(url)?.into_iter().map(shown).collect())
    }

    /// The cookies as the script-facing jar returns them: the longest path first, then the oldest.
    fn sorted(&mut self, url: &str) -> Result<Vec<Cookie>, String> {
        let mut found = self.matching(url)?;
        found.sort_by_key(|c| (Reverse(c.text("path").len()), c.created, c.order));
        Ok(found)
    }

    /// The value of the `Cookie` header for a URL.
    pub fn header(&mut self, url: &str) -> Result<String, String> {
        let mut cookies = self.matching(url)?;
        // Here a date in the past counts even when `Max-Age` says something else.
        cookies.retain(|c| c.expires.is_none_or(|at| at > time::now_ms()));
        let text = |c: &Cookie| {
            let value = c.fields.get("value").map_or(String::new(), text_of);
            if c.is("key") {
                format!("{}={value}", c.text("key"))
            } else {
                value
            }
        };
        Ok(cookies.iter().map(text).collect::<Vec<_>>().join("; "))
    }

    /// Runs one operation of the script-facing jar.
    pub fn call(&mut self, op: &str, url: &str, arg: &Value) -> Result<Value, String> {
        let need_url = if url.is_empty() { Err("URL is required".to_string()) } else { Ok(()) };
        let is_named = |c: &Cookie| arg.as_str() == Some(c.text("key"));
        if matches!(op, "getCookie" | "hasCookie" | "deleteCookie") && (url.is_empty() || !is_given(arg)) {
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
                let none = json!({});
                list.iter().try_for_each(|c| self.set(url, if c.is_object() { c } else { &none }, true))?;
                Ok(Value::Null)
            }
            "setCookie" => {
                need_url?;
                self.set(url, arg, true)?;
                Ok(Value::Null)
            }
            "setCookiePair" => {
                need_url?;
                match arg.get(0).filter(|v| odd_number(v).is_none()) {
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
                if let Some(c) = found.iter().find(|c| c.text("path") == path).or(found.first()) {
                    self.cookies.retain(|o| o.order != c.order);
                }
                Ok(Value::Null)
            }
            other => Err(format!("Unknown cookie operation {other}")),
        }
    }

    /// `shown`: whether scripts see something where the cookie has no date.
    fn set(&mut self, url: &str, cookie: &Value, shown: bool) -> Result<(), String> {
        let mut fields = match cookie {
            Value::Object(fields) => fields.clone(),
            Value::Array(_) => Map::new(),
            _ => return Err("Invalid arguments passed to setCookie".into()),
        };
        let name = |field: &str| fields.get(field).filter(|v| is_given(v));
        let key = name("key").or_else(|| name("name")).cloned().ok_or("cookieObject.key (name) is required")?;
        fields.insert("key".into(), key.clone());
        let key = key.as_str().filter(|_| odd_number(&key).is_none()).ok_or("e.startsWith is not a function")?;
        if !key.starts_with("__Host-") {
            let host = parsed(url)?.host().map(|h| h.to_string());
            fields.entry("domain").or_insert(json!(host));
        }
        let mut cookie = Cookie::from_script(fields);
        cookie.no_date = cookie.no_date.filter(|_| shown);
        self.store(cookie, url)
    }
}
