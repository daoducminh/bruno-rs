//! Reads JavaScript like the tokenizer of esprima, as far as it takes to tell whether that works
//! and where the regular expressions are.

use crate::regex;
use std::ops::Range;

/// The text of a keyword or sign, nothing for another token, and `""` where there is none.
type Token = Option<&'static str>;

const KEYWORDS: &str = "if in do var for new try let this else case void with enum while break catch throw const \
                        yield class super return typeof delete switch export import default finally extends \
                        function continue debugger instanceof";
/// Longer ones first.
const SIGNS: &str = ">>>= === !== >>> <<= >>= **= ... && || == != += -= *= /= ++ -- << >> &= |= ^= %= <= >= => ** \
                     ( { . } ) ; , [ ] : ? ~ < > = ! + - * % & | ^ /";
/// What comes before a function that is a value.
const BEFORE_VALUE: &str = "( { [ in typeof instanceof new return case delete throw void = += -= *= **= /= %= <<= >>= \
                            >>>= &= |= ^= , + - * ** / % ++ -- << >> >>> & | ^ ! ~ && || ? : === == >= <= < > != !==";

const ILLEGAL: &str = "Unexpected token ILLEGAL";
const OPEN_REGEX: &str = "Invalid regular expression: missing /";
/// What JavaScript says when the text ends after a `\`.
const CUT_OFF: &str = "Cannot read properties of undefined (reading 'charCodeAt')";

/// The insides of the regular expressions in the code, the closing `/` and the flags included.
/// Whether they are valid is not checked.
pub fn regexes(code: &str) -> Result<Vec<Range<usize>>, String> {
    let mut reader = Reader { code, at: 0, line: 1, braces: Vec::new() };
    let mut history = History { last: [Some(""); 5], before_brace: [Some(""); 5], before_paren: Some("") };
    let mut found = Vec::new();
    loop {
        reader.skip_comments()?;
        let start = reader.at;
        if start == code.len() {
            return Ok(found);
        }
        let token = if reader.byte(0) == b'/' && history.is_regex_next() {
            reader.regex()?;
            found.push(start + 1..reader.at);
            None
        } else {
            reader.token()?
        };
        history.push(token);
    }
}

/// The tokens before the current one, as far as they decide what a `/` means.
struct History {
    last: [Token; 5],
    before_brace: [Token; 5],
    before_paren: Token,
}

impl History {
    fn push(&mut self, token: Token) {
        match token {
            Some("{") => self.before_brace = self.last,
            Some("(") => self.before_paren = self.last[4],
            _ => {}
        }
        self.last.rotate_left(1);
        self.last[4] = token;
    }

    fn is_regex_next(&self) -> bool {
        // Whether a function that this comes before is a statement, after which a division makes no sense.
        let is_statement = |before: &'static str| !BEFORE_VALUE.split(' ').any(|value| value == before);
        match self.last[4] {
            None | Some("this" | "]") => false,
            Some(")") => matches!(self.before_paren, Some("if" | "while" | "for" | "with")),
            Some("}") => match self.before_brace {
                [_, before, Some("function"), ..] => before.is_some_and(|b| !b.is_empty() && is_statement(b)),
                [before, Some("function"), ..] => before.is_none_or(|b| b.is_empty() || is_statement(b)),
                _ => false,
            },
            Some(_) => true,
        }
    }
}

struct Reader<'a> {
    code: &'a str,
    at: usize,
    line: usize,
    /// The open braces: whether they are in a template.
    braces: Vec<bool>,
}

fn is_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\x0b' | '\x0c' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}

fn ends_line(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The letters of Unicode 8. Those with `U+DFFF` as their second half cannot come first, by mistake.
fn starts_name(c: char) -> bool {
    let is_letter = |c: char| {
        regex!(r"[\p{ID_Start}&&\p{Age=8.0}--\x{1cf2}\x{1cf3}]").is_match(c.encode_utf8(&mut [0; 4]))
            && (is_narrow(&c) || c as u32 & 0x3ff != 0x3ff)
    };
    matches!(c, '$' | '_' | '\\') || c.is_ascii_alphabetic() || !c.is_ascii() && is_letter(c)
}

fn is_in_name(c: char) -> bool {
    let is_part = |c: char| {
        regex!(r"[\p{ID_Continue}\x{200c}\x{200d}&&\p{Age=8.0}--\x{30fb}\x{ff65}\x{111c9}]")
            .is_match(c.encode_utf8(&mut [0; 4]))
    };
    starts_name(c) || c.is_ascii_digit() || !c.is_ascii() && is_part(c)
}

/// Whether esprima sees the whole character where it looks at 16 bits only.
fn is_narrow(c: &char) -> bool {
    *c <= '\u{ffff}'
}

impl Reader<'_> {
    fn rest(&self) -> &str {
        &self.code[self.at..]
    }

    fn byte(&self, ahead: usize) -> u8 {
        self.code.as_bytes().get(self.at + ahead).copied().unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    /// Goes past the bytes of one kind and tells how many there were.
    fn skip(&mut self, is_kind: impl Fn(&u8) -> bool) -> usize {
        let count = self.rest().bytes().take_while(|b| is_kind(b)).count();
        self.at += count;
        count
    }

    fn error<T>(&self, why: &str) -> Result<T, String> {
        Err(format!("Line {}: {why}", self.line))
    }

    /// After a sign that ends a line.
    fn new_line(&mut self, sign: char) {
        if sign == '\r' && self.byte(0) == b'\n' {
            self.at += 1;
        }
        self.line += 1;
    }

    fn skip_comments(&mut self) -> Result<(), String> {
        let mut is_line_start = self.at == 0;
        while let Some(c) = self.peek() {
            if is_space(c) {
                self.next();
            } else if ends_line(c) {
                self.next();
                self.new_line(c);
                is_line_start = true;
            } else if self.rest().starts_with("//") {
                self.skip_line();
                is_line_start = true;
            } else if self.rest().starts_with("/*") {
                self.at += 2;
                self.skip_block()?;
            } else if self.rest().starts_with("<!--") || is_line_start && self.rest().starts_with("-->") {
                self.skip_line();
            } else {
                break;
            }
        }
        Ok(())
    }

    fn skip_line(&mut self) {
        while let Some(c) = self.next() {
            if ends_line(c) {
                return self.new_line(c);
            }
        }
    }

    fn skip_block(&mut self) -> Result<(), String> {
        while !self.rest().starts_with("*/") {
            match self.next() {
                Some(c) if ends_line(c) => self.new_line(c),
                Some(_) => {}
                None => return self.error(ILLEGAL),
            }
        }
        self.at += 2;
        Ok(())
    }

    fn token(&mut self) -> Result<Token, String> {
        let first = self.peek().unwrap_or_default();
        match first {
            '"' | '\'' => self.string().map(|()| None),
            '`' => self.template().map(|()| None),
            '}' if self.braces.last() == Some(&true) => self.template().map(|()| None),
            '0'..='9' => self.number().map(|()| None),
            '.' if self.byte(1).is_ascii_digit() => self.number().map(|()| None),
            _ if starts_name(first) => self.name(),
            _ => self.sign().map(Some),
        }
    }

    fn sign(&mut self) -> Result<&'static str, String> {
        let Some(sign) = SIGNS.split(' ').find(|sign| self.rest().starts_with(sign)) else {
            return self.error(ILLEGAL);
        };
        match sign {
            "{" => self.braces.push(false),
            "}" => drop(self.braces.pop()),
            _ => {}
        }
        self.at += sign.len();
        Ok(sign)
    }

    fn name(&mut self) -> Result<Token, String> {
        let start = self.at;
        let mut name = String::new();
        while let Some(c) = self.peek().filter(|c| is_in_name(*c)) {
            self.next();
            if c != '\\' {
                name.push(c);
                continue;
            }
            if self.next() != Some('u') {
                return self.error(ILLEGAL);
            }
            if self.byte(0) == b'{' {
                name.push(self.code_point()?);
                continue;
            }
            let fits = if name.is_empty() { starts_name } else { is_in_name };
            match self.hex(4).and_then(char::from_u32).filter(|c| *c != '\\' && fits(*c)) {
                Some(c) => name.push(c),
                None => return self.error(ILLEGAL),
            }
        }
        let keyword = KEYWORDS.split(' ').find(|word| *word == name);
        if (keyword.is_some() || matches!(name.as_str(), "null" | "true" | "false")) && self.at - start != name.len() {
            return self.error("Keyword must not contain escaped characters");
        }
        Ok(keyword)
    }

    /// So many hexadecimal digits.
    fn hex(&mut self, count: usize) -> Option<u32> {
        let digits = self.rest().get(..count).filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let value = u32::from_str_radix(digits, 16).ok();
        self.at += count;
        value
    }

    /// `{1F600}`, after a `\u`.
    fn code_point(&mut self) -> Result<char, String> {
        self.at += 1;
        let start = self.at;
        let count = self.skip(u8::is_ascii_hexdigit);
        let digits = self.code[start..start + count].trim_start_matches('0');
        let value = if digits.is_empty() { Some(0) } else { u32::from_str_radix(digits, 16).ok() };
        match value.filter(|value| count > 0 && *value <= 0x10_ffff && self.byte(0) == b'}') {
            Some(value) => {
                self.at += 1;
                Ok(char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER))
            }
            None => self.error(ILLEGAL),
        }
    }

    fn number(&mut self) -> Result<(), String> {
        let is_octal = |b: &u8| matches!(b, b'0'..=b'7');
        let radix = if self.byte(0) == b'0' { self.byte(1).to_ascii_lowercase() } else { 0 };
        // Without another sign than these after them, digits after a zero are octal.
        let is_old_octal = || !self.rest()[1..].trim_start_matches(|c| matches!(c, '0'..='7')).starts_with(['8', '9']);
        let is_whole = match radix {
            b'x' | b'b' | b'o' => {
                self.at += 2;
                let count = match radix {
                    b'x' => self.skip(u8::is_ascii_hexdigit),
                    b'b' => self.skip(|b| matches!(b, b'0' | b'1')),
                    _ => self.skip(is_octal),
                };
                count > 0 && !self.byte(0).is_ascii_digit()
            }
            b'0'..=b'7' if is_old_octal() => {
                self.skip(is_octal);
                true
            }
            _ => {
                self.skip(u8::is_ascii_digit);
                if self.byte(0) == b'.' {
                    self.at += 1;
                    self.skip(u8::is_ascii_digit);
                }
                if matches!(self.byte(0), b'e' | b'E') {
                    self.at += if matches!(self.byte(1), b'+' | b'-') { 2 } else { 1 };
                    self.skip(u8::is_ascii_digit) > 0
                } else {
                    true
                }
            }
        };
        if !is_whole || self.peek().filter(is_narrow).is_some_and(starts_name) {
            return self.error(ILLEGAL);
        }
        Ok(())
    }

    fn string(&mut self) -> Result<(), String> {
        let quote = self.next();
        loop {
            match self.next() {
                Some('\\') => match self.next() {
                    Some('u') if self.byte(0) == b'{' => drop(self.code_point()?),
                    Some('u') if self.hex(4).is_none() => return self.error(ILLEGAL),
                    Some('x') if self.hex(2).is_none() => return self.error("Invalid hexadecimal escape sequence"),
                    Some('8' | '9') => return self.error(ILLEGAL),
                    Some(c) if ends_line(c) => self.new_line(c),
                    _ => {}
                },
                c if c == quote => return Ok(()),
                Some(c) if !ends_line(c) => {}
                _ => return self.error(ILLEGAL),
            }
        }
    }

    /// A template, or the part of one after a `}`, up to its end or the next `${`.
    fn template(&mut self) -> Result<(), String> {
        const OCTAL: &str = "Octal literals are not allowed in template strings.";
        let is_first = self.next() == Some('`');
        loop {
            match self.next() {
                Some('`') => break,
                Some('$') if self.byte(0) == b'{' => {
                    self.at += 1;
                    self.braces.push(true);
                    break;
                }
                Some('\\') => match self.next() {
                    Some('u') if self.byte(0) == b'{' => drop(self.code_point()?),
                    Some('x') if self.hex(2).is_none() => return self.error("Invalid hexadecimal escape sequence"),
                    Some('0') if self.byte(0).is_ascii_digit() => return self.error(OCTAL),
                    Some('1'..='7') => return self.error(OCTAL),
                    Some(c) if ends_line(c) => self.new_line(c),
                    Some(_) => {}
                    None => return Err(CUT_OFF.into()),
                },
                Some(c) if ends_line(c) => self.new_line(c),
                Some(_) => {}
                None => return self.error(ILLEGAL),
            }
        }
        if !is_first {
            self.braces.pop();
        }
        Ok(())
    }

    fn regex(&mut self) -> Result<(), String> {
        self.next();
        let mut is_in_class = false;
        loop {
            let mut c = self.next();
            if c == Some('\\') {
                c = self.next();
                if c.is_none() {
                    return Err(CUT_OFF.into());
                }
            } else if c == Some(']') {
                is_in_class = false;
            } else if c == Some('[') {
                is_in_class = true;
            } else if c == Some('/') && !is_in_class {
                break;
            }
            if c.is_none_or(ends_line) {
                return self.error(OPEN_REGEX);
            }
        }
        while let Some(c) = self.peek().filter(is_narrow).filter(|c| is_in_name(*c)) {
            self.next();
            if c == '\\' && self.at < self.code.len() {
                return self.error(ILLEGAL);
            }
        }
        Ok(())
    }
}
