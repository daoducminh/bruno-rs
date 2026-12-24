//! Splits YAML into lexemes. Follows `parse/lexer.js` of the `yaml` package; positions count UTF-16
//! units, as there.

/// Starts a document.
pub const DOCUMENT: &[u16] = &[0x02];
/// Ends a flow collection whose next line is not indented enough.
pub const FLOW_END: &[u16] = &[0x18];
/// The next lexeme is a scalar.
pub const SCALAR: &[u16] = &[0x1f];
pub const BOM: char = '\u{feff}';

enum Next {
    Stream,
    BlockStart,
    Document,
    Flow,
}

struct Lexer<'a> {
    text: &'a [u16],
    pos: usize,
    out: Vec<&'a [u16]>,
    /// The end of the current line, once it is known.
    line_end: Option<usize>,
    /// From the header of a block scalar, such as `|2+`.
    block_indent: Option<usize>,
    block_keep: bool,
    /// Whether a `:` may follow at once.
    flow_key: bool,
    flow_level: usize,
    /// How far the next lines of a scalar must be indented.
    indent_next: usize,
    indent_value: usize,
}

pub fn lex(text: &[u16]) -> Vec<&[u16]> {
    let mut lexer = Lexer {
        text,
        pos: 0,
        out: Vec::new(),
        line_end: None,
        block_indent: None,
        block_keep: false,
        flow_key: false,
        flow_level: 0,
        indent_next: 0,
        indent_value: 0,
    };
    let mut next = Next::Stream;
    while lexer.pos < text.len() {
        next = match next {
            Next::Stream => lexer.stream(),
            Next::BlockStart => lexer.block_start(),
            Next::Document => lexer.document(),
            Next::Flow => lexer.flow_collection(),
        };
    }
    lexer.out
}

/// The character at a place, or `None` after the end.
pub fn at(text: &[u16], i: usize) -> Option<char> {
    text.get(i).map(|unit| char::from_u32((*unit).into()).unwrap_or(char::REPLACEMENT_CHARACTER))
}

fn is_empty(c: Option<char>) -> bool {
    matches!(c, None | Some(' ' | '\n' | '\r' | '\t'))
}

fn is_flow(c: Option<char>) -> bool {
    matches!(c, Some(',' | '[' | ']' | '{' | '}'))
}

fn ends_anchor(c: Option<char>) -> bool {
    is_empty(c) || is_flow(c)
}

fn is_marker(text: &[u16]) -> bool {
    b"-.".iter().any(|c| text.len() >= 3 && text[..3].iter().all(|unit| *unit == u16::from(*c)))
        && is_empty(at(text, 3))
}

impl<'a> Lexer<'a> {
    /// The character so many places after the current one.
    fn ahead(&self, n: usize) -> Option<char> {
        at(self.text, self.pos + n)
    }

    fn find(&self, c: char, from: usize) -> Option<usize> {
        let rest = self.text.get(from..)?;
        rest.iter().position(|unit| u32::from(*unit) == u32::from(c)).map(|i| from + i)
    }

    fn at_line_end(&self) -> bool {
        let spaces = self.text[self.pos..].iter().take_while(|unit| matches!(**unit, 0x20 | 0x09)).count();
        match self.ahead(spaces) {
            None | Some('#' | '\n') => true,
            Some('\r') => self.ahead(spaces + 1) == Some('\n'),
            _ => false,
        }
    }

    /// Where a scalar goes on in the line that starts at `offset`, if it does.
    fn continues(&self, offset: usize) -> Option<usize> {
        if self.indent_next > 0 {
            let indent =
                self.text.get(offset..).map_or(0, |line| line.iter().take_while(|unit| **unit == 0x20).count());
            let c = at(self.text, offset + indent);
            if c == Some('\r') && at(self.text, offset + indent + 1) == Some('\n') {
                return Some(offset + indent + 1);
            }
            return (c == Some('\n') || indent >= self.indent_next).then_some(offset + indent);
        }
        let marker = self.text.get(offset..).is_some_and(is_marker);
        (!marker).then_some(offset)
    }

    /// The rest of the line.
    fn line(&mut self) -> &'a [u16] {
        let end = match self.line_end {
            Some(end) if end >= self.pos => end,
            _ => self.find('\n', self.pos).unwrap_or(usize::MAX),
        };
        self.line_end = Some(end);
        if end == usize::MAX {
            return &self.text[self.pos..];
        }
        let end = if end > 0 && at(self.text, end - 1) == Some('\r') { end - 1 } else { end };
        &self.text[end.min(self.pos)..end.max(self.pos)]
    }

    fn stream(&mut self) -> Next {
        let mut line = self.line();
        if at(line, 0) == Some(BOM) {
            self.push(1);
            line = &line[1..];
        }
        let is_space = |i: usize| matches!(at(line, i), Some(' ' | '\t'));
        if at(line, 0) == Some('%') {
            let comment = (1..line.len()).find(|i| at(line, *i) == Some('#') && is_space(i - 1));
            let mut end = comment.map_or(line.len(), |i| i - 1);
            while is_space(end - 1) {
                end -= 1;
            }
            let n = self.push(end) + self.push_spaces(true);
            self.push(line.len() - n);
            return Next::Stream;
        }
        if self.at_line_end() {
            let n = self.push_spaces(true);
            self.push(line.len().saturating_sub(n));
            self.push_newline();
            return Next::Stream;
        }
        self.out.push(DOCUMENT);
        self.line_start()
    }

    fn line_start(&mut self) -> Next {
        if is_marker(&self.text[self.pos..]) {
            let starts = self.ahead(0) == Some('-');
            self.push(3);
            self.indent_value = 0;
            self.indent_next = 0;
            return if starts { Next::Document } else { Next::Stream };
        }
        self.indent_value = self.push_spaces(false);
        if self.indent_next > self.indent_value && !is_empty(self.ahead(1)) {
            self.indent_next = self.indent_value;
        }
        self.block_start()
    }

    fn block_start(&mut self) -> Next {
        if matches!(self.ahead(0), Some('-' | '?' | ':')) && is_empty(self.ahead(1)) {
            let n = self.push(1) + self.push_spaces(true);
            self.indent_next = self.indent_value + 1;
            self.indent_value += n;
            return Next::BlockStart;
        }
        Next::Document
    }

    fn document(&mut self) -> Next {
        self.push_spaces(true);
        let line = self.line();
        let mut n = self.push_indicators();
        match at(line, n) {
            c @ (Some('#') | None) => {
                if c.is_some() {
                    self.push(line.len() - n);
                }
                self.push_newline();
                self.line_start()
            }
            Some('{' | '[') => {
                self.push(1);
                self.flow_key = false;
                self.flow_level = 1;
                Next::Flow
            }
            Some('}' | ']') => {
                self.push(1);
                Next::Document
            }
            Some('*') => {
                self.push_until(ends_anchor);
                Next::Document
            }
            Some('"' | '\'') => self.quoted_scalar(),
            Some('|' | '>') => {
                n += self.block_scalar_header();
                n += self.push_spaces(true);
                self.push(line.len().saturating_sub(n));
                self.push_newline();
                self.block_scalar()
            }
            _ => self.plain_scalar(),
        }
    }

    fn flow_collection(&mut self) -> Next {
        let mut indent = None;
        loop {
            let newline = self.push_newline();
            let mut spaces = 0;
            if newline > 0 {
                spaces = self.push_spaces(false);
                self.indent_value = spaces;
                indent = Some(spaces);
            }
            spaces += self.push_spaces(true);
            if newline + spaces == 0 {
                break;
            }
        }
        let line = self.line();
        let first = at(line, 0);
        let unindented = indent.is_some_and(|indent| indent < self.indent_next) && first != Some('#');
        if unindented || (indent == Some(0) && is_marker(line)) {
            // The last bracket may be as far left as the line of the first.
            let ends = indent.is_some_and(|indent| indent + 1 == self.indent_next)
                && self.flow_level == 1
                && matches!(first, Some(']' | '}'));
            if !ends {
                self.flow_level = 0;
                self.out.push(FLOW_END);
                return self.line_start();
            }
        }
        let mut n = 0;
        while at(line, n) == Some(',') {
            n += self.push(1);
            n += self.push_spaces(true);
            self.flow_key = false;
        }
        n += self.push_indicators();
        match at(line, n) {
            None => Next::Flow,
            Some('#') => {
                self.push(line.len() - n);
                Next::Flow
            }
            Some('{' | '[') => {
                self.push(1);
                self.flow_key = false;
                self.flow_level += 1;
                Next::Flow
            }
            Some('}' | ']') => {
                self.push(1);
                self.flow_key = true;
                self.flow_level -= 1;
                self.after_scalar()
            }
            Some('*') => {
                self.push_until(ends_anchor);
                Next::Flow
            }
            Some('"' | '\'') => {
                self.flow_key = true;
                self.quoted_scalar()
            }
            Some(':') if self.flow_key || is_empty(self.ahead(1)) || self.ahead(1) == Some(',') => {
                self.flow_key = false;
                self.push(1);
                self.push_spaces(true);
                Next::Flow
            }
            _ => {
                self.flow_key = false;
                self.plain_scalar()
            }
        }
    }

    fn after_scalar(&self) -> Next {
        if self.flow_level > 0 {
            Next::Flow
        } else {
            Next::Document
        }
    }

    fn quoted_scalar(&mut self) -> Next {
        let quote = self.ahead(0).unwrap_or('"');
        let mut end = self.find(quote, self.pos + 1);
        while let Some(i) = end {
            if quote == '\'' {
                if at(self.text, i + 1) != Some('\'') {
                    break;
                }
                end = self.find(quote, i + 2);
            } else {
                let slashes = self.text[..i].iter().rev().take_while(|unit| **unit == u16::from(b'\\')).count();
                if slashes % 2 == 0 {
                    break;
                }
                end = self.find(quote, i + 1);
            }
        }
        if let Some(last) = end {
            let mut newline = self.find('\n', self.pos).filter(|i| *i < last);
            while let Some(i) = newline {
                match self.continues(i + 1) {
                    Some(from) => newline = self.find('\n', from).filter(|i| *i < last),
                    None => {
                        // The next line is not indented enough: an error.
                        end = Some(i - if at(self.text, i - 1) == Some('\r') { 2 } else { 1 });
                        break;
                    }
                }
            }
        }
        self.push_to(end.map_or(self.text.len(), |end| end + 1), false);
        self.after_scalar()
    }

    fn block_scalar_header(&mut self) -> usize {
        self.block_indent = None;
        self.block_keep = false;
        for i in 1.. {
            match self.ahead(i) {
                Some('+') => self.block_keep = true,
                Some(c @ '1'..='9') => self.block_indent = Some(c as usize - '1' as usize),
                Some('-') => {}
                _ => break,
            }
        }
        self.push_until(|c| is_empty(c) || c == Some('#'))
    }

    fn block_scalar(&mut self) -> Next {
        // Where the line after the last known one starts.
        let mut next = self.pos;
        let mut indent = 0;
        for i in self.pos.. {
            match at(self.text, i) {
                Some(' ') => indent += 1,
                Some('\n') => {
                    next = i + 1;
                    indent = 0;
                }
                Some('\r') if at(self.text, i + 1) == Some('\n') => {}
                _ => break,
            }
        }
        if indent >= self.indent_next {
            self.indent_next = match self.block_indent {
                None => indent,
                Some(own) => own + self.indent_next.max(1),
            };
            while let Some(from) = self.continues(next) {
                match self.find('\n', from) {
                    Some(newline) => next = newline + 1,
                    None => {
                        next = self.text.len() + 1;
                        break;
                    }
                }
            }
        }
        let mut i = next;
        while at(self.text, i) == Some(' ') {
            i += 1;
        }
        if at(self.text, i) == Some('\t') {
            // Tabs that are not indented enough are invalid, which is found out later.
            while matches!(at(self.text, i), Some('\t' | ' ' | '\r' | '\n')) {
                i += 1;
            }
            next = i;
        } else if !self.block_keep {
            while let Some(newline) = self.empty_line_before(next, indent) {
                next = newline + 1;
            }
        }
        self.out.push(SCALAR);
        self.push_to(next, true);
        self.line_start()
    }

    /// The line break before the line that ends before `next`, if there is nothing more in this line.
    fn empty_line_before(&self, next: usize, indent: usize) -> Option<usize> {
        let mut i = next.checked_sub(2)?;
        if at(self.text, i) == Some('\r') {
            i = i.checked_sub(1)?;
        }
        let last = i;
        while at(self.text, i) == Some(' ') {
            i = i.checked_sub(1)?;
        }
        (at(self.text, i) == Some('\n') && i >= self.pos && i + 1 + indent > last).then_some(i)
    }

    fn plain_scalar(&mut self) -> Next {
        let in_flow = self.flow_level > 0;
        let mut end = self.pos;
        let mut i = self.pos;
        while let Some(mut c) = at(self.text, i) {
            let mut next = at(self.text, i + 1);
            if c == ':' {
                if is_empty(next) || (in_flow && is_flow(next)) {
                    break;
                }
                end = i + 1;
            } else if is_empty(Some(c)) {
                if c == '\r' {
                    if next == Some('\n') {
                        i += 1;
                        c = '\n';
                        next = at(self.text, i + 1);
                    } else {
                        end = i + 1;
                    }
                }
                if next == Some('#') || (in_flow && is_flow(next)) {
                    break;
                }
                if c == '\n' {
                    let Some(from) = self.continues(i + 1) else { break };
                    // Goes on, but still sees ` #`.
                    i = i.max(from.saturating_sub(2));
                }
            } else {
                if in_flow && is_flow(Some(c)) {
                    break;
                }
                end = i + 1;
            }
            i += 1;
        }
        self.out.push(SCALAR);
        self.push_to(end, true);
        self.after_scalar()
    }

    fn push(&mut self, n: usize) -> usize {
        self.push_to(self.pos + n, false)
    }

    fn push_to(&mut self, end: usize, even_empty: bool) -> usize {
        let end = end.min(self.text.len()).max(self.pos);
        let lexeme = &self.text[self.pos..end];
        if even_empty || !lexeme.is_empty() {
            self.out.push(lexeme);
        }
        self.pos = end;
        lexeme.len()
    }

    fn push_until(&mut self, ends: impl Fn(Option<char>) -> bool) -> usize {
        let n = (0..).find(|n| ends(self.ahead(*n))).unwrap_or(0);
        self.push(n)
    }

    fn push_indicators(&mut self) -> usize {
        let mut n = 0;
        loop {
            match self.ahead(0) {
                Some('!') => n += self.push_tag(),
                Some('&') => n += self.push_until(ends_anchor),
                Some('-' | '?' | ':') => {
                    let in_flow = self.flow_level > 0;
                    let next = self.ahead(1);
                    if !is_empty(next) && !(in_flow && is_flow(next)) {
                        return n;
                    }
                    if in_flow {
                        self.flow_key = false;
                    } else {
                        self.indent_next = self.indent_value + 1;
                    }
                    n += self.push(1);
                }
                _ => return n,
            }
            n += self.push_spaces(true);
        }
    }

    fn push_tag(&mut self) -> usize {
        if self.ahead(1) == Some('<') {
            let n = (2..).find(|n| is_empty(self.ahead(*n)) || self.ahead(*n) == Some('>')).unwrap_or(2);
            return self.push(if self.ahead(n) == Some('>') { n + 1 } else { n });
        }
        let mut n = 1;
        let is_hex = |n: usize| self.ahead(n).is_some_and(|c| c.is_ascii_hexdigit());
        while let Some(c) = self.ahead(n) {
            if c.is_ascii_alphanumeric() || "-#;/?:@&=+$_.!~*'()".contains(c) {
                n += 1;
            } else if c == '%' && is_hex(n + 1) && is_hex(n + 2) {
                n += 3;
            } else {
                break;
            }
        }
        self.push(n)
    }

    fn push_newline(&mut self) -> usize {
        match (self.ahead(0), self.ahead(1)) {
            (Some('\n'), _) => self.push(1),
            (Some('\r'), Some('\n')) => self.push(2),
            _ => 0,
        }
    }

    fn push_spaces(&mut self, tabs: bool) -> usize {
        self.push_until(|c| !(c == Some(' ') || (tabs && c == Some('\t'))))
    }
}
