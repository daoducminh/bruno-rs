//! Shows a text that nobody can change, however long it is, with parts to fold, a search and a selection.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use eframe::egui::text::{ByteIndex, CCursor, LayoutJob, LayoutSection, TextFormat};
use eframe::egui::text_selection::text_cursor_state::byte_index_from_char_index;
use eframe::egui::{
    self, pos2, vec2, Align2, CursorIcon, Event, EventFilter, FontId, Galley, Id, Key, Modifiers, Popup, Pos2, Rect,
    Response, Role, ScrollArea, Sense, Ui, WidgetInfo,
};

use super::widgets::{field_frame, icon_at, icon_button_in, input, menu_item, menu_item_with, soft};
use super::{keys_of, FIND};
use crate::icons;
use crate::syntax;
use crate::theme::{code_font, theme, Theme};
use crate::work::document::Document;

/// More places than these help nobody.
const MOST_PLACES: usize = 10_000;

/// A line on the screen. A long line of the text takes several.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Row {
    line: usize,
    start: usize,
    end: usize,
}

#[derive(Default)]
struct Search {
    is_open: bool,
    wants_focus: bool,
    needle: String,
    has_case: bool,
    places: Vec<Range<usize>>,
    now: usize,
}

/// A text with what somebody has done to look at it.
#[derive(Default)]
pub struct Sight {
    document: Option<Arc<Document>>,
    rows: Vec<Row>,
    /// How many characters the rows hold. Another number asks for new rows.
    columns: usize,
    /// The first lines of parts that are folded.
    closed: HashSet<usize>,
    /// Where the selection starts and where the pointer is, in bytes.
    selection: Option<(usize, usize)>,
    search: Search,
    /// A place that has to come on the screen.
    goal: Option<usize>,
    /// How far the text is scrolled, and how much of it there is to see.
    offset: f32,
    height: f32,
}

impl Sight {
    pub fn document(&self) -> Option<&Arc<Document>> {
        self.document.as_ref()
    }

    /// Shows another text from its start.
    pub fn open(&mut self, document: Arc<Document>) {
        *self = Sight { search: std::mem::take(&mut self.search), document: Some(document), ..Sight::default() };
        self.search();
    }

    pub fn clear(&mut self) {
        *self = Sight::default();
    }

    /// Opens the field for the search.
    pub fn start_search(&mut self) {
        self.search.is_open = true;
        self.search.wants_focus = true;
        if let Some(chosen) = self.selected().filter(|text| !text.contains('\n') && text.len() < 200) {
            self.search.needle = chosen.to_string();
            self.search();
        }
    }

    fn range(&self) -> Option<Range<usize>> {
        let (from, to) = self.selection?;
        (from != to).then(|| from.min(to)..from.max(to))
    }

    /// The text that is marked.
    pub fn selected(&self) -> Option<&str> {
        self.document.as_ref()?.text.get(self.range()?)
    }

    fn search(&mut self) {
        let Some(document) = &self.document else { return };
        let search = &mut self.search;
        search.places = find_all(&document.text, &search.needle, search.has_case);
        search.now = search.now.min(search.places.len().saturating_sub(1));
    }

    /// Goes to a place that was found. `step` is how many places further it is.
    fn go(&mut self, step: isize) {
        let count = self.search.places.len();
        if count == 0 {
            return;
        }
        self.search.now = (self.search.now as isize + step).rem_euclid(count as isize) as usize;
        let place = self.search.places[self.search.now].clone();
        if let Some(document) = &self.document {
            // It must not hide in a part that is folded.
            let line = document.line_of(place.start);
            let count = self.closed.len();
            self.closed.retain(|first| !(*first < line && document.folds.get(first).is_some_and(|last| line < *last)));
            if self.closed.len() != count {
                self.columns = 0;
            }
        }
        self.goal = Some(place.start);
    }

    pub fn show(&mut self, ui: &mut Ui, id: Id) {
        if self.search.is_open {
            self.search_bar(ui, id);
        }
        let Some(document) = self.document.clone() else { return };
        let font = code_font(ui);
        let (cell, height) = ui.fonts_mut(|fonts| (fonts.glyph_width(&font, '0'), fonts.row_height(&font)));
        let height = (height * 1.18).round();
        let digits = document.lines.len().max(10).ilog10() + 1;
        let gutter = cell * digits as f32 + 30.0;
        let columns = (((ui.available_width() - gutter - 16.0) / cell) as usize).max(10);
        if self.columns != columns {
            // The text must not move away while the window changes its size.
            let top = self.rows.get((self.offset / height) as usize).map(|row| row.start);
            self.rows = layout(&document, columns, &self.closed);
            self.columns = columns;
            if let Some(top) = top.filter(|top| *top > 0 && self.goal.is_none()) {
                self.offset = self.row_of(top) as f32 * height;
            }
        }
        let whole = ui.available_rect_before_wrap();
        let mut area = ScrollArea::vertical().id_salt(id.with("scroll")).auto_shrink(false);
        area = match self.goal.take() {
            Some(goal) => {
                let top = self.row_of(goal) as f32 * height;
                let is_visible = top >= self.offset && top + height * 2.0 < self.offset + self.height;
                let middle = (top - whole.height() / 2.0).max(0.0);
                area.vertical_scroll_offset(if is_visible { self.offset } else { middle })
            }
            None => area.vertical_scroll_offset(self.offset),
        };
        let count = self.rows.len();
        ui.spacing_mut().item_spacing.y = 0.0;
        let shown = area.show_rows(ui, height, count, |ui, visible| {
            let place = Sheet { id, font, height, gutter, top: ui.max_rect().top() - visible.start as f32 * height };
            self.paint(ui, &document, &place, visible);
        });
        self.offset = shown.state.clamped_offset().y;
        self.height = shown.inner_rect.height();
    }

    fn row_of(&self, at: usize) -> usize {
        self.rows.partition_point(|row| row.start <= at).saturating_sub(1)
    }

    fn paint(&mut self, ui: &mut Ui, document: &Document, sheet: &Sheet, visible: Range<usize>) {
        let theme = theme(ui);
        let page = ui.clip_rect().intersect(ui.max_rect().expand2(vec2(0.0, 10_000.0)));
        let response = ui.interact(page, sheet.id, Sense::click_and_drag());
        response.widget_info(|| {
            let start: String = document.text.chars().take(2000).collect();
            WidgetInfo { current_text_value: Some(start), ..WidgetInfo::labeled(Role::Document, true, "Text") }
        });
        let left = ui.max_rect().left() + sheet.gutter;
        self.point(ui, document, sheet, &response, left);
        self.press_keys(ui, document, sheet, &response);

        let marked = self.range();
        let pointer = response.hover_pos();
        let painter = ui.painter().clone();
        let mut toggled = None;
        for (number, row) in visible.clone().zip(&self.rows[visible]) {
            let top = sheet.top + number as f32 * sheet.height;
            let band = Rect::from_min_size(pos2(page.left(), top), vec2(page.width(), sheet.height));
            let galley = galley(ui, document, *row, &sheet.font, theme);
            let at = pos2(left, top + (sheet.height - galley.size().y) / 2.0);
            let text = &document.text[row.start..row.end];
            let x = |byte: usize| {
                let chars = text[..byte.clamp(row.start, row.end) - row.start].chars().count();
                left + galley.pos_from_cursor(CCursor::new(chars)).left()
            };
            let mark = |range: &Range<usize>, color| {
                // The end of a line is a part of the text too.
                let beyond = if range.end > row.end && row.end == document.line(row.line).end { 5.0 } else { 0.0 };
                let (from, to) = (x(range.start), x(range.end) + beyond);
                painter.rect_filled(Rect::from_min_max(pos2(from, top), pos2(to, band.bottom())), 0, color);
            };
            if self.search.is_open {
                let places = &self.search.places;
                let first = places.partition_point(|place| place.end <= row.start);
                for (n, place) in places.iter().enumerate().skip(first).take_while(|(_, place)| place.start < row.end) {
                    mark(place, if n == self.search.now { theme.mark_now } else { theme.mark });
                }
            }
            if let Some(range) = marked.as_ref().filter(|range| range.start <= row.end && range.end > row.start) {
                mark(range, ui.visuals().selection.bg_fill);
            }
            let end = at.x + galley.size().x;
            painter.galley(at, galley, theme.text);

            let starts_line = document.lines[row.line] == row.start;
            if !starts_line {
                continue;
            }
            let number = FontId::monospace(sheet.font.size * 0.88);
            let place = pos2(left - 22.0, band.center().y);
            painter.text(place, Align2::RIGHT_CENTER, row.line + 1, number, theme.faint);
            let is_closed = self.closed.contains(&row.line);
            if document.folds.contains_key(&row.line) {
                let hot = Rect::from_min_max(pos2(left - 20.0, band.top()), pos2(left - 2.0, band.bottom()));
                let button = ui.interact(hot, sheet.id.with(("fold", row.line)), Sense::click());
                let is_near = pointer.is_some_and(|pointer| pointer.x < left) || button.hovered();
                if is_closed || is_near {
                    let icon = if is_closed { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN };
                    let color = if button.hovered() { theme.text } else { theme.faint };
                    icon_at(ui, hot.center(), icon, color, 11.0);
                }
                let mut is_clicked = button.on_hover_cursor(CursorIcon::PointingHand).clicked();
                if is_closed && row.end == document.line(row.line).end {
                    let count = document.folds[&row.line].saturating_sub(row.line + 1);
                    let words = if count == 1 { "1 line".to_string() } else { format!("{count} lines") };
                    is_clicked |= self.closed_mark(ui, sheet, row.line, pos2(end + 8.0, band.center().y), &words);
                }
                if is_clicked {
                    toggled = Some(row.line);
                }
            }
        }
        if let Some(line) = toggled {
            if !self.closed.remove(&line) {
                self.closed.insert(line);
            }
            self.columns = 0;
            ui.ctx().request_repaint();
        }
    }

    /// Stands for the lines that are folded.
    fn closed_mark(&self, ui: &Ui, sheet: &Sheet, line: usize, at: Pos2, words: &str) -> bool {
        let theme = theme(ui);
        let galley = ui.painter().layout_no_wrap(words.into(), crate::theme::plain(crate::theme::SMALL), theme.soft);
        let rect = Rect::from_min_size(at - vec2(0.0, 8.0), vec2(galley.size().x + 12.0, 16.0));
        let response = ui.interact(rect, sheet.id.with(("closed", line)), Sense::click());
        ui.painter().rect_filled(rect, 4, if response.hovered() { theme.selected } else { theme.raised });
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme.soft);
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    }

    /// The byte under a point of the screen.
    fn hit(&self, ui: &Ui, document: &Document, sheet: &Sheet, point: Pos2, left: f32) -> usize {
        let number = ((point.y - sheet.top) / sheet.height).max(0.0) as usize;
        let Some(row) = self.rows.get(number.min(self.rows.len().saturating_sub(1))) else { return 0 };
        let galley = galley(ui, document, *row, &sheet.font, theme(ui));
        let cursor = galley.cursor_from_pos(vec2(point.x - left, 1.0));
        row.start + byte_index_from_char_index(&document.text[row.start..row.end], cursor.index).0
    }

    /// Marks text with the pointer.
    fn point(&mut self, ui: &mut Ui, document: &Document, sheet: &Sheet, response: &Response, left: f32) {
        let over_text = response.hover_pos().is_some_and(|pointer| pointer.x >= left - 2.0);
        if over_text {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        let Some(pointer) = response.interact_pointer_pos() else {
            self.menu(document, response);
            return;
        };
        let (pressed, extends) = ui.input(|input| (input.pointer.primary_pressed(), input.modifiers.shift));
        let at = self.hit(ui, document, sheet, pointer, left);
        if pressed {
            response.request_focus();
            let from = self.selection.filter(|_| extends).map_or(at, |(from, _)| from);
            self.selection = Some((from, at));
        } else if response.dragged_by(egui::PointerButton::Primary) {
            self.selection = self.selection.map(|(from, _)| (from, at));
            // The text comes along when the pointer leaves the page.
            let page = ui.clip_rect();
            let beyond = (pointer.y - page.bottom()).max(0.0) + (pointer.y - page.top()).min(0.0);
            if beyond != 0.0 {
                ui.scroll_with_delta_animation(
                    vec2(0.0, -beyond.clamp(-60.0, 60.0)),
                    egui::style::ScrollAnimation::none(),
                );
                ui.ctx().request_repaint();
            }
        }
        if response.triple_clicked() || response.double_clicked() {
            let around = if response.triple_clicked() { line(document, at) } else { word(&document.text, at) };
            self.selection = Some((around.start, around.end));
        }
        self.menu(document, response);
    }

    fn menu(&mut self, document: &Document, response: &Response) {
        Popup::context_menu(response).show(|ui| {
            let copy = keys_of(ui, &egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::C));
            if menu_item_with(ui, icons::COPY, "Copy", &copy).clicked() {
                ui.ctx().copy_text(self.selected().unwrap_or(&document.text).to_string());
            }
            if menu_item(ui, icons::SELECT, "Select everything").clicked() {
                self.selection = Some((0, document.text.len()));
            }
            let keys = keys_of(ui, &FIND);
            if menu_item_with(ui, icons::SEARCH, "Find", &keys).clicked() {
                self.start_search();
            }
            if document.folds.is_empty() {
                return;
            }
            if menu_item(ui, icons::CHEVRON_RIGHT, "Fold everything").clicked() {
                // The outermost part stays open, or there would be nothing left to see.
                self.closed = document.folds.keys().copied().filter(|line| *line > 0).collect();
                self.columns = 0;
            }
            if menu_item(ui, icons::CHEVRON_DOWN, "Unfold everything").clicked() {
                self.closed.clear();
                self.columns = 0;
            }
        });
    }

    fn press_keys(&mut self, ui: &mut Ui, document: &Document, sheet: &Sheet, response: &Response) {
        if !response.has_focus() {
            return;
        }
        let filter = EventFilter { vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, filter));
        let page = ui.clip_rect().height() - sheet.height;
        let (copies, all, by) = ui.input_mut(|input| {
            let copies = input.events.iter().any(|event| matches!(event, Event::Copy | Event::Cut));
            let all = input.consume_key(Modifiers::COMMAND, Key::A);
            let mut by = 0.0;
            for (key, step) in [
                (Key::ArrowUp, -sheet.height),
                (Key::ArrowDown, sheet.height),
                (Key::PageUp, -page),
                (Key::PageDown, page),
                (Key::Home, -f32::MAX),
                (Key::End, f32::MAX),
            ] {
                if input.consume_key(Modifiers::NONE, key) {
                    by = step;
                }
            }
            (copies, all, by)
        });
        if all {
            self.selection = Some((0, document.text.len()));
        }
        if let Some(text) = self.selected().filter(|_| copies) {
            ui.ctx().copy_text(text.to_string());
        }
        if by != 0.0 {
            let end = self.rows.len() as f32 * sheet.height;
            let by = by.clamp(-end, end);
            ui.scroll_with_delta_animation(vec2(0.0, -by), egui::style::ScrollAnimation::none());
        }
    }

    fn search_bar(&mut self, ui: &mut Ui, id: Id) {
        let theme = theme(ui);
        let before = (self.search.needle.clone(), self.search.has_case);
        let mut step = 0;
        let frame = field_frame(ui, false).fill(theme.side).stroke(egui::Stroke::NONE).inner_margin(4);
        frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_width(ui.available_width());
                let width = (ui.available_width() - 200.0).clamp(90.0, 300.0);
                let field = ui.push_id(id.with("search"), |ui| input(ui, &mut self.search.needle, "Find", width)).inner;
                if std::mem::take(&mut self.search.wants_focus) {
                    field.request_focus();
                }
                let (enter, back, escape) = ui.input(|input| {
                    (input.key_pressed(Key::Enter), input.modifiers.shift, input.key_pressed(Key::Escape))
                });
                if field.lost_focus() && enter {
                    step = if back { -1 } else { 1 };
                    field.request_focus();
                }
                if escape && (field.has_focus() || field.lost_focus()) {
                    self.search.is_open = false;
                }
                let color = if self.search.has_case { theme.accent } else { theme.soft };
                if icon_button_in(ui, icons::LETTER_CASE, "Capital letters count", color, 24.0).clicked() {
                    self.search.has_case = !self.search.has_case;
                }
                let count = self.search.places.len();
                if !self.search.needle.is_empty() {
                    let many = if count == MOST_PLACES { "+" } else { "" };
                    soft(
                        ui,
                        if count == 0 { "Nothing".into() } else { format!("{} of {count}{many}", self.search.now + 1) },
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icon_button_in(ui, icons::X, "Close the search", theme.soft, 24.0).clicked() {
                        self.search.is_open = false;
                    }
                    if icon_button_in(ui, icons::CHEVRON_DOWN, "Next", theme.soft, 24.0).clicked() {
                        step = 1;
                    }
                    if icon_button_in(ui, icons::CHEVRON_UP, "Previous", theme.soft, 24.0).clicked() {
                        step = -1;
                    }
                });
            });
        });
        ui.add_space(4.0);
        if before != (self.search.needle.clone(), self.search.has_case) {
            self.search.now = 0;
            self.search();
            // The first one after what is on the screen, not the first of all.
            self.go(0);
        } else if step != 0 {
            self.go(step);
        }
    }
}

/// Where the text is on the screen.
struct Sheet {
    id: Id,
    font: FontId,
    /// Of a row.
    height: f32,
    gutter: f32,
    /// The place of the first row, which can be far above the window.
    top: f32,
}

/// One row, laid out with its colours.
fn galley(ui: &Ui, document: &Document, row: Row, font: &FontId, theme: &Theme) -> Arc<Galley> {
    let text = document.text[row.start..row.end].to_string();
    let mut job = LayoutJob { break_on_newline: false, keep_trailing_whitespace: true, ..LayoutJob::default() };
    for (range, kind) in syntax::within(&document.parts, row.start..row.end) {
        let bytes = ByteIndex(range.start - row.start)..ByteIndex(range.end - row.start);
        job.sections.push(LayoutSection::new(bytes, TextFormat::simple(font.clone(), theme.code(kind))));
    }
    job.text = text;
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// How many places a character takes in a row.
fn cells(c: char) -> usize {
    match c {
        '\t' => 4,
        '\u{1100}'..='\u{115F}'
        | '\u{2E80}'..='\u{A4CF}'
        | '\u{AC00}'..='\u{D7A3}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE6F}'
        | '\u{FF00}'..='\u{FF60}'
        | '\u{FFE0}'..='\u{FFE6}'
        | '\u{1F300}'..='\u{1FAFF}'
        | '\u{20000}'..='\u{3FFFD}' => 2,
        _ => 1,
    }
}

/// Divides the lines of a text into rows that fit on the screen.
fn layout(document: &Document, columns: usize, closed: &HashSet<usize>) -> Vec<Row> {
    let mut rows = Vec::with_capacity(document.lines.len());
    let mut line = 0;
    while line < document.lines.len() {
        let range = document.line(line);
        let text = &document.text[range.clone()];
        let mut start = 0;
        if text.len() > columns || text.contains('\t') {
            let (mut used, mut soft) = (0, 0);
            for (at, c) in text.char_indices() {
                let width = cells(c);
                if used + width > columns && at > start {
                    // Between words, if that does not leave half of the row empty.
                    let end = if soft > start + (at - start) / 2 { soft } else { at };
                    rows.push(Row { line, start: range.start + start, end: range.start + end });
                    start = end;
                    used = text[start..at].chars().map(cells).sum();
                }
                used += width;
                if matches!(c, ' ' | ',' | ';' | '&' | '>') {
                    soft = at + 1;
                }
            }
        }
        rows.push(Row { line, start: range.start + start, end: range.end });
        // The line that closes a part stays.
        line = match document.folds.get(&line).filter(|_| closed.contains(&line)) {
            Some(last) => (*last).max(line + 1),
            None => line + 1,
        };
    }
    rows
}

/// The line at a place, with its end.
fn line(document: &Document, at: usize) -> Range<usize> {
    let number = document.line_of(at);
    document.lines[number]..document.lines.get(number + 1).copied().unwrap_or(document.text.len())
}

/// The word at a place, or the one sign that is there.
fn word(text: &str, at: usize) -> Range<usize> {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    let start = text[..at].rfind(|c| !is_part(c)).map_or(0, |n| n + text[n..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(|c| !is_part(c)).map_or(text.len(), |n| at + n);
    if start < end {
        return start..end;
    }
    at..at + text[at..].chars().next().filter(|c| *c != '\n').map_or(0, char::len_utf8)
}

/// All places of a text that hold another one.
fn find_all(text: &str, needle: &str, has_case: bool) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    let ranges = |text: &str, needle: &str| {
        text.match_indices(needle).take(MOST_PLACES).map(|(at, found)| at..at + found.len()).collect()
    };
    if has_case {
        return ranges(text, needle);
    }
    // This keeps all places where they are, which a full change to small letters would not.
    ranges(&text.to_ascii_lowercase(), &needle.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Language;

    fn shown(document: &Document, columns: usize, closed: &[usize]) -> Vec<String> {
        let rows = layout(document, columns, &closed.iter().copied().collect());
        rows.iter().map(|row| document.text[row.start..row.end].to_string()).collect()
    }

    #[test]
    fn long_lines_take_several_rows() {
        let document = Document::new("ab cdef\n\nabcdefghij\n日本語日本".into(), Language::Text);
        assert_eq!(shown(&document, 5, &[]), ["ab ", "cdef", "", "abcde", "fghij", "日本", "語日", "本"]);
        assert_eq!(shown(&document, 80, &[]), ["ab cdef", "", "abcdefghij", "日本語日本"]);
        assert_eq!(shown(&Document::new("\ta".into(), Language::Text), 4, &[]), ["\t", "a"]);
        assert_eq!(shown(&Document::new(String::new(), Language::Json), 10, &[]), [""]);
    }

    #[test]
    fn folded_lines_are_not_there() {
        let text = "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {\n    \"c\": 1\n  }\n}";
        let document = Document::new(text.into(), Language::Json);
        assert_eq!(shown(&document, 80, &[1]).len(), 7);
        assert_eq!(shown(&document, 80, &[1])[1..3], ["  \"a\": [", "  ],"]);
        assert_eq!(shown(&document, 80, &[0]), ["{", "}"]);
        assert_eq!(shown(&document, 80, &[1, 5]).len(), 6);
    }

    #[test]
    fn a_found_place_comes_out_of_its_fold() {
        let mut sight = Sight::default();
        sight.open(Arc::new(Document::new("[\n  [\n    \"Needle\"\n  ]\n]".into(), Language::Json)));
        sight.closed = HashSet::from([0, 1]);
        sight.search.needle = "needle".into();
        sight.search();
        assert_eq!(sight.search.places.len(), 1);
        sight.go(0);
        assert!(sight.closed.is_empty());
        assert_eq!(sight.goal, Some(sight.search.places[0].start));
        sight.search.has_case = true;
        sight.search();
        assert!(sight.search.places.is_empty());
    }

    #[test]
    fn words_and_lines_are_marked_as_a_whole() {
        let document = Document::new("one two-three, 日本\nnext".into(), Language::Text);
        let text = |range: Range<usize>| document.text[range].to_string();
        let words = [(5, "two-three"), (13, "two-three"), (14, " "), (15, "日本"), (0, "one"), (3, "one")];
        for (at, expected) in words {
            assert_eq!(text(word(&document.text, at)), expected, "{at}");
        }
        assert_eq!(text(line(&document, 5)), "one two-three, 日本\n");
        assert_eq!(text(line(&document, 23)), "next");
        assert_eq!(word("", 0), 0..0);
    }
}
