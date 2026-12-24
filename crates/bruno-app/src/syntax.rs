//! Splits code into parts that get different colours.

use std::ops::Range;

/// What a part of a code is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Plain,
    /// The name of a field.
    Key,
    Text,
    Number,
    /// A word that the language gives a meaning.
    Word,
    Comment,
    /// Brackets, commas and other signs.
    Sign,
    Tag,
    Call,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub enum Language {
    #[default]
    Text,
    Json,
    JavaScript,
    GraphQl,
    Xml,
    Markdown,
    /// A program in any language.
    Program,
}

/// A part goes from its start to the start of the next one.
pub type Part = (usize, Kind);

const SCRIPT_WORDS: [&str; 43] = [
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

const GRAPH_WORDS: [&str; 19] = [
    "directive",
    "enum",
    "extend",
    "false",
    "fragment",
    "implements",
    "input",
    "interface",
    "mutation",
    "null",
    "on",
    "query",
    "repeatable",
    "scalar",
    "schema",
    "subscription",
    "true",
    "type",
    "union",
];

/// Words that mean something in many languages.
const PROGRAM_WORDS: [&str; 44] = [
    "None", "async", "await", "class", "const", "curl", "def", "defer", "do", "echo", "else", "end", "exit", "false",
    "fn", "for", "func", "function", "if", "impl", "import", "int", "let", "match", "mut", "new", "nil", "null",
    "package", "public", "raise", "require", "return", "static", "throw", "throws", "true", "try", "use", "using",
    "var", "void", "while", "with",
];

/// Puts parts next to each other that belong together.
#[derive(Default)]
struct Parts(Vec<Part>);

impl Parts {
    fn add(&mut self, start: usize, kind: Kind) {
        if self.0.last().is_none_or(|(_, last)| *last != kind) {
            self.0.push((start, kind));
        }
    }
}

pub fn parts(text: &str, language: Language) -> Vec<Part> {
    let mut parts = Parts::default();
    match language {
        Language::Text => parts.add(0, Kind::Plain),
        Language::Json | Language::JavaScript | Language::GraphQl | Language::Program => {
            code(text, language, &mut parts)
        }
        Language::Xml => markup(text, &mut parts),
        Language::Markdown => markdown(text, &mut parts),
    }
    // Spaces in front have no colour of their own.
    match parts.0.first_mut() {
        Some(first) => first.0 = 0,
        None => parts.add(0, Kind::Plain),
    }
    parts.0
}

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$') || c >= 0x80
}

/// Where a text in quotes ends that starts at `start`. Only some can go over several lines.
fn end_of_text(bytes: &[u8], start: usize, is_long: bool) -> usize {
    let quote = bytes[start];
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b'\n' if !is_long => return at,
            c if c == quote => return at + 1,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

fn find(bytes: &[u8], from: usize, wanted: &[u8]) -> usize {
    let rest = bytes.get(from..).unwrap_or_default();
    rest.windows(wanted.len()).position(|part| part == wanted).map_or(bytes.len(), |at| from + at + wanted.len())
}

fn end_of_line(bytes: &[u8], from: usize) -> usize {
    bytes[from..].iter().position(|c| *c == b'\n').map_or(bytes.len(), |at| from + at)
}

fn skip(bytes: &[u8], from: usize, is_part: impl Fn(u8) -> bool) -> usize {
    bytes[from..].iter().position(|c| !is_part(*c)).map_or(bytes.len(), |at| from + at)
}

fn code(text: &str, language: Language, parts: &mut Parts) {
    let bytes = text.as_bytes();
    let is_script = language == Language::JavaScript;
    let is_graph = language == Language::GraphQl;
    let is_program = language == Language::Program;
    // Whether a `/` starts a pattern here, and does not divide.
    let mut may_be_pattern = true;
    let mut at = 0;
    while at < bytes.len() {
        let (start, c, next) = (at, bytes[at], bytes.get(at + 1).copied().unwrap_or(0));
        let kind = match c {
            b' ' | b'\t' | b'\r' | b'\n' => {
                at = skip(bytes, at, |c| c.is_ascii_whitespace());
                // It has no colour, so it belongs to what is around it.
                continue;
            }
            b'/' if next == b'/' && !is_graph => {
                at = end_of_line(bytes, at);
                Kind::Comment
            }
            b'/' if next == b'*' && !is_graph => {
                at = find(bytes, at + 2, b"*/");
                Kind::Comment
            }
            b'#' if is_graph => {
                at = end_of_line(bytes, at);
                Kind::Comment
            }
            b'#' if is_program && next == b' ' => {
                at = end_of_line(bytes, at);
                Kind::Comment
            }
            b'"' if (is_graph || is_program) && bytes[at..].starts_with(b"\"\"\"") => {
                at = find(bytes, at + 3, b"\"\"\"");
                Kind::Text
            }
            b'/' if is_script && may_be_pattern => {
                let end = end_of_text(bytes, at, false);
                at = skip(bytes, end, |c| c.is_ascii_alphabetic());
                Kind::Text
            }
            b'"' | b'\'' | b'`' => {
                at = end_of_text(bytes, at, c == b'`' || is_program);
                let is_key = !is_graph && bytes.get(skip(bytes, at, |c| c.is_ascii_whitespace())) == Some(&b':');
                may_be_pattern = false;
                if is_key && c == b'"' {
                    Kind::Key
                } else {
                    Kind::Text
                }
            }
            b'0'..=b'9' | b'-' | b'.' if c.is_ascii_digit() || !is_script && next.is_ascii_digit() => {
                at = skip(bytes, at + 1, |c| {
                    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-' if !is_script || c == b'.')
                });
                may_be_pattern = false;
                Kind::Number
            }
            b'@' if is_graph && is_name(next) => {
                at = skip(bytes, at + 1, is_name);
                Kind::Call
            }
            c if is_name(c) => {
                at = skip(bytes, at, is_name);
                let word = &text[start..at];
                let after = bytes.get(skip(bytes, at, |c| c == b' ')).copied().unwrap_or(0);
                let is_member = start > 0 && bytes[start - 1] == b'.';
                let words: &[&str] = match language {
                    Language::GraphQl => &GRAPH_WORDS,
                    Language::Program => &PROGRAM_WORDS,
                    _ => &SCRIPT_WORDS,
                };
                may_be_pattern = false;
                if !is_member && after != b':' && words.binary_search(&word).is_ok() {
                    may_be_pattern =
                        is_script && !matches!(word, "this" | "super" | "null" | "true" | "false" | "undefined");
                    Kind::Word
                } else if is_graph && c == b'$' {
                    Kind::Number
                } else if after == b':' {
                    Kind::Key
                } else if after == b'(' {
                    Kind::Call
                } else {
                    Kind::Plain
                }
            }
            _ => {
                at += 1;
                while !text.is_char_boundary(at) {
                    at += 1;
                }
                may_be_pattern = !matches!(c, b')' | b']' | b'}');
                Kind::Sign
            }
        };
        parts.add(start, kind);
    }
}

fn markup(text: &str, parts: &mut Parts) {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'<' {
            parts.add(at, Kind::Plain);
            at = skip(bytes, at, |c| c != b'<');
            continue;
        }
        let rest = &bytes[at..];
        if rest.starts_with(b"<!--") {
            parts.add(at, Kind::Comment);
            at = find(bytes, at + 4, b"-->");
            continue;
        }
        if rest.starts_with(b"<![CDATA[") {
            parts.add(at, Kind::Text);
            at = find(bytes, at + 9, b"]]>");
            continue;
        }
        parts.add(at, Kind::Sign);
        at = skip(bytes, at + 1, |c| matches!(c, b'/' | b'?' | b'!'));
        parts.add(at, Kind::Tag);
        let is_word = |c: u8| !c.is_ascii_whitespace() && !matches!(c, b'>' | b'/' | b'=' | b'?' | b'<');
        at = skip(bytes, at, is_word);
        while at < bytes.len() && bytes[at] != b'<' {
            match bytes[at] {
                b'>' => {
                    parts.add(at, Kind::Sign);
                    at += 1;
                    break;
                }
                b'"' | b'\'' => {
                    parts.add(at, Kind::Text);
                    // There are no backslashes here.
                    at = find(bytes, at + 1, &bytes[at..=at]);
                }
                c if c.is_ascii_whitespace() => at += 1,
                c if is_word(c) => {
                    parts.add(at, Kind::Key);
                    at = skip(bytes, at, |c| is_word(c) && !matches!(c, b'"' | b'\''));
                }
                _ => {
                    parts.add(at, Kind::Sign);
                    at += 1;
                }
            }
        }
    }
}

fn markdown(text: &str, parts: &mut Parts) {
    let (mut at, mut is_code) = (0, false);
    for line in text.split_inclusive('\n') {
        let start = line.trim_start();
        if start.starts_with("```") {
            is_code = !is_code;
            parts.add(at, Kind::Text);
        } else if is_code {
            parts.add(at, Kind::Text);
        } else if start.starts_with('#') {
            parts.add(at, Kind::Key);
        } else if start.starts_with('>') {
            parts.add(at, Kind::Comment);
        } else {
            // What stands between backticks is code.
            let mut start = at;
            for (number, piece) in line.split('`').enumerate() {
                parts.add(start, if number % 2 == 1 { Kind::Text } else { Kind::Plain });
                start += piece.len() + 1;
            }
        }
        at += line.len();
    }
}

/// The parts of a piece of the text, with places in the whole text.
pub fn within(parts: &[Part], range: Range<usize>) -> impl Iterator<Item = (Range<usize>, Kind)> + '_ {
    let first = parts.partition_point(|(start, _)| *start <= range.start).saturating_sub(1);
    let ends = parts.iter().skip(first + 1).map(|(start, _)| *start).chain([usize::MAX]);
    parts[first.min(parts.len())..].iter().zip(ends).map_while(move |((start, kind), end)| {
        let part = (*start).max(range.start)..end.min(range.end);
        (*start < range.end).then_some((part, *kind))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    fn split(text: &str, language: Language) -> Vec<(&str, Kind)> {
        let parts = parts(text, language);
        within(&parts, 0..text.len()).map(|(range, kind)| (text[range].trim(), kind)).collect()
    }

    #[test]
    fn json_is_split() {
        let found = split(r#"{"a" : "b\"", "c": [-1.5e+3, true], // no"#, Language::Json);
        let wanted = [
            ("{", Sign),
            ("\"a\"", Key),
            (":", Sign),
            ("\"b\\\"\"", Text),
            (",", Sign),
            ("\"c\"", Key),
            (": [", Sign),
            ("-1.5e+3", Number),
            (",", Sign),
            ("true", Word),
            ("],", Sign),
            ("// no", Comment),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn scripts_are_split() {
        let found = split("const a = /x\\/y/g.test(b) / 2 - 1; /* c */ `d\n${e}` 'f", Language::JavaScript);
        let wanted = [
            ("const", Word),
            ("a", Plain),
            ("=", Sign),
            ("/x\\/y/g", Text),
            (".", Sign),
            ("test", Call),
            ("(", Sign),
            ("b", Plain),
            (") /", Sign),
            ("2", Number),
            ("-", Sign),
            ("1", Number),
            (";", Sign),
            ("/* c */", Comment),
            ("`d\n${e}` 'f", Text),
        ];
        assert_eq!(found, wanted);
        assert_eq!(split("a.delete({if: 1})", Language::JavaScript)[2], ("delete", Call));
        assert_eq!(split("return /a/", Language::JavaScript), [("return", Word), ("/a/", Text)]);
    }

    #[test]
    fn queries_are_split() {
        let found = split("query Q($id: ID!) { user(id: $id) @skip { name } } # x", Language::GraphQl);
        assert_eq!(found[0], ("query", Word));
        assert_eq!(found[1], ("Q", Call));
        assert!(found.contains(&("$id", Number)));
        assert!(found.contains(&("@skip", Call)));
        assert_eq!(found.last(), Some(&("# x", Comment)));
    }

    #[test]
    fn markup_is_split() {
        let found = split(r#"<?xml v="1"?><a b='c>' d>x</a><!-- <n> --><br/>"#, Language::Xml);
        let wanted = [
            ("<?", Sign),
            ("xml", Tag),
            ("v", Key),
            ("=", Sign),
            ("\"1\"", Text),
            ("?><", Sign),
            ("a", Tag),
            ("b", Key),
            ("=", Sign),
            ("'c>'", Text),
            ("d", Key),
            (">", Sign),
            ("x", Plain),
            ("</", Sign),
            ("a", Tag),
            (">", Sign),
            ("<!-- <n> -->", Comment),
            ("<", Sign),
            ("br", Tag),
            ("/>", Sign),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn words_are_in_order() {
        assert!(SCRIPT_WORDS.is_sorted() && GRAPH_WORDS.is_sorted());
    }

    #[test]
    fn texts_that_do_not_end_are_no_trouble() {
        for text in
            ["\"a", "'\\", "/*", "<a b=\"", "<!--", "<![CDATA[", "`é", "\"\"\"", "é", "-", "<", "/", "€=", "```"]
        {
            for language in [Language::Json, Language::JavaScript, Language::GraphQl, Language::Xml, Language::Markdown]
            {
                let parts = parts(text, language);
                assert!(parts.iter().all(|(at, _)| text.is_char_boundary(*at)), "{text} {language:?}");
            }
        }
    }

    #[test]
    fn a_piece_has_its_own_parts() {
        let parts = parts("{\"ab\": 1}", Language::Json);
        let found: Vec<_> = within(&parts, 3..8).collect();
        assert_eq!(found, [(3..5, Key), (5..7, Sign), (7..8, Number)]);
        assert_eq!(within(&[], 0..3).count(), 0);
    }
}
