//! Picks parts out of a JSON text with a path, like `$.users[0].name`, `$..id` or `$.users[?(@.age > 30)]`.
//! It works on the text itself, so that numbers and names stay as they are written.

use bruno_lang::js;

use crate::work::document::pretty_json;

struct Node<'a> {
    raw: &'a str,
    shape: Shape<'a>,
}

enum Shape<'a> {
    Object(Vec<(String, Node<'a>)>),
    Array(Vec<Node<'a>>),
    Leaf,
}

impl<'a> Node<'a> {
    fn children(&self) -> Vec<&Node<'a>> {
        match &self.shape {
            Shape::Object(fields) => fields.iter().map(|(_, node)| node).collect(),
            Shape::Array(items) => items.iter().collect(),
            Shape::Leaf => Vec::new(),
        }
    }

    fn field(&self, name: &str) -> Option<&Node<'a>> {
        match &self.shape {
            // The last one of the same name counts, as in JavaScript.
            Shape::Object(fields) => fields.iter().rfind(|(key, _)| key == name).map(|(_, node)| node),
            _ => None,
        }
    }
}

/// Reads JSON that is known to be right.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&mut self) -> u8 {
        let rest = &self.text.as_bytes()[self.at..];
        self.at += rest.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(rest.len());
        self.text.as_bytes().get(self.at).copied().unwrap_or(0)
    }

    fn string(&mut self) -> String {
        let bytes = self.text.as_bytes();
        let start = self.at;
        self.at += 1;
        while self.at < bytes.len() && bytes[self.at] != b'"' {
            self.at += if bytes[self.at] == b'\\' { 2 } else { 1 };
        }
        self.at = (self.at + 1).min(bytes.len());
        serde_json::from_str(&self.text[start..self.at]).unwrap_or_default()
    }

    fn node(&mut self) -> Node<'a> {
        let first = self.peek();
        let start = self.at;
        let shape = match first {
            b'{' => {
                self.at += 1;
                let mut fields = Vec::new();
                while !matches!(self.peek(), b'}' | 0) {
                    let name = self.string();
                    self.peek();
                    self.at += 1;
                    fields.push((name, self.node()));
                    if self.peek() == b',' {
                        self.at += 1;
                    }
                }
                self.at += 1;
                Shape::Object(fields)
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                while !matches!(self.peek(), b']' | 0) {
                    items.push(self.node());
                    if self.peek() == b',' {
                        self.at += 1;
                    }
                }
                self.at += 1;
                Shape::Array(items)
            }
            b'"' => {
                self.string();
                Shape::Leaf
            }
            _ => {
                let rest = &self.text.as_bytes()[self.at..];
                let is_end = |c: &u8| matches!(c, b',' | b'}' | b']') || c.is_ascii_whitespace();
                self.at += rest.iter().position(is_end).unwrap_or(rest.len());
                Shape::Leaf
            }
        };
        self.at = self.at.min(self.text.len());
        Node { raw: &self.text[start..self.at], shape }
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Names(Vec<String>),
    Places(Vec<i64>),
    Range(Option<i64>, Option<i64>),
    All,
    /// Everything below, at any depth.
    Below,
    Where(Test),
}

#[derive(Debug, PartialEq)]
enum Test {
    Any(Vec<Test>),
    Every(Vec<Test>),
    Not(Box<Test>),
    Exists(Vec<Step>),
    Compare(Side, Sign, Side),
}

#[derive(Debug, PartialEq)]
enum Side {
    Path(Vec<Step>),
    /// A JSON text.
    Value(String),
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Sign {
    Equal,
    Unequal,
    Less,
    AtMost,
    More,
    AtLeast,
}

/// Reads a path.
struct Path<'a> {
    text: &'a str,
}

type Read<T> = Result<T, String>;

impl Path<'_> {
    fn eat(&mut self, token: &str) -> bool {
        match self.text.trim_start().strip_prefix(token) {
            Some(rest) => {
                self.text = rest;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, token: &str) -> Read<()> {
        if self.eat(token) {
            return Ok(());
        }
        let found: String = self.text.trim_start().chars().take(12).collect();
        Err(match found.is_empty() {
            true => format!("The path ends where a “{token}” is missing"),
            false => format!("There should be a “{token}” in front of “{found}”"),
        })
    }

    fn word(&mut self) -> Option<String> {
        let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '-');
        let end = self.text.find(|c| !is_part(c)).unwrap_or(self.text.len());
        let (word, rest) = self.text.split_at(end);
        self.text = rest;
        (!word.is_empty()).then(|| word.to_string())
    }

    fn number(&mut self) -> Option<i64> {
        let text = self.text.trim_start();
        let end = text.char_indices().find(|(at, c)| !(c.is_ascii_digit() || *at == 0 && *c == '-'));
        let (digits, rest) = text.split_at(end.map_or(text.len(), |(at, _)| at));
        let number = digits.parse().ok()?;
        self.text = rest;
        Some(number)
    }

    fn quoted(&mut self) -> Read<Option<String>> {
        let text = self.text.trim_start();
        let Some(quote) = text.chars().next().filter(|c| matches!(c, '"' | '\'')) else { return Ok(None) };
        let mut out = String::new();
        let mut rest = text[1..].char_indices();
        while let Some((at, c)) = rest.next() {
            match c {
                '\\' => out.extend(rest.next().map(|(_, c)| c)),
                c if c == quote => {
                    self.text = &text[at + 2..];
                    return Ok(Some(out));
                }
                c => out.push(c),
            }
        }
        Err("A text has no end".into())
    }

    /// `is_open` allows a name without a dot in front.
    fn steps(&mut self, mut is_open: bool) -> Read<Vec<Step>> {
        let mut steps = Vec::new();
        loop {
            if self.text.starts_with("..") {
                self.text = &self.text[2..];
                steps.push(Step::Below);
                is_open = true;
                continue;
            }
            if self.text.starts_with('[') {
                self.text = &self.text[1..];
                steps.push(self.bracket()?);
                self.expect("]")?;
            } else if is_open || self.text.starts_with('.') {
                self.text = self.text.strip_prefix('.').unwrap_or(self.text);
                if let Some(rest) = self.text.strip_prefix('*') {
                    self.text = rest;
                    steps.push(Step::All);
                } else {
                    let name = self.word().ok_or("A name is missing after a dot")?;
                    steps.push(Step::Names(vec![name]));
                }
            } else {
                return Ok(steps);
            }
            is_open = false;
        }
    }

    fn bracket(&mut self) -> Read<Step> {
        if self.eat("*") {
            return Ok(Step::All);
        }
        if self.eat("?") {
            let has_parentheses = self.eat("(");
            let test = self.any()?;
            if has_parentheses {
                self.expect(")")?;
            }
            return Ok(Step::Where(test));
        }
        if let Some(name) = self.quoted()? {
            let mut names = vec![name];
            while self.eat(",") {
                names.push(self.quoted()?.ok_or("There should be a name in quotes after the comma")?);
            }
            return Ok(Step::Names(names));
        }
        let first = self.number();
        if self.eat(":") {
            return Ok(Step::Range(first, self.number()));
        }
        let mut places = vec![first.ok_or("The brackets need a number, a name in quotes, a * or a filter")?];
        while self.eat(",") {
            places.push(self.number().ok_or("There should be a number after the comma")?);
        }
        Ok(Step::Places(places))
    }

    fn any(&mut self) -> Read<Test> {
        let mut tests = vec![self.every()?];
        while self.eat("||") {
            tests.push(self.every()?);
        }
        Ok(if tests.len() == 1 { tests.remove(0) } else { Test::Any(tests) })
    }

    fn every(&mut self) -> Read<Test> {
        let mut tests = vec![self.test()?];
        while self.eat("&&") {
            tests.push(self.test()?);
        }
        Ok(if tests.len() == 1 { tests.remove(0) } else { Test::Every(tests) })
    }

    fn test(&mut self) -> Read<Test> {
        if self.eat("!") {
            return Ok(Test::Not(Box::new(self.test()?)));
        }
        if self.eat("(") {
            let test = self.any()?;
            self.expect(")")?;
            return Ok(test);
        }
        let left = self.side()?;
        let signs = [
            ("===", Sign::Equal),
            ("!==", Sign::Unequal),
            ("==", Sign::Equal),
            ("!=", Sign::Unequal),
            ("<=", Sign::AtMost),
            (">=", Sign::AtLeast),
            ("<", Sign::Less),
            (">", Sign::More),
        ];
        match (signs.into_iter().find(|(token, _)| self.eat(token)), left) {
            (Some((_, sign)), left) => Ok(Test::Compare(left, sign, self.side()?)),
            (None, Side::Path(steps)) => Ok(Test::Exists(steps)),
            (None, Side::Value(_)) => Err("A filter compares something, like @.age > 30".into()),
        }
    }

    fn side(&mut self) -> Read<Side> {
        if self.eat("@") {
            return Ok(Side::Path(self.steps(false)?));
        }
        if let Some(text) = self.quoted()? {
            return Ok(Side::Value(js::quote(&text)));
        }
        let text = self.text.trim_start();
        let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+');
        let (value, rest) = text.split_at(text.find(|c| !is_part(c)).unwrap_or(text.len()));
        self.text = rest;
        if serde_json::from_str::<serde_json::Value>(value).is_err() {
            return Err(format!("“{value}” is no value. Texts need quotes."));
        }
        Ok(Side::Value(value.into()))
    }
}

fn walk<'a, 'n>(nodes: Vec<&'n Node<'a>>, steps: &[Step]) -> Vec<&'n Node<'a>> {
    let mut nodes = nodes;
    for step in steps {
        nodes = nodes.into_iter().flat_map(|node| take(node, step)).collect();
    }
    nodes
}

fn take<'a, 'n>(node: &'n Node<'a>, step: &Step) -> Vec<&'n Node<'a>> {
    let items = match &node.shape {
        Shape::Array(items) => items.as_slice(),
        _ => &[],
    };
    let place = |n: i64| if n < 0 { n + items.len() as i64 } else { n };
    match step {
        Step::Names(names) => names.iter().filter_map(|name| node.field(name)).collect(),
        Step::Places(places) => places.iter().filter_map(|n| items.get(usize::try_from(place(*n)).ok()?)).collect(),
        Step::Range(from, to) => {
            let (from, to) = (place(from.unwrap_or(0)), place(to.unwrap_or(i64::MAX)));
            let inside = |(n, _): &(usize, _)| (from..to).contains(&(*n as i64));
            items.iter().enumerate().filter(inside).map(|(_, node)| node).collect()
        }
        Step::All => node.children(),
        Step::Below => {
            let mut all = vec![node];
            node.children().into_iter().for_each(|child| all.extend(take(child, step)));
            all
        }
        Step::Where(test) => node.children().into_iter().filter(|child| holds(child, test)).collect(),
    }
}

fn holds(node: &Node, test: &Test) -> bool {
    match test {
        Test::Any(tests) => tests.iter().any(|test| holds(node, test)),
        Test::Every(tests) => tests.iter().all(|test| holds(node, test)),
        Test::Not(test) => !holds(node, test),
        Test::Exists(steps) => !walk(vec![node], steps).is_empty(),
        Test::Compare(left, sign, right) => compare(raw(node, left), *sign, raw(node, right)),
    }
}

fn raw<'t>(node: &'t Node, side: &'t Side) -> Option<&'t str> {
    match side {
        Side::Path(steps) => walk(vec![node], steps).first().map(|node| node.raw),
        Side::Value(value) => Some(value),
    }
}

fn compare(left: Option<&str>, sign: Sign, right: Option<&str>) -> bool {
    use serde_json::Value;
    let read = |raw: Option<&str>| raw.and_then(|raw| serde_json::from_str::<Value>(raw).ok());
    let (left, right) = (read(left), read(right));
    let order = match (&left, &right) {
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.as_f64().partial_cmp(&b.as_f64()),
        (Some(Value::String(a)), Some(Value::String(b))) => Some(a.cmp(b)),
        _ => None,
    };
    match (sign, order) {
        (Sign::Equal, Some(order)) => order.is_eq(),
        (Sign::Unequal, Some(order)) => order.is_ne(),
        (Sign::Equal, None) => left == right,
        (Sign::Unequal, None) => left != right,
        (Sign::Less, order) => order.is_some_and(|order| order.is_lt()),
        (Sign::AtMost, order) => order.is_some_and(|order| order.is_le()),
        (Sign::More, order) => order.is_some_and(|order| order.is_gt()),
        (Sign::AtLeast, order) => order.is_some_and(|order| order.is_ge()),
    }
}

/// What a path finds, as JSON. A path that can find several things gives a list.
pub fn select(json: &str, path: &str) -> Result<String, String> {
    if pretty_json(json).is_none() {
        return Err("The body is no JSON".into());
    }
    let mut path = Path { text: path.trim() };
    let has_root = path.eat("$");
    let steps = path.steps(!has_root)?;
    if !path.text.trim().is_empty() {
        return Err(format!("“{}” is not understood here", path.text.trim()));
    }
    let root = Reader { text: json, at: 0 }.node();
    let found = walk(vec![&root], &steps);
    let is_single = steps.iter().all(|step| match step {
        Step::Names(names) => names.len() == 1,
        Step::Places(places) => places.len() == 1,
        _ => false,
    });
    let text = match (is_single, found.first()) {
        (true, None) => return Err("Nothing is there".into()),
        (true, Some(node)) => node.raw.to_string(),
        (false, _) => format!("[{}]", found.iter().map(|node| node.raw).collect::<Vec<_>>().join(",")),
    };
    pretty_json(&text).ok_or_else(|| "The body is no JSON".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = r#"{
        "books": [
            {"id": 12345678901234567890, "title": "A", "price": 8.950, "tags": ["x", "y"]},
            {"id": 2, "title": "B \"b\"", "price": 12, "sold": true},
            {"id": 3, "title": "C", "price": 20, "tags": []}
        ],
        "odd name": {"id": 7}, "empty": null
    }"#;

    fn found(path: &str) -> String {
        select(SHOP, path).unwrap_or_else(|e| format!("! {e}")).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn paths_find_things() {
        for (path, wanted) in [
            ("$.books[0].id", "12345678901234567890"),
            ("books[0].price", "8.950"),
            ("$['odd name'].id", "7"),
            ("$.books[-1].title", r#""C""#),
            ("$.books[*].id", "[ 12345678901234567890, 2, 3 ]"),
            ("$.books[1:].id", "[ 2, 3 ]"),
            ("$.books[:-2].id", "[ 12345678901234567890 ]"),
            ("$.books[0,2].id", "[ 12345678901234567890, 3 ]"),
            ("$.books[1]['id','title']", r#"[ 2, "B \"b\"" ]"#),
            ("$..id", "[ 12345678901234567890, 2, 3, 7 ]"),
            ("$.books[0]..*", r#"[ 12345678901234567890, "A", 8.950, [ "x", "y" ], "x", "y" ]"#),
            ("$.empty", "null"),
            ("$.books[?(@.price > 10)].id", "[ 2, 3 ]"),
            ("$.books[?(@.price > 10 && !@.sold)].id", "[ 3 ]"),
            ("$.books[?(@.title == 'A' || @.sold === true)].id", "[ 12345678901234567890, 2 ]"),
            ("$.books[?@.tags[0] == \"x\"].title", r#"[ "A" ]"#),
            ("$.books[?(@.sold != true)].id", "[ 12345678901234567890, 3 ]"),
            ("$.nothing[*]", "[]"),
        ] {
            assert_eq!(found(path), wanted, "{path}");
        }
        assert_eq!(select(" [1] ", "$").unwrap(), "[\n  1\n]");
    }

    #[test]
    fn mistakes_are_explained() {
        for (path, wanted) in [
            ("$.nothing", "Nothing is there"),
            ("$.books[", "The brackets need a number"),
            ("$.books[0", "a “]” is missing"),
            ("$.", "A name is missing"),
            ("$.a b", "“b” is not understood here"),
            ("$.books[?(@.id == x)]", "“x” is no value"),
            ("$.books[?(1)]", "A filter compares something"),
            ("$['a", "A text has no end"),
        ] {
            let trouble = select(SHOP, path).unwrap_err();
            assert!(trouble.contains(wanted), "{path}: {trouble}");
        }
        assert_eq!(select("oops", "$").unwrap_err(), "The body is no JSON");
    }
}
