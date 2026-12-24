//! Removes `//` and `/* */` comments from JSON bodies.

pub fn decomment(code: &str) -> String {
    // Markup is left for the server to read; only its own comments go.
    if code.trim_start().starts_with('<') {
        return strip_markup(code);
    }
    let eol = if code.contains("\r\n") { "\r\n" } else { "\n" };
    let bytes = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut indent = String::new();
    let mut empty_line = true;
    let mut i = 0;
    while i < bytes.len() {
        let rest = &code[i..];
        let escaped = i > 0 && bytes[i - 1] == b'\\';
        if !escaped && rest.starts_with("//") {
            let Some(end) = rest.find(eol) else { return out };
            i += end;
            if empty_line {
                indent.clear();
                i += eol.len();
            }
            continue;
        }
        if !escaped && rest.starts_with("/*") {
            let Some(end) = rest[2..].find("*/") else { return out };
            i += end + 4;
            if empty_line {
                indent.clear();
                // A line that held only the comment disappears with it.
                if let Some(gap) = code[i..].find(eol) {
                    if gap > 0 && code[i..i + gap].bytes().all(|b| b == b' ' || b == b'\t') || gap == 0 {
                        i += gap + eol.len();
                    }
                }
            }
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        i += c.len_utf8();
        match c {
            '\r' | '\n' => {
                if rest.starts_with(eol) {
                    empty_line = true;
                }
                out.push(c);
            }
            ' ' | '\t' if empty_line => indent.push(c),
            _ => {
                empty_line &= c == ' ' || c == '\t';
                if !empty_line {
                    out += &indent;
                    indent.clear();
                }
                out.push(c);
            }
        }
        if matches!(c, '"' | '\'' | '`') && !escaped {
            let mut end = i;
            loop {
                let Some(at) = code[end..].find(c) else { return out };
                end += at;
                let slashes = code[..end].bytes().rev().take_while(|b| *b == b'\\').count();
                end += 1;
                if slashes % 2 == 0 {
                    break;
                }
            }
            out += &code[i..end];
            i = end;
        }
    }
    out
}

fn strip_markup(code: &str) -> String {
    let mut out = String::new();
    let mut rest = code;
    while let Some(start) = rest.find("<!--") {
        out += &rest[..start];
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => return out,
        }
    }
    out + rest
}
