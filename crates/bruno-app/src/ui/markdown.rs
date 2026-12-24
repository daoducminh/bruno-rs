//! Shows documentation that is written in Markdown.

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, vec2, FontId, Label, Layout, OpenUrl, RichText, Sense, Stroke, Ui};

use super::widgets::rule;
use crate::theme::{plain, strong, theme, Theme};

#[derive(Clone, PartialEq, Debug)]
enum Block {
    Heading(usize, String),
    Text(String),
    Code(String),
    Quote(Vec<Block>),
    /// The depth, what stands in front, and the text.
    Point(usize, String, String),
    Table(Vec<Vec<String>>),
    Rule,
}

/// A piece of a line that looks the same.
#[derive(Clone, PartialEq, Default, Debug)]
struct Span {
    text: String,
    is_strong: bool,
    is_slanted: bool,
    is_struck: bool,
    is_code: bool,
    link: Option<String>,
}

pub fn show(ui: &mut Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 7.0;
    for block in blocks(text) {
        paint(ui, &block);
    }
}

fn paint(ui: &mut Ui, block: &Block) {
    let theme = theme(ui);
    match block {
        Block::Heading(level, text) => {
            let size = [21.0, 17.5, 15.0, 14.0, 13.0, 13.0][(level - 1).min(5)];
            ui.add_space(if *level < 3 { 7.0 } else { 3.0 });
            line(ui, text, strong(size));
            if *level < 3 {
                rule(ui);
            }
        }
        Block::Text(text) => line(ui, text, plain(13.5)),
        Block::Code(code) => {
            egui::Frame::new().fill(theme.side).corner_radius(6).inner_margin(10).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(Label::new(RichText::new(code).monospace().size(12.5)).wrap().selectable(true));
            });
        }
        Block::Quote(blocks) => {
            let shown = egui::Frame::new()
                .inner_margin(egui::Margin { left: 14, ..Default::default() })
                .show(ui, |ui| blocks.iter().for_each(|block| paint(ui, block)));
            let rect = shown.response.rect;
            ui.painter().vline(rect.left() + 3.0, rect.y_range(), Stroke::new(3.0, theme.line));
        }
        Block::Point(depth, sign, text) => {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(8.0 + 18.0 * *depth as f32);
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 17.0), Sense::hover());
                match sign.as_str() {
                    "[ ]" | "[x]" => {
                        let square =
                            egui::Rect::from_center_size(rect.left_center() + vec2(5.0, 1.0), vec2(11.0, 11.0));
                        let stroke = Stroke::new(1.0, theme.soft);
                        ui.painter().rect_stroke(square, 2, stroke, egui::StrokeKind::Inside);
                        if sign == "[x]" {
                            ui.painter().rect_filled(square.shrink(2.5), 1, theme.accent);
                        }
                    }
                    "" => drop(ui.painter().circle_filled(rect.left_center() + vec2(4.0, 1.0), 2.2, theme.soft)),
                    number => {
                        let place = rect.left_center() + vec2(12.0, 0.0);
                        ui.painter().text(place, egui::Align2::RIGHT_CENTER, number, plain(13.0), theme.soft);
                    }
                }
                ui.vertical(|ui| line(ui, text, plain(13.5)));
            });
        }
        Block::Table(rows) => {
            let id = ui.next_auto_id();
            let count = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
            let width = (ui.available_width() / count as f32 - 12.0).max(50.0);
            egui::Grid::new(id).striped(true).spacing([12.0, 8.0]).show(ui, |ui| {
                for (number, row) in rows.iter().enumerate() {
                    for cell in row {
                        ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_max_width(width);
                            line(ui, cell, if number == 0 { strong(13.0) } else { plain(13.0) });
                        });
                    }
                    ui.end_row();
                }
            });
        }
        Block::Rule => rule(ui),
    }
}

/// A line with its links, which can be clicked.
fn line(ui: &mut Ui, text: &str, font: FontId) {
    let theme = theme(ui);
    let spans = spans(text);
    if spans.iter().all(|span| span.link.is_none()) {
        let mut job = LayoutJob::default();
        spans.iter().for_each(|span| append(&mut job, span, &font, theme));
        ui.add(Label::new(job).wrap().selectable(true));
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in &spans {
            let mut job = LayoutJob::default();
            append(&mut job, span, &font, theme);
            let label = Label::new(job).wrap();
            let Some(link) = &span.link else {
                ui.add(label.selectable(true));
                continue;
            };
            let response = ui.add(label.sense(Sense::click())).on_hover_text(link);
            // Only what leads into the web. A file could be a program.
            let is_web = ["http://", "https://", "mailto:"].iter().any(|start| link.starts_with(start));
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && is_web {
                ui.ctx().open_url(OpenUrl::new_tab(link));
            }
        }
    });
}

fn append(job: &mut LayoutJob, span: &Span, font: &FontId, theme: &Theme) {
    let mut format = TextFormat::simple(font.clone(), theme.text);
    if span.is_strong {
        format.font_id = strong(font.size);
    }
    if span.is_code {
        format.font_id = FontId::monospace(font.size * 0.93);
        format.background = theme.raised;
    }
    if span.link.is_some() {
        format.color = theme.accent;
    }
    if span.is_struck {
        format.strikethrough = Stroke::new(1.0, theme.soft);
    }
    format.italics = span.is_slanted;
    job.append(&span.text, 0.0, format);
}

/// Splits a text into its parts.
fn blocks(text: &str) -> Vec<Block> {
    let mut found = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut lines = text.lines().peekable();
    let end = |paragraph: &mut Vec<&str>, found: &mut Vec<Block>| {
        if !paragraph.is_empty() {
            found.push(Block::Text(std::mem::take(paragraph).join(" ")));
        }
    };
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        let depth = line.len() - line.trim_start().len();
        let fence = trimmed.get(..3).filter(|start| ["```", "~~~"].contains(start));
        if let Some(fence) = fence {
            end(&mut paragraph, &mut found);
            let code = lines.by_ref().take_while(|line| !line.trim_start().starts_with(fence));
            let code = code.map(|line| line.get(depth.min(line.len() - line.trim_start().len())..).unwrap_or(line));
            found.push(Block::Code(code.collect::<Vec<_>>().join("\n")));
        } else if trimmed.is_empty() {
            end(&mut paragraph, &mut found);
        } else if let Some((level, text)) = heading(trimmed) {
            end(&mut paragraph, &mut found);
            found.push(Block::Heading(level, text.into()));
        } else if is_rule(trimmed) {
            end(&mut paragraph, &mut found);
            found.push(Block::Rule);
        } else if trimmed.starts_with('>') {
            end(&mut paragraph, &mut found);
            let strip = |line: &str| {
                let line = line.trim_start().trim_start_matches('>');
                line.strip_prefix(' ').unwrap_or(line).to_string()
            };
            let mut quoted = vec![strip(trimmed)];
            while let Some(line) = lines.next_if(|line| line.trim_start().starts_with('>')) {
                quoted.push(strip(line));
            }
            found.push(Block::Quote(blocks(&quoted.join("\n"))));
        } else if let Some((sign, text)) = point(trimmed) {
            end(&mut paragraph, &mut found);
            let mut text = text.to_string();
            // Lines that are moved in go on with the point.
            while let Some(line) = lines.next_if(|line| {
                let inner = line.trim_start();
                !inner.is_empty()
                    && line.len() - inner.len() > depth
                    && point(inner).is_none()
                    && !inner.starts_with("```")
            }) {
                text = format!("{text} {}", line.trim());
            }
            found.push(Block::Point(depth.div_ceil(2).min(8), sign, text));
        } else if trimmed.starts_with('|') && lines.peek().is_some_and(|next| is_table_rule(next)) {
            end(&mut paragraph, &mut found);
            lines.next();
            let mut rows = vec![cells(trimmed)];
            while let Some(line) = lines.next_if(|line| line.trim_start().starts_with('|')) {
                rows.push(cells(line.trim()));
            }
            found.push(Block::Table(rows));
        } else {
            paragraph.push(trimmed);
            // Two spaces at the end of a line keep the next one on its own.
            if line.ends_with("  ") {
                end(&mut paragraph, &mut found);
            }
        }
    }
    end(&mut paragraph, &mut found);
    found
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.len() - line.trim_start_matches('#').len();
    let text = line[level..].strip_prefix(' ')?;
    (1..=6).contains(&level).then(|| (level, text.trim().trim_end_matches('#').trim_end()))
}

fn is_rule(line: &str) -> bool {
    ['-', '*', '_'].iter().any(|sign| {
        let count = line.chars().filter(|c| c == sign).count();
        count >= 3 && line.chars().all(|c| c == *sign || c == ' ')
    })
}

fn is_table_rule(line: &str) -> bool {
    let line = line.trim();
    line.contains('-') && line.contains('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn cells(line: &str) -> Vec<String> {
    line.trim_start_matches('|').trim_end_matches('|').split('|').map(|cell| cell.trim().to_string()).collect()
}

/// What stands in front of a point of a list, and its text.
fn point(line: &str) -> Option<(String, &str)> {
    if let Some(text) = ["- ", "* ", "+ "].iter().find_map(|sign| line.strip_prefix(sign)) {
        for (box_, sign) in [("[ ] ", "[ ]"), ("[x] ", "[x]"), ("[X] ", "[x]")] {
            if let Some(text) = text.strip_prefix(box_) {
                return Some((sign.into(), text));
            }
        }
        return Some((String::new(), text));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let text = line[digits..].strip_prefix(". ").or(line[digits..].strip_prefix(") "))?;
    (1..=9).contains(&digits).then(|| (format!("{}.", &line[..digits]), text))
}

/// Splits a line at the signs that change how it looks.
fn spans(line: &str) -> Vec<Span> {
    let mut found: Vec<Span> = Vec::new();
    let mut now = Span::default();
    let mut rest = line;
    let end = |now: &mut Span, found: &mut Vec<Span>| {
        if !now.text.is_empty() {
            found.push(now.clone());
            now.text.clear();
        }
    };
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '\\' if after.starts_with(|c: char| c.is_ascii_punctuation()) => {
                now.text.push_str(&after[..1]);
                rest = &after[1..];
            }
            '`' => match after.find('`') {
                Some(length) => {
                    end(&mut now, &mut found);
                    found.push(Span { text: after[..length].into(), is_code: true, ..now.clone() });
                    rest = &after[length + 1..];
                }
                None => {
                    now.text.push(c);
                    rest = after;
                }
            },
            '*' | '_' if after.starts_with(c) && (now.is_strong || after[1..].contains(&format!("{c}{c}"))) => {
                end(&mut now, &mut found);
                now.is_strong = !now.is_strong;
                rest = &after[1..];
            }
            '~' if after.starts_with('~') && (now.is_struck || after[1..].contains("~~")) => {
                end(&mut now, &mut found);
                now.is_struck = !now.is_struck;
                rest = &after[1..];
            }
            '*' | '_' if is_slant(&now, after, c) => {
                end(&mut now, &mut found);
                now.is_slanted = !now.is_slanted;
                rest = after;
            }
            '[' | '!' => match link(rest) {
                Some((text, address, length)) => {
                    end(&mut now, &mut found);
                    found.push(Span { text: text.into(), link: Some(address.into()), ..now.clone() });
                    rest = &rest[length..];
                }
                None => {
                    now.text.push(c);
                    rest = after;
                }
            },
            'h' if rest.starts_with("https://") || rest.starts_with("http://") => {
                end(&mut now, &mut found);
                let length =
                    rest.find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | '"')).unwrap_or(rest.len());
                let address = rest[..length].trim_end_matches(['.', ',', ';', ':', '!', '?']);
                found.push(Span { text: address.into(), link: Some(address.into()), ..now.clone() });
                rest = &rest[address.len()..];
            }
            _ => {
                now.text.push(c);
                rest = after;
            }
        }
    }
    end(&mut now, &mut found);
    found
}

/// Whether a sign begins or ends slanted text. In `snake_case` it does not.
fn is_slant(now: &Span, after: &str, sign: char) -> bool {
    if now.is_slanted {
        return !now.text.ends_with(' ');
    }
    let is_in_word = sign == '_' && now.text.ends_with(char::is_alphanumeric);
    !is_in_word
        && after.starts_with(|c: char| !c.is_whitespace() && c != sign)
        && after.chars().skip(1).any(|c| c == sign)
}

/// A link or a picture at the start of a text: its words, its address and how long it is.
fn link(text: &str) -> Option<(&str, &str, usize)> {
    let start = if text.starts_with("![") { 2 } else { 1 };
    let words = text.get(start..).filter(|_| text[start - 1..].starts_with('['))?;
    let end = words.find("](")?;
    let address = &words[end + 2..];
    let length = address.find(')')?;
    let shown = address[..length].split(" \"").next().unwrap_or_default().trim();
    (!words[..end].contains('[')).then_some((&words[..end], shown, start + end + 2 + length + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_has_blocks() {
        let text = "# Title #\nOne\ntwo  \nthree\n\n- a\n  b\n  - [x] c\n1. d\n\n> q\n> r\n\n```js\n  x\n```\n---\n| A | B |\n|---|:-:|\n| 1 | 2 |";
        let expected = [
            Block::Heading(1, "Title".into()),
            Block::Text("One two".into()),
            Block::Text("three".into()),
            Block::Point(0, String::new(), "a b".into()),
            Block::Point(1, "[x]".into(), "c".into()),
            Block::Point(0, "1.".into(), "d".into()),
            Block::Quote(vec![Block::Text("q r".into())]),
            Block::Code("  x".into()),
            Block::Rule,
            Block::Table(vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]),
        ];
        assert_eq!(blocks(text), expected);
    }

    #[test]
    fn a_line_has_spans() {
        let plain = |text: &str| Span { text: text.into(), ..Span::default() };
        assert_eq!(spans("a_b_c * d"), [plain("a_b_c * d")]);
        let found = spans("a **b** *c* `*d*` [e](http://f \"g\") \\*h ~~i~~");
        assert_eq!(found[1], Span { is_strong: true, ..plain("b") });
        assert_eq!(found[3], Span { is_slanted: true, ..plain("c") });
        assert_eq!(found[5], Span { is_code: true, ..plain("*d*") });
        assert_eq!(found[7], Span { link: Some("http://f".into()), ..plain("e") });
        assert_eq!(found[8].text, " *h ");
        assert_eq!(found[9], Span { is_struck: true, ..plain("i") });
        let found = spans("see https://a.b/c.");
        assert_eq!((found[1].text.as_str(), found[2].text.as_str()), ("https://a.b/c", "."));
    }

    #[test]
    fn nothing_breaks_the_reader() {
        for text in [
            "", "*", "**", "`", "[", "![", "[a](", "\\", "_", "~~", "|", "|\n|-", "```", ">", "#", "é*é", "*é",
            "[é](é)",
        ] {
            for text in [text.to_string(), format!("{text}\n{text}"), format!("é{text}é")] {
                let _ = blocks(&text);
                let _ = spans(&text);
            }
        }
    }
}
