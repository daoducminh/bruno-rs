//! Reads YAML like the `yaml` npm package, errors included, and writes single values like it.

mod compose;
mod lexer;
mod tree;
mod write;

use std::collections::HashMap;

use bruno_lang::js;
use serde_json::{Map, Value};

use compose::{Content, Meaning, Problem};
pub use write::{key, value};

/// How often anchored values may be repeated.
const MAX_ALIASES: u64 = 100;

/// The value of the only document in `text`.
pub fn parse(text: &str) -> Result<Value, String> {
    let text: Vec<u16> = text.encode_utf16().collect();
    let (nodes, lines) = tree::parse(&text)?;
    let (document, problem) = compose::compose(&nodes, text.len());
    if let Some(problem) = problem {
        return Err(describe(&text, &lines, &problem));
    }
    let value = document.map_or(Ok(Value::Null), |document| Reader::default().value(&document));
    value.map(js::normalize)
}

/// Where the code of a script starts in a request, folder or collection file: its line, counted
/// from 1. Works for files with errors too.
pub fn script_line(text: &str, kind: &str) -> Option<usize> {
    let text: Vec<u16> = text.encode_utf16().collect();
    let (nodes, lines) = tree::parse(&text).ok()?;
    let document = compose::compose(&nodes, text.len()).0?;
    ["runtime", "request"].iter().find_map(|part| {
        let Content::List(scripts) = &document.get(part)?.get("scripts")?.content else { return None };
        let is_wanted = |script: &&compose::Value| {
            let kind_of = script.get("type").map(|value| &value.content);
            matches!(kind_of, Some(Content::Scalar { meaning: Meaning::Text, text, .. }) if text == kind)
        };
        let code = scripts.iter().filter(is_wanted).find_map(|script| script.get("code"))?;
        Some(position(&lines, code.range[0]).0)
    })
}

/// The line and column of an offset, both counted from 1.
fn position(lines: &[usize], offset: usize) -> (usize, usize) {
    let line = lines.partition_point(|start| *start <= offset);
    (line, offset - lines[line - 1] + 1)
}

/// The message with its place, and that line with a mark under it.
fn describe(text: &[u16], lines: &[usize], problem: &Problem) -> String {
    const DOTS: u16 = 0x2026;
    let (line, column) = position(lines, problem.start);
    let source = |line: usize| &text[lines[line - 1]..lines.get(line).copied().unwrap_or(text.len())];
    let message = format!("{} at line {line}, column {column}", problem.message);

    let mut shown = source(line);
    while let Some((0x0a | 0x0d, rest)) = shown.split_last() {
        shown = rest;
    }
    let mut shown = shown.to_vec();
    let mut before = column - 1;
    // At most 80 characters, with the place near the middle.
    if before >= 60 && shown.len() > 80 {
        let from = (before - 39).min(shown.len() - 79);
        shown.splice(..from, [DOTS]);
        before -= from - 1;
    }
    let shorten = |line: &mut Vec<u16>, end: &[u16]| {
        if line.len() > 80 {
            line.truncate(79);
            line.extend(end);
        }
    };
    shorten(&mut shown, &[DOTS]);
    if line > 1 && shown.iter().take(before).all(|unit| *unit == 0x20) {
        let mut previous = source(line - 1).to_vec();
        shorten(&mut previous, &[DOTS, 0x0a]);
        shown.splice(..0, previous);
    }
    if shown.iter().all(|unit| *unit == 0x20) {
        return message;
    }
    let length = match position(lines, problem.end) {
        (end, to) if end == line && to > column => (to - column).min(80_usize.saturating_sub(before)).max(1),
        _ => 1,
    };
    let (shown, before, mark) = (String::from_utf16_lossy(&shown), " ".repeat(before), "^".repeat(length));
    format!("{message}:\n\n{shown}\n{before}{mark}\n")
}

/// A value that aliases can stand for.
struct Anchored<'a> {
    node: &'a compose::Value,
    /// Missing while its own parts are being read.
    value: Option<Value>,
    used: u64,
    /// The most values that an alias inside of it stands for.
    aliases: u64,
}

/// Turns what was read into plain values.
#[derive(Default)]
struct Reader<'a> {
    anchored: HashMap<usize, Anchored<'a>>,
}

impl<'a> Reader<'a> {
    fn value(&mut self, node: &'a compose::Value) -> Result<Value, String> {
        if let Some(anchor) = &node.anchor {
            self.anchored.insert(anchor.id, Anchored { node, value: None, used: 1, aliases: 0 });
        }
        let value = match &node.content {
            Content::Scalar { meaning, text, .. } => match meaning {
                Meaning::Null => Value::Null,
                Meaning::Bool(b) => (*b).into(),
                Meaning::Number(n) if n.is_finite() => js::num(*n),
                // JSON has no such numbers. Bruno turns them into text wherever it reads them.
                Meaning::Number(n) => js::number_to_string(*n).into(),
                Meaning::Text => text.as_str().into(),
            },
            Content::Alias { name, source } => self.alias(name, *source)?,
            Content::List(items) => items.iter().map(|item| self.value(item)).collect::<Result<_, _>>()?,
            Content::Map(pairs) => {
                let mut map = Map::new();
                for (key, value) in pairs {
                    let key = match (self.value(key)?, &key.content) {
                        (Value::Null, _) => String::new(),
                        (Value::Array(_) | Value::Object(_), _) => write::flow(key),
                        (value, _) => js::to_string(&value),
                    };
                    let value = value.as_ref().map_or(Ok(Value::Null), |value| self.value(value))?;
                    map.insert(key, value);
                }
                Value::Object(map)
            }
        };
        if let Some(anchored) = node.anchor.as_ref().and_then(|anchor| self.anchored.get_mut(&anchor.id)) {
            anchored.value = Some(value.clone());
        }
        Ok(value)
    }

    fn alias(&mut self, name: &str, source: Option<usize>) -> Result<Value, String> {
        let Some((id, node, known)) = source.and_then(|id| self.anchored.get(&id).map(|a| (id, a.node, a.aliases)))
        else {
            return Err(format!("Unresolved alias (the anchor must be set before the alias): {name}"));
        };
        let aliases = if known == 0 { self.count(node) } else { known };
        let Some(anchored) = self.anchored.get_mut(&id) else { return Ok(Value::Null) };
        anchored.used += 1;
        anchored.aliases = aliases;
        if anchored.used * aliases > MAX_ALIASES {
            return Err("Excessive alias count indicates a resource exhaustion attack".into());
        }
        anchored.value.clone().ok_or_else(|| format!("The alias {name} is inside of the value that it stands for"))
    }

    fn count(&self, node: &compose::Value) -> u64 {
        match &node.content {
            Content::Alias { source, .. } => {
                source.and_then(|id| self.anchored.get(&id)).map_or(0, |source| source.used * source.aliases)
            }
            Content::List(items) => items.iter().map(|item| self.count(item)).max().unwrap_or(0),
            Content::Map(pairs) => pairs
                .iter()
                .map(|(key, value)| self.count(key).max(value.as_ref().map_or(1, |value| self.count(value))))
                .max()
                .unwrap_or(0),
            Content::Scalar { .. } => 1,
        }
    }
}
