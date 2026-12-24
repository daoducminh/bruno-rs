//! A small PEG engine with the matching rules and the failure messages of
//! ohm-js 16, which the original parsers are written in. Running the same
//! grammar text through it keeps both what is accepted and how a syntax error
//! reads identical to the original.

use std::collections::HashMap;
use std::rc::Rc;

enum Expr {
    Any,
    End,
    /// One control or space character (`"\u0000".." "`).
    Space,
    Digit,
    Lower,
    Upper,
    OtherLetter,
    Terminal(Vec<char>, String),
    Apply(usize),
    Alt(Vec<Expr>),
    Seq(Vec<Expr>),
    Iter {
        expr: Box<Expr>,
        min: usize,
        max: usize,
        op: char,
        arity: usize,
    },
    Not(Box<Expr>),
}

struct Rule {
    name: String,
    description: Option<&'static str>,
    syntactic: bool,
    body: Expr,
    arity: usize,
}

pub struct Grammar {
    rules: Vec<Rule>,
    start: usize,
    spaces: usize,
}

/// A node of the parse tree. `start..end` are character offsets.
#[derive(Clone, Debug)]
pub struct Node {
    kind: Kind,
    pub start: usize,
    pub end: usize,
    children: Vec<Node>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Terminal,
    Iter,
    Rule(usize),
}

/// A successful parse: the tree plus what is needed to read it.
pub struct Match<'g> {
    grammar: &'g Grammar,
    input: Vec<char>,
    pub root: Node,
}

impl Match<'_> {
    /// `node.sourceString`
    pub fn text(&self, n: &Node) -> String {
        self.input[n.start..n.end].iter().collect()
    }

    pub fn name(&self, n: &Node) -> &str {
        match n.kind {
            Kind::Rule(i) => &self.grammar.rules[i].name,
            _ => "",
        }
    }

    /// The nearest nodes named `name` below `n`, looking through repetition
    /// and through the wrapper rules that only pick an alternative.
    pub fn all<'n>(&self, n: &'n Node, name: &str) -> Vec<&'n Node> {
        let mut out = Vec::new();
        for c in &n.children {
            if self.name(c) == name {
                out.push(c);
            } else if c.kind == Kind::Iter {
                out.extend(self.all(c, name));
            }
        }
        out
    }

    pub fn find<'n>(&self, n: &'n Node, name: &str) -> Option<&'n Node> {
        self.all(n, name).into_iter().next()
    }

    /// The first child that is itself a rule.
    pub fn only<'n>(&self, n: &'n Node) -> Option<&'n Node> {
        n.children.iter().find(|c| matches!(c.kind, Kind::Rule(_)))
    }

    pub fn rules<'n>(&self, n: &'n Node) -> Vec<&'n Node> {
        let mut out = Vec::new();
        for c in &n.children {
            match c.kind {
                Kind::Rule(_) => out.push(c),
                Kind::Iter => out.extend(self.rules(c)),
                Kind::Terminal => {}
            }
        }
        out
    }

    pub fn nth_text(&self, n: &Node, i: usize) -> String {
        n.children.get(i).map(|c| self.text(c)).unwrap_or_default()
    }
}

// ---------------------------------------------------------------- grammar text

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Sym(char),
}

fn tokenize(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        match c[i] {
            ch if ch.is_whitespace() => i += 1,
            '/' if c.get(i + 1) == Some(&'/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '"' => {
                let mut s = String::new();
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        i += 1;
                        s.push(match c[i] {
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            other => other,
                        });
                    } else {
                        s.push(c[i]);
                    }
                    i += 1;
                }
                i += 1;
                out.push(Tok::Str(s));
            }
            ch if ch.is_alphanumeric() || ch == '_' => {
                let start = i;
                while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                    i += 1;
                }
                out.push(Tok::Ident(c[start..i].iter().collect()));
            }
            ch => {
                out.push(Tok::Sym(ch));
                i += 1;
            }
        }
    }
    out
}

struct GrammarParser {
    toks: Vec<Tok>,
    pos: usize,
    names: HashMap<String, usize>,
}

impl GrammarParser {
    fn is_sym(&self, at: usize, c: char) -> bool {
        self.toks.get(at) == Some(&Tok::Sym(c))
    }

    fn alt(&mut self) -> Expr {
        let mut terms = vec![self.seq()];
        while self.is_sym(self.pos, '|') {
            self.pos += 1;
            terms.push(self.seq());
        }
        if terms.len() == 1 {
            terms.remove(0)
        } else {
            Expr::Alt(terms)
        }
    }

    fn seq(&mut self) -> Expr {
        let mut factors = Vec::new();
        while let Some(tok) = self.toks.get(self.pos) {
            let stop = match tok {
                Tok::Sym(c) => matches!(c, '|' | ')' | '}'),
                Tok::Ident(_) => self.is_sym(self.pos + 1, '='),
                Tok::Str(_) => false,
            };
            if stop {
                break;
            }
            factors.push(self.factor());
        }
        if factors.len() == 1 {
            factors.remove(0)
        } else {
            Expr::Seq(factors)
        }
    }

    fn factor(&mut self) -> Expr {
        if self.is_sym(self.pos, '~') {
            self.pos += 1;
            return Expr::Not(Box::new(self.factor()));
        }
        let tok = self.toks[self.pos].clone();
        self.pos += 1;
        let base = match tok {
            Tok::Str(s) => Expr::Terminal(s.chars().collect(), s),
            Tok::Ident(name) if name == "any" => Expr::Any,
            Tok::Ident(name) => match self.names.get(&name) {
                Some(i) => Expr::Apply(*i),
                None => panic!("grammar refers to unknown rule {name}"), // INFALLIBLE: grammars are compiled in and covered by tests
            },
            Tok::Sym(_) => {
                let e = self.alt();
                self.pos += 1; // ')'
                e
            }
        };
        let (min, max) = match self.toks.get(self.pos) {
            Some(Tok::Sym('*')) => (0, usize::MAX),
            Some(Tok::Sym('+')) => (1, usize::MAX),
            Some(Tok::Sym('?')) => (0, 1),
            _ => return base,
        };
        let Some(Tok::Sym(op)) = self.toks.get(self.pos).cloned() else { return base };
        self.pos += 1;
        Expr::Iter { expr: Box::new(base), min, max, op, arity: 0 }
    }
}

fn arity(e: &Expr) -> usize {
    match e {
        Expr::Alt(t) => t.first().map_or(0, arity),
        Expr::Seq(f) => f.iter().map(arity).sum(),
        Expr::Iter { expr, .. } => arity(expr),
        Expr::Not(_) => 0,
        _ => 1,
    }
}

fn set_arity(e: &mut Expr) {
    match e {
        Expr::Alt(v) | Expr::Seq(v) => v.iter_mut().for_each(set_arity),
        Expr::Not(inner) => set_arity(inner),
        Expr::Iter { expr, arity: a, .. } => {
            set_arity(expr);
            *a = arity(expr);
        }
        _ => {}
    }
}

impl Grammar {
    /// Reads a grammar written in ohm's notation. The first rule is the start.
    pub fn new(src: &str) -> Grammar {
        let toks = tokenize(src);
        let builtins: Vec<(&str, Option<&'static str>, Expr)> = vec![
            ("space", Some("a space"), Expr::Space),
            ("spaces", None, Expr::Iter { expr: Box::new(Expr::Apply(0)), min: 0, max: usize::MAX, op: '*', arity: 1 }),
            ("digit", Some("a digit"), Expr::Digit),
            ("lower", Some("a lowercase letter"), Expr::Lower),
            ("upper", Some("an uppercase letter"), Expr::Upper),
            ("unicodeLtmo", Some("a Unicode character in Lt, Lm, or Lo"), Expr::OtherLetter),
            ("letter", Some("a letter"), Expr::Alt(vec![Expr::Apply(3), Expr::Apply(4), Expr::Apply(5)])),
            ("alnum", Some("an alpha-numeric character"), Expr::Alt(vec![Expr::Apply(6), Expr::Apply(2)])),
        ];
        let mut names: HashMap<String, usize> = HashMap::new();
        let mut rules: Vec<Rule> = Vec::new();
        for (name, description, body) in builtins {
            names.insert(name.into(), rules.len());
            rules.push(Rule { name: name.into(), description, syntactic: false, arity: arity(&body), body });
        }
        let start = rules.len();
        let mut order = Vec::new();
        for (i, tok) in toks.iter().enumerate() {
            if let (Tok::Ident(name), Some(Tok::Sym('='))) = (tok, toks.get(i + 1)) {
                names.insert(name.clone(), start + order.len());
                order.push((name.clone(), i + 2));
            }
        }
        let mut p = GrammarParser { toks, pos: 0, names };
        for (name, at) in order {
            p.pos = at;
            let mut body = p.alt();
            set_arity(&mut body);
            rules.push(Rule {
                syntactic: name.starts_with(char::is_uppercase),
                description: None,
                arity: arity(&body),
                name,
                body,
            });
        }
        Grammar { rules, start, spaces: 1 }
    }

    /// Matches `input`, or returns ohm's `match.message`.
    pub fn parse(&self, input: &str) -> Result<Match<'_>, String> {
        let input: Vec<char> = input.chars().collect();
        let mut s = State::new(self, &input, None);
        if s.run() {
            let root = s.nodes.swap_remove(0);
            drop(s);
            return Ok(Match { grammar: self, input, root });
        }
        // Second pass: collect what was expected at the furthest failure.
        let pos = s.rightmost.unwrap_or(0);
        let mut s = State::new(self, &input, Some(pos));
        s.run();
        let expected: Vec<String> = s.recorded.iter().filter(|f| !f.fluffy).map(|f| f.failure.display()).collect();
        Err(line_and_column_message(&input, pos) + "Expected " + &join_expected(&expected))
    }
}

// -------------------------------------------------------------------- matching

#[derive(Clone, PartialEq)]
struct Failure {
    text: Rc<str>,
    string: bool,
}

impl Failure {
    fn display(&self) -> String {
        if self.string {
            crate::js::quote(&self.text)
        } else {
            self.text.to_string()
        }
    }
}

#[derive(Clone)]
struct Recorded {
    failure: Failure,
    fluffy: bool,
}

struct State<'a> {
    g: &'a Grammar,
    input: &'a [char],
    pos: usize,
    nodes: Vec<Node>,
    /// Whether the rule being applied skips spaces between its parts.
    syntactic: bool,
    rightmost: Option<usize>,
    record_at: Option<usize>,
    recorded: Vec<Recorded>,
}

impl<'a> State<'a> {
    fn new(g: &'a Grammar, input: &'a [char], record_at: Option<usize>) -> Self {
        State { g, input, pos: 0, nodes: Vec::new(), syntactic: true, rightmost: None, record_at, recorded: Vec::new() }
    }

    fn run(&mut self) -> bool {
        self.eval(&Expr::Seq(vec![Expr::Apply(self.g.start), Expr::End]))
    }

    fn fail(&mut self, pos: usize, e: &Expr) -> bool {
        self.rightmost = self.rightmost.max(Some(pos));
        if self.record_at == Some(pos) {
            let failure = self.describe(e);
            self.record(Recorded { failure, fluffy: false });
        }
        false
    }

    fn record(&mut self, r: Recorded) {
        match self.recorded.iter_mut().find(|x| x.failure == r.failure) {
            Some(x) => x.fluffy &= r.fluffy,
            None => self.recorded.push(r),
        }
    }

    fn describe(&self, e: &Expr) -> Failure {
        let desc = |s: String| Failure { text: s.into(), string: false };
        let list = |v: &[Expr], sep: &str| {
            let parts: Vec<_> = v.iter().map(|e| self.describe(e).display()).collect();
            desc(format!("({})", parts.join(sep)))
        };
        match e {
            Expr::Any => desc("any object".into()),
            Expr::End => desc("end of input".into()),
            Expr::Space => Failure { text: "\"\\u0000\"..\" \"".into(), string: false },
            Expr::Digit => desc("\"0\"..\"9\"".into()),
            Expr::Lower => desc("a Unicode [Ll] character".into()),
            Expr::Upper => desc("a Unicode [Lu] character".into()),
            Expr::OtherLetter => desc("a Unicode [Ltmo] character".into()),
            Expr::Terminal(_, s) => Failure { text: s.as_str().into(), string: true },
            Expr::Apply(i) => {
                let r = &self.g.rules[*i];
                desc(match r.description {
                    Some(d) => d.into(),
                    None => {
                        let vowel = r.name.starts_with(|c: char| "aeiouAEIOU".contains(c));
                        format!("{} {}", if vowel { "an" } else { "a" }, r.name)
                    }
                })
            }
            Expr::Not(inner) if matches!(**inner, Expr::Any) => desc("nothing".into()),
            Expr::Not(inner) => desc(format!("not {}", self.describe(inner).display())),
            Expr::Alt(v) => list(v, " or "),
            Expr::Seq(v) => list(v, " "),
            Expr::Iter { expr, op, .. } => desc(format!("({}{op})", self.describe(expr).display())),
        }
    }

    fn skip_spaces(&mut self) {
        let saved = (self.rightmost, std::mem::take(&mut self.recorded));
        while self.input.get(self.pos).is_some_and(|c| *c <= ' ') {
            self.pos += 1;
        }
        (self.rightmost, self.recorded) = saved;
    }

    fn eval(&mut self, e: &Expr) -> bool {
        let depth = self.nodes.len();
        let orig = self.pos;
        let outer = self.record_at.map(|_| std::mem::take(&mut self.recorded));
        let skips = !matches!(e, Expr::Alt(_) | Expr::Seq(_) | Expr::Iter { .. } | Expr::Not(_));
        if self.syntactic && skips {
            self.skip_spaces();
        }
        let ok = self.eval_inner(e);
        if ok {
            if self.record_at == Some(self.pos) {
                self.recorded.iter_mut().for_each(|r| r.fluffy = true);
            }
        } else {
            self.pos = orig;
            self.nodes.truncate(depth);
        }
        if let Some(outer) = outer {
            outer.into_iter().for_each(|r| self.record(r));
        }
        ok
    }

    fn one(&mut self, e: &Expr, accept: impl Fn(char) -> bool) -> bool {
        let start = self.pos;
        match self.input.get(start) {
            Some(c) if accept(*c) => {
                self.pos += 1;
                self.push(Kind::Terminal, start, Vec::new());
                true
            }
            _ => self.fail(start, e),
        }
    }

    fn push(&mut self, kind: Kind, start: usize, children: Vec<Node>) {
        self.nodes.push(Node { kind, start, end: self.pos, children });
    }

    fn eval_inner(&mut self, e: &Expr) -> bool {
        let start = self.pos;
        match e {
            Expr::Any => self.one(e, |_| true),
            Expr::Space => self.one(e, |c| c <= ' '),
            Expr::Digit => self.one(e, |c| c.is_ascii_digit()),
            Expr::Lower => self.one(e, char::is_lowercase),
            Expr::Upper => self.one(e, char::is_uppercase),
            Expr::OtherLetter => self.one(e, |c| c.is_alphabetic() && !c.is_lowercase() && !c.is_uppercase()),
            Expr::End => {
                if start == self.input.len() {
                    self.push(Kind::Terminal, start, Vec::new());
                    true
                } else {
                    self.fail(start, e)
                }
            }
            Expr::Terminal(want, _) => {
                if self.input[start..].starts_with(want) {
                    self.pos += want.len();
                    self.push(Kind::Terminal, start, Vec::new());
                    true
                } else {
                    self.fail(start, e)
                }
            }
            Expr::Alt(terms) => terms.iter().any(|t| self.eval(t)),
            Expr::Seq(factors) => factors.iter().all(|f| self.eval(f)),
            Expr::Not(inner) => {
                let saved = (self.rightmost, self.recorded.clone());
                let matched = self.eval(inner);
                (self.rightmost, self.recorded) = saved;
                if matched {
                    return self.fail(start, e);
                }
                self.pos = start;
                true
            }
            Expr::Iter { expr, min, max, arity, .. } => self.repeat(expr, *min, *max, *arity),
            Expr::Apply(i) => self.apply(*i, e),
        }
    }

    fn repeat(&mut self, expr: &Expr, min: usize, max: usize, arity: usize) -> bool {
        let start = self.pos;
        // Runs of single characters are only ever read back as text.
        let leaf = matches!(expr, Expr::Apply(i) if self.g.rules[*i].name.ends_with("char") && self.g.rules[*i].name != "disable_char");
        let mut cols: Vec<Vec<Node>> = vec![Vec::new(); arity];
        let (mut first, mut last, mut count) = (None, start, 0);
        while count < max && self.eval(expr) {
            count += 1;
            let row = self.nodes.split_off(self.nodes.len() - arity);
            if let (None, Some(n)) = (first, row.first()) {
                first = Some(n.start);
            }
            if let Some(n) = row.last() {
                last = n.end;
            }
            if !leaf {
                for (col, n) in cols.iter_mut().zip(row) {
                    col.push(n);
                }
            }
        }
        if count < min {
            return false;
        }
        for children in cols {
            self.nodes.push(Node { kind: Kind::Iter, start: first.unwrap_or(start), end: last, children });
        }
        true
    }

    fn apply(&mut self, i: usize, e: &Expr) -> bool {
        let rule = &self.g.rules[i];
        let start = self.pos;
        let caller = (self.syntactic, self.rightmost.take());
        self.syntactic = rule.syntactic;
        let hidden = rule.description.map(|_| std::mem::take(&mut self.recorded));
        let ok = self.eval(&rule.body);
        if let Some(recorded) = hidden {
            self.rightmost = None;
            self.recorded = recorded;
            if !ok {
                self.fail(start, e);
            }
        }
        self.syntactic = caller.0;
        self.rightmost = self.rightmost.max(caller.1);
        if ok {
            let children = self.nodes.split_off(self.nodes.len() - rule.arity);
            let children = if i == self.g.spaces { Vec::new() } else { children };
            self.push(Kind::Rule(i), start, children);
        }
        ok
    }
}

// -------------------------------------------------------------------- messages

fn join_expected(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} or {b}"),
        [init @ .., last] => format!("{}, or {last}", init.join(", ")),
    }
}

fn line_and_column_message(input: &[char], offset: usize) -> String {
    let mut starts = vec![0];
    let mut col = 1;
    for (i, c) in input[..offset].iter().enumerate() {
        if *c == '\n' {
            starts.push(i + 1);
            col = 1;
        } else if *c != '\r' {
            col += c.len_utf16();
        }
    }
    let line_no = starts.len();
    let line_at = |from: usize| -> (String, Option<usize>) {
        let end = input[from..].iter().position(|c| *c == '\n').map(|n| from + n);
        let mut text: String = input[from..end.unwrap_or(input.len())].iter().collect();
        if text.ends_with('\r') {
            text.pop();
        }
        (text, end.map(|e| e + 1))
    };
    let (line, next) = line_at(starts[line_no - 1]);
    let prev = (line_no > 1).then(|| line_at(starts[line_no - 2]).0);
    let next = next.map(|n| line_at(n).0);

    let width = [prev.as_ref().map(|_| line_no - 1), Some(line_no), next.as_ref().map(|_| line_no + 1)]
        .iter()
        .flatten()
        .map(|n| n.to_string().len())
        .max()
        .unwrap_or(1);
    let mut out = format!("Line {line_no}, col {col}:\n");
    if let Some(prev) = prev {
        out += &format!("  {:>width$} | {prev}\n", line_no - 1);
    }
    out += &format!("> {line_no:>width$} | {line}\n");
    out += &format!("{}^\n", " ".repeat(2 + width + 3 + col - 1));
    if let Some(next) = next {
        out += &format!("  {:>width$} | {next}\n", line_no + 1);
    }
    out
}
