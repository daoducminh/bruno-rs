//! URL and form helpers.

use bruno_lang::js;
use percent_encoding::{percent_decode_str, percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Captures;
use serde_json::Value;
use url::Url;

use crate::{inspect::Thrown, regex};

/// What `new URL(address)` gives.
pub fn parsed(address: &str) -> Result<Url, String> {
    Url::parse(address).map_err(|_| "Invalid URL".into())
}

/// The error of `new URL(address)`.
pub fn invalid_url(address: &str) -> Thrown {
    let fields = vec![("code", "ERR_INVALID_URL".into()), ("input", address.into())];
    Thrown { name: "TypeError".into(), fields, ..Thrown::new("Invalid URL") }
}

/// What `encodeURIComponent` leaves alone.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub fn encode_component(s: &str) -> String {
    percent_encode(s.as_bytes(), COMPONENT).to_string()
}

/// `encodeURI`.
pub fn encode_uri(s: &str) -> String {
    const URI: &AsciiSet = &COMPONENT
        .remove(b';')
        .remove(b'/')
        .remove(b'?')
        .remove(b':')
        .remove(b'@')
        .remove(b'&')
        .remove(b'=')
        .remove(b'+')
        .remove(b'$')
        .remove(b',')
        .remove(b'#');
    percent_encode(s.as_bytes(), URI).to_string()
}

/// `decodeURIComponent` or, when these characters are to stay escaped, `decodeURI`.
/// `None` when something is malformed.
pub fn strictly_decoded(s: &str, keep: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('%') {
        out += &rest[..at];
        rest = &rest[at..];
        let byte = |n: usize| {
            rest.get(n * 3..n * 3 + 3)?
                .strip_prefix('%')
                .filter(|s| !s.starts_with('+'))
                .and_then(|s| u8::from_str_radix(s, 16).ok())
        };
        let size = byte(0)?.leading_ones().max(1) as usize;
        let bytes = (0..size).map(byte).collect::<Option<Vec<_>>>()?;
        let decoded = std::str::from_utf8(&bytes).ok()?;
        out += if keep.contains(decoded) { &rest[..3] } else { decoded };
        rest = &rest[size * 3..];
    }
    Some(out + rest)
}

/// Like `encodeURIComponent`, but only letters, digits and `-._~` stay.
pub fn rfc3986(s: &str) -> String {
    encode_component(s)
        .replace('!', "%21")
        .replace('*', "%2A")
        .replace('\'', "%27")
        .replace('(', "%28")
        .replace(')', "%29")
}

/// `decodeURIComponent`, falling back to single escapes when the whole is malformed.
pub fn decode_component(s: &str) -> String {
    let decode = |s: &str| percent_decode_str(s).decode_utf8().ok().map(|v| v.into_owned());
    let escapes = regex!(r"%[0-9A-Fa-f]{2}");
    if s.matches('%').count() == escapes.find_iter(s).count() {
        if let Some(whole) = decode(s) {
            return whole;
        }
    }
    escapes.replace_all(s, |c: &Captures| decode(&c[0]).unwrap_or_else(|| c[0].to_string())).into_owned()
}

/// `new URLSearchParams(text)`, the way Node.js reads it.
pub fn search_params(text: &str) -> Vec<(String, String)> {
    let decode = |s: &str| {
        let spaced = s.replace('+', " ");
        if !regex!("%[0-9A-Fa-f]{2}").is_match(&s.replace('+', "")) {
            return spaced;
        }
        strictly_decoded(&spaced, "").unwrap_or_else(|| {
            // Something is malformed. Every character becomes one byte then, letters outside of Latin-1 included.
            let units: Vec<u16> = spaced.encode_utf16().collect();
            let digit = |at: usize| units.get(at).and_then(|unit| char::from(u8::try_from(*unit).ok()?).to_digit(16));
            let (mut bytes, mut at) = (Vec::new(), 0);
            while at < units.len() {
                match (units[at] == u16::from(b'%')).then(|| digit(at + 1).zip(digit(at + 2))).flatten() {
                    Some((high, low)) => {
                        bytes.push((high * 16 + low) as u8);
                        at += 3;
                    }
                    None => {
                        bytes.push(units[at] as u8);
                        at += 1;
                    }
                }
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let pairs = text.strip_prefix('?').unwrap_or(text).split('&').filter(|pair| !pair.is_empty());
    pairs.map(|pair| pair.split_once('=').unwrap_or((pair, ""))).map(|(k, v)| (decode(k), decode(v))).collect()
}

pub fn has_scheme(url: &str) -> bool {
    url.find("://").is_some_and(|end| {
        let mut scheme = url[..end].chars();
        scheme.next().is_some_and(|c| c.is_ascii_alphabetic())
            && scheme.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// Refuses `http:` without `//` like axios. Whatever may be a secret does not show in the message.
pub fn check_slashes(url: &str) -> Result<(), String> {
    const HIDDEN: &str = "[REDACTED ****]";
    let url = url.trim_start_matches(|c| c <= ' ').replace(['\t', '\n', '\r'], "");
    if !regex!(r"(?i)^https?:").is_match(&url) || regex!(r"(?i)^https?://").is_match(&url) {
        return Ok(());
    }
    let url = regex!(r"(?i)^(https?:/{0,2})[^/?#]*@").replace(&url, format!("${{1}}{HIDDEN}@"));
    let (address, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    let shown = regex!(r"([?&][^=&#]*=)[^&#]*").replace_all(address, format!("${{1}}{HIDDEN}")).into_owned()
        + &regex!(r"(^#|&)([^=&]*=)?[^&]+").replace_all(fragment, format!("${{1}}${{2}}{HIDDEN}"));
    Err(format!("Invalid URL {}: missing \"//\" after protocol", js::quote(&shown)))
}

/// The address that axios asks. A whole `url` stands for itself unless `under_base` is set.
pub fn full_address(base: &str, url: &str, under_base: bool) -> Result<String, String> {
    check_slashes(url)?;
    if base.is_empty() || !under_base && (url.starts_with("//") || has_scheme(url)) {
        return Ok(url.into());
    }
    check_slashes(base)?;
    Ok(match url {
        "" => base.into(),
        _ => format!("{}/{}", base.trim_end_matches('/'), url.trim_start_matches('/')),
    })
}

/// Encodes the path segments once and the query as it is written.
pub fn encode_url(url: &str) -> String {
    let (before, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let origin = regex!(r"(?i)^[a-z][a-z0-9+.-]*://[^/?#]*").find(before).map_or("", |m| m.as_str());
    let path: Vec<_> = before[origin.len()..].split('/').map(|s| encode_component(&decode_component(s))).collect();
    let mut out = format!("{origin}{}", path.join("/"));
    if let Some(query) = query {
        let pairs: Vec<_> = query
            .split('&')
            .filter_map(|pair| {
                let (name, value) = match pair.split_once('=') {
                    Some((n, v)) => (n, Some(v)),
                    None => (pair, None),
                };
                let name = (!name.is_empty()).then(|| encode_component(name))?;
                Some(value.map_or(name.clone(), |v| format!("{name}={}", encode_component(v))))
            })
            .collect();
        out += "?";
        out += &pairs.join("&");
    }
    out
}

pub fn same_origin(a: &str, b: &str) -> bool {
    matches!((Url::parse(a), Url::parse(b)), (Ok(a), Ok(b)) if a.origin() == b.origin() && a.origin().is_tuple())
}

/// `url.searchParams.set(name, value)`.
pub fn set_query(url: &mut Url, name: &str, value: &str) {
    let mut done = false;
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (k, v) in url.query_pairs() {
        if k == name {
            if !done {
                pairs.push((name.into(), value.into()));
            }
            done = true;
        } else {
            pairs.push((k.into(), v.into()));
        }
    }
    if !done {
        pairs.push((name.into(), value.into()));
    }
    url.query_pairs_mut().clear().extend_pairs(pairs);
}

pub fn form_encode<'a>(pairs: impl IntoIterator<Item = (&'a str, String)>) -> String {
    let mut out = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        out.append_pair(k, &v);
    }
    out.finish()
}

/// Nested data as a query string in the way of `qs`, with `a=1&a=2` for lists.
pub fn qs(data: &Value) -> String {
    fn visit(name: &str, value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Array(all) => all.iter().for_each(|v| visit(name, v, out)),
            Value::Object(fields) => fields.iter().for_each(|(k, v)| visit(&format!("{name}[{k}]"), v, out)),
            Value::Null => out.push(format!("{}=", rfc3986(name))),
            v => out.push(format!("{}={}", rfc3986(name), rfc3986(&js::to_string(v)))),
        }
    }
    let mut out = Vec::new();
    if let Value::Object(fields) = data {
        fields.iter().for_each(|(k, v)| visit(k, v, &mut out));
    }
    out.join("&")
}

/// How axios names the fields of nested data.
pub struct Nesting {
    /// `a[0]` for the items of a list when true, `a[]` when false and only `a` when there is nothing.
    pub indexes: Option<bool>,
    /// `a.b` instead of `a[b]`.
    pub dots: bool,
    /// Keeps the `{}` at the end of a name, which asks for JSON.
    pub braces: bool,
}

impl Nesting {
    /// Reads the `paramsSerializer` or `formSerializer` of a request.
    pub fn new(options: Option<&Value>) -> Nesting {
        let get = |name: &str| options.and_then(|o| o.get(name));
        Nesting {
            indexes: get("indexes").map_or(Some(false), |v| (!v.is_null()).then_some(*v == Value::Bool(true))),
            dots: get("dots").is_some_and(js::truthy),
            braces: get("metaTokens").is_none_or(js::truthy),
        }
    }

    fn child(&self, parent: &str, name: &str) -> String {
        match self.dots {
            true => format!("{parent}.{name}"),
            false => format!("{parent}[{name}]"),
        }
    }

    /// Nested data as pairs. A value is a list only inside one whose name ends in `[]`.
    pub fn pairs(&self, data: &Value) -> Vec<(String, Value)> {
        let mut pairs = Vec::new();
        self.children(data, None, &mut pairs);
        pairs
    }

    /// Only the last part of a name loses the blanks around it.
    fn visit(&self, value: &Value, key: &str, parent: Option<&str>, out: &mut Vec<(String, Value)>) {
        let flat = |all: &[Value]| !all.iter().any(|v| v.is_object() || v.is_array());
        let bare = |name: &str| name.strip_suffix("[]").unwrap_or(name).to_string();
        let under = |parent: &str, key: &str| self.child(parent, &bare(key));
        let (name, top) = (js::trim(key), parent.is_none());
        match value {
            Value::Null => {}
            Value::Object(_) | Value::Array(_) if top && name.ends_with("{}") => {
                let name = if self.braces { name } else { &name[..name.len() - 2] };
                out.push((name.into(), js::json_stringify(value, 0).into()));
            }
            Value::Array(all) if top && (flat(all) || name.ends_with("[]")) => {
                let name = |i: usize| match self.indexes {
                    Some(true) => self.child(&bare(name), &i.to_string()),
                    Some(false) => bare(name) + "[]",
                    None => bare(name),
                };
                let all = all.iter().enumerate().filter(|(_, v)| !v.is_null());
                out.extend(all.map(|(i, v)| (name(i), v.clone())));
            }
            Value::Object(_) | Value::Array(_) => {
                self.children(value, Some(&parent.map_or_else(|| bare(key), |p| under(p, key))), out);
            }
            v => out.push((parent.map_or_else(|| name.into(), |p| under(p, name)), v.clone())),
        }
    }

    fn children(&self, value: &Value, parent: Option<&str>, out: &mut Vec<(String, Value)>) {
        match value {
            Value::Object(fields) => fields.iter().for_each(|(k, v)| self.visit(v, k, parent, out)),
            Value::Array(all) => all.iter().enumerate().for_each(|(i, v)| self.visit(v, &i.to_string(), parent, out)),
            _ => {}
        }
    }

    /// Nested data as a form.
    pub fn form(&self, data: &Value) -> String {
        form_encode(self.pairs(data).iter().map(|(k, v)| (k.as_str(), js::to_string(v))))
    }
}

pub fn media_type(content_type: &str) -> String {
    js::trim(content_type.split(';').next().unwrap_or_default()).to_lowercase()
}

pub fn boundary(content_type: &str) -> Option<String> {
    let c = regex!(r#"(?i)boundary="([^"]+)"|boundary=([^;\s]+)"#).captures(content_type)?;
    c.get(1).or(c.get(2)).map(|m| m.as_str().to_string())
}

/// Host, path and query as scripts see them, for URLs that may hold `{{variables}}`.
pub fn split_for_script(url: &str) -> Option<(String, String, String)> {
    if url.is_empty() {
        return None;
    }
    if !url.contains("{{") {
        if let Some(u) = Url::parse(url).ok().filter(|u| u.host_str().is_some_and(|h| !h.is_empty())) {
            return Some((host_with_port(&u), u.path().into(), u.query().unwrap_or_default().into()));
        }
    }
    let rest = regex!(r"^[^/?#]*://").replace(url, "");
    let rest = rest.split('#').next().unwrap_or_default();
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    let host = host.rsplit('@').next().unwrap_or_default();
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    Some((host.into(), path.into(), query.into()))
}

/// `pathname` and `search`.
pub fn path_and_query(u: &Url) -> String {
    u.path().to_string() + &u.query().filter(|q| !q.is_empty()).map_or(String::new(), |q| format!("?{q}"))
}

pub fn host_with_port(u: &Url) -> String {
    match (u.host_str(), u.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (h, _) => h.unwrap_or_default().into(),
    }
}

/// Whether secure cookies may go to this URL.
pub fn is_trustworthy(url: &Url) -> bool {
    if matches!(url.scheme(), "https" | "wss" | "file") {
        return true;
    }
    match url.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_lowercase();
            d == "localhost" || d.ends_with(".localhost")
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Expected values come from axios' `toURLEncodedForm`.
    #[test]
    fn nested_forms_match_axios() {
        for (data, expected) in [
            (r#"{"a":1,"b":"x y","c":null,"d":true}"#, "a=1&b=x+y&d=true"),
            (
                r#"{"a":[1,2,null,"z"],"b[]":[1,{"x":1}],"o{}":{"a":[1]},"l{}":[1,2]}"#,
                "a%5B%5D=1&a%5B%5D=2&a%5B%5D=z&b%5B%5D=1&b%5B%5D=%5Bobject+Object%5D&o%7B%7D=%7B%22a%22%3A%5B1%5D%7D&l%7B%7D=%5B1%2C2%5D",
            ),
            (
                r#"{"n":{"a":{"b":[1,{"c":2}]}," k ":[]}," t ":"v","q[]":{"x":1}}"#,
                "n%5Ba%5D%5Bb%5D%5B0%5D=1&n%5Ba%5D%5Bb%5D%5B1%5D%5Bc%5D=2&t=v&q%5Bx%5D=1",
            ),
            ("[1,[2,3]]", "0=1&1%5B%5D=2&1%5B%5D=3"),
            (r#"{"é":"ü&="}"#, "%C3%A9=%C3%BC%26%3D"),
        ] {
            assert_eq!(Nesting::new(None).form(&serde_json::from_str(data).unwrap()), expected);
        }
    }
}
