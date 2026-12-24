//! Prints values the way `console.log` does in Node.js.

use bruno_lang::js;
use serde_json::Value;

/// Lines are broken beyond this many characters.
const BREAK: usize = 80;
const MAX_ITEMS: usize = 100;
const MAX_STRING: usize = 10_000;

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

fn key(k: &str) -> String {
    let mut c = k.chars();
    let plain = c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && c.all(|c| c.is_ascii_alphanumeric() || c == '_');
    match k {
        "__proto__" => "['__proto__']".into(),
        _ if plain => k.into(),
        _ => quoted(k),
    }
}

pub fn length(s: &str) -> usize {
    s.encode_utf16().count()
}

/// How far to look into a value.
struct Depth {
    limit: usize,
    /// `%o` also shows the length of lists.
    hidden: bool,
    /// The level of the list or object that was shown last.
    current: usize,
}

impl Depth {
    fn show(&mut self, v: &Value, level: usize, indent: usize) -> String {
        let (open, close, mut parts, list) = match v {
            Value::String(s) => return text(s, indent),
            Value::Array(a) if a.is_empty() && !self.hidden => return "[]".into(),
            Value::Object(o) if o.is_empty() => return "{}".into(),
            Value::Array(_) if level > self.limit => return "[Array]".into(),
            Value::Object(_) if level > self.limit => return "[Object]".into(),
            Value::Array(a) => {
                self.current = level + 1;
                let mut parts: Vec<String> =
                    a.iter().take(MAX_ITEMS).map(|v| self.show(v, level + 1, indent + 2)).collect();
                if let Some(more) = a.len().checked_sub(MAX_ITEMS).filter(|n| *n > 0) {
                    parts.push(format!("... {more} more item{}", if more > 1 { "s" } else { "" }));
                }
                if self.hidden {
                    parts.push(format!("[length]: {}", a.len()));
                }
                ('[', ']', parts, Some(a))
            }
            Value::Object(o) => {
                self.current = level + 1;
                (
                    '{',
                    '}',
                    o.iter().map(|(k, v)| format!("{}: {}", key(k), self.show(v, level + 1, indent + 2))).collect(),
                    None,
                )
            }
            v => return js::to_string(v),
        };
        let count = parts.len();
        if let Some(a) = list.filter(|_| count > 6) {
            parts = group(parts, indent, a);
        }
        // At most three levels are put on one line, and only if they are short.
        if self.current - (level + 1) < 3 && parts.len() == count {
            let total = 2 * count + indent + 11 + parts.iter().map(|p| length(p)).sum::<usize>();
            if total <= BREAK && !parts.iter().any(|p| p.contains('\n')) {
                return format!("{open} {} {close}", parts.join(", "));
            }
        }
        let pad = " ".repeat(indent);
        format!("{open}\n{pad}  {}\n{pad}{close}", parts.join(&format!(",\n{pad}  ")))
    }
}

fn text(s: &str, indent: usize) -> String {
    let units = length(s);
    let mut shown = s.to_string();
    let mut more = String::new();
    if let Some(left) = units.checked_sub(MAX_STRING).filter(|n| *n > 0) {
        shown = String::from_utf16_lossy(&s.encode_utf16().take(MAX_STRING).collect::<Vec<_>>());
        more = format!("... {left} more character{}", if left > 1 { "s" } else { "" });
    }
    let units = units.min(MAX_STRING);
    if units > 16 && units + indent + 4 > BREAK {
        let lines: Vec<String> = shown.split_inclusive('\n').map(quoted).collect();
        return lines.join(&format!(" +\n{}", " ".repeat(indent + 2))) + &more;
    }
    quoted(&shown) + &more
}

/// Lines up long lists of short values in columns.
fn group(parts: Vec<String>, indent: usize, values: &[Value]) -> Vec<String> {
    let count = parts.len() - usize::from(parts.len() > MAX_ITEMS);
    let sizes: Vec<usize> = parts[..count].iter().map(|p| length(p) + 2).collect();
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
    for row in parts[..count].chunks(columns) {
        let mut line = String::new();
        for (i, cell) in row.iter().enumerate() {
            let last = i + 1 == row.len();
            let pad = " ".repeat((widths[i] - 2).saturating_sub(length(cell)));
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

pub fn inspect(v: &Value) -> String {
    Depth { limit: 2, hidden: false, current: 0 }.show(v, 0, 0)
}

/// Joins console arguments, filling in `%s`-style placeholders of the first.
pub fn format(args: &[Value]) -> String {
    let plain = |v: &Value| v.as_str().map_or_else(|| inspect(v), str::to_string);
    let Some((Value::String(first), mut rest)) = args.split_first().filter(|(_, rest)| !rest.is_empty()) else {
        return args.iter().map(plain).collect::<Vec<_>>().join(" ");
    };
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
        out += &match kind {
            Some('s') if value.is_object() || value.is_array() => {
                Depth { limit: 0, hidden: false, current: 0 }.show(value, 0, 0)
            }
            Some('s') => js::to_string(value),
            Some('d') => js::number_to_string(number(value)),
            Some('i') => js::number_to_string(js::parse_int(&js::to_string(value)).unwrap_or(f64::NAN)),
            Some('f') => js::number_to_string(js::parse_float(&js::to_string(value))),
            Some('j') => js::json_stringify(value, 0),
            Some('o') => Depth { limit: 4, hidden: true, current: 0 }.show(value, 0, 0),
            Some('O') => inspect(value),
            _ => String::new(),
        };
    }
    std::iter::once(out).chain(rest.iter().map(plain)).collect::<Vec<_>>().join(" ")
}

/// `Number(value)`.
fn number(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(*b),
        v => js::to_number(&js::to_string(v)),
    }
}
