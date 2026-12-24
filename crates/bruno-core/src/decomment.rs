//! Removes comments from JSON bodies.

use crate::tokens;

/// Takes the `//` and `/* */` comments out of a JSON text, or the `<!-- -->` ones out of markup.
/// A text that is no markup and cannot be read as JavaScript is an error.
pub fn decomment(code: &str) -> Result<String, String> {
    let is_markup = code.trim_start_matches([' ', '\t', '\r', '\n']).starts_with('<');
    let regexes = if is_markup { Vec::new() } else { tokens::regexes(code)? };
    let is_in_regex = |at: usize| regexes.iter().any(|regex| regex.contains(&at));
    // The end of most lines.
    let (windows, all) = (code.matches("\r\n").count(), code.matches('\n').count());
    let eol = if windows > all - windows { "\r\n" } else { "\n" };
    let (mut out, mut indent) = (String::with_capacity(code.len()), String::new());
    let (mut is_empty_line, mut at) = (true, 0);
    while let Some(c) = code[at..].chars().next() {
        let rest = &code[at..];
        let is_plain = !is_markup && !code[..at].ends_with('\\');
        let block = match is_markup {
            true => rest.starts_with("<!--").then_some(("<!--", "-->")),
            false => (is_plain && rest.starts_with("/*")).then_some(("/*", "*/")),
        };
        let is_line_comment = is_plain && rest.starts_with("//");
        if (block.is_some() || is_line_comment) && !is_in_regex(at) {
            // Without an end, the comment is the rest of the text.
            let (start, end) = block.unwrap_or(("//", eol));
            let Some(length) = rest[start.len()..].find(end) else { return Ok(out) };
            at += start.len() + length;
            if block.is_some() {
                at += end.len();
            }
            if is_empty_line {
                indent.clear();
                // A line that held only comments disappears with them.
                let gap = code[at..].find(eol).filter(|gap| code[at..at + gap].bytes().all(|b| b" \t".contains(&b)));
                at += gap.map_or(0, |gap| gap + eol.len());
            }
            continue;
        }
        at += c.len_utf8();
        match c {
            '\r' | '\n' => is_empty_line |= rest.starts_with(eol),
            ' ' | '\t' if is_empty_line => {
                indent.push(c);
                continue;
            }
            ' ' | '\t' => {}
            _ => {
                is_empty_line &= block.is_some() || is_line_comment;
                out += &std::mem::take(&mut indent);
            }
        }
        out.push(c);
        if is_plain && matches!(c, '"' | '\'' | '`') && !is_in_regex(at - 1) {
            let mut end = at;
            loop {
                let Some(length) = code[end..].find(c) else { return Ok(out) };
                end += length;
                let is_closed = code[..end].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 0;
                end += 1;
                if is_closed {
                    break;
                }
            }
            out += &code[at..end];
            at = end;
        }
    }
    Ok(out)
}
