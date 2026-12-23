//! URL and form helpers.

use percent_encoding::{percent_decode_str, percent_encode, AsciiSet, NON_ALPHANUMERIC};
use regex::Captures;
use url::Url;

use crate::interpolate::regex;

/// What `encodeURIComponent` leaves alone.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~')
    .remove(b'*').remove(b'\'').remove(b'(').remove(b')');

pub fn encode_component(s: &str) -> String {
    percent_encode(s.as_bytes(), COMPONENT).to_string()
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

pub fn has_scheme(url: &str) -> bool {
    url.find("://").is_some_and(|end| {
        let mut scheme = url[..end].chars();
        scheme.next().is_some_and(|c| c.is_ascii_alphabetic())
            && scheme.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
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

pub fn media_type(content_type: &str) -> String {
    bruno_lang::js::trim(content_type.split(';').next().unwrap_or_default()).to_lowercase()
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

pub fn host_with_port(u: &Url) -> String {
    match (u.host_str(), u.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (h, _) => h.unwrap_or_default().into(),
    }
}

/// Whether secure cookies may go to this URL.
pub fn is_trustworthy(url: &str) -> bool {
    let Ok(u) = Url::parse(url) else { return false };
    if matches!(u.scheme(), "https" | "wss" | "file") {
        return true;
    }
    match u.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_lowercase();
            d == "localhost" || d.ends_with(".localhost")
        }
        None => false,
    }
}
