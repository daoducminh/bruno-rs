//! `JSON.parse`, with the messages V8 gives for broken text.

use serde_json::{Map, Value};

use crate::js::{num, order_keys};

/// Deeper documents would exhaust the stack.
const MAX_DEPTH: usize = 1000;

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

/// `JSON.parse(text)`; the error is the message of the `SyntaxError`.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser { text, at: 0 };
    let value = p.value(0)?;
    match p.token() {
        None => Ok(value),
        Some(_) => Err(p.located("Unexpected non-whitespace character after JSON")),
    }
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    /// The next byte that is not white space.
    fn token(&mut self) -> Option<u8> {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
        self.peek()
    }

    fn eat(&mut self, byte: u8) -> bool {
        let found = self.token() == Some(byte);
        self.at += usize::from(found);
        found
    }

    fn located(&self, message: &str) -> String {
        let before = &self.text[..self.at];
        let lines = before.replace("\r\n", "\n").replace('\r', "\n");
        let column = lines.rsplit('\n').next().unwrap_or_default().encode_utf16().count() + 1;
        let line = lines.matches('\n').count() + 1;
        format!("{message} at position {} (line {line} column {column})", before.encode_utf16().count())
    }

    fn unexpected(&self) -> String {
        match self.peek() {
            None => return "Unexpected end of JSON input".into(),
            Some(b'"') => return self.located("Unexpected string in JSON"),
            Some(b'-' | b'0'..=b'9') => return self.located("Unexpected number in JSON"),
            _ => {}
        }
        if ["[object Object]", "NaN", "Infinity", "undefined"].contains(&self.text) {
            return format!("\"{}\" is not valid JSON", self.text);
        }
        let units: Vec<u16> = self.text.encode_utf16().collect();
        let at = self.text[..self.at].encode_utf16().count();
        let part = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
        let (context, near_start, near_end) = match units.len() {
            0..=20 => (part(0, units.len()), true, true),
            _ if at < 10 => (part(0, at + 10), true, false),
            len if at < len - 10 => (part(at - 10, at + 10), false, false),
            len => (part(at - 10, len), false, true),
        };
        let dots = |hidden: bool| if hidden { "" } else { "..." };
        format!(
            "Unexpected token '{}', {}\"{context}\"{} is not valid JSON",
            part(at, at + 1),
            dots(near_start),
            dots(near_end)
        )
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("Maximum call stack size exceeded".into());
        }
        match self.token() {
            Some(b'"') => self.string().map(Value::String),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b't') => self.literal("true", true.into()),
            Some(b'f') => self.literal("false", false.into()),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            _ => Err(self.unexpected()),
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value, String> {
        for byte in word.bytes() {
            if self.peek() != Some(byte) {
                return Err(self.unexpected());
            }
            self.at += 1;
        }
        Ok(value)
    }

    fn array(&mut self, depth: usize) -> Result<Value, String> {
        self.at += 1;
        let mut items = Vec::new();
        if self.eat(b']') {
            return Ok(items.into());
        }
        loop {
            items.push(self.value(depth + 1)?);
            if self.eat(b']') {
                return Ok(items.into());
            }
            if !self.eat(b',') {
                return Err(self.located("Expected ',' or ']' after array element in JSON"));
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, String> {
        self.at += 1;
        let mut fields = Map::new();
        if self.eat(b'}') {
            return Ok(fields.into());
        }
        let mut problem = "Expected property name or '}' in JSON";
        loop {
            if self.token() != Some(b'"') {
                return Err(self.located(problem));
            }
            let name = self.string()?;
            if !self.eat(b':') {
                return Err(self.located("Expected ':' after property name in JSON"));
            }
            let value = self.value(depth + 1)?;
            fields.insert(name, value);
            if self.eat(b'}') {
                return Ok(order_keys(fields).into());
            }
            if !self.eat(b',') {
                return Err(self.located("Expected ',' or '}' after property value in JSON"));
            }
            problem = "Expected double-quoted property name in JSON";
        }
    }

    fn digits(&mut self) -> bool {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at > start
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        if self.peek() == Some(b'0') {
            self.at += 1;
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.unexpected());
            }
        } else if !self.digits() {
            return Err(self.located("No number after minus sign in JSON"));
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !self.digits() {
                return Err(self.located("Unterminated fractional number in JSON"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'-' | b'+')) {
                self.at += 1;
            }
            if !self.digits() {
                return Err(self.located("Exponent part is missing a number in JSON"));
            }
        }
        Ok(num(self.text[start..self.at].parse().unwrap_or(f64::NAN)))
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let plain = rest.bytes().position(|b| b < 0x20 || matches!(b, b'"' | b'\\')).unwrap_or(rest.len());
            out.push_str(&rest[..plain]);
            self.at += plain;
            match self.peek() {
                None => return Err(self.located("Unterminated string in JSON")),
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => self.escape(&mut out)?,
                Some(_) => return Err(self.located("Bad control character in string literal in JSON")),
            }
        }
    }

    fn escape(&mut self, out: &mut String) -> Result<(), String> {
        self.at += 1;
        let c = match self.peek() {
            Some(b'u') => return self.unicode(out),
            Some(b'n') => '\n',
            Some(b't') => '\t',
            Some(b'r') => '\r',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(c @ (b'"' | b'\\' | b'/')) => c.into(),
            // V8 only looks for escapes among the first 256 characters.
            _ if self.text[self.at..].chars().next().is_none_or(|c| c > 'ÿ') => return Err(self.unexpected()),
            _ => return Err(self.located("Bad escaped character in JSON")),
        };
        out.push(c);
        self.at += 1;
        Ok(())
    }

    /// Reads escapes like `\u00e9`, joining surrogate pairs. Half a pair becomes U+FFFD.
    fn unicode(&mut self, out: &mut String) -> Result<(), String> {
        let mut units = Vec::new();
        loop {
            self.at += 1;
            let mut unit = 0;
            for _ in 0..4 {
                let Some(digit) = self.peek().and_then(|b| char::from(b).to_digit(16)) else {
                    return Err(self.located("Bad Unicode escape in JSON"));
                };
                unit = unit << 4 | digit as u16;
                self.at += 1;
            }
            units.push(unit);
            if !(0xd800..0xdc00).contains(&unit) || !self.text[self.at..].starts_with("\\u") {
                break;
            }
            self.at += 1;
        }
        out.push_str(&String::from_utf16_lossy(&units));
        Ok(())
    }
}
