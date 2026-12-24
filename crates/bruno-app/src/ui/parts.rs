//! Parts that requests, folders and collections have in common.

use bruno_lang::js;
use eframe::egui::{Align, Id, Layout, ScrollArea, Ui};
use serde_json::{json, Value};

use super::body::editor;
use super::fields::Editor;
use super::markdown;
use super::table::{text_cell, variables as variable_table, Cell, Pairs, Table, HEADERS};
use super::widgets::{caption, hint, quiet, tab_bar, Badge};
use crate::icons;
use crate::model::json::{is_on, put, rows, rows_mut, text};
use crate::model::variables::Variables;
use crate::syntax::Language;

/// How many rows of a list are filled in and switched on.
pub fn count(value: &Value, path: &str) -> usize {
    rows(value, path).iter().filter(|row| is_on(row) && !text(row, "name").trim().is_empty()).count()
}

pub fn has_text(value: &Value, path: &str) -> bool {
    !text(value, path).trim().is_empty()
}

/// Lets something change a part of a value. One that is not there does not come into being without a change.
pub fn edit_part<R>(value: &mut Value, path: &str, change: impl FnOnce(&mut Value) -> R) -> R {
    let old = js::get(value, path).cloned().unwrap_or_default();
    let mut new = old.clone();
    let result = change(&mut new);
    if new != old {
        put(value, path, new);
    }
    result
}

/// A page that scrolls when it is longer than the window.
pub fn scroll(ui: &mut Ui, id: Id, content: impl FnOnce(&mut Ui)) {
    ScrollArea::vertical().id_salt(id.with("scroll")).auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 6.0);
        content(ui);
        ui.add_space(16.0);
    });
}

pub fn headers(ui: &mut Ui, id: Id, request: &mut Value, variables: &Variables, note: &str) {
    scroll(ui, id, |ui| {
        let mut list = rows(request, "headers").to_vec();
        let blank = json!({"name": "", "value": "", "enabled": true});
        if (Pairs { id, title: "Headers", blank, variables, names: &HEADERS }).show(ui, &mut list) {
            *rows_mut(request, "headers") = list;
        }
        if !note.is_empty() {
            ui.add_space(6.0);
            hint(ui, note);
        }
    });
}

/// Variables that are set before a request, and those that take a value from its answer.
pub fn variables(ui: &mut Ui, id: Id, request: &mut Value, known: &Variables) {
    scroll(ui, id, |ui| {
        caption(ui, "Set before the request");
        let mut list = rows(request, "vars.req").to_vec();
        if variable_table(ui, id.with("before"), &mut list, known) {
            *rows_mut(request, "vars.req") = list;
        }
        ui.add_space(12.0);
        caption(ui, "Taken from the answer");
        let mut list = rows(request, "vars.res").to_vec();
        let blank = json!({"name": "", "value": "", "enabled": true, "local": false});
        let columns = [("Name", 0.4), ("Expression", 0.6)];
        let table = Table { id: id.with("after"), columns: &columns, blank: Some(blank), has_switches: true };
        const PLACES: [&str; 5] = ["res.body", "res.status", "res.headers", "res.responseTime", "res.body.id"];
        let is_new = table.show(ui, &mut list, |ui, Cell { id, column, .. }, row| {
            let (key, hint, names) =
                if column == 0 { ("name", "", &[][..]) } else { ("value", "res.body.id", &PLACES[..]) };
            text_cell(ui, id, row, key, hint, known, names);
        });
        if is_new {
            *rows_mut(request, "vars.res") = list;
        }
        ui.add_space(6.0);
        hint(ui, "The second list holds expressions in JavaScript. Other requests find the values as {{name}}.");
    });
}

/// The scripts before and after a request. `is_after` tells which one is open.
pub fn scripts(ui: &mut Ui, id: Id, request: &mut Value, known: &Variables, is_after: &mut bool) {
    let tabs = [
        (false, "Before the request", Badge::dot(has_text(request, "script.req"))),
        (true, "After the answer", Badge::dot(has_text(request, "script.res"))),
    ];
    let room = ui.available_width();
    tab_bar(ui, id.with("which"), is_after, &tabs, room);
    ui.add_space(4.0);
    let (path, hint) = match *is_after {
        false => ("script.req", "req.setHeader('X-Time', Date.now());"),
        true => ("script.res", "bru.setVar('id', res.getBody().id);"),
    };
    editor(ui, id.with(path), request, path, Language::JavaScript, known, hint);
}

pub fn tests(ui: &mut Ui, id: Id, request: &mut Value, known: &Variables) {
    let hint = "test('it works', () => {\n  expect(res.getStatus()).to.equal(200);\n});";
    editor(ui, id, request, "tests", Language::JavaScript, known, hint);
}

/// Documentation in Markdown: shown, or as a text to write.
pub fn docs(ui: &mut Ui, id: Id, value: &mut Value, path: &str, is_writing: &mut bool) {
    let is_empty = !has_text(value, path);
    ui.horizontal(|ui| {
        caption(ui, "Documentation");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (icon, label) = if *is_writing { (icons::EYE, "Read") } else { (icons::PENCIL, "Write") };
            if quiet(ui, icon, label).clicked() {
                *is_writing = !*is_writing;
            }
        });
    });
    if *is_writing {
        let mut content = text(value, path).to_string();
        let height = (ui.available_height() - 6.0).max(120.0);
        let hint = "# What this is for\n\nMarkdown works here.";
        let field = Editor { id, label: "Documentation", language: Language::Markdown, variables: None, hint, height };
        if field.show(ui, &mut content).changed() {
            put(value, path, content);
        }
    } else if is_empty {
        hint(ui, "Nobody has written anything yet.");
    } else {
        let content = text(value, path).to_string();
        scroll(ui, id, |ui| markdown::show(ui, &content));
    }
}
