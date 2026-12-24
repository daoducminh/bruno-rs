//! Fields for text with variables: one line, or a whole script.

use std::sync::Arc;

use eframe::egui::cache::{ComputerMut, FrameCache};
use eframe::egui::text::{ByteIndex, CCursor, CCursorRange, LayoutJob, LayoutSection, TextFormat};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::text_selection::text_cursor_state::{byte_index_from_char_index, char_index_from_byte_index};
use eframe::egui::{
    self, vec2, Align2, Color32, EventFilter, FontId, Frame, Galley, Id, Key, Margin, Modifiers, Response, Role,
    ScrollArea, TextBuffer, TextEdit, Ui, WidgetInfo,
};

use super::suggest;
use super::widgets::field_frame;
use crate::model::address::placeholders;
use crate::model::variables::{Scope, Variables};
use crate::syntax::{self, Kind, Language};
use crate::theme::{code_font, plain, theme, Theme, BASE};

impl Theme {
    pub fn code(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Plain => self.text,
            Kind::Key => self.blue,
            Kind::Text => self.green,
            Kind::Number => self.amber,
            Kind::Word => self.violet,
            Kind::Comment => self.faint,
            Kind::Sign => self.soft,
            Kind::Tag => self.blue,
            Kind::Call => self.teal,
        }
    }

    pub fn variable(&self, variables: &Variables, name: &str) -> Color32 {
        match variables.get(name).map(|variable| variable.scope) {
            None => self.red,
            Some(Scope::Prompt) => self.violet,
            Some(_) => self.accent,
        }
    }
}

/// Lays out one line, with the variables in their colours.
fn line_galley(ui: &Ui, text: &str, font: &FontId, color: Color32, variables: &Variables) -> Arc<Galley> {
    let theme = theme(ui);
    let mut job = LayoutJob { break_on_newline: false, ..LayoutJob::default() };
    let mut at = 0;
    let format = |color| TextFormat::simple(font.clone(), color);
    for range in placeholders(text) {
        job.append(&text[at..range.start], 0.0, format(color));
        let name = &text[range.start + 2..range.end - 2];
        job.append(&text[range.clone()], 0.0, format(theme.variable(variables, name)));
        at = range.end;
    }
    job.append(&text[at..], 0.0, format(color));
    job.keep_trailing_whitespace = true;
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// A field for one line of text with variables.
pub struct Line<'a> {
    pub id: Id,
    pub hint: &'a str,
    pub variables: &'a Variables,
    pub width: f32,
    pub is_secret: bool,
    /// Without a border, for a place that already has one.
    pub is_bare: bool,
    /// For text that is switched off.
    pub is_faint: bool,
    pub font: FontId,
    /// Words that this field often holds.
    pub names: &'a [&'a str],
    /// What the field is for, if there is no text next to it that says so.
    pub label: String,
}

impl<'a> Line<'a> {
    pub fn new(id: Id, variables: &'a Variables) -> Self {
        let font = plain(BASE);
        Line {
            id,
            hint: "",
            variables,
            width: f32::INFINITY,
            is_secret: false,
            is_bare: false,
            is_faint: false,
            font,
            names: &[],
            label: String::new(),
        }
    }

    pub fn called(self, label: impl Into<String>) -> Self {
        Line { label: label.into(), ..self }
    }

    pub fn hint(self, hint: &'a str) -> Self {
        Line { hint, ..self }
    }

    pub fn width(self, width: f32) -> Self {
        Line { width, ..self }
    }

    pub fn secret(self, is_secret: bool) -> Self {
        Line { is_secret, ..self }
    }

    pub fn names(self, names: &'a [&'a str]) -> Self {
        Line { names, ..self }
    }

    /// Without a border of its own.
    pub fn bare(self) -> Self {
        Line { is_bare: true, ..self }
    }

    pub fn show(self, ui: &mut Ui, text: &mut String) -> Response {
        let theme = theme(ui);
        let keys = suggest::keys(ui, self.id);
        let has_focus = ui.memory(|memory| memory.has_focus(self.id));
        let color = if self.is_faint { theme.faint } else { theme.text };
        let (font, variables) = (self.font.clone(), self.variables);
        let mut layouter =
            move |ui: &Ui, text: &dyn TextBuffer, _: f32| line_galley(ui, text.as_str(), &font, color, variables);
        let frame = match self.is_bare {
            true => Frame::new().inner_margin(Margin::symmetric(9, 7)),
            false => field_frame(ui, has_focus).inner_margin(Margin::symmetric(9, 6)),
        };
        let mut edit = TextEdit::singleline(text)
            .id(self.id)
            .hint_text(self.hint)
            .font(self.font.clone())
            .frame(frame)
            .desired_width(self.width)
            .event_filter(EventFilter {
                tab: keys.is_open,
                escape: keys.is_open,
                horizontal_arrows: true,
                vertical_arrows: keys.is_open,
            });
        if self.is_secret {
            edit = edit.password(true);
        } else {
            edit = edit.layouter(&mut layouter);
        }
        let output = edit.show(ui);
        let mut response = output.response.response.clone();
        if !self.label.is_empty() {
            let role = if self.is_secret { Role::PasswordInput } else { Role::TextInput };
            response.widget_info(|| WidgetInfo::labeled(role, ui.is_enabled(), &self.label));
        }
        if !self.is_secret {
            if suggest::show(ui, self.id, text, &output, self.variables, self.names, keys) {
                response.mark_changed();
            }
            suggest::hint(text, &output, self.variables);
        }
        response
    }
}

/// Remembers the colours of texts, because splitting them takes time.
#[derive(Default)]
struct Painter;

type Input<'a> = (&'a str, Language, bool, u32, u64);

impl ComputerMut<Input<'_>, LayoutJob> for Painter {
    fn compute(&mut self, (text, language, is_dark, size, _): Input) -> LayoutJob {
        let theme = if is_dark { &crate::theme::DARK } else { &crate::theme::LIGHT };
        code_job(text, language, theme, &FontId::monospace(f32::from_bits(size)))
    }
}

fn code_job(text: &str, language: Language, theme: &Theme, font: &FontId) -> LayoutJob {
    let format = |kind| TextFormat::simple(font.clone(), theme.code(kind));
    let mut job = LayoutJob { text: text.into(), keep_trailing_whitespace: true, ..LayoutJob::default() };
    let parts = if text.len() > 400_000 { vec![(0, Kind::Plain)] } else { syntax::parts(text, language) };
    let mut sections = syntax::within(&parts, 0..text.len()).peekable();
    let mut start = 0;
    while let Some((range, kind)) = sections.next() {
        let end = if sections.peek().is_some() { range.end } else { text.len() };
        let byte_range = ByteIndex(start)..ByteIndex(end);
        job.sections.push(LayoutSection::new(byte_range, format(kind)));
        start = end;
    }
    if job.sections.is_empty() {
        // Without a font, the first line of an empty field would have no height.
        job.sections.push(LayoutSection::new(ByteIndex(0)..ByteIndex(0), format(Kind::Plain)));
    }
    job
}

/// Gives the variables in a laid out text their colours.
fn mark_variables(job: &mut LayoutJob, theme: &Theme, variables: &Variables) {
    let found = placeholders(&job.text);
    if found.is_empty() {
        return;
    }
    let mut sections = Vec::with_capacity(job.sections.len() + found.len() * 2);
    let mut found = found.into_iter().peekable();
    for section in std::mem::take(&mut job.sections) {
        let (mut at, end) = (section.byte_range.start.0, section.byte_range.end.0);
        while at < end {
            while found.next_if(|range| range.end <= at).is_some() {}
            let (stop, color) = match found.peek() {
                Some(range) if range.start <= at => {
                    let name = &job.text[range.start + 2..range.end - 2];
                    (range.end.min(end), Some(theme.variable(variables, name)))
                }
                Some(range) => (range.start.min(end), None),
                None => (end, None),
            };
            let mut part = section.clone();
            part.byte_range = ByteIndex(at)..ByteIndex(stop);
            part.format.color = color.unwrap_or(part.format.color);
            sections.push(part);
            at = stop;
        }
    }
    job.sections = sections;
}

/// A field for code, with line numbers.
pub struct Editor<'a> {
    pub id: Id,
    /// What is in it.
    pub label: &'a str,
    pub language: Language,
    pub variables: Option<&'a Variables>,
    pub hint: &'a str,
    /// How much room it takes. The rest scrolls.
    pub height: f32,
}

impl Editor<'_> {
    pub fn show(self, ui: &mut Ui, text: &mut String) -> Response {
        let theme = theme(ui);
        let font = code_font(ui);
        let has_focus = ui.memory(|memory| memory.has_focus(self.id));
        let keys = suggest::keys(ui, self.id);
        let is_edited = has_focus && type_code(ui, self.id, text, self.language);

        let digits = text.bytes().filter(|c| *c == b'\n').count().max(9).ilog10() + 1;
        let digit = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let gutter = digit * digits as f32 + 22.0;
        let (language, variables) = (self.language, self.variables);
        let (size, is_dark) = (font.size.to_bits(), ui.visuals().dark_mode);
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
            let mut job = ui.memory_mut(|memory| {
                let cache = memory.caches.cache::<FrameCache<LayoutJob, Painter>>();
                cache.get((text.as_str(), language, is_dark, size, 0)).clone()
            });
            if let Some(variables) = variables {
                mark_variables(&mut job, theme, variables);
            }
            job.wrap.max_width = width;
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };

        let frame = field_frame(ui, has_focus);
        let shown = frame.show(ui, |ui| {
            let height = (self.height - 2.0).max(60.0);
            ui.set_min_size(vec2(ui.available_width(), height));
            ui.set_max_height(height);
            let area = ScrollArea::vertical().id_salt(self.id.with("scroll")).auto_shrink(false);
            area.show(ui, |ui| {
                let margin = Margin { left: gutter as i8, right: 8, top: 8, bottom: 8 };
                let edit = TextEdit::multiline(text)
                    .id(self.id)
                    .hint_text(egui::RichText::new(self.hint).font(font.clone()))
                    .font(font.clone())
                    .frame(Frame::new().inner_margin(margin))
                    .desired_width(f32::INFINITY)
                    .min_size(vec2(0.0, height - 2.0))
                    .align(Align2::LEFT_TOP)
                    .event_filter(EventFilter {
                        tab: true,
                        escape: keys.is_open,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                    })
                    .layouter(&mut layouter);
                let output = edit.show(ui);
                let left = output.response.rect.left() + gutter - 12.0;
                line_numbers(ui, &output.galley, output.galley_pos.y, left, &font, theme.faint);
                let mut response = output.response.response.clone();
                response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, ui.is_enabled(), self.label));
                if let Some(variables) = self.variables {
                    if suggest::show(ui, self.id, text, &output, variables, &[], keys) {
                        response.mark_changed();
                    }
                    suggest::hint(text, &output, variables);
                }
                response
            })
        });
        let mut response = shown.inner.inner;
        if is_edited {
            response.mark_changed();
        }
        response
    }
}

/// Paints the numbers of the lines that are on the screen.
fn line_numbers(ui: &Ui, galley: &Galley, top: f32, right: f32, font: &FontId, color: Color32) {
    let visible = ui.clip_rect().y_range();
    let small = FontId::monospace(font.size * 0.88);
    let (mut number, mut is_start) = (1, true);
    for row in &galley.rows {
        let y = row.rect().translate(vec2(0.0, top)).y_range();
        if y.min > visible.max {
            break;
        }
        if is_start && y.max >= visible.min {
            let at = egui::pos2(right, y.center());
            ui.painter().text(at, Align2::RIGHT_CENTER, number, small.clone(), color);
        }
        is_start = row.ends_with_newline;
        number += usize::from(is_start);
    }
}

/// Handles the keys that work in another way in code: Tab moves lines, Enter keeps the indent, brackets come in pairs.
fn type_code(ui: &Ui, id: Id, text: &mut String, language: Language) -> bool {
    if language == Language::Text || language == Language::Markdown {
        return false;
    }
    let Some(mut state) = TextEditState::load(ui.ctx(), id) else { return false };
    let Some(range) = state.cursor.char_range() else { return false };
    let [start, end] = range.sorted_cursors().map(|cursor| byte_index_from_char_index(text, cursor.index).0);
    let press = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
    let line = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let selection = if press(Modifiers::SHIFT, Key::Tab) {
        let (block, removed) = outdented(&text[line..end]);
        let first = indent(&text[line..end]).min(2);
        text.replace_range(line..end, &block);
        (start.saturating_sub(first).max(line), end - removed)
    } else if press(Modifiers::NONE, Key::Tab) {
        if text[start..end].contains('\n') {
            let block = text[line..end].split('\n').map(|line| match line.is_empty() {
                true => String::new(),
                false => format!("  {line}"),
            });
            let block = block.collect::<Vec<_>>().join("\n");
            let added = block.len() - (end - line);
            text.replace_range(line..end, &block);
            (start + 2, end + added)
        } else {
            text.replace_range(start..end, "  ");
            (start + 2, start + 2)
        }
    } else if press(Modifiers::NONE, Key::Enter) {
        let blank = &text[line..line + indent(&text[line..start])];
        let opens = text[..start].trim_end_matches([' ', '\t']).ends_with(['{', '[', '(']);
        let closes = text[end..].trim_start_matches([' ', '\t']).starts_with(['}', ']', ')']);
        let more = if opens { "  " } else { "" };
        let new = format!("\n{blank}{more}");
        let rest = if opens && closes { format!("\n{blank}") } else { String::new() };
        let cursor = start + new.len();
        text.replace_range(start..end, &format!("{new}{rest}"));
        (cursor, cursor)
    } else {
        return false;
    };
    let cursor = |at: usize| CCursor::new(char_index_from_byte_index(text, ByteIndex(at)));
    state.cursor.set_char_range(Some(CCursorRange::two(cursor(selection.0), cursor(selection.1))));
    state.store(ui.ctx(), id);
    true
}

/// Lines with up to two spaces less in front, and how many bytes that saves.
fn outdented(block: &str) -> (String, usize) {
    let lines =
        block.split('\n').map(|line| line.strip_prefix("  ").or(line.strip_prefix([' ', '\t'])).unwrap_or(line));
    let new = lines.collect::<Vec<_>>().join("\n");
    let removed = block.len() - new.len();
    (new, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_move_to_the_left() {
        assert_eq!(outdented("    a\n b\n\tc\nd"), ("  a\nb\nc\nd".into(), 4));
    }

    #[test]
    fn colours_cover_the_whole_text() {
        for text in ["", "{\"a\": \"{{b}} c\"}\n", "  ", "{{a}}{{b}}"] {
            let mut job = code_job(text, Language::Json, &crate::theme::LIGHT, &FontId::monospace(13.0));
            mark_variables(&mut job, &crate::theme::LIGHT, &Variables::default());
            let mut at = 0;
            for section in &job.sections {
                assert_eq!(section.byte_range.start.0, at, "{text}");
                at = section.byte_range.end.0;
            }
            assert_eq!(at, text.len(), "{text}");
        }
        let mut job = code_job("\"{{b}}\"", Language::Json, &crate::theme::LIGHT, &FontId::monospace(13.0));
        mark_variables(&mut job, &crate::theme::LIGHT, &Variables::default());
        let colors: Vec<_> = job.sections.iter().map(|section| section.format.color).collect();
        let (text, unknown) = (crate::theme::LIGHT.green, crate::theme::LIGHT.red);
        assert_eq!(colors, [text, unknown, text]);
    }
}
