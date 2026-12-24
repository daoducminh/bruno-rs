//! Turns the tree of tokens into values, and finds what is wrong with them. Follows the `compose`
//! folder of the `yaml` package.

use std::collections::HashMap;

use bruno_lang::js;

use super::lexer::at;
use super::tree::{Item, Kind, Node, Shape, Token};
use crate::interpolate::regex;

/// The part of the text that an error points to, and its message.
pub struct Problem {
    pub start: usize,
    pub end: usize,
    pub message: String,
}

/// What the text of a scalar stands for.
#[derive(Clone, Copy, PartialEq)]
pub enum Meaning {
    Null,
    Bool(bool),
    Number(f64),
    Text,
}

pub enum Content {
    Scalar {
        meaning: Meaning,
        text: String,
        style: Kind,
    },
    /// `source` is the number of the anchor.
    Alias {
        name: String,
        source: Option<usize>,
    },
    List(Vec<Value>),
    Map(Pairs),
}

pub struct Anchor {
    pub name: String,
    pub id: usize,
}

pub struct Value {
    pub content: Content,
    pub anchor: Option<Anchor>,
    /// Where it starts, where it ends, and where it ends with the spaces and comments after it.
    pub range: [usize; 3],
}

impl Value {
    /// The value of a key, if this is a map.
    pub fn get(&self, name: &str) -> Option<&Value> {
        let Content::Map(pairs) = &self.content else { return None };
        let is_wanted =
            |key: &Value| matches!(&key.content, Content::Scalar { meaning: Meaning::Text, text, .. } if text == name);
        pairs.iter().find(|(key, _)| is_wanted(key))?.1.as_ref()
    }
}

pub type Pairs = Vec<(Value, Option<Value>)>;

/// What comes before a value.
#[derive(Default)]
struct Props<'a> {
    comma: Option<Token<'a>>,
    found: Option<Token<'a>>,
    comment: Vec<u16>,
    has_newline: bool,
    anchor: Option<Token<'a>>,
    tag: Option<Token<'a>>,
    newline_after_prop: Option<usize>,
    end: usize,
    start: usize,
}

/// Where these props are.
struct Place<'n, 'a> {
    /// The name of the collection in brackets that they are in.
    flow: Option<&'static str>,
    indicator: Kind,
    next: Next<'n, 'a>,
    offset: usize,
    parent_indent: usize,
    starts_line: bool,
}

/// What follows the props.
enum Next<'n, 'a> {
    Node(&'n Node<'a>),
    Token(&'n Token<'a>),
    Nothing,
}

const COLUMN: &str = "All mapping items must start at the same column";
const NESTED: &str = "Block collections are not allowed within flow collections";
const SPACE_BEFORE_COMMENT: &str = "Comments must be separated from other tokens by white space characters";
const SPACE_AFTER_PROPS: &str = "Tags and anchors must be separated from the next token by white space";
const TAB: &str = "Tabs are not allowed as indentation";
const CORE: &str = "tag:yaml.org,2002:";

struct Composer {
    /// The number of the last anchor with each name, and of all.
    anchors: HashMap<String, usize>,
    anchor_count: usize,
    /// Until the first collection of the document.
    at_root: bool,
    /// The meaning of tag handles.
    tags: HashMap<String, String>,
    problems: Vec<Problem>,
}

/// The first document, and the first error in it.
pub fn compose(nodes: &[Node], length: usize) -> (Option<Value>, Option<Problem>) {
    let default_tags = || HashMap::from([("!!".to_string(), CORE.to_string())]);
    let mut composer = Composer {
        anchors: HashMap::new(),
        anchor_count: 0,
        at_root: true,
        tags: default_tags(),
        problems: Vec::new(),
    };
    let mut first: Option<(Value, Vec<Problem>)> = None;
    let mut after_directives = false;
    for node in nodes {
        match &node.shape {
            Shape::Directive(source) => {
                composer.directive(node.offset, source);
                after_directives = true;
            }
            Shape::Document { start, value, end } => {
                composer.at_root = true;
                let starts = start.iter().any(|t| t.kind == Kind::DocStart);
                let document = composer.document(node.offset, start, value.as_deref(), end.as_deref());
                if after_directives && !starts {
                    composer.fail(node.offset, "Missing directives-end/doc-start indicator line");
                }
                composer.tags = default_tags();
                after_directives = false;
                if let Some((value, mut problems)) = first {
                    let [start, end, _] = document.range;
                    let message = "Source contains multiple documents; please use YAML.parseAllDocuments()".into();
                    problems.push(Problem { start, end, message });
                    return (Some(value), problems.into_iter().next());
                }
                first = Some((document, std::mem::take(&mut composer.problems)));
            }
            Shape::Error { message, source } => {
                let source = match source {
                    [] => String::new(),
                    text => format!(": {}", js::quote(&String::from_utf16_lossy(text))),
                };
                let (start, end) = span(node);
                let problem = Problem { start, end, message: format!("{message}{source}") };
                match &mut first {
                    Some((_, problems)) if !after_directives => problems.push(problem),
                    _ => composer.problems.push(problem),
                }
            }
            Shape::DocEnd { source, end } => match &mut first {
                None => {
                    let message = "Unexpected doc-end without preceding document".into();
                    composer.problems.push(Problem { start: node.offset, end: node.offset + source.len(), message });
                }
                Some((_, problems)) => {
                    composer.end(end.as_deref(), node.offset + source.len(), true);
                    problems.append(&mut composer.problems);
                }
            },
            _ => {}
        }
    }
    let Some((value, mut problems)) = first else {
        if after_directives {
            composer.fail(length, "Missing directives-end indicator line");
        }
        return (None, composer.problems.into_iter().next());
    };
    problems.append(&mut composer.problems);
    (Some(value), problems.into_iter().next())
}

/// What an error about this node points to.
fn span(node: &Node) -> (usize, usize) {
    let length = match &node.shape {
        Shape::Flow { source, .. } | Shape::Block { source, .. } | Shape::Error { source, .. } => source.len(),
        _ => 1,
    };
    (node.offset, node.offset + length)
}

fn has_newline(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| t.kind == Kind::Newline)
}

fn contains_newline(node: Option<&Node>) -> bool {
    match node.map(|node| &node.shape) {
        None => false,
        Some(Shape::Flow { source, end, .. }) => {
            source.contains(&u16::from(b'\n')) || end.as_ref().is_some_and(|end| has_newline(end))
        }
        Some(Shape::Collection { items, .. }) => items.iter().any(|item| {
            has_newline(&item.start)
                || item.sep.as_ref().is_some_and(|sep| has_newline(sep))
                || contains_newline(item.key.as_ref())
                || contains_newline(item.value.as_ref())
        }),
        Some(_) => true,
    }
}

/// Where an empty value is: after the last token that is not empty, and the spaces after that.
fn empty_position(offset: usize, before: &[Token]) -> usize {
    let is_blank = |t: &Token| matches!(t.kind, Kind::Space | Kind::Comment | Kind::Newline);
    let length = |tokens: &[Token]| tokens.iter().map(|t| t.source.len()).sum::<usize>();
    let blank = before.iter().rev().take_while(|t| is_blank(t)).count();
    let from = before.len() - blank;
    let spaces = if from == 0 { 0 } else { before[from..].iter().take_while(|t| t.kind == Kind::Space).count() };
    (offset + length(&before[from..from + spaces])).saturating_sub(length(&before[from..]))
}

/// The text of a comment, which is never empty.
fn comment<'a>(token: &Token<'a>) -> &'a [u16] {
    match token.source.get(1..) {
        Some(text) if !text.is_empty() => text,
        _ => &[0x20],
    }
}

impl Composer {
    fn fail(&mut self, offset: usize, message: impl Into<String>) {
        self.problems.push(Problem { start: offset, end: offset + 1, message: message.into() });
    }

    fn fail_at(&mut self, token: &Token, message: impl Into<String>) {
        let end = token.offset + token.source.len();
        self.problems.push(Problem { start: token.offset, end, message: message.into() });
    }

    fn fail_in(&mut self, (start, end): (usize, usize), message: impl Into<String>) {
        self.problems.push(Problem { start, end, message: message.into() });
    }

    fn directive(&mut self, offset: usize, source: &[u16]) {
        let end = offset + source.len();
        let line = String::from_utf16_lossy(source);
        let mut parts = js::trim(&line).split([' ', '\t']).filter(|part| !part.is_empty());
        match (parts.next(), parts.collect::<Vec<_>>().as_slice()) {
            (Some("%TAG"), parts) => {
                if parts.len() != 2 {
                    self.fail_in((offset, end), "%TAG directive should contain exactly two parts");
                }
                if let [handle, prefix, ..] = parts {
                    self.tags.insert(handle.to_string(), prefix.to_string());
                }
            }
            (Some("%YAML"), ["1.1" | "1.2"]) => {}
            (Some("%YAML"), [version]) => {
                // Other versions only get a warning.
                if !regex!(r"^[0-9]+\.[0-9]+$").is_match(version) {
                    self.fail_in((offset + 6, end), format!("Unsupported YAML version {version}"));
                }
            }
            (Some("%YAML"), _) => self.fail_in((offset, end), "%YAML directive should contain exactly one part"),
            _ => {}
        }
    }

    /// The full name of a tag.
    fn tag_name(&mut self, tag: &Token) -> Option<String> {
        let source = String::from_utf16_lossy(tag.source);
        if source == "!" {
            return Some(source);
        }
        if let Some(verbatim) = source.strip_prefix("!<") {
            let name = verbatim.strip_suffix(|_| true).unwrap_or_default();
            if name == "!" || name == "!!" {
                self.fail_at(tag, format!("Verbatim tags aren't resolved, so {source} is invalid."));
                return None;
            }
            if !source.ends_with('>') {
                self.fail_at(tag, "Verbatim tags must end with a >");
            }
            return Some(name.into());
        }
        let (handle, suffix) = source.split_at(source.rfind('!').map_or(0, |i| i + 1));
        if suffix.is_empty() {
            self.fail_at(tag, format!("The {source} tag has no suffix"));
        }
        if let Some(prefix) = self.tags.get(handle).filter(|prefix| !prefix.is_empty()) {
            let decoded = percent_encoding::percent_decode_str(suffix).decode_utf8();
            return match decoded {
                Ok(suffix) => Some(format!("{prefix}{suffix}")),
                Err(_) => {
                    self.fail_at(tag, "URIError: URI malformed");
                    None
                }
            };
        }
        if handle == "!" {
            return Some(source);
        }
        self.fail_at(tag, format!("Could not resolve tag: {source}"));
        None
    }

    fn document(&mut self, offset: usize, start: &[Token], value: Option<&Node>, end: Option<&[Token]>) -> Value {
        let next = match (value, end) {
            (Some(value), _) => Next::Node(value),
            (None, Some([token, ..])) => Next::Token(token),
            _ => Next::Nothing,
        };
        let place = Place { flow: None, indicator: Kind::DocStart, next, offset, parent_indent: 0, starts_line: true };
        let props = self.props(start, place);
        if props.found.is_some() && value.is_some_and(Node::is_block) && !props.has_newline {
            let message = "Block collection cannot start on same line with directives-end marker";
            self.fail(props.end, message);
        }
        let mut value = match value {
            Some(value) => self.node(value, &props),
            None => self.empty(props.end, start, &props),
        };
        let content_end = value.range[2];
        value.range = [offset, content_end, self.end(end, content_end, false).1];
        value
    }

    fn props<'a>(&mut self, tokens: &[Token<'a>], place: Place<'_, 'a>) -> Props<'a> {
        let Place { flow, indicator, next, offset, parent_indent, starts_line } = place;
        let mut props = Props::default();
        let mut comment_sep: Vec<u16> = Vec::new();
        let (mut at_newline, mut has_space) = (starts_line, starts_line);
        let mut needs_space = false;
        let mut tab: Option<&Token> = None;
        let mut start = None;
        let tabs_count = flow.is_none()
            && !(indicator == Kind::DocStart
                && matches!(next, Next::Node(Node { shape: Shape::Collection { .. }, .. })));
        for token in tokens {
            if std::mem::take(&mut needs_space) && !matches!(token.kind, Kind::Space | Kind::Newline | Kind::Comma) {
                self.fail(token.offset, SPACE_AFTER_PROPS);
            }
            if let Some(tab) = tab.take() {
                if at_newline && !matches!(token.kind, Kind::Comment | Kind::Newline) {
                    self.fail_at(tab, TAB);
                }
            }
            match token.kind {
                Kind::Space => {
                    if tabs_count && token.source.contains(&u16::from(b'\t')) {
                        tab = Some(token);
                    }
                    has_space = true;
                }
                Kind::Comment => {
                    if !has_space {
                        self.fail_at(token, SPACE_BEFORE_COMMENT);
                    }
                    if !props.comment.is_empty() {
                        props.comment.append(&mut comment_sep);
                    }
                    props.comment.extend(comment(token));
                    comment_sep.clear();
                    at_newline = false;
                }
                Kind::Newline => {
                    if !at_newline {
                        comment_sep.extend(token.source);
                    } else if !props.comment.is_empty() {
                        props.comment.extend(token.source);
                    }
                    at_newline = true;
                    props.has_newline = true;
                    if props.anchor.is_some() || props.tag.is_some() {
                        props.newline_after_prop = Some(token.offset);
                    }
                    has_space = true;
                }
                Kind::Anchor | Kind::Tag => {
                    let (old, message) = if token.kind == Kind::Anchor {
                        (&mut props.anchor, "A node can have at most one anchor")
                    } else {
                        (&mut props.tag, "A node can have at most one tag")
                    };
                    if old.replace(*token).is_some() {
                        self.fail_at(token, message);
                    }
                    start.get_or_insert(token.offset);
                    at_newline = false;
                    has_space = false;
                    needs_space = true;
                }
                kind if kind == indicator => {
                    let source = String::from_utf16_lossy(token.source);
                    if props.anchor.is_some() || props.tag.is_some() {
                        self.fail_at(token, format!("Anchors and tags must be after the {source} indicator"));
                    }
                    if props.found.is_some() {
                        self.fail_at(token, format!("Unexpected {source} in {}", flow.unwrap_or("collection")));
                    }
                    props.found = Some(*token);
                    at_newline = matches!(indicator, Kind::SeqItem | Kind::ExplicitKey);
                    has_space = false;
                }
                Kind::Comma if flow.is_some() => {
                    if props.comma.is_some() {
                        self.fail_at(token, format!("Unexpected , in {}", flow.unwrap_or_default()));
                    }
                    props.comma = Some(*token);
                    at_newline = false;
                    has_space = false;
                }
                kind => {
                    self.fail_at(token, format!("Unexpected {} token", kind.name()));
                    at_newline = false;
                    has_space = false;
                }
            }
        }
        props.end = tokens.last().map_or(offset, |last| last.offset + last.source.len());
        props.start = start.unwrap_or(props.end);
        let follows = match &next {
            Next::Node(Node { offset, shape: Shape::Flow { kind: Kind::Scalar, source, .. }, .. }) => {
                (!source.is_empty()).then_some(*offset)
            }
            Next::Node(node) => Some(node.offset),
            Next::Token(token) if matches!(token.kind, Kind::Space | Kind::Newline | Kind::Comma) => None,
            Next::Token(token) if token.kind == Kind::Scalar && token.source.is_empty() => None,
            Next::Token(token) => Some(token.offset),
            Next::Nothing => None,
        };
        if let Some(offset) = follows.filter(|_| needs_space) {
            self.fail(offset, SPACE_AFTER_PROPS);
        }
        let before_block = matches!(next, Next::Node(node) if node.is_block());
        if let Some(tab) = tab.filter(|tab| before_block || (at_newline && tab.indent <= parent_indent)) {
            self.fail_at(tab, TAB);
        }
        props
    }

    /// Checks what follows a value. Gives back whether there is a comment, and where it ends.
    fn end(&mut self, tokens: Option<&[Token]>, mut offset: usize, needs_space: bool) -> (bool, usize) {
        let (mut has_comment, mut has_space) = (false, false);
        for token in tokens.unwrap_or_default() {
            match token.kind {
                Kind::Space | Kind::Newline => has_space = true,
                Kind::Comment => {
                    if needs_space && !has_space {
                        self.fail_at(token, SPACE_BEFORE_COMMENT);
                    }
                    has_comment = true;
                }
                kind => self.fail_at(token, format!("Unexpected {} at node end", kind.name())),
            }
            offset += token.source.len();
        }
        (has_comment, offset)
    }

    fn node(&mut self, node: &Node, props: &Props) -> Value {
        let is_empty = matches!(node.shape, Shape::Error { .. });
        let anchor = if is_empty { None } else { self.anchor(props) };
        let (content, range) = match &node.shape {
            Shape::Flow { kind: Kind::Alias, source, end } => {
                let name = String::from_utf16_lossy(&source[1..]);
                if name.is_empty() {
                    self.fail(node.offset, "Alias cannot be an empty string");
                }
                let value_end = node.offset + source.len();
                let end = self.end(end.as_deref(), value_end, true).1;
                if props.anchor.is_some() || props.tag.is_some() {
                    self.fail_in(span(node), "An alias node must not specify any properties");
                }
                let source = self.anchors.get(&name).copied();
                (Content::Alias { name, source }, [node.offset, value_end, end])
            }
            Shape::Flow { kind, source, end } => {
                let value = self.flow_scalar(node.offset, *kind, source);
                let value_end = node.offset + source.len();
                let end = self.end(end.as_deref(), value_end, true).1;
                (self.scalar(value, *kind, props.tag.as_ref()), [node.offset, value_end, end])
            }
            Shape::Block { props: header, source } => {
                let (value, end) = self.block_scalar(node, header, source);
                (self.scalar(value, Kind::BlockScalarHeader, props.tag.as_ref()), [node.offset, end, end])
            }
            Shape::Map(items) => {
                self.collection_tag(props);
                let (pairs, range) = self.block_map(node, items);
                (Content::Map(pairs), range)
            }
            Shape::List(items) => {
                self.collection_tag(props);
                let last_prop = match (&props.anchor, &props.tag) {
                    (Some(anchor), Some(tag)) if anchor.offset > tag.offset => Some(anchor),
                    (anchor, tag) => tag.as_ref().or(anchor.as_ref()),
                };
                if let Some(prop) = last_prop.filter(|p| props.newline_after_prop.is_none_or(|nl| nl < p.offset)) {
                    self.fail_at(prop, "Missing newline after block sequence props");
                }
                let (values, range) = self.block_list(node, items);
                (Content::List(values), range)
            }
            Shape::Collection { start, items, end } => {
                self.collection_tag(props);
                self.collection(node, start, items, end)
            }
            Shape::Error { message, .. } => {
                self.fail_in(span(node), message.clone());
                return self.empty(node.offset, &[], props);
            }
            _ => return self.empty(node.offset, &[], props),
        };
        self.check_anchor(props);
        Value { content, anchor, range }
    }

    /// Aliases inside of the value can already mean it, so this comes before the value is read.
    fn anchor(&mut self, props: &Props) -> Option<Anchor> {
        let name = String::from_utf16_lossy(&props.anchor.as_ref()?.source[1..]);
        self.anchor_count += 1;
        self.anchors.insert(name.clone(), self.anchor_count);
        Some(Anchor { name, id: self.anchor_count })
    }

    fn check_anchor(&mut self, props: &Props) {
        if let Some(anchor) = props.anchor.as_ref().filter(|anchor| anchor.source.len() == 1) {
            self.fail_at(anchor, "Anchor cannot be an empty string");
        }
    }

    /// The value where there is nothing to read.
    fn empty(&mut self, offset: usize, before: &[Token], props: &Props) -> Value {
        let offset = empty_position(offset, before);
        let content = self.scalar(String::new(), Kind::Scalar, props.tag.as_ref());
        let end = if props.comment.is_empty() { offset } else { props.end };
        self.check_anchor(props);
        Value { content, anchor: self.anchor(props), range: [offset, offset, end] }
    }

    /// Unknown tags of collections only get a warning.
    fn collection_tag(&mut self, props: &Props) {
        if let Some(tag) = &props.tag {
            self.tag_name(tag);
        }
    }

    /// A scalar in YAML 1.2's core schema.
    fn scalar(&mut self, text: String, style: Kind, tag: Option<&Token>) -> Content {
        let name = tag.and_then(|tag| self.tag_name(tag));
        let meaning = match &name {
            None if style != Kind::Scalar => Meaning::Text,
            // Unknown tags only get a warning.
            Some(name) => meaning(&text, Some(name.strip_prefix(CORE).unwrap_or_default())),
            None => meaning(&text, None),
        };
        Content::Scalar { meaning, text, style }
    }

    fn block_map(&mut self, node: &Node, items: &[Item]) -> (Pairs, [usize; 3]) {
        self.at_root = false;
        let mut pairs = Pairs::new();
        let mut offset = node.offset;
        let mut comment_end = None;
        for Item { start, key, sep, value, .. } in items {
            let next = match (key, sep.as_deref()) {
                (Some(key), _) => Next::Node(key),
                (None, Some([token, ..])) => Next::Token(token),
                _ => Next::Nothing,
            };
            let parent_indent = node.indent;
            let indicator = Kind::ExplicitKey;
            let place = Place { flow: None, indicator, next, offset, parent_indent, starts_line: true };
            let key_props = self.props(start, place);
            match &key_props.found {
                Some(found) if found.indent != node.indent => self.fail(offset, COLUMN),
                Some(_) => {}
                None => {
                    match key {
                        Some(Node { shape: Shape::List(_), .. }) => {
                            self.fail(offset, "A block sequence may not be used as an implicit map key")
                        }
                        Some(key) if key.is_indented() && key.indent != node.indent => self.fail(offset, COLUMN),
                        _ => {}
                    }
                    if key_props.anchor.is_none() && key_props.tag.is_none() && sep.is_none() {
                        comment_end = Some(key_props.end);
                        continue;
                    }
                    if key_props.newline_after_prop.is_some() || contains_newline(key.as_ref()) {
                        let message = "Implicit keys need to be on a single line";
                        match (key, start.last()) {
                            (Some(key), _) => self.fail_in(span(key), message),
                            (None, Some(last)) => self.fail_at(last, message),
                            _ => {}
                        }
                    }
                }
            }
            let implicit = key_props.found.is_none();
            let key_start = key_props.end;
            let key_node = match key {
                Some(key) => self.node(key, &key_props),
                None => self.empty(key_start, start, &key_props),
            };
            if includes(&pairs, &key_node) {
                self.fail(key_start, "Map keys must be unique");
            }
            let sep = sep.as_deref().unwrap_or_default();
            let place = Place {
                flow: None,
                indicator: Kind::MapValue,
                next: value.as_ref().map_or(Next::Nothing, Next::Node),
                offset: key_node.range[2],
                parent_indent,
                starts_line: matches!(key, None | Some(Node { shape: Shape::Block { .. }, .. })),
            };
            let value_props = self.props(sep, place);
            offset = value_props.end;
            let [from, to, _] = key_node.range;
            let Some(found) = &value_props.found else {
                if implicit {
                    self.fail_in((from, to), "Implicit map keys need to be followed by map values");
                }
                pairs.push((key_node, None));
                continue;
            };
            if implicit {
                if matches!(value, Some(Node { shape: Shape::Map(_), .. })) && !value_props.has_newline {
                    self.fail(offset, "Nested mappings are not allowed in compact mappings");
                }
                if key_props.start + 1024 < found.offset {
                    let message = "The : indicator must be at most 1024 chars after the start of an implicit block \
                                   mapping key";
                    self.fail_in((from, to), message);
                }
            }
            let value_node = match value {
                Some(value) => self.node(value, &value_props),
                None => self.empty(offset, sep, &value_props),
            };
            offset = value_node.range[2];
            pairs.push((key_node, Some(value_node)));
        }
        if let Some(end) = comment_end.filter(|end| *end < offset) {
            self.fail(end, "Map comment with trailing content");
        }
        (pairs, [node.offset, offset, comment_end.unwrap_or(offset)])
    }

    fn block_list(&mut self, node: &Node, items: &[Item]) -> (Vec<Value>, [usize; 3]) {
        self.at_root = false;
        let mut values = Vec::new();
        let mut offset = node.offset;
        let mut comment_end = None;
        for Item { start, value, .. } in items {
            let place = Place {
                flow: None,
                indicator: Kind::SeqItem,
                next: value.as_ref().map_or(Next::Nothing, Next::Node),
                offset,
                parent_indent: node.indent,
                starts_line: true,
            };
            let props = self.props(start, place);
            if props.found.is_none() {
                if props.anchor.is_none() && props.tag.is_none() && value.is_none() {
                    comment_end = Some(props.end);
                    continue;
                }
                if matches!(value, Some(Node { shape: Shape::List(_), .. })) {
                    self.fail(props.end, "All sequence items must start at the same column");
                } else {
                    self.fail(offset, "Sequence item without - indicator");
                }
            }
            let value = match value {
                Some(value) => self.node(value, &props),
                None => self.empty(props.end, start, &props),
            };
            offset = value.range[2];
            values.push(value);
        }
        (values, [node.offset, offset, comment_end.unwrap_or(offset)])
    }

    /// A map or list in brackets.
    fn collection(&mut self, node: &Node, open: &Token, items: &[Item], end: &[Token]) -> (Content, [usize; 3]) {
        let is_map = open.kind == Kind::FlowMapStart;
        let name = if is_map { "flow map" } else { "flow sequence" };
        let at_root = std::mem::take(&mut self.at_root);
        let mut pairs = Pairs::new();
        let mut values = Vec::new();
        let mut offset = node.offset + open.source.len();
        for (i, Item { start, key, sep, value, .. }) in items.iter().enumerate() {
            let next = match (key, sep.as_deref()) {
                (Some(key), _) => Next::Node(key),
                (None, Some([token, ..])) => Next::Token(token),
                _ => Next::Nothing,
            };
            let parent_indent = node.indent;
            let indicator = Kind::ExplicitKey;
            let place = Place { flow: Some(name), indicator, next, offset, parent_indent, starts_line: false };
            let mut props = self.props(start, place);
            let implicit = props.found.is_none();
            if implicit {
                if props.anchor.is_none() && props.tag.is_none() && sep.is_none() && value.is_none() {
                    match &props.comma {
                        Some(comma) if i == 0 => self.fail_at(comma, format!("Unexpected , in {name}")),
                        _ if i + 1 < items.len() => self.fail(props.start, format!("Unexpected empty item in {name}")),
                        _ => {}
                    }
                    offset = props.end;
                    continue;
                }
                if let Some(key) = key.as_ref().filter(|key| !is_map && contains_newline(Some(key))) {
                    let message = "Implicit keys of flow sequence pairs need to be on a single line";
                    self.fail_in(span(key), message);
                }
            }
            match &props.comma {
                Some(comma) if i == 0 => self.fail_at(comma, format!("Unexpected , in {name}")),
                None if i > 0 => self.fail(props.start, format!("Missing , between {name} items")),
                _ => {}
            }
            if i > 0 && !props.comment.is_empty() {
                // A comment right after the comma is about the item before it.
                let first = start.iter().find(|t| !matches!(t.kind, Kind::Comma | Kind::Space));
                let length = first.filter(|t| t.kind == Kind::Comment).map_or(0, |t| t.source.len() - 1);
                if length > 0 {
                    props.comment.drain(..props.comment.len().min(length + 1));
                }
            }
            if !is_map && sep.is_none() && implicit {
                let item = match value {
                    Some(value) => self.node(value, &props),
                    None => self.empty(props.end, &[], &props),
                };
                offset = item.range[2];
                if value.as_ref().is_some_and(Node::is_block) {
                    self.fail_in((item.range[0], item.range[1]), NESTED);
                }
                values.push(item);
                continue;
            }
            let key_start = props.end;
            let key_node = match key {
                Some(key) => self.node(key, &props),
                None => self.empty(key_start, start, &props),
            };
            if key.as_ref().is_some_and(Node::is_block) {
                self.fail_in((key_node.range[0], key_node.range[1]), NESTED);
            }
            let sep = sep.as_deref().unwrap_or_default();
            let place = Place {
                flow: Some(name),
                indicator: Kind::MapValue,
                next: value.as_ref().map_or(Next::Nothing, Next::Node),
                offset: key_node.range[2],
                parent_indent,
                starts_line: false,
            };
            let value_props = self.props(sep, place);
            match (&value_props.found, value) {
                (Some(found), _) if !is_map && implicit => {
                    let before = sep.iter().take_while(|t| t.offset < found.offset);
                    if let Some(newline) = before.into_iter().find(|t| t.kind == Kind::Newline) {
                        let message = "Implicit keys of flow sequence pairs need to be on a single line";
                        self.fail_at(newline, message);
                    }
                    if props.start + 1024 < found.offset {
                        let message = "The : indicator must be at most 1024 chars after the start of an implicit \
                                       flow sequence key";
                        self.fail_at(found, message);
                    }
                }
                (None, Some(value)) => {
                    let source = match &value.shape {
                        Shape::Flow { source, .. } | Shape::Block { source, .. } | Shape::Error { source, .. } => {
                            source
                        }
                        _ => &[][..],
                    };
                    if at(source, 0) == Some(':') {
                        self.fail_in(span(value), format!("Missing space after : in {name}"));
                    } else {
                        self.fail(value_props.start, format!("Missing , or : between {name} items"));
                    }
                }
                _ => {}
            }
            let value_node = match value {
                Some(value) => Some(self.node(value, &value_props)),
                None if value_props.found.is_some() => Some(self.empty(value_props.end, sep, &value_props)),
                None => None,
            };
            offset = value_node.as_ref().map_or(value_props.end, |value| value.range[2]);
            if let Some(value_node) = value_node.as_ref().filter(|_| value.as_ref().is_some_and(Node::is_block)) {
                self.fail_in((value_node.range[0], value_node.range[1]), NESTED);
            }
            if is_map {
                if includes(&pairs, &key_node) {
                    self.fail(key_start, "Map keys must be unique");
                }
                pairs.push((key_node, value_node));
            } else {
                let [_, end, all] = value_node.as_ref().unwrap_or(&key_node).range;
                let range = [key_node.range[0], end, all];
                values.push(Value { content: Content::Map(vec![(key_node, value_node)]), anchor: None, range });
            }
        }
        let (bracket, kind) = if is_map { ("}", Kind::FlowMapEnd) } else { ("]", Kind::FlowSeqEnd) };
        let (mut value_end, mut rest) = (offset, end.get(1..).unwrap_or_default());
        match end.first() {
            Some(last) if last.kind == kind => value_end = last.offset + last.source.len(),
            last => {
                let name = if is_map { "Flow map" } else { "Flow sequence" };
                let message = if at_root {
                    format!("{name} must end with a {bracket}")
                } else {
                    format!("{name} in block collection must be sufficiently indented and end with a {bracket}")
                };
                self.fail(offset, message);
                if last.is_some_and(|last| last.source.len() != 1) {
                    rest = end;
                }
            }
        }
        let all = self.end(Some(rest), value_end, true).1;
        let content = if is_map { Content::Map(pairs) } else { Content::List(values) };
        (content, [node.offset, value_end, all])
    }

    fn flow_scalar(&mut self, offset: usize, kind: Kind, source: &[u16]) -> String {
        let value = match kind {
            Kind::SingleQuoted => {
                if source.len() == 1 || source.last() != Some(&u16::from(b'\'')) {
                    self.fail(offset + source.len(), "Missing closing 'quote");
                }
                let text = unfold(source.get(1..source.len() - 1).unwrap_or_default());
                return String::from_utf16_lossy(&text).replace("''", "'");
            }
            Kind::DoubleQuoted => self.double_quoted(offset, source),
            _ => {
                let bad = match at(source, 0) {
                    Some('\t') => Some("a tab character".into()),
                    Some(',') => Some("flow indicator character ,".into()),
                    Some('%') => Some("directive indicator character %".into()),
                    Some(c @ ('|' | '>')) => Some(format!("block scalar indicator {c}")),
                    Some(c @ ('@' | '`')) => Some(format!("reserved character {c}")),
                    _ => None,
                };
                if let Some(bad) = bad {
                    self.fail(offset, format!("Plain value cannot start with {bad}"));
                }
                unfold(source)
            }
        };
        String::from_utf16_lossy(&value)
    }

    fn double_quoted(&mut self, offset: usize, source: &[u16]) -> Vec<u16> {
        let mut out = Vec::new();
        let is_space = |i: usize| matches!(at(source, i), Some(' ' | '\t'));
        let is_crlf = |i: usize| at(source, i) == Some('\r') && at(source, i + 1) == Some('\n');
        let last = source.len() - 1;
        let mut i = 1;
        while i < last {
            match at(source, i) {
                Some('\r') if is_crlf(i) => {}
                Some('\n') => {
                    // One line break becomes a space, more become one less.
                    let mut breaks = 0;
                    while matches!(at(source, i + 1), Some(' ' | '\t' | '\n')) || is_crlf(i + 1) {
                        i += 1;
                        breaks += usize::from(at(source, i) == Some('\n'));
                    }
                    out.extend(if breaks == 0 { vec![0x20] } else { vec![0x0a; breaks] });
                }
                Some('\\') => {
                    i += 1;
                    let next = at(source, i);
                    let escaped = match next {
                        Some('0') => Some('\0'),
                        Some('a') => Some('\x07'),
                        Some('b') => Some('\x08'),
                        Some('e') => Some('\x1b'),
                        Some('f') => Some('\x0c'),
                        Some('n') => Some('\n'),
                        Some('r') => Some('\r'),
                        Some('t' | '\t') => Some('\t'),
                        Some('v') => Some('\x0b'),
                        Some('N') => Some('\u{85}'),
                        Some('_') => Some('\u{a0}'),
                        Some('L') => Some('\u{2028}'),
                        Some('P') => Some('\u{2029}'),
                        Some(c @ (' ' | '"' | '/' | '\\')) => Some(c),
                        _ => None,
                    };
                    let digits = match next {
                        Some('x') => 2,
                        Some('u') => 4,
                        Some('U') => 8,
                        _ => 0,
                    };
                    if let Some(c) = escaped {
                        out.push(c as u16);
                    } else if next == Some('\n') || is_crlf(i) {
                        if next == Some('\r') {
                            i += 1;
                        }
                        while is_space(i + 1) {
                            i += 1;
                        }
                    } else if digits > 0 {
                        let code = source.get(i + 1..i + 1 + digits).map(String::from_utf16_lossy);
                        let code = code.filter(|code| code.chars().all(|c| c.is_ascii_hexdigit()));
                        match code.and_then(|code| u32::from_str_radix(&code, 16).ok()) {
                            Some(unit @ 0..=0xffff) => out.push(unit as u16),
                            Some(code) if char::from_u32(code).is_some() => {
                                let c = char::from_u32(code).unwrap_or_default();
                                out.extend(c.encode_utf16(&mut [0; 2]).iter());
                            }
                            _ => {
                                let raw = &source[i - 1..source.len().min(i + 1 + digits)];
                                self.bad_escape(offset + i - 1, raw, &mut out);
                            }
                        }
                        i += digits;
                    } else {
                        let raw = &source[i - 1..source.len().min(i + 1)];
                        self.bad_escape(offset + i - 1, raw, &mut out);
                    }
                }
                Some(' ' | '\t') => {
                    let from = i;
                    while is_space(i + 1) {
                        i += 1;
                    }
                    if at(source, i + 1) != Some('\n') && !is_crlf(i + 1) {
                        out.extend(&source[from..=i]);
                    }
                }
                _ => out.push(source[i]),
            }
            i += 1;
        }
        if source.len() == 1 || source.last() != Some(&u16::from(b'"')) {
            self.fail(offset + source.len(), "Missing closing \"quote");
        }
        out
    }

    fn bad_escape(&mut self, offset: usize, raw: &[u16], out: &mut Vec<u16>) {
        self.fail(offset, format!("Invalid escape sequence {}", String::from_utf16_lossy(raw)));
        out.extend(raw);
    }

    /// The text of a block scalar, and where it ends.
    fn block_scalar(&mut self, node: &Node, props: &[(Token, Option<String>)], source: &[u16]) -> (String, usize) {
        let header = self.block_header(node.offset, props);
        let end = node.offset + header.length + source.len();
        // Each line as its indentation and the rest.
        let lines: Vec<(usize, &[u16])> = match source {
            [] => Vec::new(),
            _ => source
                .split(|unit| *unit == u16::from(b'\n'))
                .map(|line| line.split_at(line.iter().take_while(|unit| **unit == 0x20).count()))
                .map(|(indent, rest)| (indent.len(), rest))
                .collect(),
        };
        let is_empty = |line: &(usize, &[u16])| matches!(line.1, [] | [0x0d]);
        let mut count = lines.iter().rposition(|line| !is_empty(line)).map_or(0, |i| i + 1);
        if count == 0 {
            let breaks = if header.chomp == Some('+') && !lines.is_empty() { (lines.len() - 1).max(1) } else { 0 };
            return ("\n".repeat(breaks), end);
        }
        let mut trim = node.indent + header.indent;
        let mut offset = node.offset + header.length;
        let first = lines.iter().position(|line| !is_empty(line)).unwrap_or(0);
        for (indent, rest) in &lines[..first] {
            if header.indent == 0 {
                trim = trim.max(*indent);
            }
            offset += indent + rest.len() + 1;
        }
        let indent = lines[first].0;
        if indent < trim {
            let message = "Block scalars with more-indented leading empty lines must use an explicit indentation \
                           indicator";
            self.fail(offset + indent, message);
        }
        if header.indent == 0 {
            trim = indent;
        }
        if trim == 0 && !self.at_root {
            self.fail(offset, "Block scalar values in collections must be indented");
        }
        // Empty lines at the end are content if they are more indented.
        count = lines.iter().rposition(|line| line.0 > trim).map_or(count, |i| count.max(i + 1));

        let mut value: Vec<u16> = Vec::new();
        let spaces = |n: usize| std::iter::repeat_n(0x20, n);
        for (indent, _) in &lines[..first] {
            value.extend(spaces(indent.saturating_sub(trim)));
            value.push(0x0a);
        }
        let mut sep = "";
        let mut was_more_indented = false;
        for (indent, rest) in &lines[first..count] {
            offset += indent + rest.len() + 1;
            let crlf = rest.last() == Some(&0x0d);
            let rest = if crlf { &rest[..rest.len() - 1] } else { rest };
            let more = indent.saturating_sub(trim);
            if !rest.is_empty() && *indent < trim {
                let what = if header.indent > 0 { "explicit indentation indicator" } else { "first line" };
                let message = format!("Block scalar lines must not be less indented than their {what}");
                self.fail(offset - rest.len() - if crlf { 2 } else { 1 }, message);
            }
            if header.is_literal {
                value.extend(sep.encode_utf16());
                value.extend(spaces(more));
                value.extend(rest);
                sep = "\n";
            } else if more > 0 || rest.first() == Some(&0x09) {
                if sep == " " {
                    sep = "\n";
                } else if !was_more_indented && sep == "\n" {
                    sep = "\n\n";
                }
                value.extend(sep.encode_utf16());
                value.extend(spaces(more));
                value.extend(rest);
                sep = "\n";
                was_more_indented = true;
            } else if rest.is_empty() {
                if sep == "\n" {
                    value.push(0x0a);
                } else {
                    sep = "\n";
                }
            } else {
                value.extend(sep.encode_utf16());
                value.extend(rest);
                sep = " ";
                was_more_indented = false;
            }
        }
        match header.chomp {
            Some('-') => {}
            Some(_) => {
                for (indent, _) in &lines[count..] {
                    value.push(0x0a);
                    value.extend(spaces(indent.saturating_sub(trim)));
                }
                if value.last() != Some(&0x0a) {
                    value.push(0x0a);
                }
            }
            None => value.push(0x0a),
        }
        (String::from_utf16_lossy(&value), end)
    }

    fn block_header(&mut self, offset: usize, props: &[(Token, Option<String>)]) -> Header {
        let mut header = Header { is_literal: true, indent: 0, chomp: None, length: 0 };
        let Some(((first, _), props)) = props.split_first() else { return header };
        header.is_literal = at(first.source, 0) == Some('|');
        header.length = first.source.len();
        let mut extra = None;
        for i in 1..first.source.len() {
            match at(first.source, i) {
                Some(c @ ('-' | '+')) if header.chomp.is_none() => header.chomp = Some(c),
                Some(c @ '1'..='9') if header.indent == 0 => header.indent = c as usize - '0' as usize,
                _ => extra = extra.or(Some(offset + i)),
            }
        }
        if let Some(at) = extra {
            let source = String::from_utf16_lossy(first.source);
            self.fail(at, format!("Block scalar header includes extra characters: {source}"));
        }
        let mut has_space = false;
        for (token, message) in props {
            header.length += token.source.len();
            match (message, token.kind) {
                (Some(message), _) => self.fail_at(token, message.clone()),
                (None, Kind::Space) => has_space = true,
                (None, Kind::Comment) if !has_space => self.fail_at(token, SPACE_BEFORE_COMMENT),
                _ => {}
            }
        }
        header
    }
}

struct Header {
    is_literal: bool,
    /// Zero if it is not given.
    indent: usize,
    chomp: Option<char>,
    length: usize,
}

fn includes(pairs: &Pairs, key: &Value) -> bool {
    let Content::Scalar { meaning, text, .. } = &key.content else { return false };
    let is_same = |other: &Value| match &other.content {
        Content::Scalar { meaning: Meaning::Text, text: other, .. } => *meaning == Meaning::Text && other == text,
        Content::Scalar { meaning: other, .. } => other == meaning,
        _ => false,
    };
    pairs.iter().any(|(other, _)| is_same(other))
}

/// What a text stands for: anything, or only what the tag allows.
pub fn meaning(text: &str, tag: Option<&str>) -> Meaning {
    let is = |wanted: &str| tag.is_none_or(|tag| tag == wanted);
    let radix = |digits: &str, radix: u32| {
        digits.chars().filter_map(|c| c.to_digit(radix)).fold(0.0, |n, d| n * f64::from(radix) + f64::from(d))
    };
    match text {
        "" | "~" | "null" | "Null" | "NULL" if is("null") => Meaning::Null,
        "true" | "True" | "TRUE" if is("bool") => Meaning::Bool(true),
        "false" | "False" | "FALSE" if is("bool") => Meaning::Bool(false),
        ".nan" | ".NaN" | ".NAN" if is("float") => Meaning::Number(f64::NAN),
        ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" if is("float") => Meaning::Number(f64::INFINITY),
        "-.inf" | "-.Inf" | "-.INF" if is("float") => Meaning::Number(f64::NEG_INFINITY),
        t if is("int") && regex!(r"^0o[0-7]+$").is_match(t) => Meaning::Number(radix(&t[2..], 8)),
        t if is("int") && regex!(r"^0x[0-9a-fA-F]+$").is_match(t) => Meaning::Number(radix(&t[2..], 16)),
        t if is("int") && regex!(r"^[-+]?[0-9]+$").is_match(t) => Meaning::Number(js::parse_float(t)),
        t if is("float")
            && regex!(r"^[-+]?(?:\.[0-9]+|[0-9]+\.[0-9]*|(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)[eE][-+]?[0-9]+)$")
                .is_match(t) =>
        {
            Meaning::Number(js::parse_float(t))
        }
        _ => Meaning::Text,
    }
}

/// Joins the lines of a plain or single-quoted scalar.
fn unfold(source: &[u16]) -> Vec<u16> {
    let is_space = |unit: &u16| matches!(unit, 0x20 | 0x09);
    let trim_start = |line: &[u16]| line.iter().take_while(|unit| is_space(unit)).count();
    let mut lines: Vec<&[u16]> = source.split(|unit| *unit == u16::from(b'\n')).collect();
    let Some(last) = lines.pop().filter(|_| !lines.is_empty()) else { return source.to_vec() };
    let mut out = Vec::new();
    let mut sep = 0x20;
    for (i, line) in lines.into_iter().enumerate() {
        let line = line.strip_suffix(&[0x0d]).unwrap_or(line);
        let line = &line[..line.len() - line.iter().rev().take_while(|unit| is_space(unit)).count()];
        if i == 0 {
            out.extend(line);
            continue;
        }
        let line = &line[trim_start(line)..];
        if !line.is_empty() {
            out.push(sep);
            out.extend(line);
            sep = 0x20;
        } else if sep == 0x0a {
            out.push(sep);
        } else {
            sep = 0x0a;
        }
    }
    out.push(sep);
    out.extend(&last[trim_start(last)..]);
    out
}
