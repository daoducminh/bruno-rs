//! Shows script errors with the lines around them, in the user's own files.

use std::sync::LazyLock;

use fancy_regex::Regex;
use serde_json::Value;

use crate::script::{ScriptError, WRAPPER_LINES};
use bruno_lang::js;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    PreRequest,
    PostResponse,
    Test,
}

struct Frame {
    file: String,
    line: usize,
    /// What follows the line number, such as `:5)`.
    tail: String,
}

fn frame(line: &str) -> Option<Frame> {
    // INFALLIBLE: constant patterns.
    static AT: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        [r"at (?:[^\s(]+\s*)?\(((?:[A-Za-z]:)?[^:]+):(\d+)((?::\d+)?\))", r"at (?:.*?\()?((?:[A-Za-z]:)?[^:]+):(\d+)((?::\d+)?)"]
            .map(|p| Regex::new(p).expect("valid pattern"))
    });
    AT.iter().find_map(|at| {
        let c = at.captures(line).ok()??;
        let part = |i| c.get(i).map_or("", |m| m.as_str());
        part(1).contains(['/', '\\']).then(|| Frame { file: part(1).into(), line: part(2).parse().unwrap_or(0), tail: part(3).into() })
    })
}

fn lines(path: &str) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(str::to_string).collect())
}

/// The first line of a script inside its file, counted from 1.
fn block_start(path: &str, kind: Kind) -> Option<usize> {
    let lines = lines(path)?;
    if path.ends_with(".bru") {
        let head = match kind {
            Kind::PreRequest => "script:pre-request",
            Kind::PostResponse => "script:post-response",
            Kind::Test => "tests",
        };
        return lines.iter().position(|l| l.strip_prefix(head).is_some_and(|r| r.trim_start().starts_with('{'))).map(|i| i + 2);
    }
    if !path.ends_with(".yml") {
        return None;
    }
    let wanted = match kind {
        Kind::PreRequest => "before-request",
        Kind::PostResponse => "after-response",
        Kind::Test => "tests",
    };
    // Looks for `code:` in the list item whose `type:` matches.
    let (mut section, mut in_scripts, mut matches, mut code) = (false, None, false, None);
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if indent == 0 {
            section = trimmed.starts_with("runtime:") || trimmed.starts_with("request:");
            in_scripts = None;
            continue;
        }
        if section && trimmed == "scripts:" {
            in_scripts = Some(indent);
            continue;
        }
        let Some(depth) = in_scripts else { continue };
        let item = trimmed.strip_prefix("- ");
        if indent < depth || (indent == depth && item.is_none()) {
            in_scripts = None;
            continue;
        }
        if item.is_some() && indent <= depth + 2 {
            (matches, code) = (false, None);
        }
        let field = item.unwrap_or(trimmed);
        if indent <= depth + 4 {
            if let Some(kind) = field.strip_prefix("type:") {
                matches = kind.trim().trim_matches(['"', '\'']) == wanted;
            }
            if field.starts_with("code:") {
                code = Some(i + 2);
            }
        }
        if matches && code.is_some() {
            return code;
        }
    }
    None
}

struct Place {
    file: String,
    shown: String,
    line: usize,
}

/// Finds which file and line a line of the combined script came from.
fn locate(f: &Frame, kind: Kind, meta: &Value, shown: &str) -> Option<Place> {
    let same = |line| Place { file: f.file.clone(), shown: shown.into(), line };
    if !f.file.ends_with(".bru") && !f.file.ends_with(".yml") {
        return Some(same(f.line));
    }
    let Some(at) = f.line.checked_sub(WRAPPER_LINES).filter(|n| *n > 0) else { return Some(same(f.line)) };
    let number = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).map(|n| n as usize);
    let own = number(meta, "requestStartLine").zip(number(meta, "requestEndLine"));
    let Some((start, end)) = own else {
        return Some(same(block_start(&f.file, kind).map_or(at, |b| b + at - 1)));
    };
    if (start..=end).contains(&at) {
        return Some(same(match block_start(&f.file, kind) {
            Some(b) => (b + at - start).saturating_sub(1),
            None => at,
        }));
    }
    let segments = meta.get("segments").and_then(Value::as_array)?;
    let segment = segments.iter().find(|s| {
        number(s, "startLine").zip(number(s, "endLine")).is_some_and(|(a, b)| (a..=b).contains(&at))
    })?;
    let file = js::get_str(segment, "filePath")?.to_string();
    let line = (block_start(&file, kind)? + at - number(segment, "startLine")?).checked_sub(1)?;
    Some(Place { file, shown: js::get_str(segment, "displayPath")?.into(), line })
}

fn rewrite(line: &str, kind: Kind, meta: &Value) -> String {
    let Some(f) = frame(line) else { return line.into() };
    let Some(place) = locate(&f, kind, meta, "") else { return line.into() };
    let tail = &f.tail;
    line.replacen(&format!("{}:{}{tail}", f.file, f.line), &format!("{}:{}{tail}", place.file, place.line), 1)
}

pub fn format(error: &ScriptError, shown: &str, kind: Kind, meta: &Value) -> String {
    let plain = || {
        // Thrown values that are not errors have no stack and a name of their own.
        let head = if error.stack.is_empty() { format!("QuickJSUnwrapError: {}", error.message) } else { title(error) };
        format!("{}\n{head}\n{}", error.message, error.stack.trim_end())
    };
    let Some(first) = error.stack.lines().find_map(frame) else { return plain() };
    let stack = |rewritten: bool| {
        let lines = error.stack.lines().filter(|l| !l.trim().is_empty());
        lines.map(move |l| format!("    {}", if rewritten { rewrite(l, kind, meta) } else { l.into() }.trim()))
    };
    let Some(place) = locate(&first, kind, meta, shown) else {
        return std::iter::once(title(error)).chain(stack(false)).collect::<Vec<_>>().join("\n");
    };
    let source = [".bru", ".yml"].iter().any(|e| place.file.ends_with(e)).then(|| lines(&place.file)).flatten();
    let Some(source) = source.filter(|s| (1..=s.len()).contains(&place.line)) else { return plain() };
    let (from, to) = (place.line.saturating_sub(5).max(1), (place.line + 5).min(source.len()));
    let width = to.to_string().len();
    let mut out = vec![format!("File: {}", place.shown), String::new()];
    for n in from..=to {
        let mark = if n == place.line { '>' } else { ' ' };
        out.push(format!("{mark} {n:>width$} |  {}", source[n - 1]));
    }
    out.push(String::new());
    out.push(title(error));
    out.extend(stack(true));
    out.join("\n")
}

fn title(e: &ScriptError) -> String {
    format!("{}: {}", e.name, e.message)
}

