//! Prints values the way `console.log` does in Node.js.

use std::borrow::Cow;
use std::fmt::{self, Display};

use bruno_lang::js;
use icu_normalizer::ComposingNormalizerBorrowed;
use icu_properties::props::{EastAsianWidth, EmojiModifier, EmojiPresentation, GeneralCategory};
use icu_properties::{CodePointMapData, CodePointSetData};
use serde_json::{Map, Value};

use crate::query::parse_int;
use crate::regex;

/// Lines are broken beyond this many characters.
const BREAK: usize = 80;
const MAX_ITEMS: usize = 100;
const MAX_STRING: usize = 10_000;
/// Why `%j` cannot show a big integer.
pub const NO_BIG_INTEGERS: &str = "Do not know how to serialize a BigInt";
/// Why `%d` cannot count a list with a symbol.
pub const NO_SYMBOLS: &str = "Cannot convert a Symbol value to a string";

/// How values are printed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// In the colours of Node.js.
    pub colors: bool,
    /// Text behind a NUL is the name of a value that JSON has no form for, such as `undefined`, `10n` or
    /// `Symbol(a)`. Two NULs stand for one.
    pub raw: bool,
}

/// The numbers that turn a style on and off.
type Style = [u8; 2];
const BOLD: Style = [1, 22];
const GREEN: Style = [32, 39];
const YELLOW: Style = [33, 39];
const CYAN: Style = [36, 39];
const GREY: Style = [90, 39];

/// A text, or else the name of a value that JSON has no form for.
fn read(text: &str, look: Look) -> Result<&str, &str> {
    match text.strip_prefix('\0').filter(|_| look.raw) {
        Some(name) if !name.starts_with('\0') => Err(name),
        rest => Ok(rest.unwrap_or(text)),
    }
}

/// A text without the codes for colours. Those of the value itself are escaped at this point.
fn bare(text: &str) -> Cow<'_, str> {
    regex!("\x1b\\[[0-9]+m").replace_all(text, "")
}

/// How many columns of a terminal a text takes.
fn width(text: &str) -> usize {
    let columns = |c: char| {
        const NONE: [GeneralCategory; 4] = [
            GeneralCategory::Control,
            GeneralCategory::Format,
            GeneralCategory::EnclosingMark,
            GeneralCategory::NonspacingMark,
        ];
        let is_picture = || CodePointSetData::new::<EmojiPresentation>().contains(c);
        let has_no_width = || {
            CodePointSetData::new::<EmojiModifier>().contains(c)
                || NONE.contains(&CodePointMapData::<GeneralCategory>::new().get(c))
        };
        match CodePointMapData::<EastAsianWidth>::new().get(c) {
            EastAsianWidth::Fullwidth | EastAsianWidth::Wide => 2,
            EastAsianWidth::Ambiguous | EastAsianWidth::Neutral if is_picture() => 2,
            // A soft hyphen is the exception.
            _ if c != '\u{ad}' && has_no_width() => 0,
            _ => 1,
        }
    };
    let text = bare(text);
    let (simple, rest) = text.split_at(text.find(|c| c >= '\x7f').unwrap_or(text.len()));
    let rest = ComposingNormalizerBorrowed::new_nfc().normalize(rest);
    simple.bytes().filter(|b| *b >= b' ').count() + rest.chars().map(columns).sum::<usize>()
}

/// A text in quotes.
pub fn quoted(s: &str) -> String {
    let quote = if !s.contains('\'') {
        '\''
    } else if !s.contains('"') {
        '"'
    } else if !s.contains('`') && !s.contains("${") {
        '`'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            '\r' => out += "\\r",
            '\u{8}' => out += "\\b",
            '\u{c}' => out += "\\f",
            '\\' => out += "\\\\",
            '\'' if quote == '\'' => out += "\\'",
            c if (c as u32) < 32 || (127..160).contains(&(c as u32)) => out += &format!("\\x{:02X}", c as u32),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

pub fn length(s: &str) -> usize {
    s.encode_utf16().count()
}

/// How to look into a value, and how far.
struct View {
    look: Look,
    limit: usize,
    /// `%o` also shows the length of lists.
    hidden: bool,
    /// The level of the list or object that was shown last.
    current: usize,
}

impl View {
    fn new(look: Look) -> View {
        View { look, limit: 2, hidden: false, current: 0 }
    }

    fn paint(&self, [on, off]: Style, text: impl Display) -> String {
        if self.look.colors {
            format!("\x1b[{on}m{text}\x1b[{off}m")
        } else {
            text.to_string()
        }
    }

    fn show(&mut self, v: &Value, level: usize, indent: usize) -> String {
        let (open, close, mut parts, list) = match v {
            Value::Null => return self.paint(BOLD, "null"),
            Value::Bool(_) | Value::Number(_) => return self.paint(YELLOW, js::to_string(v)),
            Value::String(s) => match read(s, self.look) {
                Ok(text) => return self.text(text, indent),
                Err("undefined") => return self.paint(GREY, "undefined"),
                Err(symbol) if symbol.starts_with('S') => return self.paint(GREEN, symbol),
                Err(number) => return self.paint(YELLOW, number),
            },
            Value::Array(a) if a.is_empty() && !self.hidden => return "[]".into(),
            Value::Object(o) if o.is_empty() => return "{}".into(),
            Value::Array(_) if level > self.limit => return self.paint(CYAN, "[Array]"),
            Value::Object(_) if level > self.limit => return self.paint(CYAN, "[Object]"),
            Value::Array(a) => {
                self.current = level + 1;
                let mut parts: Vec<String> =
                    a.iter().take(MAX_ITEMS).map(|v| self.show(v, level + 1, indent + 2)).collect();
                if let Some(more) = a.len().checked_sub(MAX_ITEMS).filter(|n| *n > 0) {
                    parts.push(format!("... {more} more item{}", if more > 1 { "s" } else { "" }));
                }
                if self.hidden {
                    parts.push(format!("[length]: {}", self.paint(YELLOW, a.len())));
                }
                ('[', ']', parts, Some(a))
            }
            Value::Object(o) => {
                self.current = level + 1;
                let fields = o.iter().map(|(k, v)| format!("{}: {}", self.key(k), self.show(v, level + 1, indent + 2)));
                ('{', '}', fields.collect(), None)
            }
        };
        let count = parts.len();
        if let Some(a) = list.filter(|_| count > 6) {
            parts = group(parts, indent, a);
        }
        // At most three levels are put on one line, and only if they are short.
        if self.current - (level + 1) < 3 && parts.len() == count {
            let total = 2 * count + indent + 11 + parts.iter().map(|p| length(&bare(p))).sum::<usize>();
            if total <= BREAK && !parts.iter().any(|p| p.contains('\n')) {
                return format!("{open} {} {close}", parts.join(", "));
            }
        }
        let pad = " ".repeat(indent);
        format!("{open}\n{pad}  {}\n{pad}{close}", parts.join(&format!(",\n{pad}  ")))
    }

    fn key(&self, k: &str) -> String {
        match k {
            "__proto__" => "['__proto__']".into(),
            _ if regex!("^[a-zA-Z_][a-zA-Z_0-9]*$").is_match(k) => k.into(),
            _ => self.paint(GREEN, quoted(k)),
        }
    }

    fn text(&self, s: &str, indent: usize) -> String {
        let units = length(s);
        let mut shown = Cow::Borrowed(s);
        let mut more = String::new();
        if let Some(left) = units.checked_sub(MAX_STRING).filter(|n| *n > 0) {
            shown = String::from_utf16_lossy(&s.encode_utf16().take(MAX_STRING).collect::<Vec<_>>()).into();
            more = format!("... {left} more character{}", if left > 1 { "s" } else { "" });
        }
        let units = units.min(MAX_STRING);
        if units > 16 && units + indent + 4 > BREAK {
            let lines = shown.split_inclusive('\n').map(|line| self.paint(GREEN, quoted(line)));
            return lines.collect::<Vec<_>>().join(&format!(" +\n{}", " ".repeat(indent + 2))) + &more;
        }
        self.paint(GREEN, quoted(&shown)) + &more
    }
}

/// Lines up long lists of short values in columns.
fn group(parts: Vec<String>, indent: usize, values: &[Value]) -> Vec<String> {
    let count = parts.len() - usize::from(parts.len() > MAX_ITEMS);
    let sizes: Vec<usize> = parts[..count].iter().map(|p| width(p) + 2).collect();
    let (total, widest) = (sizes.iter().sum::<usize>() as f64, sizes.iter().copied().max().unwrap_or(2));
    if widest * 3 + indent >= BREAK || (total / widest as f64 <= 5.0 && widest > 8) {
        return parts;
    }
    let bias = (widest as f64 - total / parts.len() as f64).sqrt();
    let biased = (widest as f64 - 3.0 - bias).max(1.0);
    let square = ((2.5 * biased * count as f64).sqrt() / biased).round() as usize;
    let columns = square.min((BREAK - indent) / widest).min(12);
    if columns <= 1 {
        return parts;
    }
    let widths: Vec<usize> =
        (0..columns).map(|c| sizes.iter().skip(c).step_by(columns).copied().max().unwrap_or(0)).collect();
    let numeric = (0..parts.len()).all(|i| values.get(i).is_some_and(Value::is_number));
    let mut out: Vec<String> = Vec::new();
    for (row, sizes) in parts[..count].chunks(columns).zip(sizes.chunks(columns)) {
        let mut line = String::new();
        for (i, cell) in row.iter().enumerate() {
            let last = i + 1 == row.len();
            let pad = " ".repeat(widths[i] - sizes[i]);
            line += &match (numeric, last) {
                (true, true) => format!("{pad}{cell}"),
                (true, false) => format!("{pad}{cell}, "),
                (false, true) => cell.clone(),
                (false, false) => format!("{cell}, {pad}"),
            };
        }
        out.push(line);
    }
    out.extend(parts.into_iter().skip(count));
    out
}

pub fn inspect(v: &Value, look: Look) -> String {
    View::new(look).show(v, 0, 0)
}

/// An error that Node.js throws.
#[derive(Clone, Debug)]
pub struct Thrown {
    /// The name, and the code behind it if there is one: `TypeError [ERR_INVALID_ARG_TYPE]`.
    pub name: String,
    pub message: String,
    pub fields: Vec<(&'static str, Value)>,
}

impl Thrown {
    pub fn new(message: impl Into<String>) -> Thrown {
        Thrown { name: "Error".into(), message: message.into(), fields: Vec::new() }
    }

    pub fn of_type(code: &str, message: impl Into<String>) -> Thrown {
        let fields = vec![("code", code.into())];
        Thrown { name: format!("TypeError [{code}]"), message: message.into(), fields }
    }

    /// What `console.error` prints for it, without the calls that led to it.
    pub fn show(&self, look: Look) -> String {
        let mut view = View::new(look);
        let fields: Vec<_> = self.fields.iter().map(|(k, v)| format!("\n  {k}: {}", view.show(v, 1, 2))).collect();
        let fields = if fields.is_empty() { String::new() } else { format!(" {{{}\n}}", fields.join(",")) };
        format!("{}: {}{fields}", self.name, self.message)
    }
}

impl fmt::Display for Thrown {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// What `JSON.stringify` makes of a value. There is nothing for `undefined` and symbols.
fn plain(v: &Value, look: Look) -> Result<Option<Value>, &'static str> {
    Ok(Some(match v {
        Value::String(s) => match read(s, look) {
            Ok(text) => text.into(),
            Err("NaN" | "Infinity" | "-Infinity") => Value::Null,
            Err("-0") => 0.into(),
            Err(number) if number.ends_with('n') => return Err(NO_BIG_INTEGERS),
            Err(_) => return Ok(None),
        },
        Value::Array(items) => {
            let mut out = Vec::new();
            for v in items {
                out.push(plain(v, look)?.unwrap_or_default());
            }
            out.into()
        }
        Value::Object(fields) => {
            let mut out = Map::new();
            for (k, v) in fields {
                out.extend(plain(v, look)?.map(|v| (k.clone(), v)));
            }
            out.into()
        }
        v => v.clone(),
    }))
}

fn word(v: &Value, look: Look) -> Option<Result<&str, &str>> {
    v.as_str().map(|s| read(s, look))
}

/// `String(value)`.
fn text(v: &Value, look: Look) -> Result<String, &'static str> {
    Ok(match v {
        Value::String(s) => match read(s, look) {
            Ok(text) => text.into(),
            Err("-0") => "0".into(),
            Err(symbol) if symbol.starts_with('S') => return Err(NO_SYMBOLS),
            Err(name) => name.trim_end_matches('n').into(),
        },
        Value::Array(items) if look.raw => {
            let nothing = |v: &Value| v.is_null() || v.as_str() == Some("\0undefined");
            let items = items.iter().map(|v| if nothing(v) { Ok(String::new()) } else { text(v, look) });
            items.collect::<Result<Vec<_>, _>>()?.join(",")
        }
        v => js::to_string(v),
    })
}

/// A number in the words of Node.js, which show a negative zero.
fn numeral(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".into()
    } else {
        js::number_to_string(n)
    }
}

/// Joins console arguments, filling in `%s`-style placeholders of the first.
pub fn format(args: &[Value], look: Look) -> Result<String, &'static str> {
    let shown = |v: &Value| match word(v, look) {
        Some(Ok(text)) => text.into(),
        _ => inspect(v, look),
    };
    let Some(Ok(first)) = args.first().filter(|_| args.len() > 1).and_then(|v| word(v, look)) else {
        return Ok(args.iter().map(shown).collect::<Vec<_>>().join(" "));
    };
    let mut rest = &args[1..];
    let mut out = String::new();
    let mut chars = first.chars().peekable();
    while let Some(c) = chars.next() {
        let kind = if c == '%' { chars.peek().copied() } else { None };
        let (value, others) = match (kind, rest.split_first()) {
            (Some('%'), _) => {
                chars.next();
                out.push('%');
                continue;
            }
            (Some('s' | 'd' | 'i' | 'f' | 'j' | 'o' | 'O' | 'c'), Some(found)) => found,
            _ => {
                out.push(c);
                continue;
            }
        };
        rest = others;
        chars.next();
        out += &match (kind, word(value, look)) {
            (Some('s'), Some(Ok(text) | Err(text))) => text.into(),
            (Some('d' | 'i'), Some(Err(number))) if number.ends_with('n') => number.into(),
            (Some('d'), Some(Err("-0"))) => "-0".into(),
            (Some('d' | 'i' | 'f'), Some(Err(symbol))) if symbol.starts_with('S') => "NaN".into(),
            (Some('s'), _) if value.is_object() || value.is_array() => {
                View { limit: 0, ..View::new(Look { colors: false, ..look }) }.show(value, 0, 0)
            }
            (Some('s'), _) => js::to_string(value),
            (Some('d'), _) => numeral(number(value, look)?),
            (Some('i'), _) => numeral(parse_int(&text(value, look)?).unwrap_or(f64::NAN)),
            (Some('f'), _) => numeral(js::parse_float(&text(value, look)?)),
            (Some('j'), _) => plain(value, look)?.map_or("undefined".into(), |v| js::json_stringify(&v, 0)),
            (Some('o'), _) => View { limit: 4, hidden: true, ..View::new(look) }.show(value, 0, 0),
            (Some('O'), _) => inspect(value, look),
            _ => String::new(),
        };
    }
    Ok(std::iter::once(out).chain(rest.iter().map(shown)).collect::<Vec<_>>().join(" "))
}

/// `Number(value)`.
fn number(v: &Value, look: Look) -> Result<f64, &'static str> {
    Ok(match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(*b),
        _ => js::to_number(&text(v, look)?),
    })
}
