//! Prepares bodies for the screen: as text with lines, colours and parts that can be folded.

use std::collections::HashMap;
use std::ops::Range;

use bruno_engine::runner::body_text;
use serde::de::IgnoredAny;

use crate::syntax::{self, Kind, Language, Part};

/// Above this size a text is shown without colours.
const COLOURED: usize = 8 << 20;

/// How a body is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Form {
    #[default]
    Json,
    Xml,
    Html,
    JavaScript,
    Text,
    Hex,
    Base64,
}

impl Form {
    pub const ALL: [(Form, &'static str); 7] = [
        (Form::Json, "JSON"),
        (Form::Xml, "XML"),
        (Form::Html, "HTML"),
        (Form::JavaScript, "JavaScript"),
        (Form::Text, "Plain text"),
        (Form::Hex, "Hex"),
        (Form::Base64, "Base64"),
    ];

    /// The form that fits a body best.
    pub fn of(content_type: &str, body: &[u8]) -> Form {
        let kind = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        let has = |word: &str| kind.contains(word);
        if has("json") {
            Form::Json
        } else if has("html") {
            Form::Html
        } else if has("xml") {
            Form::Xml
        } else if has("javascript") || has("ecmascript") {
            Form::JavaScript
        } else if has("text/") || has("urlencoded") {
            Form::guess(body)
        } else if is_binary(body) {
            Form::Hex
        } else {
            Form::guess(body)
        }
    }

    fn guess(body: &[u8]) -> Form {
        match body.iter().find(|c| !c.is_ascii_whitespace()) {
            Some(b'{' | b'[') if serde_json::from_slice::<IgnoredAny>(body).is_ok() => Form::Json,
            Some(b'<') => Form::Xml,
            _ => Form::Text,
        }
    }

    pub fn language(self) -> Language {
        match self {
            Form::Json => Language::Json,
            Form::Xml | Form::Html => Language::Xml,
            Form::JavaScript => Language::JavaScript,
            Form::Text | Form::Hex | Form::Base64 => Language::Text,
        }
    }
}

/// Whether a body is not meant to be read.
pub fn is_binary(body: &[u8]) -> bool {
    let start = &body[..body.len().min(4096)];
    let bad = start.iter().filter(|c| matches!(c, 0..=8 | 14..=26 | 28..=31)).count();
    start.contains(&0) || bad * 20 > start.len()
}

/// A text that is ready to be painted.
#[derive(Default, Debug)]
pub struct Document {
    pub text: String,
    /// Where each line starts.
    pub lines: Vec<usize>,
    pub parts: Vec<Part>,
    /// The last line of each part that can be folded, by its first line.
    pub folds: HashMap<usize, usize>,
    /// Why the text is not in the form that somebody asked for.
    pub trouble: Option<String>,
}

impl Document {
    pub fn new(text: String, language: Language) -> Self {
        let lines: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        let parts = match text.len() {
            ..=COLOURED => syntax::parts(&text, language),
            _ => vec![(0, Kind::Plain)],
        };
        let folds = if language == Language::Json { folds(&text, &lines) } else { HashMap::new() };
        Document { text, lines, parts, folds, trouble: None }
    }

    /// The bytes of a line, without its end.
    pub fn line(&self, number: usize) -> Range<usize> {
        let start = self.lines.get(number).copied().unwrap_or(self.text.len());
        let end = self.lines.get(number + 1).map_or(self.text.len(), |next| next - 1);
        let end = if self.text[start..end].ends_with('\r') { end - 1 } else { end };
        start..end
    }

    /// The line that holds a byte.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|start| *start <= at).saturating_sub(1)
    }

    /// The body of a response. `filter` is a path into JSON.
    pub fn of_body(body: &[u8], content_type: &str, form: Form, is_pretty: bool, filter: &str) -> Self {
        let text = match form {
            Form::Hex => return Document::new(hex(body), Language::Text),
            Form::Base64 => {
                use base64::prelude::{Engine, BASE64_STANDARD};
                return Document::new(BASE64_STANDARD.encode(body), Language::Text);
            }
            _ => body_text(body, content_type),
        };
        let filter = filter.trim();
        if form == Form::Json && !filter.is_empty() {
            let found = crate::select::select(&text, filter);
            return match found {
                Ok(found) => Document::new(found, Language::Json),
                Err(trouble) => Document { trouble: Some(trouble), ..Document::default() },
            };
        }
        let pretty = match form {
            Form::Json if is_pretty => pretty_json(&text),
            Form::Xml if is_pretty => Some(pretty_markup(&text, false)),
            Form::Html if is_pretty => Some(pretty_markup(&text, true)),
            _ => None,
        };
        Document::new(pretty.unwrap_or(text), form.language())
    }
}

/// Finds the pairs of brackets that stand on different lines.
fn folds(text: &str, lines: &[usize]) -> HashMap<usize, usize> {
    let mut folds = HashMap::new();
    let (mut open, mut line) = (Vec::new(), 0);
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\n' => line += 1,
            b'"' => {
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' && bytes[at] != b'\n' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                if bytes.get(at) == Some(&b'\n') {
                    line += 1;
                }
            }
            b'{' | b'[' => open.push(line),
            b'}' | b']' => {
                if let Some(first) = open.pop().filter(|first| *first < line) {
                    // The outer one of two that start on the same line.
                    folds.insert(first, line);
                }
            }
            _ => {}
        }
        at += 1;
    }
    debug_assert!(folds.values().all(|last| *last < lines.len()));
    folds
}

/// Gives JSON one line for each value. Numbers and names stay exactly as they are. Nothing if it is no JSON.
pub fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<IgnoredAny>(text).ok()?;
    let mut out = String::with_capacity(text.len() * 2);
    let bytes = text.as_bytes();
    let (mut at, mut depth) = (0, 0usize);
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    while at < bytes.len() {
        let start = at;
        at += 1;
        match bytes[start] {
            c if c.is_ascii_whitespace() => {}
            b'"' => {
                while bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at += 1;
                out.push_str(&text[start..at]);
            }
            c @ (b'{' | b'[') => {
                out.push(c as char);
                let next = at + bytes[at..].iter().position(|c| !c.is_ascii_whitespace())?;
                if matches!(bytes[next], b'}' | b']') {
                    out.push(bytes[next] as char);
                    at = next + 1;
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            c @ (b'}' | b']') => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c as char);
            }
            b',' => {
                out.push(',');
                line(&mut out, depth);
            }
            b':' => out.push_str(": "),
            _ => {
                while at < bytes.len()
                    && !matches!(bytes[at], b',' | b'}' | b']' | b':')
                    && !bytes[at].is_ascii_whitespace()
                {
                    at += 1;
                }
                out.push_str(&text[start..at]);
            }
        }
    }
    Some(out)
}

/// Elements of HTML that never have an end.
const EMPTY_ELEMENTS: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// Puts elements on lines of their own. An element that only holds a short text stays on one line.
pub fn pretty_markup(text: &str, is_html: bool) -> String {
    let mut out = String::with_capacity(text.len() * 5 / 4);
    let (mut depth, mut rest) = (0usize, text);
    // Whether something can still follow on the line of the last start tag.
    let mut is_fresh = false;
    let line = |out: &mut String, depth: usize| {
        if !out.is_empty() {
            out.push('\n');
        }
        out.extend(std::iter::repeat_n("  ", depth));
    };
    while !rest.is_empty() {
        if !rest.starts_with('<') {
            let (words, more) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
            rest = more;
            let words = words.trim();
            if !words.is_empty() {
                is_fresh &= !words.contains('\n') && more.starts_with("</");
                if !is_fresh {
                    line(&mut out, depth);
                }
                out.push_str(words);
            }
            continue;
        }
        let end = |mark: &str| rest.find(mark).map(|at| at + mark.len());
        let is_data = rest.starts_with("<![CDATA[");
        let end = match rest {
            _ if rest.starts_with("<!--") => end("-->"),
            _ if is_data => end("]]>"),
            _ => end_of_tag(rest),
        };
        let (tag, more) = rest.split_at(end.unwrap_or(rest.len()));
        rest = more;
        if is_data {
            is_fresh &= !tag.contains('\n') && more.starts_with("</");
        }
        if tag.starts_with("</") {
            depth = depth.saturating_sub(1);
        }
        if !(is_fresh && (is_data || tag.starts_with("</"))) {
            line(&mut out, depth);
        }
        out.push_str(tag);
        if is_data {
            continue;
        }
        let name = tag[1..].split(|c: char| c.is_whitespace() || matches!(c, '>' | '/')).next();
        let name = name.unwrap_or_default().to_ascii_lowercase();
        is_fresh = !["</", "<!", "<?"].iter().any(|start| tag.starts_with(start))
            && !tag.ends_with("/>")
            && !(is_html && EMPTY_ELEMENTS.contains(&name.as_str()));
        if !is_fresh {
            continue;
        }
        depth += 1;
        if is_html && matches!(name.as_str(), "script" | "style" | "pre" | "textarea") {
            // Every space counts in these.
            let close = rest.to_ascii_lowercase().find(&format!("</{name}")).unwrap_or(rest.len());
            let (inside, more) = rest.split_at(close);
            out.push_str(inside);
            rest = more;
        }
    }
    out
}

fn end_of_tag(text: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in text.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(at + 1),
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), c) if open == c => quote = None,
            _ => {}
        }
    }
    None
}

/// Sixteen bytes on a line, with their places and what they are as letters.
fn hex(body: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(body.len() * 5);
    for (number, line) in body.chunks(16).enumerate() {
        if number > 0 {
            out.push('\n');
        }
        let _ = write!(out, "{:08x}  ", number * 16);
        for at in 0..16 {
            let _ = match line.get(at) {
                Some(byte) => write!(out, "{byte:02x} "),
                None => write!(out, "   "),
            };
            if at == 7 {
                out.push(' ');
            }
        }
        out.push(' ');
        out.extend(line.iter().map(|c| if (32..127).contains(c) { *c as char } else { '.' }));
    }
    out
}

/// How a size in bytes is written.
pub fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..0x10_0000 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// How a time in milliseconds is written.
pub fn duration(millis: u64) -> String {
    match millis {
        0..1000 => format!("{millis} ms"),
        1000..60_000 => format!("{:.2} s", millis as f64 / 1000.0),
        _ => format!("{} min {} s", millis / 60_000, millis / 1000 % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_gets_lines() {
        let text = r#"{"a":1.0,"b":[1e5,{"c":"x,\"{y"},[ ],{}],"d":123456789012345678901,"a":null}"#;
        let wanted = r#"{
  "a": 1.0,
  "b": [
    1e5,
    {
      "c": "x,\"{y"
    },
    [],
    {}
  ],
  "d": 123456789012345678901,
  "a": null
}"#;
        assert_eq!(pretty_json(text).unwrap(), wanted);
        assert_eq!(pretty_json(wanted).unwrap(), wanted);
        assert_eq!(pretty_json(" 5 ").unwrap(), "5");
        for bad in ["", "{", "{a: 1}", "1 2"] {
            assert_eq!(pretty_json(bad), None, "{bad}");
        }
    }

    #[test]
    fn markup_gets_lines() {
        let text = "<?xml version=\"1.0\"?><!-- c --><a x='>'><b>text</b><b/><c><![CDATA[<raw>]]></c>loose <d></d></a>";
        let wanted = "<?xml version=\"1.0\"?>\n<!-- c -->\n<a x='>'>\n  <b>text</b>\n  <b/>\n  <c><![CDATA[<raw>]]></c>\n  loose\n  <d></d>\n</a>";
        assert_eq!(pretty_markup(text, false), wanted);
        assert_eq!(pretty_markup(wanted, false), wanted);
        let page = "<!DOCTYPE html><p>a<br>b</p><pre>\n  x </pre><script>if (a < b) {}</script>";
        let wanted = "<!DOCTYPE html>\n<p>\n  a\n  <br>\n  b\n</p>\n<pre>\n  x </pre>\n<script>if (a < b) {}</script>";
        assert_eq!(pretty_markup(page, true), wanted);
        for broken in ["<", "<a", "</a></b>", "<!--", "<a b='", "a < b"] {
            pretty_markup(broken, true);
        }
    }

    #[test]
    fn documents_know_their_lines() {
        let document = Document::new("{\r\n  \"a\": [\n    1\n  ], \"b\": {}\n}".into(), Language::Json);
        assert_eq!(document.lines.len(), 5);
        assert_eq!(&document.text[document.line(0)], "{");
        assert_eq!(&document.text[document.line(2)], "    1");
        assert_eq!(&document.text[document.line(4)], "}");
        assert_eq!((document.line_of(0), document.line_of(3), document.line_of(1000)), (0, 1, 4));
        assert_eq!(document.folds, HashMap::from([(0, 4), (1, 3)]));
        assert_eq!(Document::new(String::new(), Language::Text).lines, [0]);
    }

    #[test]
    fn bodies_find_their_form() {
        for (kind, body, wanted) in [
            ("application/problem+json; charset=utf-8", "{", Form::Json),
            ("text/html", "", Form::Html),
            ("image/svg+xml", "", Form::Xml),
            ("text/javascript", "", Form::JavaScript),
            ("text/plain", "{\"a\": 1}", Form::Json),
            ("text/plain", "{a", Form::Text),
            ("", "<a/>", Form::Xml),
            ("application/octet-stream", "\0\u{1}\u{2}", Form::Hex),
            ("", "", Form::Text),
        ] {
            assert_eq!(Form::of(kind, body.as_bytes()), wanted, "{kind} {body}");
        }
    }

    #[test]
    fn bytes_can_be_read() {
        let document = Document::of_body(b"0123456789abcdef\n\xff", "", Form::Hex, true, "");
        assert_eq!(
            document.text,
            "00000000  30 31 32 33 34 35 36 37  38 39 61 62 63 64 65 66  0123456789abcdef\n\
             00000010  0a ff                                             .."
        );
        assert_eq!(Document::of_body(b"hi", "", Form::Base64, true, "").text, "aGk=");
    }

    #[test]
    fn a_filter_shows_a_part() {
        let of = |filter: &str| Document::of_body(br#"{"a": [1, 2]}"#, "", Form::Json, true, filter);
        assert_eq!(of("$.a[1]").text, "2");
        assert_eq!(of("$.b").trouble.as_deref(), Some("Nothing is there"));
    }

    #[test]
    fn sizes_and_times_are_short() {
        assert_eq!((size(900), size(1536), size(5 << 20)), ("900 B".into(), "1.5 KB".into(), "5.0 MB".into()));
        assert_eq!(
            (duration(18), duration(2350), duration(125_000)),
            ("18 ms".into(), "2.35 s".into(), "2 min 5 s".into())
        );
    }
}
