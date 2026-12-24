//! Command-line options, read the way `yargs` reads them in the original.

use std::collections::{HashMap, HashSet};
use std::fmt;

use bruno_lang::js;
use regex::Regex;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Flag,
    Text,
    Number,
    List,
}
use Kind::{Flag, List, Number, Text};

struct Opt {
    name: &'static str,
    short: Option<char>,
    kind: Kind,
    help: &'static str,
}

const fn opt(name: &'static str, short: Option<char>, kind: Kind, help: &'static str) -> Opt {
    Opt { name, short, kind, help }
}

const OPTIONS: &[Opt] = &[
    opt("r", None, Flag, "Include the requests in subfolders"),
    opt("env", None, Text, "Name of an environment in the collection's environments folder"),
    opt("env-file", None, Text, "Path to an environment file (.bru, .yml or .json)"),
    opt("env-var", None, Text, "Set one environment variable, name=value; can be repeated"),
    opt("global-env", None, Text, "Name of a global environment in the workspace"),
    opt("global-env-var", None, Text, "Set one global environment variable, name=value; can be repeated"),
    opt("workspace-path", None, Text, "Path to the workspace; found automatically when left out"),
    opt("tags", None, Text, "Only run requests with one of these tags, separated by commas"),
    opt("exclude-tags", None, Text, "Leave out requests with one of these tags"),
    opt("tests-only", None, Flag, "Only run requests that have a test or an enabled assertion"),
    opt("bail", None, Flag, "Stop after the first failure"),
    opt("delay", None, Number, "Wait this many milliseconds between requests"),
    opt("output", Some('o'), Text, "Write the results to this file"),
    opt("format", Some('f'), Text, "Format of --output: json (default), junit or html"),
    opt("reporter-json", None, Text, "Write a JSON report to this file"),
    opt("reporter-junit", None, Text, "Write a JUnit report to this file"),
    opt("reporter-html", None, Text, "Write an HTML report to this file"),
    opt("reporter-skip-all-headers", None, Flag, "Leave all headers out of the reports"),
    opt("reporter-skip-headers", None, List, "Leave these headers out of the reports"),
    opt("reporter-skip-request-body", None, Flag, "Leave request bodies out of the reports"),
    opt("reporter-skip-response-body", None, Flag, "Leave response bodies out of the reports"),
    opt("reporter-skip-body", None, Flag, "Leave all bodies out of the reports"),
    opt("insecure", None, Flag, "Accept invalid TLS certificates"),
    opt("cacert", None, Text, "Also trust the CA certificates in this file"),
    opt("ignore-truststore", None, Flag, "Trust only the certificates given with --cacert"),
    opt("client-cert-config", None, Text, "JSON file that describes client certificates"),
    opt("noproxy", None, Flag, "Ignore the collection's and the system's proxy settings"),
    opt("disable-cookies", None, Flag, "Do not store or send cookies"),
    opt("http-version", None, Text, "1.1 (default) or auto; HTTP/2 is not supported"),
    opt("sandbox", None, Text, "safe (default) or developer; both run scripts in the safe sandbox"),
    opt("cache-ssl-session", None, Flag, "Accepted for compatibility; has no effect"),
    opt("cache-modules", None, Flag, "Accepted for compatibility; has no effect"),
    opt("experimental-cache-modules", None, Flag, "Old name of --cache-modules"),
    opt("verbose", None, Flag, "Accepted for compatibility; has no effect"),
];

/// What an option without a value stands for, and one that is not given.
const DEFAULTS: &[(&str, &str)] = &[("format", "json"), ("f", "json"), ("sandbox", "safe")];
const HTTP_VERSIONS: [&str; 3] = ["auto", "1.1", "2"];
/// The commands of the original.
const COMMANDS: &[&str] = &["run", "import", "docs"];

/// What an option was set to.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// A number option without a number.
    Nothing,
    Flag(bool),
    Number(f64),
    Text(String),
    /// The values of an option that was given more than once.
    List(Vec<Arg>),
    /// `--name.key value`
    Group(Vec<(String, Arg)>),
}

impl Arg {
    fn truthy(&self) -> bool {
        match self {
            Arg::Nothing => false,
            Arg::Flag(on) => *on,
            Arg::Number(n) => *n != 0.0 && !n.is_nan(),
            Arg::Text(text) => !text.is_empty(),
            Arg::List(_) | Arg::Group(_) => true,
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Arg::Nothing => Value::Null,
            Arg::Flag(on) => (*on).into(),
            Arg::Number(n) => js::num(*n),
            Arg::Text(text) => text.as_str().into(),
            Arg::List(items) => items.iter().map(Arg::to_json).collect(),
            Arg::Group(fields) => Value::Object(fields.iter().map(|(k, v)| (k.clone(), v.to_json())).collect()),
        }
    }

    /// The text, or the complaint of a function of Node.js that needs one.
    pub fn text(&self, argument: &str) -> Result<&str, String> {
        let received = match self {
            Arg::Text(text) => return Ok(text),
            Arg::Nothing => "undefined".into(),
            Arg::Flag(on) => format!("type boolean ({on})"),
            Arg::Number(n) => format!("type number ({})", js::number_to_string(*n)),
            Arg::List(_) => "an instance of Array".into(),
            Arg::Group(_) => "an instance of Object".to_string(),
        };
        Err(format!("The \"{argument}\" argument must be of type string. Received {received}"))
    }
}

/// How JavaScript puts the value into a text.
impl fmt::Display for Arg {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Arg::Nothing => f.write_str("undefined"),
            Arg::Flag(on) => on.fmt(f),
            Arg::Number(n) => f.write_str(&js::number_to_string(*n)),
            Arg::Text(text) => f.write_str(text),
            Arg::List(items) => {
                let shown = |item: &Arg| if *item == Arg::Nothing { String::new() } else { item.to_string() };
                f.write_str(&items.iter().map(shown).collect::<Vec<_>>().join(","))
            }
            Arg::Group(_) => f.write_str("[object Object]"),
        }
    }
}

type Fields = Vec<(String, Arg)>;

fn find<'a>(fields: &'a Fields, name: &str) -> Option<&'a Arg> {
    fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// The place for a name, which is made when there is none.
fn place<'a>(fields: &'a mut Fields, name: &str) -> &'a mut Arg {
    let name = if name == "__proto__" { "___proto___" } else { name };
    let at = fields.iter().position(|(k, _)| k == name).unwrap_or_else(|| {
        fields.push((name.into(), Arg::Nothing));
        fields.len() - 1
    });
    &mut fields[at].1
}

/// The options of `bru run`, by their names in camel case.
#[derive(Debug, Default)]
pub struct Args(Fields);

impl Args {
    /// The value of an option, whatever it is.
    pub fn any(&self, name: &str) -> Option<&Arg> {
        find(&self.0, name)
    }
    /// The value of an option. An empty text, `false` and 0 count as absent.
    pub fn get(&self, name: &str) -> Option<&Arg> {
        self.any(name).filter(|value| value.truthy())
    }
    pub fn flag(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

/// What the command line asks for.
#[derive(Debug)]
pub enum Request {
    Run(Args),
    Help {
        run: bool,
    },
    Version,
    /// Words after `--` only. The original ends without a word then.
    Nothing,
    /// A command that only the original has.
    Other(String),
    Wrong {
        run: bool,
        message: String,
    },
}

/// The patterns of `yargs-parser`. (`[^…]` is what `.` stands for in JavaScript.)
struct Patterns {
    dashes: Regex,
    assigned: Regex,
    pair: Regex,
    negated: Regex,
    long: Regex,
    dotted_pair: Regex,
    dotted: Regex,
    negative: Regex,
    short_number: Regex,
    hex: Regex,
    number: Regex,
}

impl Patterns {
    fn new() -> Patterns {
        // INFALLIBLE: constant patterns that every start uses.
        let new =
            |pattern: &str| Regex::new(&pattern.replace("ANY", r"[^\n\r\u{2028}\u{2029}]")).expect("valid pattern");
        Patterns {
            dashes: new(r"^---+(=|$)"),
            assigned: new(r"^--ANY+="),
            pair: new(r"(?s)^--?([^=]+)=(.*)$"),
            negated: new(r"^--no-(ANY+)"),
            long: new(r"^--(ANY+)"),
            dotted_pair: new(r"^-ANY\.ANY+="),
            dotted: new(r"^-(ANY\.ANY+)"),
            negative: new(r"^-([0-9]+(\.[0-9]+)?|\.[0-9]+)$"),
            short_number: new(r"^-?[0-9]+(\.[0-9]*)?(e-?[0-9]+)?$"),
            hex: new(r"^0[xX][0-9a-fA-F]+$"),
            number: new(r"^-?([0-9]+(\.[0-9]*)?|\.[0-9]+)(e[-+]?[0-9]+)?$"),
        }
    }

    fn is_number(&self, text: &str) -> bool {
        let leading_zero = text.starts_with('0') && !text[1..].is_empty() && !text[1..].starts_with('.');
        let looks_like_one = self.hex.is_match(text) || !leading_zero && self.number.is_match(text);
        looks_like_one && js::parse_float(text).floor().abs() <= 9_007_199_254_740_991.0
    }

    /// Whether a word is the name of an option, not a value of the one before it.
    fn is_option(&self, word: &str) -> bool {
        word.starts_with('-') && !self.negative.is_match(word)
    }
}

struct Parser<'a> {
    patterns: &'a Patterns,
    kinds: HashMap<String, Kind>,
    /// The other names of each name.
    aliases: HashMap<String, Vec<String>>,
    /// Names that were not given to the parser, but derived from others.
    derived: HashSet<String>,
    values: Fields,
    /// What follows after `--`.
    rest: usize,
}

impl<'a> Parser<'a> {
    fn new(patterns: &'a Patterns, options: &[Opt]) -> Parser<'a> {
        let (kinds, aliases, derived) = Default::default();
        let values = vec![("_".to_string(), Arg::List(Vec::new()))];
        let mut parser = Parser { patterns, kinds, aliases, derived, values, rest: 0 };
        parser.know("version", None, Flag);
        parser.know("h", Some("help".into()), Flag);
        for option in options {
            parser.know(option.name, option.short.map(String::from), option.kind);
        }
        parser
    }

    fn know(&mut self, name: &str, short: Option<String>, kind: Kind) {
        self.kinds.insert(name.into(), kind);
        let mut others: Vec<String> = short.into_iter().collect();
        if name.contains('-') {
            self.derived.insert(camel_case(name));
            others.push(camel_case(name));
        }
        for other in &others {
            self.aliases.insert(other.clone(), vec![name.into()]);
        }
        self.aliases.insert(name.into(), others);
    }

    fn others(&self, name: &str) -> Vec<String> {
        self.aliases.get(name).cloned().unwrap_or_default()
    }

    fn kind(&self, name: &str) -> Option<Kind> {
        let others = self.aliases.get(name).into_iter().flatten().map(String::as_str);
        others.chain([name]).find_map(|n| self.kinds.get(n).copied())
    }

    /// The value of an option that is given without one.
    fn default(&self, name: &str) -> Arg {
        match (DEFAULTS.iter().find(|(k, _)| *k == name), self.kind(name)) {
            (Some((_, value)), Some(Text)) => Arg::Text((*value).into()),
            (_, Some(Text)) => Arg::Text(String::new()),
            (_, Some(Number)) => Arg::Nothing,
            (_, Some(List)) => Arg::List(Vec::new()),
            _ => Arg::Flag(true),
        }
    }

    fn read(&mut self, words: &[String]) {
        let mut at = 0;
        while let Some(word) = words.get(at) {
            at += 1;
            if word == "--" {
                break;
            }
            at = self.take(word, words, at);
        }
        self.rest = words.len() - at.min(words.len());
        let defaults: Vec<(String, Arg)> = OPTIONS
            .iter()
            .filter(|o| self.kinds.contains_key(o.name))
            .filter(|o| matches!(o.kind, List) || DEFAULTS.iter().any(|(k, _)| *k == o.name))
            .flat_map(|o| {
                self.others(o.name).into_iter().chain([o.name.to_string()]).map(|n| (n, self.default(o.name)))
            })
            .collect();
        for (name, value) in defaults {
            if find(&self.values, &name).is_none() {
                self.values.push((name, value));
            }
        }
    }

    /// Reads one word, and the values of the option that it is. `next` is where the next word is;
    /// gives back where to go on.
    fn take(&mut self, word: &str, words: &[String], next: usize) -> usize {
        let p = self.patterns;
        let first = |pattern: &Regex| pattern.captures(word).map(|c| c[1].to_string());
        if p.dashes.is_match(word) {
            self.add_word(word);
        } else if p.assigned.is_match(word) {
            if let Some(found) = p.pair.captures(word) {
                return self.assign(&found[1], &found[2], words, next, true);
            }
        } else if let Some(name) = first(&p.negated) {
            let off = Arg::Flag(false);
            let value = if self.kind(&name) == Some(List) { Arg::List(vec![off]) } else { off };
            self.set(&name, value);
        } else if let Some(name) = first(&p.long) {
            return self.value_from(&name, words, next, |word| !p.is_option(word));
        } else if p.dotted_pair.is_match(word) {
            if let Some(found) = p.pair.captures(word) {
                self.set(&found[1], Arg::Text(found[2].into()));
            }
        } else if let Some(name) = first(&p.dotted).filter(|_| !p.negative.is_match(word)) {
            if let Some(value) = words.get(next).filter(|w| !w.starts_with('-') && self.kind(&name) != Some(Flag)) {
                self.set(&name, Arg::Text(value.clone()));
                return next + 1;
            }
            self.set(&name, self.default(&name));
        } else if word.len() > 1 && !word.starts_with("--") && p.is_option(word) {
            return self.take_letters(word, words, next);
        } else {
            self.add_word(word);
        }
        next
    }

    /// `-abc`, where the last letters can be a value.
    fn take_letters(&mut self, word: &str, words: &[String], next: usize) -> usize {
        let p = self.patterns;
        let letters: Vec<char> = word.chars().skip(1).collect();
        let last = letters.len() - 1;
        for (i, letter) in letters[..last].iter().enumerate() {
            let name = letter.to_string();
            let rest: String = letters[i + 1..].iter().collect();
            // The last letter does not count as one here.
            let following = letters[i + 1..last].first();
            if following == Some(&'=') {
                return self.assign(&name, &rest[1..], words, next, false);
            }
            if rest == "-" {
                self.set(&name, Arg::Text(rest));
                continue;
            }
            let number = letter.is_ascii_alphabetic() && p.short_number.is_match(&rest);
            if number || following.is_some_and(|c| !c.is_ascii_alphanumeric() && *c != '_') {
                self.set(&name, Arg::Text(rest));
                return next;
            }
            self.set(&name, self.default(&name));
        }
        if letters[last] == '-' {
            return next;
        }
        self.value_from(&letters[last].to_string(), words, next, |word| {
            let mut after = word.strip_prefix("-").unwrap_or_default().chars();
            // `/^(-|--)[^-]/`
            let is_option = after.next().is_some_and(|c| c != '-' || after.next().is_some_and(|c| c != '-'));
            !is_option || p.negative.is_match(word)
        })
    }

    /// `name=value`
    fn assign(&mut self, name: &str, value: &str, words: &[String], next: usize, unquote: bool) -> usize {
        if self.kind(name) == Some(List) {
            return self.take_list(name, Some(value), words, next);
        }
        self.set(name, Arg::Text(if unquote { without_quotes(value) } else { value }.into()));
        next
    }

    /// An option whose value can be the next word.
    fn value_from(&mut self, name: &str, words: &[String], next: usize, is_value: impl Fn(&str) -> bool) -> usize {
        let kind = self.kind(name);
        if kind == Some(List) {
            return self.take_list(name, None, words, next);
        }
        let is_flag = kind == Some(Flag);
        let value = words.get(next).filter(|w| is_value(w) && !is_flag || matches!(w.as_str(), "true" | "false"));
        self.set(name, value.map_or_else(|| self.default(name), |w| Arg::Text(w.clone())));
        next + usize::from(value.is_some())
    }

    /// A list takes all words up to the next option.
    fn take_list(&mut self, name: &str, given: Option<&str>, words: &[String], mut next: usize) -> usize {
        let given = given.filter(|v| !v.is_empty() || next < words.len());
        let mut values: Vec<Arg> = given.map(|v| Arg::Text(without_quotes(v).into())).into_iter().collect();
        while let Some(word) = words.get(next).filter(|w| !self.patterns.is_option(w)) {
            values.push(Arg::Text(word.clone()));
            next += 1;
        }
        self.set(name, Arg::List(values));
        next
    }

    fn add_word(&mut self, word: &str) {
        self.put(&["_"], Arg::Text(word.into()));
    }

    fn set(&mut self, name: &str, value: Arg) {
        if name.contains('-') {
            self.derive(name, &name.split('.').map(camel_case).collect::<Vec<_>>().join("."));
        }
        let value = match value {
            Arg::List(items) => Arg::List(items.into_iter().map(|v| self.typed(name, v)).collect()),
            v => self.typed(name, v),
        };
        let path: Vec<&str> = name.split('.').collect();
        self.put(&path, value.clone());
        let others = self.others(name);
        for other in &others {
            self.put(&other.split('.').collect::<Vec<_>>(), value.clone());
        }
        if path.len() > 1 {
            for other in self.others(path[0]) {
                let full: Vec<&str> = other.split('.').chain(path[1..].iter().copied()).collect();
                if !others.contains(&full.join(".")) {
                    self.put(&full, value.clone());
                }
            }
        }
    }

    fn derive(&mut self, name: &str, alias: &str) {
        for (name, alias) in [(name, alias), (alias, name)] {
            let others = self.aliases.entry(name.into()).or_default();
            if others.is_empty() {
                others.push(alias.into());
                self.derived.insert(alias.into());
            }
        }
    }

    /// Reads numbers and flags. Unknown options are numbers when they look like one.
    fn typed(&self, name: &str, value: Arg) -> Arg {
        match (self.kind(name), value) {
            (Some(Flag), Arg::Text(text)) => Arg::Flag(text == "true"),
            (Some(Flag | Text), value) => value,
            // Words are read as numbers only when they are paths.
            (_, value) if name == "_" => value,
            (Some(Number), Arg::Text(text)) => Arg::Number(js::to_number(&text)),
            (Some(Number), Arg::Flag(on)) => Arg::Number(f64::from(on)),
            (_, Arg::Text(text)) if self.patterns.is_number(&text) => Arg::Number(js::to_number(&text)),
            (_, value) => value,
        }
    }

    fn put(&mut self, path: &[&str], value: Arg) {
        let is_list = self.kind(&path.join(".")) == Some(List);
        let (last, parents) = path.split_last().unwrap_or((&"", &[]));
        let is_flag = self.kind(last) == Some(Flag);
        let mut fields = &mut self.values;
        for name in parents {
            let slot = place(fields, name);
            if *slot == Arg::Nothing {
                *slot = Arg::Group(Vec::new());
            }
            if !matches!(slot, Arg::Group(_) | Arg::List(_)) {
                *slot = Arg::List(vec![std::mem::replace(slot, Arg::Nothing)]);
            }
            if let Arg::List(items) = slot {
                items.push(Arg::Group(Vec::new()));
            }
            fields = match slot {
                Arg::Group(fields) => fields,
                Arg::List(items) => match items.last_mut() {
                    Some(Arg::Group(fields)) => fields,
                    _ => return,
                },
                _ => return,
            };
        }
        let slot = place(fields, last);
        *slot = match (std::mem::replace(slot, Arg::Nothing), value) {
            (Arg::List(mut items), Arg::List(more)) if is_list => {
                items.extend(more);
                Arg::List(items)
            }
            (Arg::List(mut items), value) => {
                items.push(value);
                Arg::List(items)
            }
            (Arg::Nothing, value @ Arg::List(_)) if is_list => value,
            (Arg::Nothing, value) if is_list => Arg::List(vec![value]),
            (old, value) if old != Arg::Nothing && !is_flag => Arg::List(vec![old, value]),
            (_, value) => value,
        };
    }

    fn words(&self) -> &[Arg] {
        match find(&self.values, "_") {
            Some(Arg::List(words)) => words,
            _ => &[],
        }
    }

    fn is_on(&self, name: &str) -> bool {
        find(&self.values, name).is_some_and(Arg::truthy)
    }

    /// Options that nobody knows. Numbers come first, like the keys of any object in JavaScript.
    fn unknown(&self) -> Vec<String> {
        let is_known = |name: &str| {
            let others = self.aliases.get(name);
            others
                .is_some_and(|others| !self.derived.contains(name) || others.iter().any(|n| !self.derived.contains(n)))
        };
        let names = self.values.iter().map(|(name, _)| name.as_str());
        let mut names: Vec<&str> = names.filter(|n| !["_", "--", "$0"].contains(n) && !is_known(n)).collect();
        names.sort_by_key(|name| js::array_index_key(name).map_or((1, 0), |n| (0, n)));
        names.into_iter().map(str::to_string).collect()
    }
}

fn unknown_message(unknown: &[String]) -> String {
    let shown = |name: &String| if js::trim(name).is_empty() { format!("\"{name}\"") } else { name.clone() };
    let plural = if unknown.len() > 1 { "s" } else { "" };
    format!("Unknown argument{plural}: {}", unknown.iter().map(shown).collect::<Vec<_>>().join(", "))
}

fn without_quotes(value: &str) -> &str {
    ['"', '\''].into_iter().find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote)).unwrap_or(value)
}

/// `env-var` to `envVar`, like `camelCase` of `yargs-parser`.
fn camel_case(name: &str) -> String {
    let (lower, upper) = (name.to_lowercase(), name.to_uppercase());
    let is_mixed = name != lower && name != upper;
    let name = if is_mixed { name } else { &lower };
    let mut out = String::new();
    let mut raise = false;
    for (at, c) in name.char_indices().skip_while(|(_, c)| *c == '-') {
        match c {
            '-' | '_' => raise = at > 0,
            c if raise => {
                out.extend(c.to_uppercase());
                raise = false;
            }
            c => out.push(c),
        }
    }
    out
}

/// Reads the command line without the name of the program.
pub fn read(input: &[String]) -> Request {
    let patterns = Patterns::new();
    // The command is looked for before its options are known.
    let mut all = Parser::new(&patterns, &[]);
    all.read(input);
    let help_as_word = |words: &[Arg]| words.last().is_some_and(|w| w.to_string() == "help");
    let mut words: Vec<String> = all.words().iter().map(Arg::to_string).collect();
    let mut help = all.is_on("h");
    if help_as_word(all.words()) {
        words.pop();
        help = true;
    }
    match words.first().map(String::as_str) {
        Some("run") => return read_run(&patterns, input),
        Some(other) if COMMANDS.contains(&other) => return Request::Other(other.into()),
        _ if help => return Request::Help { run: false },
        _ if all.is_on("version") => return Request::Version,
        None if all.rest == 0 => {
            return Request::Wrong { run: false, message: "No command given. Try `bru run`.".into() };
        }
        _ => {}
    }
    let mut unknown = all.unknown();
    unknown.extend(words.into_iter().filter(|w| !COMMANDS.contains(&w.as_str())));
    if unknown.is_empty() {
        return Request::Nothing;
    }
    Request::Wrong { run: false, message: unknown_message(&unknown) }
}

fn read_run(patterns: &Patterns, input: &[String]) -> Request {
    let mut parser = Parser::new(patterns, OPTIONS);
    parser.read(input);
    let mut words = parser.words().to_vec();
    if words.last().is_some_and(|w| w.to_string() == "help") {
        return Request::Help { run: true };
    }
    if parser.is_on("h") {
        return Request::Help { run: true };
    }
    if parser.is_on("version") {
        return Request::Version;
    }
    // The first word is the command. The others are read again, as values of an option.
    words.drain(..words.len().min(1));
    let words: Vec<String> = words.iter().flat_map(|w| ["--paths".to_string(), w.to_string()]).collect();
    if !words.is_empty() {
        let mut second = Parser::new(patterns, OPTIONS);
        second.know("paths", None, List);
        second.read(&words);
        let found = find(&second.values, "paths").cloned();
        let paths = place(&mut parser.values, "paths");
        *paths = match (std::mem::replace(paths, Arg::Nothing), found) {
            (Arg::Nothing, found) => found.unwrap_or(Arg::Nothing),
            (Arg::List(mut before), Some(Arg::List(more))) => {
                before.extend(more);
                Arg::List(before)
            }
            (before, Some(Arg::List(mut more))) => {
                more.insert(0, before);
                Arg::List(more)
            }
            (before, _) => before,
        };
    }
    let mut unknown = parser.unknown();
    unknown.retain(|name| name != "paths");
    if !unknown.is_empty() {
        return Request::Wrong { run: true, message: unknown_message(&unknown) };
    }
    let versions = match find(&parser.values, "http-version") {
        Some(Arg::List(versions)) => versions.as_slice(),
        version => version.map_or(&[][..], std::slice::from_ref),
    };
    let is_known = |v: &Arg| matches!(v, Arg::Text(v) if HTTP_VERSIONS.contains(&v.as_str()));
    let wrong = versions.iter().filter(|v| !is_known(v)).map(|v| js::json_stringify(&v.to_json(), 0));
    let wrong: Vec<String> = wrong.collect();
    if !wrong.is_empty() {
        let choices = HTTP_VERSIONS.map(|v| format!("\"{v}\"")).join(", ");
        let message =
            format!("Invalid values:\n  Argument: http-version, Given: {}, Choices: {choices}", wrong.join(", "));
        return Request::Wrong { run: true, message };
    }
    Request::Run(Args(parser.values))
}

pub fn run_help() -> String {
    let mut out = String::from(
        "bru run [paths...]\n\nRun one or more requests or folders. Without paths, the whole collection runs.\n\nOptions:\n",
    );
    for o in OPTIONS {
        let dash = if o.name.len() == 1 { "-" } else { "--" };
        let short = o.short.map_or(String::new(), |s| format!("-{s}, "));
        let value = match o.kind {
            Flag => "",
            Text => " <text>",
            Number => " <number>",
            List => " <text...>",
        };
        out += &format!("  {:<38} {}\n", format!("{short}{dash}{}{value}", o.name), o.help);
    }
    out += &format!("  {:<38} {}\n  {:<38} {}\n", "-h, --help", "Show this help", "--version", "Show the version");
    out + "\nExamples:\n  bru run\n  bru run users/create.bru --env local\n  bru run users -r --env-var token=abc --reporter-junit results.xml\n"
}

pub const MAIN_HELP: &str = "Usage: bru <command> [options]

Commands:
  bru run [paths...]  Run one or more requests or folders

Options:
  -h, --help     Show help
      --version  Show the version
";

#[cfg(test)]
mod tests {
    use super::*;

    fn request(line: &str) -> Request {
        read(&line.split_whitespace().map(str::to_string).collect::<Vec<_>>())
    }

    fn run(line: &str) -> Args {
        match request(line) {
            Request::Run(args) => args,
            other => panic!("{line}: {other:?}"),
        }
    }

    fn complaint(line: &str) -> String {
        match request(line) {
            Request::Wrong { message, .. } => message,
            other => panic!("{line}: {other:?}"),
        }
    }

    fn text(value: &str) -> Arg {
        Arg::Text(value.into())
    }

    fn texts(values: &[&str]) -> Arg {
        Arg::List(values.iter().map(|v| text(v)).collect())
    }

    #[test]
    fn reads_values_in_every_form() {
        let a = run("run folder -r --env=Local --env-var a=1 --envVar b=2 -o out.json --no-insecure");
        assert_eq!(a.get("paths"), Some(&texts(&["folder"])));
        assert!(a.flag("r") && !a.flag("insecure") && !a.flag("bail"));
        assert_eq!(a.get("env"), Some(&text("Local")));
        assert_eq!(a.get("envVar"), Some(&texts(&["a=1", "b=2"])));
        assert_eq!(a.get("output"), Some(&text("out.json")));
        assert_eq!((a.any("format"), a.any("sandbox")), (Some(&text("json")), Some(&text("safe"))));
        assert_eq!(run("run --env 'a.b' --format=").any("format"), Some(&text("")));
        assert_eq!(run("run --env='a.b'").get("env"), Some(&text("a.b")));
    }

    #[test]
    fn flags_do_not_take_paths_and_lists_take_all() {
        let a = run("run --bail ping.bru --reporter-skip-headers a b --delay 5");
        assert_eq!(a.get("paths"), Some(&texts(&["ping.bru"])));
        assert_eq!(a.get("reporterSkipHeaders"), Some(&texts(&["a", "b"])));
        assert_eq!(a.get("delay"), Some(&Arg::Number(5.0)));
        assert!(!run("run --bail false").flag("bail") && !run("run --bail --bail=false").flag("bail"));
    }

    #[test]
    fn options_can_lack_a_value_or_have_two() {
        assert_eq!(run("run --env --bail").any("env"), Some(&text("")));
        assert!(matches!(run("run --delay").any("delay"), Some(Arg::Nothing)));
        assert!(matches!(run("run --delay soon").any("delay"), Some(Arg::Number(n)) if n.is_nan()));
        assert_eq!(run("run --tags a --tags b").get("tags"), Some(&texts(&["a", "b"])));
        let group = Arg::Group(vec![("a".into(), Arg::Number(1.0))]);
        assert_eq!(run("run --env-var.a 1").get("envVar"), Some(&group));
    }

    #[test]
    fn words_that_look_like_numbers_are_numbers() {
        let paths = run("run 5 0x10 007 a.bru").get("paths").cloned();
        let numbers = [5.0, 16.0].map(Arg::Number).into_iter();
        assert_eq!(paths, Some(Arg::List(numbers.chain([text("007"), text("a.bru")]).collect())));
    }

    #[test]
    fn words_after_two_dashes_are_left_out() {
        assert_eq!(run("run a.bru -- b.bru --bogus").get("paths"), Some(&texts(&["a.bru"])));
        assert!(matches!(request("-- run"), Request::Nothing));
    }

    #[test]
    fn unknown_options_are_errors() {
        assert_eq!(complaint("run --bogus"), "Unknown argument: bogus");
        assert_eq!(complaint("run --bo-gus --x=1"), "Unknown arguments: bo-gus, boGus, x");
        assert_eq!(complaint("run -ofile"), "Unknown arguments: i, l, e");
        assert_eq!(complaint("walk"), "Unknown argument: walk");
        let choices = "Choices: \"auto\", \"1.1\", \"2\"";
        let message = format!("Invalid values:\n  Argument: http-version, Given: \"3\", {choices}");
        assert_eq!(complaint("run --http-version 3"), message);
    }

    #[test]
    fn finds_what_is_asked_for() {
        assert!(matches!(request("--help"), Request::Help { run: false }));
        assert!(matches!(request("run -h --bogus"), Request::Help { run: true }));
        assert!(matches!(request("run help"), Request::Help { run: true }));
        assert!(matches!(request("--version"), Request::Version));
        assert!(matches!(request("import openapi"), Request::Other(name) if name == "import"));
        assert!(matches!(request(""), Request::Wrong { run: false, .. }));
        assert!(run_help().contains("  -o, --output <text> "));
    }
}
