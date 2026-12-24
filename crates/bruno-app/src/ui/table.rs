//! Tables of names and values, in which somebody can type everywhere.

use bruno_lang::parse_value_by_data_type;
use eframe::egui::{
    self, pos2, vec2, Align2, CursorIcon, DragAndDrop, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui,
};
use serde_json::{json, Value};

use super::fields::{Editor, Line};
use super::widgets::{bare_choice, caption_with, checkbox, icon_at, icon_button_at, icon_button_in, within};
use crate::icons;
use crate::model::json::{is_on, shown, text};
use crate::model::variables::Variables;
use crate::syntax::Language;
use crate::theme::{plain, theme, BASE, SMALL};

pub const ROW: f32 = 32.0;
const GRIP: f32 = 16.0;
const SWITCH: f32 = 26.0;
const END: f32 = 30.0;

/// The frame of a table: its lines, the switches and the row for something new.
pub struct Table<'a> {
    pub id: Id,
    /// Names over the columns. Each gets a share of the room, or as many points if it is more than 1.
    pub columns: &'a [(&'a str, f32)],
    /// What a new row is like. Without it, rows can neither come nor go.
    pub blank: Option<Value>,
    pub has_switches: bool,
}

/// Which part of a table is being drawn.
#[derive(Clone, Copy)]
pub struct Cell {
    pub id: Id,
    pub row: usize,
    pub column: usize,
}

/// Which row somebody drags.
struct DraggedRow(Id, usize);

impl Table<'_> {
    /// `cell` draws one column of a row. Returns whether something has changed. Where there is little room, the table
    /// keeps columns that one can read, and moves sideways.
    pub fn show(self, ui: &mut Ui, rows: &mut Vec<Value>, cell: impl FnMut(&mut Ui, Cell, &mut Value)) -> bool {
        const LEAST: f32 = 86.0;
        let widths = self.columns.iter().map(|(_, share)| if *share > 1.0 { *share } else { LEAST });
        let least = GRIP + SWITCH + END + widths.sum::<f32>();
        if ui.available_width() >= least {
            return self.draw(ui, rows, cell);
        }
        egui::ScrollArea::horizontal()
            .id_salt(self.id.with("sideways"))
            .show(ui, |ui| {
                ui.set_width(least);
                self.draw(ui, rows, cell)
            })
            .inner
    }

    fn draw(self, ui: &mut Ui, rows: &mut Vec<Value>, mut cell: impl FnMut(&mut Ui, Cell, &mut Value)) -> bool {
        let theme = theme(ui);
        let before = rows.clone();
        let can_change = self.blank.is_some();
        let left = if can_change { GRIP } else { 0.0 } + if self.has_switches { SWITCH } else { 6.0 };
        let end = if can_change { END } else { 0.0 };
        let count = rows.len() + usize::from(can_change) + 1;
        let size = vec2(ui.available_width(), ROW * count as f32 - 4.0);
        let (whole, _) = ui.allocate_exact_size(size, Sense::hover());

        let fixed: f32 = self.columns.iter().map(|(_, share)| if *share > 1.0 { *share } else { 0.0 }).sum();
        let room = (whole.width() - left - end - fixed).max(60.0);
        let mut edges = vec![whole.left() + left];
        for (_, share) in self.columns {
            let width = if *share > 1.0 { *share } else { room * share };
            edges.push(edges[edges.len() - 1] + width);
        }

        let line = Stroke::new(1.0, theme.line);
        let head = Rect::from_min_size(whole.min, vec2(whole.width(), ROW - 4.0));
        let corners = egui::CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 };
        ui.painter().rect_filled(head, corners, theme.side);
        for (at, (title, _)) in self.columns.iter().enumerate() {
            let from = pos2(edges[at] + 9.0, head.center().y);
            ui.painter().text(from, Align2::LEFT_CENTER, title, plain(SMALL), theme.soft);
        }
        let mut deleted = None;
        let mut moved = None;
        let mut new = self.blank.clone();
        for number in 0..count - 1 {
            let top = head.bottom() + ROW * number as f32;
            let rect = Rect::from_min_size(pos2(whole.left(), top), vec2(whole.width(), ROW));
            ui.painter().hline(rect.x_range(), rect.top(), line);
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let is_new = number == rows.len();
            let Some(row) = rows.get_mut(number).or(new.as_mut()) else { continue };
            let id = self.id.with(number);
            let is_hot = ui.rect_contains_pointer(rect);
            if can_change && !is_new {
                let grip = Rect::from_min_size(rect.min, vec2(GRIP, ROW));
                moved = self.grip(ui, id, number, rect, grip, is_hot).or(moved);
            }
            if self.has_switches && !is_new {
                let square = Rect::from_min_size(pos2(edges[0] - SWITCH, rect.top()), vec2(SWITCH, ROW));
                let mut is_row_on = is_on(row);
                let response = within(ui, id.with("switch"), square.shrink2(vec2(5.0, 6.0)), |ui| {
                    let response = checkbox(ui, &mut is_row_on, "");
                    let name = format!("Use {}", text(row, "name"));
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, is_on(row), &name));
                    response
                });
                if response.changed() {
                    row["enabled"] = is_row_on.into();
                }
            }
            for column in 0..self.columns.len() {
                let place = Rect::from_x_y_ranges(edges[column]..=edges[column + 1], rect.y_range());
                within(ui, id.with(("cell", column)), place, |ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                    cell(ui, Cell { id: id.with(column), row: number, column }, row);
                });
            }
            if can_change && !is_new && is_hot {
                let center = pos2(rect.right() - END / 2.0, rect.center().y);
                let button = Rect::from_center_size(center, vec2(22.0, 22.0));
                if icon_button_at(ui, button, id.with("delete"), icons::X, "Remove").clicked() {
                    deleted = Some(number);
                }
            }
        }
        for edge in &edges[usize::from(!can_change && !self.has_switches)..self.columns.len()] {
            ui.painter().vline(*edge, whole.y_range(), line);
        }
        ui.painter().rect_stroke(whole, 6, line, StrokeKind::Inside);

        if let Some(row) = new.filter(|row| Some(row) != self.blank.as_ref()) {
            rows.push(row);
        }
        if let Some((from, to)) = moved.filter(|(from, _)| *from < rows.len()) {
            let row = rows.remove(from);
            rows.insert(if to > from { to - 1 } else { to }.min(rows.len()), row);
        }
        if let Some(number) = deleted {
            rows.remove(number);
        }
        *rows != before
    }

    /// The handle that moves a row. Returns where a row comes from and where it goes when somebody drops it.
    fn grip(&self, ui: &mut Ui, id: Id, number: usize, rect: Rect, grip: Rect, is_hot: bool) -> Option<(usize, usize)> {
        let theme = theme(ui);
        let response = ui.interact(grip, id.with("grip"), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
        response.dnd_set_drag_payload(DraggedRow(self.id, number));
        if is_hot || response.dragged() {
            icon_at(ui, grip.center() + vec2(1.0, 0.0), icons::GRIP_VERTICAL, theme.faint, 11.0);
        }
        let dragged = DragAndDrop::payload::<DraggedRow>(ui.ctx()).filter(|dragged| dragged.0 == self.id)?;
        let pointer = ui.ctx().pointer_interact_pos().filter(|pointer| rect.contains(*pointer))?;
        let is_below = pointer.y > rect.center().y;
        let y = if is_below { rect.bottom() } else { rect.top() };
        ui.painter().hline(rect.x_range(), y, Stroke::new(2.0, theme.accent));
        if !ui.input(|input| input.pointer.any_released()) {
            return None;
        }
        DragAndDrop::clear_payload(ui.ctx());
        Some((dragged.1, number + usize::from(is_below)))
    }
}

/// Shows that a cell has the focus.
fn ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        let rect = ui.max_rect().shrink(0.5);
        ui.painter().rect_stroke(rect, 3, Stroke::new(1.5, theme(ui).accent), StrokeKind::Inside);
    }
}

/// A cell with text.
pub fn text_cell(
    ui: &mut Ui,
    id: Id,
    row: &mut Value,
    key: &str,
    hint: &str,
    variables: &Variables,
    names: &[&str],
) -> Response {
    let mut content = row.get(key).map(shown).unwrap_or_default();
    let mut line = Line::new(id, variables).bare().hint(hint).names(names).called(cell_label(row, key));
    line.is_faint = !is_on(row);
    let response = line.show(ui, &mut content);
    if response.changed() {
        row[key] = content.into();
    }
    ring(ui, &response);
    response
}

/// What somebody hears who cannot see the table.
fn cell_label(row: &Value, key: &str) -> String {
    let what = match key {
        "name" => "Name",
        "value" => "Value",
        "description" => "Description",
        "contentType" => "Content type",
        _ => key,
    };
    match text(row, "name") {
        "" => format!("{what} in a new row"),
        _ if key == "name" => what.into(),
        name => format!("{what} of {name}"),
    }
}

/// A cell in which somebody chooses one of several values. It is faint in a row that nobody has filled in.
pub fn choice_cell<T: Clone + PartialEq>(ui: &mut Ui, row: &Value, value: &mut T, all: &[(T, &str)]) -> bool {
    let theme = theme(ui);
    let is_used = is_on(row) && !text(row, "name").is_empty();
    ui.add_space(1.0);
    bare_choice(ui, value, all, if is_used { theme.text } else { theme.faint })
}

pub const HEADERS: [&str; 44] = [
    "Accept",
    "Accept-Charset",
    "Accept-Encoding",
    "Accept-Language",
    "Authorization",
    "Cache-Control",
    "Connection",
    "Content-Disposition",
    "Content-Encoding",
    "Content-Language",
    "Content-Length",
    "Content-Type",
    "Cookie",
    "Date",
    "Expect",
    "Forwarded",
    "From",
    "Host",
    "Idempotency-Key",
    "If-Match",
    "If-Modified-Since",
    "If-None-Match",
    "If-Range",
    "If-Unmodified-Since",
    "Max-Forwards",
    "Origin",
    "Pragma",
    "Prefer",
    "Proxy-Authorization",
    "Range",
    "Referer",
    "TE",
    "Trailer",
    "Transfer-Encoding",
    "Upgrade",
    "User-Agent",
    "Via",
    "X-API-Key",
    "X-Correlation-ID",
    "X-CSRF-Token",
    "X-Forwarded-For",
    "X-HTTP-Method-Override",
    "X-Request-ID",
    "X-Requested-With",
];

pub const CONTENT_TYPES: [&str; 14] = [
    "application/json",
    "application/x-www-form-urlencoded",
    "application/xml",
    "application/octet-stream",
    "application/graphql-response+json",
    "application/ld+json",
    "application/pdf",
    "application/problem+json",
    "image/png",
    "multipart/form-data",
    "text/csv",
    "text/html",
    "text/plain",
    "text/xml",
];

/// What a table of names and values needs to know.
pub struct Pairs<'a> {
    pub id: Id,
    pub title: &'a str,
    /// What a new row is like.
    pub blank: Value,
    pub variables: &'a Variables,
    /// Usual names.
    pub names: &'a [&'a str],
}

impl Pairs<'_> {
    /// A table with its title, which can also be a text and can have descriptions.
    pub fn show(self, ui: &mut Ui, rows: &mut Vec<Value>) -> bool {
        let (text_id, notes_id) = (self.id.with("as text"), self.id.with("notes"));
        let mut as_text: Option<String> = ui.data(|data| data.get_temp(text_id));
        let has_notes = rows.iter().any(|row| !text(row, "description").is_empty());
        let mut shows_notes = ui.data(|data| data.get_temp(notes_id)).unwrap_or(false);
        caption_with(ui, self.title, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let theme = theme(ui);
            let color = |is_on: bool| if is_on { theme.accent } else { theme.soft };
            let is_text = as_text.is_some();
            if icon_button_in(ui, icons::FORMS, "Edit as text", color(is_text), 24.0).clicked() {
                as_text = if is_text { None } else { Some(to_text(rows)) };
            }
            let is_noted = shows_notes || has_notes;
            if !is_text && icon_button_in(ui, icons::NOTE, "Descriptions", color(is_noted), 24.0).clicked() {
                shows_notes = !shows_notes;
            }
        });
        ui.data_mut(|data| {
            data.insert_temp(notes_id, shows_notes);
            match &as_text {
                Some(text) => drop(data.insert_temp(text_id, text.clone())),
                None => data.remove::<String>(text_id),
            }
        });
        if let Some(mut content) = as_text {
            let height = (content.lines().count() as f32 * 18.0 + 50.0).clamp(140.0, 420.0);
            let editor = Editor {
                id: self.id.with("editor"),
                label: "Rows as text",
                language: Language::Text,
                variables: Some(self.variables),
                hint: "One name: value on each line. Those behind // are off.",
                height,
            };
            if !editor.show(ui, &mut content).changed() {
                return false;
            }
            *rows = from_text(&content, rows, &self.blank);
            ui.data_mut(|data| data.insert_temp(text_id, content));
            return true;
        }
        let with_notes = [("Name", 0.3), ("Value", 0.4), ("Description", 0.3)];
        let columns = if shows_notes || has_notes { &with_notes[..] } else { &[("Name", 0.4), ("Value", 0.6)] };
        let table = Table { id: self.id, columns, blank: Some(self.blank), has_switches: true };
        table.show(ui, rows, |ui, Cell { id, column, .. }, row| {
            let is_type = ["content-type", "accept"].contains(&text(row, "name").to_lowercase().as_str());
            let (key, names) = match column {
                0 => ("name", self.names),
                1 if is_type && !self.names.is_empty() => ("value", &CONTENT_TYPES[..]),
                1 => ("value", &[][..]),
                _ => ("description", &[][..]),
            };
            text_cell(ui, id, row, key, "", self.variables, names);
        })
    }
}

/// Rows as lines, those that are off behind two slashes.
fn to_text(rows: &[Value]) -> String {
    let line = |row: &Value| {
        let off = if is_on(row) { "" } else { "// " };
        let value = shown(row.get("value").unwrap_or(&Value::Null)).replace('\n', "\\n");
        format!("{off}{}: {value}", text(row, "name"))
    };
    rows.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// The rows that lines stand for. One with a name that was there before keeps what else it had.
fn from_text(text_of_rows: &str, old: &[Value], blank: &Value) -> Vec<Value> {
    let mut old: Vec<Option<&Value>> = old.iter().map(Some).collect();
    let mut rows = Vec::new();
    for line in text_of_rows.lines().filter(|line| !line.trim().is_empty()) {
        let trimmed = line.trim();
        let off = trimmed.strip_prefix("//");
        let (name, value) = off.unwrap_or(trimmed).split_once(':').unwrap_or((off.unwrap_or(trimmed), ""));
        let (name, value) = (name.trim(), value.trim().replace("\\n", "\n"));
        let known = old.iter_mut().find(|row| row.is_some_and(|row| text(row, "name") == name)).and_then(Option::take);
        let mut row = known.unwrap_or(blank).clone();
        row["name"] = name.into();
        if shown(row.get("value").unwrap_or(&Value::Null)) != value {
            row["value"] = value.into();
        }
        if is_on(&row) != off.is_none() {
            row["enabled"] = off.is_none().into();
        }
        rows.push(row);
    }
    rows
}

const TYPES: [(&str, &str); 4] = [("string", "Text"), ("number", "Number"), ("boolean", "Boolean"), ("object", "JSON")];

/// Variables, whose values can have a type.
pub fn variables(ui: &mut Ui, id: Id, rows: &mut Vec<Value>, known: &Variables) -> bool {
    let blank = json!({"name": "", "value": "", "enabled": true, "local": false});
    let columns = [("Name", 0.4), ("Value", 0.6), ("Type", 92.0)];
    let table = Table { id, columns: &columns, blank: Some(blank), has_switches: true };
    table.show(ui, rows, |ui, Cell { id, column, .. }, row| match column {
        0 => drop(text_cell(ui, id, row, "name", "", known, &[])),
        1 => value_cell(ui, id, row, known, false),
        _ => variable_type(ui, row),
    })
}

/// The value of a variable. It keeps its type while somebody types.
pub fn value_cell(ui: &mut Ui, id: Id, row: &mut Value, known: &Variables, is_secret: bool) {
    let before = row.get("value").map(shown).unwrap_or_default();
    let mut content = before.clone();
    // What somebody types is not always a number yet, so it waits here until it is one.
    let typed: Option<String> = ui.data(|data| data.get_temp(id.with("typed")));
    if let Some(typed) = typed.filter(|_| ui.memory(|memory| memory.has_focus(id))) {
        content = typed;
    }
    let mut line = Line::new(id, known).bare().secret(is_secret).called(cell_label(row, "value"));
    line.is_faint = !is_on(row);
    let response = line.show(ui, &mut content);
    if response.changed() {
        let kind = text(row, "dataType").to_string();
        row["value"] =
            parse_value_by_data_type(content.clone().into(), Some(&kind).filter(|k| !k.is_empty()).map(|k| k.as_str()));
        ui.data_mut(|data| data.insert_temp(id.with("typed"), content));
    } else if response.gained_focus() {
        ui.data_mut(|data| data.remove::<String>(id.with("typed")));
    }
    ring(ui, &response);
}

/// The type of a variable. Its value goes along as far as it can.
pub fn variable_type(ui: &mut Ui, row: &mut Value) {
    let kind = text(row, "dataType");
    let mut kind = TYPES.iter().map(|(name, _)| *name).find(|name| *name == kind).unwrap_or("string");
    if !choice_cell(ui, row, &mut kind, &TYPES) {
        return;
    }
    let content: Value = row.get("value").map(shown).unwrap_or_default().into();
    if kind == "string" {
        row["value"] = content;
        row.as_object_mut().map(|fields| fields.shift_remove("dataType"));
    } else {
        row["dataType"] = kind.into();
        row["value"] = parse_value_by_data_type(content, Some(kind));
    }
}

/// What the check of a value can ask, with the word for it.
const CHECKS: [(&str, &str); 28] = [
    ("eq", "equals"),
    ("neq", "is not"),
    ("gt", "is greater than"),
    ("gte", "is at least"),
    ("lt", "is less than"),
    ("lte", "is at most"),
    ("between", "is between"),
    ("in", "is one of"),
    ("notIn", "is none of"),
    ("contains", "contains"),
    ("notContains", "does not contain"),
    ("startsWith", "starts with"),
    ("endsWith", "ends with"),
    ("matches", "matches"),
    ("notMatches", "does not match"),
    ("length", "has the length"),
    ("isEmpty", "is empty"),
    ("isNotEmpty", "is not empty"),
    ("isNull", "is null"),
    ("isUndefined", "is undefined"),
    ("isDefined", "is defined"),
    ("isTruthy", "is truthy"),
    ("isFalsy", "is falsy"),
    ("isJson", "is JSON"),
    ("isNumber", "is a number"),
    ("isString", "is a text"),
    ("isBoolean", "is a boolean"),
    ("isArray", "is a list"),
];

fn is_alone(check: &str) -> bool {
    check.starts_with("is")
}

/// Splits `eq 200` into what is asked and what the value is compared with.
fn split_check(value: &str) -> (&'static str, &str) {
    let (first, rest) = value.trim_start().split_once(' ').unwrap_or((value.trim(), ""));
    match CHECKS.iter().find(|(name, _)| *name == first) {
        Some((name, _)) => (name, if is_alone(name) { "" } else { rest }),
        None => ("eq", value),
    }
}

/// Checks of the answer that need no script.
pub fn assertions(ui: &mut Ui, id: Id, rows: &mut Vec<Value>, known: &Variables) -> bool {
    const HINTS: [&str; 7] =
        ["res.status", "res.body", "res.responseTime", "res.headers", "res.statusText", "res.url", "res.body.id"];
    let blank = json!({"name": "", "value": "eq ", "enabled": true});
    let columns = [("What", 0.45), ("Check", 142.0), ("With", 0.55)];
    let table = Table { id, columns: &columns, blank: Some(blank), has_switches: true };
    table.show(ui, rows, |ui, Cell { id, column, .. }, row| {
        let value = text(row, "value").to_string();
        let (mut check, mut operand) = (split_check(&value).0, split_check(&value).1.to_string());
        let old = (check, operand.clone());
        match column {
            0 => drop(text_cell(ui, id, row, "name", "res.status", known, &HINTS)),
            1 => drop(choice_cell(ui, row, &mut check, &CHECKS)),
            _ if is_alone(check) => {}
            _ => {
                let mut line = Line::new(id, known).bare().called(cell_label(row, "value"));
                line.is_faint = !is_on(row);
                let response = line.show(ui, &mut operand);
                ring(ui, &response);
            }
        }
        if (check, operand.clone()) != old {
            row["value"] = if is_alone(check) { check.into() } else { format!("{check} {operand}").into() };
        }
    })
}

/// Where the answers to questions about files go: the place of the field that a file is for.
pub type AskFile<'a> = &'a mut dyn FnMut(String);

/// The parts of a multipart form. `path` says where the rows are, for the choice of a file.
pub fn parts(ui: &mut Ui, id: Id, rows: &mut Vec<Value>, known: &Variables, path: &str, ask: AskFile) -> bool {
    let blank = json!({"name": "", "value": "", "type": "text", "contentType": "", "enabled": true});
    let columns = [("Name", 0.3), ("", 74.0), ("Value", 0.45), ("Content type", 0.25)];
    let table = Table { id, columns: &columns, blank: Some(blank), has_switches: true };
    table.show(ui, rows, |ui, Cell { id, row: number, column }, row| {
        let is_file = text(row, "type") == "file";
        match column {
            0 => drop(text_cell(ui, id, row, "name", "", known, &[])),
            1 => {
                let mut kind = if is_file { "file" } else { "text" };
                if choice_cell(ui, row, &mut kind, &[("text", "Text"), ("file", "File")]) {
                    row["type"] = kind.into();
                    row["value"] = if kind == "file" { json!([]) } else { "".into() };
                }
            }
            2 if is_file => files_cell(ui, row, &format!("{path}.{number}"), ask),
            2 => drop(text_cell(ui, id, row, "value", "", known, &[])),
            _ => drop(text_cell(ui, id, row, "contentType", "Automatic", known, &CONTENT_TYPES)),
        }
    })
}

/// The files of a form field.
fn files_cell(ui: &mut Ui, row: &mut Value, place: &str, ask: AskFile) {
    let theme = theme(ui);
    let files: Vec<String> = match row.get("value") {
        Some(Value::Array(files)) => files.iter().map(shown).filter(|file| !file.is_empty()).collect(),
        Some(other) if !shown(other).is_empty() => vec![shown(other)],
        _ => Vec::new(),
    };
    let mut removed = None;
    ui.horizontal_centered(|ui| {
        ui.add_space(7.0);
        egui::ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_width(ui.available_width() - 28.0)
            .show(ui, |ui| {
                for (at, file) in files.iter().enumerate() {
                    if file_chip(ui, file).clicked() {
                        removed = Some(at);
                    }
                }
                if files.is_empty() {
                    ui.label(egui::RichText::new("No file").size(BASE).color(theme.faint));
                }
            });
        if icon_button_in(ui, icons::PLUS, "Add a file", theme.soft, 22.0).clicked() {
            ask(place.to_string());
        }
    });
    if let Some(at) = removed {
        let left = files.iter().enumerate().filter(|(n, _)| *n != at).map(|(_, file)| Value::from(file.clone()));
        row["value"] = left.collect::<Vec<_>>().into();
    }
}

/// A file with a cross to remove it.
pub fn file_chip(ui: &mut Ui, file: &str) -> Response {
    let theme = theme(ui);
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let galley = ui.painter().layout_no_wrap(format!("{}  {name}", icons::FILE), plain(12.0), theme.text);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(32.0, 7.0), Sense::hover());
    ui.painter().rect_filled(rect, 4, theme.raised);
    ui.painter().galley(rect.left_center() + vec2(7.0, -galley.size().y / 2.0), galley, theme.text);
    response.on_hover_text(file);
    let cross = Rect::from_center_size(rect.right_center() - vec2(12.0, 0.0), vec2(16.0, 16.0));
    icon_button_at(ui, cross, ui.next_auto_id().with(file), icons::X, &format!("Remove {name}"))
}

/// The files that can be the whole body. One of them is sent.
pub fn bodies(ui: &mut Ui, id: Id, rows: &mut Vec<Value>, known: &Variables, ask: AskFile) -> bool {
    let columns = [("Send", 48.0), ("File", 0.6), ("Content type", 0.4)];
    let before = rows.clone();
    let mut chosen = None;
    let mut removed = None;
    let table = Table { id, columns: &columns, blank: None, has_switches: false };
    table.show(ui, rows, |ui, Cell { id, row: number, column }, row| match column {
        0 => {
            ui.horizontal_centered(|ui| {
                ui.add_space(12.0);
                if super::widgets::radio(ui, row["selected"] == true, "").clicked() {
                    chosen = Some(number);
                }
            });
        }
        1 => {
            ui.horizontal_centered(|ui| {
                ui.add_space(6.0);
                if file_chip(ui, text(row, "filePath")).clicked() {
                    removed = Some(number);
                }
            });
        }
        _ => drop(text_cell(ui, id, row, "contentType", "Automatic", known, &CONTENT_TYPES)),
    });
    ui.add_space(8.0);
    if super::widgets::button_with(ui, icons::PLUS, "Add a file").clicked() {
        ask("body.file".into());
    }
    if let Some(chosen) = chosen {
        rows.iter_mut().enumerate().for_each(|(at, row)| row["selected"] = (at == chosen).into());
    }
    if let Some(at) = removed {
        let was_chosen = rows.remove(at)["selected"] == true;
        if let Some(first) = rows.first_mut().filter(|_| was_chosen) {
            first["selected"] = true.into();
        }
    }
    *rows != before
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_become_text_and_come_back() {
        let blank = json!({"name": "", "value": "", "enabled": true});
        let rows = vec![
            json!({"name": "a", "value": "1: 2", "enabled": true, "description": "first"}),
            json!({"name": "b", "value": "", "enabled": false}),
        ];
        let text = to_text(&rows);
        assert_eq!(text, "a: 1: 2\n// b: ");
        assert_eq!(from_text(&text, &rows, &blank), rows);
        let changed = from_text("//a: 3\n\nc:x", &rows, &blank);
        assert_eq!(changed[0], json!({"name": "a", "value": "3", "enabled": false, "description": "first"}));
        assert_eq!(changed[1], json!({"name": "c", "value": "x", "enabled": true}));
    }

    #[test]
    fn checks_have_a_word_and_a_value() {
        assert_eq!(split_check("eq 200"), ("eq", "200"));
        assert_eq!(split_check("isNull"), ("isNull", ""));
        assert_eq!(split_check("200"), ("eq", "200"));
        assert_eq!(split_check("contains a b"), ("contains", "a b"));
        assert_eq!(split_check(""), ("eq", ""));
    }
}
