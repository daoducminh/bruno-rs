//! Prints values the way `console.log` does in Node.js.

use bruno_lang::js;
use serde_json::Value;

const WIDTH: usize = 72;

fn quoted(s: &str) -> String {
    let quote = if !s.contains('\'') { '\'' } else if !s.contains('"') { '"' } else if !s.contains('`') && !s.contains("${") { '`' } else { '\'' };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\n' => out += "\\n",
            '\t' => out += "\\t",
            '\r' => out += "\\r",
            '\u{8}' => out += "\\b",
            '\u{c}' => out += "\\f",
            '\u{b}' => out += "\\v",
            '\\' => out += "\\\\",
            c if c == quote => out.extend(['\\', c]),
            c if (c as u32) < 32 || (127..160).contains(&(c as u32)) => out += &format!("\\x{:02X}", c as u32),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn key(k: &str) -> String {
    let mut c = k.chars();
    let plain = c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain { k.into() } else { quoted(k) }
}

fn length(s: &str) -> usize {
    s.chars().count()
}

/// Lines up long lists of short values in columns.
fn group(parts: Vec<String>, extra: bool, numeric: bool) -> Vec<String> {
    let count = parts.len() - usize::from(extra);
    let sizes: Vec<usize> = parts[..count].iter().map(|p| length(p) + 2).collect();
    let (total, widest) = (sizes.iter().sum::<usize>(), sizes.iter().copied().max().unwrap_or(0));
    if widest * 3 + 0 >= 80 || !(total as f64 / widest as f64 > 5.0 || widest <= 8) {
        return parts;
    }
    let bias = (widest as f64 - total as f64 / parts.len() as f64).sqrt();
    let biased = (widest as f64 - 3.0 - bias + 1.0).max(1.0);
    let columns = ((2.5 * biased * count as f64).sqrt() / biased).round().min(((80.0) / widest as f64).floor()).min(12.0).min(15.0) as usize;
    if columns <= 1 {
        return parts;
    }
    let widths: Vec<usize> = (0..columns).map(|c| sizes.iter().skip(c).step_by(columns).copied().max().unwrap_or(0)).collect();
    let mut out: Vec<String> = Vec::new();
    for row in (0..count).step_by(columns) {
        let end = (row + columns).min(count);
        let mut line = String::new();
        for i in row..end {
            let last = i + 1 == end;
            let cell = if last && !numeric { parts[i].clone() } else if last { parts[i].clone() } else { format!("{}, ", parts[i]) };
            let width = if last { widths[i - row] - 2 } else { widths[i - row] };
            let pad = " ".repeat(width.saturating_sub(length(&cell)));
            if numeric {
                line += &format!("{pad}{cell}");
            } else if last {
                line += &cell;
            } else {
                line += &format!("{cell}{pad}");
            }
        }
        out.push(line);
    }
    if extra {
        out.extend(parts.last().cloned());
    }
    out
}

fn show(v: &Value, depth: usize, indent: usize) -> (String, usize) {
    let (open, close, mut parts, list) = match v {
        Value::String(s) => return (quoted(s), 0),
        Value::Array(a) if a.is_empty() => return ("[]".into(), 0),
        Value::Object(o) if o.is_empty() => return ("{}".into(), 0),
        Value::Array(_) if depth > 2 => return ("[Array]".into(), 0),
        Value::Object(_) if depth > 2 => return ("[Object]".into(), 0),
        Value::Array(a) => {
            let parts = a.iter().take(100).map(|v| show(v, depth + 1, indent + 2)).collect::<Vec<_>>();
            ('[', ']', parts, Some(a))
        }
        Value::Object(o) => {
            let parts = o.iter().map(|(k, v)| {
                let (text, nesting) = show(v, depth + 1, indent + 2);
                // Long strings do not move to their own line.
                (format!("{}: {text}", key(k)), nesting)
            });
            ('{', '}', parts.collect(), None)
        }
        v => return (js::to_string(v), 0),
    };
    let nesting = parts.iter().map(|p| p.1).max().unwrap_or(0) + 1;
    let hidden = list.map_or(0, |a| a.len().saturating_sub(100));
    if hidden > 0 {
        parts.push((format!("... {hidden} more item{}", if hidden > 1 { "s" } else { "" }), 0));
    }
    let count = parts.len();
    let mut lines: Vec<String> = parts.into_iter().map(|p| p.0).collect();
    if let Some(a) = list.filter(|_| count > 6) {
        lines = group(lines, hidden > 0, a.iter().all(Value::is_number));
    }
    // At most three levels are put on one line, and only if they are short.
    if nesting <= 3 && lines.len() == count {
        let start = lines.len() + indent + 1 + 10;
        let total = lines.iter().map(|l| length(l)).sum::<usize>() + lines.len() + start;
        if total <= WIDTH + 8 && !lines.iter().any(|l| l.contains('\n')) {
            return (format!("{open} {} {close}", lines.join(", ")), nesting);
        }
    }
    let pad = " ".repeat(indent);
    (format!("{open}\n{pad}  {}\n{pad}{close}", lines.join(&format!(",\n{pad}  "))), nesting)
}

pub fn inspect(v: &Value) -> String {
    show(v, 0, 0).0
}

/// Joins console arguments, filling in `%s`-style placeholders of the first.
pub fn format(args: &[Value]) -> String {
    let plain = |v: &Value| v.as_str().map_or_else(|| inspect(v), str::to_string);
    let mut rest = args.iter();
    let mut out = String::new();
    if let (Some(Value::String(f)), true) = (args.first(), args.len() > 1) {
        rest.next();
        let mut chars = f.chars().peekable();
        while let Some(c) = chars.next() {
            let kind = if c == '%' { chars.peek().copied() } else { None };
            match kind {
                Some('%') => {
                    chars.next();
                    out.push('%');
                }
                Some(k @ ('s' | 'd' | 'i' | 'f' | 'j' | 'o' | 'O' | 'c')) if rest.len() > 0 => {
                    chars.next();
                    let v = rest.next().unwrap_or(&Value::Null);
                    let number = js::to_number(&js::to_string(v));
                    out += &match k {
                        's' => plain(v),
                        'd' | 'f' if !v.is_object() => js::number_to_string(number),
                        'i' if !v.is_object() => js::number_to_string(number.trunc()),
                        'd' | 'f' | 'i' => "NaN".into(),
                        'j' => js::json_stringify(v, 0),
                        'c' => String::new(),
                        _ => inspect(v),
                    };
                }
                _ => out.push(c),
            }
        }
        if rest.len() > 0 {
            out.push(' ');
        }
    }
    out + &rest.map(plain).collect::<Vec<_>>().join(" ")
}
