//! The page of a request: what it sends on one side, what came back on the other.

use bruno_core::filestore::normalize_tags;
use eframe::egui::{self, vec2, Id, Key, Layout, Margin, RichText, Stroke, Ui};
use serde_json::{json, Value};

use super::auth::{Auth, Event};
use super::fields::Line;
use super::parts::{self, count, has_text};
use super::response::{self, Answer};
use super::table::{assertions, text_cell, Cell, Pairs, Table};
use super::widgets::{
    caption, checkbox, danger, empty, field_frame, hint, icon_button_in, input, labelled, menu, menu_rule, primary,
    rule, splitter, tab_bar, within, Badge, HEIGHT,
};
use super::{body, keys_of, SAVE};
use crate::app::{Action, App, Owner, Place, Record};
use crate::icons;
use crate::model::address::{edit_rows, follow_table, follow_url};
use crate::model::collection::{Collection, Item};
use crate::model::json::{put, rows, rows_mut, shown, text};
use crate::model::request::METHODS;
use crate::model::variables::Variables;
use crate::theme::{plain, strong, theme, BASE};
use crate::ui::dialogs::Dialog;
use crate::work::Wish;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub enum Part {
    #[default]
    Params,
    Body,
    Headers,
    Auth,
    Vars,
    Script,
    Checks,
    Tests,
    Docs,
    Settings,
}

/// What somebody looks at on the page of a request.
#[derive(Default)]
pub struct View {
    /// Nothing until somebody has seen the page.
    pub part: Option<Part>,
    pub is_after: bool,
    pub is_writing: bool,
    pub answer: Answer,
}

pub fn show(app: &mut App, ui: &mut Ui, place: &Place) {
    let Some(item) = app.item(place) else { return };
    if let Some(error) = &item.error {
        broken(ui, item, error);
        return;
    }
    if !item.is_sendable() {
        foreign(ui, item);
        return;
    }
    let variables = app.variables(place);
    let mut value = item.now().clone();
    let mut record = app.records.remove(place.path()).unwrap_or_default();
    let mut actions = Vec::new();

    address_bar(app, ui, place, &mut value, &variables, &record, &mut actions);
    let split = ui.scope_id().with("split");
    let whole = ui.available_rect_before_wrap();
    let is_wide = !app.preferences.is_stacked;
    let least = if is_wide { 280.0 } else { 130.0 };
    let (first, second, share) = splitter(ui, split, whole, app.sizes.request, is_wide, least);
    within(ui, "request", first, |ui| {
        editor(app, ui, place, &mut value, &variables, &mut record, &mut actions);
    });
    within(ui, "answer", second, |ui| match record.running.as_ref().map(|running| running.since) {
        Some(since) => response::waiting(ui, place, since, &mut actions),
        None => response::show(app, ui, &Owner::Request(place.path().into()), &mut record, &mut actions),
    });

    if let Some(share) = share {
        app.sizes.request = share;
    }
    app.records.insert(place.path().into(), record);
    app.actions.extend(actions);
    let is_new = match app.collection_mut(&place.collection).and_then(|collection| collection.find_mut(place.path())) {
        Some(item) if *item.now() != value => {
            item.edit(|old| *old = value);
            true
        }
        _ => false,
    };
    if is_new {
        app.keep(place);
    }
}

/// The page of a file that cannot be read.
fn broken(ui: &mut Ui, item: &Item, error: &str) {
    egui::Frame::new().inner_margin(16).show(ui, |ui| {
        let theme = theme(ui);
        super::widgets::notice(ui, icons::FILE_ALERT, theme.red, error);
        ui.add_space(8.0);
        let content = std::fs::read_to_string(&item.path).unwrap_or_default();
        let id = ui.scope_id().with("broken");
        parts::scroll(ui, id, |ui| {
            ui.add(egui::Label::new(RichText::new(content).monospace()).wrap().selectable(true));
        });
    });
}

/// The page of a request that this app cannot send.
fn foreign(ui: &mut Ui, item: &Item) {
    let kind = match item.kind() {
        "grpc-request" => "a gRPC request",
        "ws-request" => "a WebSocket request",
        "app" => "an app",
        _ => "something",
    };
    let words = "This app cannot open it. Its file stays as it is.";
    empty(ui, icons::PLUG, &format!("“{}” is {kind}", item.name()), words);
}

fn address_bar(
    app: &App,
    ui: &mut Ui,
    place: &Place,
    value: &mut Value,
    variables: &Variables,
    record: &Record,
    actions: &mut Vec<Action>,
) {
    let theme = theme(ui);
    egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 6 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let id = ui.scope_id().with("address");
            let has_focus = ui.memory(|memory| memory.has_focus(id));
            let width = ui.available_width() - 170.0;
            field_frame(ui, has_focus).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.set_width(width - 2.0);
                method(ui, value);
                let line = ui.max_rect();
                let x = ui.cursor().left();
                ui.painter().vline(x, line.top() + 6.0..=line.top() + HEIGHT - 8.0, Stroke::new(1.0, theme.line));
                let mut url = text(value, "request.url").to_string();
                let field = Line::new(id, variables).bare().hint("https://… or {{host}}/path");
                let mut field = field.called("Address");
                field.font = egui::FontId::monospace(BASE);
                let response = field.show(ui, &mut url);
                if has_just_come(ui, id) && url.is_empty() {
                    response.request_focus();
                }
                if response.changed() {
                    let url = url.replace(['\n', '\r'], "");
                    match crate::model::curl::parse(&url) {
                        Some(found) => crate::model::curl::fill(value, found),
                        None => put(value, "request.url", url),
                    }
                    follow_url(&mut value["request"]);
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                    actions.push(Action::Send(place.clone()));
                }
            });
            let is_changed = app.is_changed(place);
            let keys = keys_of(ui, &SAVE);
            let color = if is_changed { theme.accent } else { theme.faint };
            if icon_button_in(ui, icons::DEVICE_FLOPPY, &format!("Save  {keys}"), color, HEIGHT).clicked() {
                actions.push(Action::Save(place.clone()));
            }
            if icon_button_in(ui, icons::CODE, "As code", theme.soft, HEIGHT).clicked() {
                actions.push(Action::Show(Dialog::Code(place.clone())));
            }
            let size = vec2(ui.available_width(), HEIGHT);
            ui.allocate_ui_with_layout(size, Layout::centered_and_justified(egui::Direction::TopDown), |ui| {
                if record.running.is_some() {
                    if danger(ui, "Stop").clicked() {
                        actions.push(Action::Stop(place.clone()));
                    }
                } else if primary(ui, "Send").clicked() {
                    actions.push(Action::Send(place.clone()));
                }
            });
        });
    });
}

/// Whether another page was here a moment ago.
fn has_just_come(ui: &Ui, id: Id) -> bool {
    let place = Id::unique("shown request");
    let now = ui.ctx().cumulative_pass_nr();
    let before: Option<(Id, u64)> = ui.data(|data| data.get_temp(place));
    ui.data_mut(|data| data.insert_temp(place, (id, now)));
    before.is_none_or(|(last, pass)| last != id || pass + 1 < now)
}

/// The menu with the methods, and a field for one that is not there.
fn method(ui: &mut Ui, value: &mut Value) {
    let theme = theme(ui);
    let now = text(value, "request.method").to_uppercase();
    let color = theme.method(&now);
    let galley = ui.painter().layout_no_wrap(now.clone(), strong(12.5), color);
    let size = vec2(galley.size().x + 34.0, HEIGHT - 2.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("Method {now}")));
    if response.hovered() {
        ui.painter().rect_filled(rect.shrink(2.0), 4, theme.hover);
    }
    ui.painter().galley(rect.left_center() + vec2(12.0, -galley.size().y / 2.0), galley, color);
    super::widgets::icon_at(ui, rect.right_center() - vec2(12.0, 0.0), icons::CHEVRON_DOWN, theme.faint, 11.0);
    menu(&response, |ui| {
        ui.set_min_width(150.0);
        for method in METHODS {
            if super::widgets::menu_line(ui, "", method, "", theme.method(method), method == now).clicked() {
                put(value, "request.method", method);
            }
        }
        menu_rule(ui);
        let id = ui.scope_id().with("other method");
        let mut other: String = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let field = super::widgets::called(input(ui, &mut other, "Another one", 130.0), "Another method");
        other.retain(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        if field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) && !other.is_empty() {
            put(value, "request.method", other.to_uppercase());
            other.clear();
            ui.close();
        }
        ui.data_mut(|data| data.insert_temp(id, other));
    });
}

/// The page that somebody most likely wants to see first.
fn first_part(value: &Value) -> Part {
    let is_filled = |part| match part {
        Part::Params => !rows(value, "request.params").is_empty(),
        Part::Body => body::mode_of(&value["request"]) != "none",
        Part::Headers => count(value, "request.headers") > 0,
        _ => false,
    };
    if text(value, "type") == "graphql-request" {
        return Part::Body;
    }
    let order = if text(value, "request.method") == "GET" {
        [Part::Params, Part::Body, Part::Headers]
    } else {
        [Part::Body, Part::Params, Part::Headers]
    };
    order.into_iter().find(|part| is_filled(*part)).unwrap_or(Part::Params)
}

fn editor(
    app: &App,
    ui: &mut Ui,
    place: &Place,
    value: &mut Value,
    variables: &Variables,
    record: &mut Record,
    actions: &mut Vec<Action>,
) {
    let mut part = record.view.part.unwrap_or_else(|| first_part(value));
    let is_graph = text(value, "type") == "graphql-request";
    let request = &value["request"];
    let auth = text(request, "auth.mode");
    let has_body = is_graph || body::mode_of(request) != "none";
    let count = |path: &str| Badge::Count(count(request, path));
    let tabs = [
        (Part::Params, "Params", count("params")),
        (Part::Body, if is_graph { "Query" } else { "Body" }, Badge::dot(has_body && !is_graph)),
        (Part::Headers, "Headers", count("headers")),
        (Part::Auth, "Sign-in", Badge::dot(!matches!(auth, "" | "none" | "inherit"))),
        (Part::Vars, "Variables", Badge::Count(self::count(request, "vars.req") + self::count(request, "vars.res"))),
        (Part::Script, "Scripts", Badge::dot(has_text(request, "script.req") || has_text(request, "script.res"))),
        (Part::Checks, "Checks", count("assertions")),
        (Part::Tests, "Tests", Badge::dot(has_text(request, "tests"))),
        (Part::Docs, "Docs", Badge::dot(has_text(request, "docs"))),
        (Part::Settings, "Settings", Badge::None),
    ];
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.add_space(12.0);
        let room = ui.available_width() - 12.0;
        let id = ui.scope_id().with("tabs");
        tab_bar(ui, id, &mut part, &tabs, room);
    });
    record.view.part = Some(part);
    rule(ui);
    let id = ui.scope_id().with(("request part", part));
    egui::Frame::new().inner_margin(Margin { left: 12, right: 8, top: 10, bottom: 4 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let ask = |field: String| Action::Ask(Wish::Field(format!("{}#{field}", place.path().display())));
        match part {
            Part::Params => parts::scroll(ui, id, |ui| params(ui, id, &mut value["request"], variables)),
            Part::Body if is_graph => body::graphql(ui, id, &mut value["request"], variables),
            Part::Body => {
                let mut wanted = |field: String| actions.push(ask(field));
                body::show(ui, id, &mut value["request"], variables, &mut wanted);
            }
            Part::Headers => {
                let note = inherited_headers(app, place);
                parts::headers(ui, id, &mut value["request"], variables, &note);
            }
            Part::Auth => parts::scroll(ui, id, |ui| {
                let config = &value["request"]["auth"];
                let (name, url) = (text(config, "oauth2.credentialsId"), text(config, "oauth2.accessTokenUrl"));
                let (name, url) = (variables.fill(name), variables.fill(url));
                let tokens = app.tokens.get(&place.collection);
                let auth = Auth {
                    id,
                    variables,
                    above: above(app, place),
                    format: app.collection(&place.collection).map_or(App::GLOBAL_FORMAT, |c| c.format),
                    token: tokens.and_then(|tokens| tokens.get(&name, &url)),
                    fetching: Some(record.running.is_some()),
                };
                for event in parts::edit_part(value, "request.auth", |config| auth.show(ui, config)) {
                    actions.push(match event {
                        Event::Fetch => Action::FetchToken(place.clone()),
                        Event::Forget(name) => Action::ForgetToken(place.collection.clone(), variables.fill(&name)),
                        Event::File(field) => ask(format!("request.{field}")),
                    });
                }
            }),
            Part::Vars => parts::variables(ui, id, &mut value["request"], variables),
            Part::Script => parts::scripts(ui, id, &mut value["request"], variables, &mut record.view.is_after),
            Part::Checks => parts::scroll(ui, id, |ui| {
                caption(ui, "What the answer should be like");
                let mut list = rows(value, "request.assertions").to_vec();
                if assertions(ui, id, &mut list, variables) {
                    *rows_mut(value, "request.assertions") = list;
                }
            }),
            Part::Tests => parts::tests(ui, id, &mut value["request"], variables),
            Part::Docs => parts::docs(ui, id, value, "request.docs", &mut record.view.is_writing),
            Part::Settings => parts::scroll(ui, id, |ui| settings_page(app, ui, id, place, value, variables)),
        }
    });
}

fn params(ui: &mut Ui, id: Id, request: &mut Value, variables: &Variables) {
    let is_for_path = |row: &&Value| text(row, "type") == "path";
    let mut query: Vec<Value> = rows(request, "params").iter().filter(|row| !is_for_path(row)).cloned().collect();
    let blank = json!({"name": "", "value": "", "type": "query", "enabled": true});
    let table =
        Pairs { id: id.with("query"), title: "In the address, after the question mark", blank, variables, names: &[] };
    if table.show(ui, &mut query) {
        edit_rows(request, false, |rows| {
            *rows = query;
            true
        });
        follow_table(request);
    }
    let mut path: Vec<Value> = rows(request, "params").iter().filter(is_for_path).cloned().collect();
    ui.add_space(12.0);
    if path.is_empty() {
        hint(ui, "A part of the path that begins with a colon, as in /users/:id, gets a table of its own here.");
        return;
    }
    caption(ui, "In the path");
    let columns = [("Name", 0.4), ("Value", 0.6)];
    let table = Table { id: id.with("path"), columns: &columns, blank: None, has_switches: false };
    let is_new = table.show(ui, &mut path, |ui, Cell { id, column, .. }, row| {
        if column == 0 {
            ui.horizontal_centered(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(text(row, "name")).color(theme(ui).soft));
            });
        } else {
            text_cell(ui, id, row, "value", "", variables, &[]);
        }
    });
    if is_new {
        edit_rows(request, true, |rows| {
            *rows = path;
            true
        });
    }
}

/// The folder or collection that settles how a request signs in, and what it says.
pub fn above(app: &App, place: &Place) -> Option<(String, String)> {
    let collection = app.collection(&place.collection)?;
    let trail = collection.trail(place.path());
    let folders = trail.iter().rev().filter(|item| item.is_folder && item.path != place.path());
    let found = folders.map(|item| (item.name().to_string(), text(item.now(), "root.request.auth.mode").to_string()));
    let found = found.into_iter().find(|(_, mode)| !matches!(mode.as_str(), "" | "none" | "inherit"));
    let own = text(&collection.now().root, "request.auth.mode").to_string();
    Some(found.unwrap_or((collection.name().to_string(), own)))
}

/// Tells which headers come from the folders above.
fn inherited_headers(app: &App, place: &Place) -> String {
    let Some(collection) = app.collection(&place.collection) else { return String::new() };
    let mut names: Vec<String> = Vec::new();
    let mut add = |value: &Value, path: &str| {
        for row in rows(value, path).iter().filter(|row| crate::model::json::is_on(row)) {
            let name = text(row, "name").to_string();
            if !name.is_empty() && !names.iter().any(|known| known.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
    };
    add(&collection.now().root, "request.headers");
    for folder in collection.trail(place.path()).iter().filter(|item| item.is_folder) {
        add(folder.now(), "root.request.headers");
    }
    match names.is_empty() {
        true => String::new(),
        false => format!("From the collection and its folders: {}", names.join(", ")),
    }
}

fn settings_page(app: &App, ui: &mut Ui, id: Id, place: &Place, value: &mut Value, variables: &Variables) {
    caption(ui, "Tags");
    let known = app.collection(&place.collection).map(Collection::all_tags).unwrap_or_default();
    tags(ui, id.with("tags"), value, "tags", &known);
    ui.add_space(10.0);
    caption(ui, "Address");
    let is_on = |value: &Value, key: &str, default: bool| {
        value.pointer(&format!("/settings/{key}")).and_then(Value::as_bool).unwrap_or(default)
    };
    let switch = |ui: &mut Ui, value: &mut Value, key: &str, default: bool, words: &str| {
        let mut now = is_on(value, key, default);
        if checkbox(ui, &mut now, words).changed() {
            put(value, &format!("settings.{key}"), now);
        }
    };
    switch(ui, value, "encodeUrl", false, "Write special characters in the address as %20 and the like");
    ui.add_space(10.0);
    caption(ui, "Redirects");
    switch(ui, value, "followRedirects", true, "Go where the server sends us");
    switch(ui, value, "forwardAuthorizationHeader", true, "Take the sign-in along to other servers");
    let number = |ui: &mut Ui, value: &mut Value, key: &str, words: &str, hint: &str| {
        let now = value.pointer(&format!("/settings/{key}")).filter(|v| v.is_number()).map(shown).unwrap_or_default();
        let mut content = now.clone();
        labelled(ui, words, 190.0, |ui| {
            Line::new(id.with(key), variables).width(110.0).hint(hint).show(ui, &mut content)
        });
        if content != now {
            let digits: String = content.chars().filter(char::is_ascii_digit).take(9).collect();
            match digits.parse::<u64>() {
                Ok(number) => put(value, &format!("settings.{key}"), number),
                // Nothing means the usual number.
                Err(_) if key == "timeout" => put(value, "settings.timeout", "inherit"),
                Err(_) => crate::model::json::remove(value, &format!("settings.{key}")),
            }
        }
    };
    number(ui, value, "maxRedirects", "At most", "5");
    ui.add_space(10.0);
    caption(ui, "Time");
    let usual = match app.preferences.timeout {
        0 => "No limit".to_string(),
        millis => millis.to_string(),
    };
    number(ui, value, "timeout", "Wait at most (ms)", &usual);
}

/// Words that somebody can choose requests by.
pub fn tags(ui: &mut Ui, id: Id, value: &mut Value, path: &str, known: &[String]) {
    let mut list: Vec<String> = rows(value, path).iter().map(shown).collect();
    let before = list.clone();
    tag_field(ui, id, &mut list, known);
    if list != before {
        put(value, path, normalize_tags(Some(&json!(list))));
    }
}

/// The same for a list that is not part of a file.
pub fn tag_field(ui: &mut Ui, id: Id, list: &mut Vec<String>, known: &[String]) {
    let theme = theme(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let mut removed = None;
        for (at, tag) in list.iter().enumerate() {
            let galley = ui.painter().layout_no_wrap(tag.clone(), plain(12.0), theme.text);
            let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(32.0, 9.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 5, theme.raised);
            ui.painter().galley(rect.left_center() + vec2(8.0, -galley.size().y / 2.0), galley, theme.text);
            let cross = egui::Rect::from_center_size(rect.right_center() - vec2(12.0, 0.0), vec2(17.0, 17.0));
            let label = format!("Remove {tag}");
            if super::widgets::icon_button_at(ui, cross, id.with(("remove", tag)), icons::X, &label).clicked() {
                removed = Some(at);
            }
        }
        if let Some(at) = removed {
            list.remove(at);
        }
        let mut new: String = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let names: Vec<&str> = known.iter().filter(|tag| !list.contains(tag)).map(String::as_str).collect();
        let nothing = Variables::default();
        let field = Line::new(id.with("new"), &nothing).width(150.0).hint("New tag").names(&names).called("New tag");
        let response = field.show(ui, &mut new);
        let has_ended = response.lost_focus() || new.ends_with([',', ' ']);
        if has_ended && !new.trim().is_empty() {
            let tag = new.trim_matches([',', ' ']).to_string();
            if !tag.is_empty() && !list.contains(&tag) {
                list.push(tag);
            }
            new.clear();
            if ui.input(|input| input.key_pressed(Key::Enter)) {
                response.request_focus();
            }
        }
        ui.data_mut(|data| data.insert_temp(id, new));
    });
}

/// Puts the path of a file into a field: `body.multipartForm.<row>`, `body.file` or a field with a text.
pub fn fill_field(value: &mut Value, field: &str, path: &str) {
    if field == "body.file" {
        let list = rows_mut(value, "request.body.file");
        list.iter_mut().for_each(|row| row["selected"] = false.into());
        list.push(json!({"filePath": path, "contentType": "", "selected": true}));
    } else if let Some(row) = field.strip_prefix("body.multipartForm.").and_then(|row| row.parse::<usize>().ok()) {
        let Some(row) = rows_mut(value, "request.body.multipartForm").get_mut(row) else { return };
        match row.get_mut("value").and_then(Value::as_array_mut) {
            Some(files) => files.push(path.into()),
            None => row["value"] = json!([path]),
        }
    } else {
        put(value, field, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_file_goes_into_its_field() {
        let mut value =
            json!({"request": {"body": {"multipartForm": [{"name": "a", "value": ["x"], "type": "file"}]}}});
        fill_field(&mut value, "body.multipartForm.0", "y.txt");
        fill_field(&mut value, "body.multipartForm.7", "z.txt");
        assert_eq!(value["request"]["body"]["multipartForm"][0]["value"], json!(["x", "y.txt"]));
        fill_field(&mut value, "body.file", "a.bin");
        fill_field(&mut value, "body.file", "b.bin");
        let selected: Vec<_> = rows(&value, "request.body.file").iter().map(|row| row["selected"].clone()).collect();
        assert_eq!(selected, [json!(false), json!(true)]);
        fill_field(&mut value, "request.auth.oauth1.privateKey", "key.pem");
        assert_eq!(text(&value, "request.auth.oauth1.privateKey"), "key.pem");
    }

    #[test]
    fn a_page_opens_where_something_is() {
        let mut value = crate::model::request::blank("http-request");
        assert_eq!(first_part(&value), Part::Params);
        put(&mut value, "request.headers", json!([{"name": "a", "value": "b"}]));
        assert_eq!(first_part(&value), Part::Headers);
        put(&mut value, "request.method", "POST");
        put(&mut value, "request.body.mode", "json");
        put(&mut value, "request.params", json!([{"name": "a", "value": "b"}]));
        assert_eq!(first_part(&value), Part::Body);
        assert_eq!(first_part(&crate::model::request::blank("graphql-request")), Part::Body);
    }
}
