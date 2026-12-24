//! Builds the tree of tokens from lexemes. Follows `parse/parser.js` of the `yaml` package.

use super::lexer::{self, lex};

/// Deeper documents are refused instead of exhausting the stack.
const MAX_DEPTH: usize = 1000;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    ByteOrderMark,
    DocMode,
    FlowErrorEnd,
    Scalar,
    DocStart,
    DocEnd,
    Newline,
    SeqItem,
    ExplicitKey,
    MapValue,
    FlowMapStart,
    FlowMapEnd,
    FlowSeqStart,
    FlowSeqEnd,
    Comma,
    Space,
    Comment,
    Directive,
    Alias,
    Anchor,
    Tag,
    SingleQuoted,
    DoubleQuoted,
    BlockScalarHeader,
}

impl Kind {
    fn of(source: &[u16]) -> Option<Kind> {
        let text = |i| lexer::at(source, i);
        Some(match source {
            lexer::DOCUMENT => Kind::DocMode,
            lexer::FLOW_END => Kind::FlowErrorEnd,
            lexer::SCALAR => Kind::Scalar,
            [] => Kind::Newline,
            _ => match (text(0)?, source.len()) {
                (lexer::BOM, 1) => Kind::ByteOrderMark,
                ('-', 3) if text(1) == Some('-') && text(2) == Some('-') => Kind::DocStart,
                ('.', 3) if text(1) == Some('.') && text(2) == Some('.') => Kind::DocEnd,
                ('\n', 1) => Kind::Newline,
                ('\r', 2) if text(1) == Some('\n') => Kind::Newline,
                ('-', 1) => Kind::SeqItem,
                ('?', 1) => Kind::ExplicitKey,
                (':', 1) => Kind::MapValue,
                ('{', 1) => Kind::FlowMapStart,
                ('}', 1) => Kind::FlowMapEnd,
                ('[', 1) => Kind::FlowSeqStart,
                (']', 1) => Kind::FlowSeqEnd,
                (',', 1) => Kind::Comma,
                (' ' | '\t', _) => Kind::Space,
                ('#', _) => Kind::Comment,
                ('%', _) => Kind::Directive,
                ('*', _) => Kind::Alias,
                ('&', _) => Kind::Anchor,
                ('!', _) => Kind::Tag,
                ('\'', _) => Kind::SingleQuoted,
                ('"', _) => Kind::DoubleQuoted,
                ('|' | '>', _) => Kind::BlockScalarHeader,
                _ => return None,
            },
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::ByteOrderMark => "byte-order-mark",
            Kind::DocMode => "doc-mode",
            Kind::FlowErrorEnd => "flow-error-end",
            Kind::Scalar => "scalar",
            Kind::DocStart => "doc-start",
            Kind::DocEnd => "doc-end",
            Kind::Newline => "newline",
            Kind::SeqItem => "seq-item-ind",
            Kind::ExplicitKey => "explicit-key-ind",
            Kind::MapValue => "map-value-ind",
            Kind::FlowMapStart => "flow-map-start",
            Kind::FlowMapEnd => "flow-map-end",
            Kind::FlowSeqStart => "flow-seq-start",
            Kind::FlowSeqEnd => "flow-seq-end",
            Kind::Comma => "comma",
            Kind::Space => "space",
            Kind::Comment => "comment",
            Kind::Directive => "directive-line",
            Kind::Alias => "alias",
            Kind::Anchor => "anchor",
            Kind::Tag => "tag",
            Kind::SingleQuoted => "single-quoted-scalar",
            Kind::DoubleQuoted => "double-quoted-scalar",
            Kind::BlockScalarHeader => "block-scalar-header",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Token<'a> {
    pub kind: Kind,
    pub offset: usize,
    pub indent: usize,
    pub source: &'a [u16],
}

type Tokens<'a> = Vec<Token<'a>>;

/// A part of a map or list: what comes before it, and as far as there are such parts a key, what
/// comes between key and value, and a value.
#[derive(Default)]
pub struct Item<'a> {
    pub start: Tokens<'a>,
    explicit: bool,
    pub key: Option<Node<'a>>,
    pub sep: Option<Tokens<'a>>,
    pub value: Option<Node<'a>>,
}

impl<'a> Item<'a> {
    fn start(start: Tokens<'a>) -> Self {
        Item { start, ..Item::default() }
    }

    fn pair(start: Tokens<'a>, key: Option<Node<'a>>, sep: Tokens<'a>) -> Self {
        Item { start, key, sep: Some(sep), ..Item::default() }
    }
}

pub struct Node<'a> {
    pub offset: usize,
    pub indent: usize,
    pub shape: Shape<'a>,
}

pub enum Shape<'a> {
    /// A scalar on its own line or lines, or an alias.
    Flow {
        kind: Kind,
        source: &'a [u16],
        end: Option<Tokens<'a>>,
    },
    /// `props` is the header and what follows it, with the message for what must not be there.
    Block {
        props: Vec<(Token<'a>, Option<String>)>,
        source: &'a [u16],
    },
    Map(Vec<Item<'a>>),
    List(Vec<Item<'a>>),
    /// A map or list in brackets.
    Collection {
        start: Token<'a>,
        items: Vec<Item<'a>>,
        end: Tokens<'a>,
    },
    Document {
        start: Tokens<'a>,
        value: Option<Box<Node<'a>>>,
        end: Option<Tokens<'a>>,
    },
    DocEnd {
        source: &'a [u16],
        end: Option<Tokens<'a>>,
    },
    Directive(&'a [u16]),
    Error {
        message: String,
        source: &'a [u16],
    },
}

impl<'a> Node<'a> {
    /// Whether it has an indentation of its own.
    pub fn is_indented(&self) -> bool {
        !matches!(self.shape, Shape::Document { .. } | Shape::DocEnd { .. } | Shape::Error { .. })
    }

    pub fn is_block(&self) -> bool {
        matches!(self.shape, Shape::Map(_) | Shape::List(_))
    }

    /// What follows it in its last line, if that is kept with it.
    fn end(&mut self) -> Option<&mut Tokens<'a>> {
        match &mut self.shape {
            Shape::Flow { end, .. } | Shape::Document { end, .. } | Shape::DocEnd { end, .. } => end.as_mut(),
            Shape::Collection { end, .. } => Some(end),
            _ => None,
        }
    }

    fn add_to_end(&mut self, token: Token<'a>) {
        match &mut self.shape {
            Shape::Flow { end, .. } | Shape::Document { end, .. } | Shape::DocEnd { end, .. } => {
                end.get_or_insert_default().push(token)
            }
            Shape::Collection { end, .. } => end.push(token),
            _ => {}
        }
    }
}

fn includes(tokens: &[Token], kind: Kind) -> bool {
    tokens.iter().any(|t| t.kind == kind)
}

fn is_blank(token: &Token) -> bool {
    matches!(token.kind, Kind::Space | Kind::Comment | Kind::Newline)
}

/// Takes what belongs to the first key of a new map from the tokens before it.
fn first_key_props<'a>(node: Option<&mut Node<'a>>) -> Tokens<'a> {
    let tokens = match node.map(|node| &mut node.shape) {
        Some(Shape::Document { start, .. }) => start,
        Some(Shape::Map(items)) => match items.last_mut() {
            Some(item) => item.sep.as_mut().unwrap_or(&mut item.start),
            None => return Vec::new(),
        },
        Some(Shape::List(items)) => match items.last_mut() {
            Some(item) => &mut item.start,
            None => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    take_key_props(tokens)
}

fn take_key_props<'a>(tokens: &mut Tokens<'a>) -> Tokens<'a> {
    let ends = |t: &Token| {
        matches!(t.kind, Kind::DocStart | Kind::ExplicitKey | Kind::MapValue | Kind::SeqItem | Kind::Newline)
    };
    let from = tokens.iter().rposition(ends).map_or(0, |i| i + 1);
    let spaces = tokens[from..].iter().take_while(|t| t.kind == Kind::Space).count();
    tokens.split_off(from + spaces)
}

/// Entries of a list in brackets are read as keys until it is clear that they are not.
fn fix_list_items(node: &mut Node) {
    let Shape::Collection { start, items, .. } = &mut node.shape else { return };
    if start.kind != Kind::FlowSeqStart {
        return;
    }
    for item in items {
        if item.value.is_some() || includes(&item.start, Kind::ExplicitKey) {
            continue;
        }
        let Some(mut sep) = item.sep.take_if(|sep| !includes(sep, Kind::MapValue)) else { continue };
        item.value = item.key.take();
        match item.value.as_mut().map(|value| &mut value.shape) {
            Some(Shape::Flow { end, .. }) => end.get_or_insert_default().append(&mut sep),
            Some(Shape::Collection { end, .. }) => end.append(&mut sep),
            _ => item.start.append(&mut sep),
        }
    }
}

/// Takes empty lines and less indented comments after the last item, which belong to what follows.
fn take_rest<'a>(node: &mut Node<'a>) -> Option<Tokens<'a>> {
    let indent = node.indent;
    let (Shape::Map(items) | Shape::List(items)) = &mut node.shape else { return None };
    let last = items.pop_if(|last| {
        last.sep.is_none()
            && last.value.is_none()
            && !last.start.is_empty()
            && last.start.iter().all(is_blank)
            && (indent == 0 || last.start.iter().all(|t| t.kind != Kind::Comment || t.indent < indent))
    });
    last.map(|last| last.start)
}

struct Parser<'a> {
    at_new_line: bool,
    at_scalar: bool,
    /// Of the current line.
    indent: usize,
    offset: usize,
    /// Whether the key of a block map is on this line.
    on_key_line: bool,
    stack: Vec<Node<'a>>,
    source: &'a [u16],
    kind: Kind,
    out: Vec<Node<'a>>,
    lines: Vec<usize>,
}

/// The directives, documents and errors of a text, and where its lines start.
pub fn parse(text: &[u16]) -> Result<(Vec<Node<'_>>, Vec<usize>), String> {
    let mut parser = Parser {
        at_new_line: true,
        at_scalar: false,
        indent: 0,
        offset: 0,
        on_key_line: false,
        stack: Vec::new(),
        source: &[],
        kind: Kind::Space,
        out: Vec::new(),
        lines: vec![0],
    };
    for lexeme in lex(text) {
        parser.next(lexeme);
        if parser.stack.len() > MAX_DEPTH {
            return Err("The document is nested too deeply".into());
        }
    }
    while !parser.stack.is_empty() {
        parser.pop();
    }
    Ok((parser.out, parser.lines))
}

impl<'a> Parser<'a> {
    fn next(&mut self, source: &'a [u16]) {
        self.source = source;
        if self.at_scalar {
            self.at_scalar = false;
            self.step();
            self.offset += source.len();
            return;
        }
        let Some(kind) = Kind::of(source) else {
            let message = format!("Not a YAML token: {}", String::from_utf16_lossy(source));
            self.attach(self.error(message));
            self.offset += source.len();
            return;
        };
        if kind == Kind::Scalar {
            self.at_new_line = false;
            self.at_scalar = true;
            self.kind = kind;
            return;
        }
        self.kind = kind;
        self.step();
        match kind {
            Kind::Newline => {
                self.at_new_line = true;
                self.indent = 0;
                self.lines.push(self.offset + source.len());
            }
            Kind::Space if self.at_new_line && source[0] == u16::from(b' ') => self.indent += source.len(),
            Kind::ExplicitKey | Kind::MapValue | Kind::SeqItem if self.at_new_line => self.indent += source.len(),
            Kind::Space | Kind::ExplicitKey | Kind::MapValue | Kind::SeqItem => {}
            Kind::DocMode | Kind::FlowErrorEnd => return,
            _ => self.at_new_line = false,
        }
        self.offset += source.len();
    }

    fn token(&self) -> Token<'a> {
        Token { kind: self.kind, offset: self.offset, indent: self.indent, source: self.source }
    }

    fn node(&self, shape: Shape<'a>) -> Node<'a> {
        Node { offset: self.offset, indent: self.indent, shape }
    }

    fn error(&self, message: String) -> Node<'a> {
        self.node(Shape::Error { message, source: self.source })
    }

    fn step(&mut self) {
        let is_end = matches!(self.stack.last(), Some(Node { shape: Shape::DocEnd { .. }, .. }));
        if self.kind == Kind::DocEnd && !is_end {
            while !self.stack.is_empty() {
                self.pop();
            }
            self.stack.push(self.node(Shape::DocEnd { source: self.source, end: None }));
            return;
        }
        match self.stack.last().map(|top| &top.shape) {
            None => self.stream(),
            Some(Shape::Document { .. }) => self.document(),
            Some(Shape::Flow { .. }) => self.flow_scalar_end(),
            Some(Shape::Block { .. }) => self.block_scalar(),
            Some(Shape::Map(_)) => self.block_map(),
            Some(Shape::List(_)) => self.block_list(),
            Some(Shape::Collection { .. }) => self.collection(),
            Some(Shape::DocEnd { .. }) => self.document_end(),
            Some(Shape::Directive(_) | Shape::Error { .. }) => self.pop(),
        }
    }

    /// Ends the current node, and goes on in the one around it.
    fn leave(&mut self) {
        self.pop();
        self.step();
    }

    fn pop(&mut self) {
        if let Some(node) = self.stack.pop() {
            self.attach(node);
        }
    }

    /// Puts a node into the one it is in.
    fn attach(&mut self, mut node: Node<'a>) {
        let Some(top) = self.stack.last_mut() else { return self.out.push(node) };
        match node.shape {
            // A block scalar counts from its parent, not from its header.
            Shape::Block { .. } => node.indent = if top.is_indented() { top.indent } else { 0 },
            Shape::Collection { .. } if matches!(top.shape, Shape::Document { .. }) => node.indent = 0,
            _ => {}
        }
        fix_list_items(&mut node);
        match &mut top.shape {
            Shape::Document { value, end, .. } => {
                *end = take_rest(&mut node).or(end.take());
                *value = Some(Box::new(node));
            }
            Shape::Block { props, .. } => {
                if let Shape::Error { message, source } = node.shape {
                    let token = Token { kind: Kind::Space, offset: node.offset, indent: 0, source };
                    props.push((token, Some(message)));
                }
            }
            Shape::Map(items) => match items.last_mut() {
                Some(item) if item.value.is_none() && item.sep.is_some() => {
                    let rest = take_rest(&mut node);
                    item.value = Some(node);
                    items.extend(rest.map(Item::start));
                }
                Some(item) if item.value.is_none() => {
                    item.key = Some(node);
                    item.sep = Some(Vec::new());
                    self.on_key_line = !item.explicit;
                }
                _ => {
                    items.push(Item::pair(Vec::new(), Some(node), Vec::new()));
                    self.on_key_line = true;
                }
            },
            Shape::List(items) => {
                let rest = take_rest(&mut node);
                match items.last_mut() {
                    Some(item) if item.value.is_none() => item.value = Some(node),
                    _ => items.push(Item { value: Some(node), ..Item::default() }),
                }
                items.extend(rest.map(Item::start));
            }
            Shape::Collection { items, .. } => match items.last_mut() {
                Some(item) if item.value.is_none() && item.sep.is_some() => item.value = Some(node),
                Some(item) if item.value.is_none() => {
                    item.key = Some(node);
                    item.sep = Some(Vec::new());
                }
                _ => items.push(Item::pair(Vec::new(), Some(node), Vec::new())),
            },
            _ => {
                self.pop();
                self.attach(node);
            }
        }
    }

    fn stream(&mut self) {
        match self.kind {
            Kind::Directive => self.out.push(self.node(Shape::Directive(self.source))),
            Kind::ByteOrderMark | Kind::Space | Kind::Comment | Kind::Newline => {}
            Kind::DocMode | Kind::DocStart => {
                let start = if self.kind == Kind::DocStart { vec![self.token()] } else { Vec::new() };
                self.stack.push(self.node(Shape::Document { start, value: None, end: None }));
            }
            kind => self.out.push(self.error(format!("Unexpected {} token in YAML stream", kind.name()))),
        }
    }

    fn document(&mut self) {
        let token = self.token();
        let Some(Node { shape: Shape::Document { start, value, .. }, .. }) = self.stack.last_mut() else { return };
        if value.is_some() {
            return self.line_end();
        }
        match self.kind {
            Kind::DocStart if !start.iter().all(is_blank) => self.leave(),
            Kind::DocStart | Kind::Anchor | Kind::Tag | Kind::Space | Kind::Comment | Kind::Newline => {
                start.push(token)
            }
            kind => match self.start_value() {
                Some(value) => self.stack.push(value),
                None => self.out.push(self.error(format!("Unexpected {} token in YAML document", kind.name()))),
            },
        }
    }

    /// Goes on after a scalar, which is a key if a `:` follows.
    fn flow_scalar_end(&mut self) {
        if self.kind != Kind::MapValue {
            return self.line_end();
        }
        let token = self.token();
        let Some(mut scalar) = self.stack.pop() else { return };
        let start = first_key_props(self.stack.last_mut());
        let mut sep = match &mut scalar.shape {
            Shape::Flow { end, .. } => end.take().unwrap_or_default(),
            _ => Vec::new(),
        };
        sep.push(token);
        self.start_map(scalar, start, sep);
    }

    fn start_map(&mut self, key: Node<'a>, start: Tokens<'a>, sep: Tokens<'a>) {
        let (offset, indent) = (key.offset, key.indent);
        self.on_key_line = true;
        self.stack.push(Node { offset, indent, shape: Shape::Map(vec![Item::pair(start, Some(key), sep)]) });
    }

    fn block_scalar(&mut self) {
        let token = self.token();
        let text = self.source;
        let Some(Node { shape: Shape::Block { props, source }, .. }) = self.stack.last_mut() else { return };
        match self.kind {
            Kind::Space | Kind::Comment | Kind::Newline => props.push((token, None)),
            Kind::Scalar => {
                *source = text;
                self.at_new_line = true;
                self.indent = 0;
                self.count_lines();
                self.pop();
            }
            _ => self.leave(),
        }
    }

    /// Notes the lines that start inside the current lexeme.
    fn count_lines(&mut self) {
        let breaks = self.source.iter().enumerate().filter(|(_, unit)| **unit == u16::from(b'\n'));
        self.lines.extend(breaks.map(|(i, _)| self.offset + i + 1));
    }

    /// Adds an empty line, a space or a comment to the last item. Gives back whether that worked.
    fn blank_line(&mut self) -> bool {
        let token = self.token();
        let Some(Node { indent, shape: Shape::Map(items) | Shape::List(items), .. }) = self.stack.last_mut() else {
            return false;
        };
        let (count, indent) = (items.len(), *indent);
        let Some(item) = items.last_mut() else { return false };
        if let Some(value) = &mut item.value {
            let after_comment = |end: &&mut Tokens| end.last().is_some_and(|t| t.kind == Kind::Comment);
            match value.end().filter(after_comment) {
                Some(end) if token.kind == Kind::Newline => end.push(token),
                _ => items.push(Item::start(vec![token])),
            }
            return true;
        }
        if let Some(sep) = &mut item.sep {
            sep.push(token);
            return true;
        }
        let is_empty = item.start.iter().all(|t| matches!(t.kind, Kind::Newline | Kind::Space));
        if token.kind == Kind::Comment && token.indent > indent && is_empty && count > 1 {
            // An indented comment still belongs to the value before it.
            let start = std::mem::take(&mut item.start);
            if let Some(end) = items[count - 2].value.as_mut().and_then(Node::end) {
                end.extend(start);
                end.push(token);
                items.pop();
                return true;
            }
            items[count - 1].start = start;
        }
        items[count - 1].start.push(token);
        true
    }

    fn block_map(&mut self) {
        let token = self.token();
        if is_blank(&token) {
            if self.kind == Kind::Newline {
                self.on_key_line = false;
            }
            self.blank_line();
            return;
        }
        let (kind, on_key_line) = (self.kind, self.on_key_line);
        let Some(Node { indent, shape: Shape::Map(items), .. }) = self.stack.last_mut() else { return };
        let Some(item) = items.last_mut() else { return };
        let own_indent = *indent;
        if token.indent < own_indent {
            return self.leave();
        }
        let at_map_indent = !on_key_line && token.indent == own_indent;
        let at_next_item = at_map_indent && (item.sep.is_some() || item.explicit) && kind != Kind::SeqItem;
        // After an empty value, lines that are not indented belong to the next item.
        let mut start = Vec::new();
        if let Some(sep) = item.sep.as_mut().filter(|_| at_next_item && item.value.is_none()) {
            let mut newlines = Vec::new();
            for (i, t) in sep.iter().enumerate() {
                match t.kind {
                    Kind::Newline => newlines.push(i),
                    Kind::Space => {}
                    Kind::Comment if t.indent <= own_indent => {}
                    _ => newlines.clear(),
                }
            }
            if newlines.len() >= 2 {
                start = sep.split_off(newlines[1]);
            }
        }
        let has_value = item.value.is_some();
        match kind {
            Kind::Anchor | Kind::Tag => {
                if at_next_item || has_value {
                    start.push(token);
                    items.push(Item::start(start));
                    self.on_key_line = true;
                } else {
                    item.sep.as_mut().unwrap_or(&mut item.start).push(token);
                }
            }
            Kind::ExplicitKey => {
                if item.sep.is_none() && !item.explicit {
                    item.start.push(token);
                    item.explicit = true;
                } else if at_next_item || has_value {
                    start.push(token);
                    items.push(Item { start, explicit: true, ..Item::default() });
                } else {
                    let first = Item { start: vec![token], explicit: true, ..Item::default() };
                    self.stack.push(self.node(Shape::Map(vec![first])));
                }
                self.on_key_line = true;
            }
            Kind::MapValue => {
                let nested = match &mut item.sep {
                    None if item.explicit && !includes(&item.start, Kind::Newline) => {
                        Some(Item::pair(take_key_props(&mut item.start), None, vec![token]))
                    }
                    None => {
                        item.key = None;
                        item.sep = Some(vec![token]);
                        None
                    }
                    Some(_) if has_value || (at_next_item && !item.explicit) => {
                        let start = if item.explicit { Vec::new() } else { start };
                        items.push(Item::pair(start, None, vec![token]));
                        None
                    }
                    Some(sep) if includes(sep, Kind::MapValue) => {
                        let start = if item.explicit { start } else { Vec::new() };
                        Some(Item::pair(start, None, vec![token]))
                    }
                    Some(sep) => {
                        let is_flow = matches!(
                            &item.key,
                            Some(Node { shape: Shape::Flow { .. } | Shape::Collection { .. }, .. })
                        );
                        if item.explicit && is_flow && !includes(sep, Kind::Newline) {
                            let mut sep = item.sep.take().unwrap_or_default();
                            sep.push(token);
                            Some(Item::pair(take_key_props(&mut item.start), item.key.take(), sep))
                        } else {
                            // Not at the next item after all.
                            sep.append(&mut start);
                            sep.push(token);
                            None
                        }
                    }
                };
                if let Some(first) = nested {
                    self.stack.push(self.node(Shape::Map(vec![first])));
                }
                self.on_key_line = true;
            }
            Kind::Alias | Kind::Scalar | Kind::SingleQuoted | Kind::DoubleQuoted => {
                let scalar = Node {
                    offset: token.offset,
                    indent: token.indent,
                    shape: Shape::Flow { kind, source: token.source, end: None },
                };
                if at_next_item || has_value {
                    items.push(Item::pair(start, Some(scalar), Vec::new()));
                    self.on_key_line = true;
                } else if item.sep.is_some() {
                    self.stack.push(scalar);
                } else {
                    item.key = Some(scalar);
                    item.sep = Some(Vec::new());
                    self.on_key_line = true;
                }
                self.count_lines();
            }
            _ => {
                let same_line = !item.explicit && item.sep.as_ref().is_some_and(|sep| !includes(sep, Kind::Newline));
                let Some(value) = self.start_value() else { return self.leave() };
                if kind == Kind::SeqItem {
                    if same_line {
                        let error = self.error("Unexpected block-seq-ind on same line with key".into());
                        return self.attach(error);
                    }
                } else if at_map_indent {
                    if let Some(Node { shape: Shape::Map(items), .. }) = self.stack.last_mut() {
                        items.push(Item::start(start));
                    }
                }
                self.stack.push(value);
            }
        }
    }

    fn block_list(&mut self) {
        let token = self.token();
        if is_blank(&token) {
            self.blank_line();
            return;
        }
        let Some(Node { indent, shape: Shape::List(items), .. }) = self.stack.last_mut() else { return };
        let Some(item) = items.last_mut() else { return };
        let is_inside = token.indent > *indent;
        match self.kind {
            Kind::Anchor | Kind::Tag if item.value.is_none() && is_inside => return item.start.push(token),
            Kind::SeqItem if token.indent == *indent => {
                if item.value.is_some() || includes(&item.start, Kind::SeqItem) {
                    items.push(Item::start(vec![token]));
                } else {
                    item.start.push(token);
                }
                return;
            }
            _ => {}
        }
        match is_inside.then(|| self.start_value()).flatten() {
            Some(value) => self.stack.push(value),
            None => self.leave(),
        }
    }

    fn collection(&mut self) {
        let token = self.token();
        if self.kind == Kind::FlowErrorEnd {
            while matches!(self.stack.last(), Some(Node { shape: Shape::Collection { .. }, .. })) {
                self.pop();
            }
            return;
        }
        let Some(Node { indent, shape: Shape::Collection { items, end, .. }, .. }) = self.stack.last_mut() else {
            return;
        };
        if !end.is_empty() {
            let own_indent = *indent;
            return self.after_collection(own_indent);
        }
        let item = items.last_mut();
        match self.kind {
            Kind::Comma | Kind::ExplicitKey => match item {
                Some(item) if item.sep.is_none() => item.start.push(token),
                _ => items.push(Item::start(vec![token])),
            },
            Kind::MapValue => match item {
                Some(item) if item.value.is_none() => item.sep.get_or_insert_default().push(token),
                _ => items.push(Item::pair(Vec::new(), None, vec![token])),
            },
            Kind::Space | Kind::Comment | Kind::Newline | Kind::Anchor | Kind::Tag => match item {
                Some(item) if item.value.is_none() => item.sep.as_mut().unwrap_or(&mut item.start).push(token),
                _ => items.push(Item::start(vec![token])),
            },
            Kind::Alias | Kind::Scalar | Kind::SingleQuoted | Kind::DoubleQuoted => {
                let scalar = Node {
                    offset: token.offset,
                    indent: token.indent,
                    shape: Shape::Flow { kind: token.kind, source: token.source, end: None },
                };
                match item {
                    Some(item) if item.value.is_none() && item.sep.is_some() => self.stack.push(scalar),
                    Some(item) if item.value.is_none() => {
                        item.key = Some(scalar);
                        item.sep = Some(Vec::new());
                    }
                    _ => items.push(Item::pair(Vec::new(), Some(scalar), Vec::new())),
                }
                self.count_lines();
            }
            Kind::FlowMapEnd | Kind::FlowSeqEnd => end.push(token),
            _ => match self.start_value() {
                Some(value) => self.stack.push(value),
                None => self.leave(),
            },
        }
    }

    /// Goes on after the last bracket. The collection is a key if a `:` follows.
    fn after_collection(&mut self, indent: usize) {
        let parent = self.stack.len().checked_sub(2).and_then(|i| self.stack.get(i));
        let mut in_collection = false;
        let ends = match parent.map(|parent| (&parent.shape, parent.indent)) {
            Some((Shape::Map(items), parent_indent)) => {
                (self.kind == Kind::MapValue && parent_indent == indent)
                    || (self.kind == Kind::Newline && items.last().is_none_or(|item| item.sep.is_none()))
            }
            Some((Shape::Collection { .. }, _)) => {
                in_collection = true;
                false
            }
            _ => false,
        };
        if ends {
            return self.leave();
        }
        if self.kind != Kind::MapValue || in_collection {
            return self.line_end();
        }
        let token = self.token();
        let Some(mut key) = self.stack.pop() else { return };
        let start = first_key_props(self.stack.last_mut());
        fix_list_items(&mut key);
        let mut sep = match &mut key.shape {
            Shape::Collection { end, .. } => end.split_off(1),
            _ => Vec::new(),
        };
        sep.push(token);
        self.start_map(key, start, sep);
    }

    /// The value that the current lexeme starts inside of the current node.
    fn start_value(&mut self) -> Option<Node<'a>> {
        let token = self.token();
        let shape = match self.kind {
            Kind::Alias | Kind::Scalar | Kind::SingleQuoted | Kind::DoubleQuoted => {
                self.count_lines();
                Shape::Flow { kind: self.kind, source: self.source, end: None }
            }
            Kind::BlockScalarHeader => Shape::Block { props: vec![(token, None)], source: &[] },
            Kind::FlowMapStart | Kind::FlowSeqStart => {
                Shape::Collection { start: token, items: Vec::new(), end: Vec::new() }
            }
            Kind::SeqItem => Shape::List(vec![Item::start(vec![token])]),
            Kind::ExplicitKey => {
                self.on_key_line = true;
                let mut start = first_key_props(self.stack.last_mut());
                start.push(token);
                Shape::Map(vec![Item { start, explicit: true, ..Item::default() }])
            }
            Kind::MapValue => {
                self.on_key_line = true;
                let start = first_key_props(self.stack.last_mut());
                Shape::Map(vec![Item::pair(start, None, vec![token])])
            }
            _ => return None,
        };
        Some(self.node(shape))
    }

    fn document_end(&mut self) {
        if self.kind == Kind::DocMode {
            return;
        }
        self.end_with_token();
    }

    fn end_with_token(&mut self) {
        let token = self.token();
        if let Some(top) = self.stack.last_mut() {
            top.add_to_end(token);
        }
        if self.kind == Kind::Newline {
            self.pop();
        }
    }

    /// Goes on in the line in which a value ended.
    fn line_end(&mut self) {
        match self.kind {
            Kind::Comma | Kind::DocStart | Kind::DocEnd | Kind::FlowSeqEnd | Kind::FlowMapEnd | Kind::MapValue => {
                return self.leave()
            }
            Kind::Newline => self.on_key_line = false,
            // Whatever is not empty is an error, which is found out later.
            _ => {}
        }
        self.end_with_token();
    }
}
