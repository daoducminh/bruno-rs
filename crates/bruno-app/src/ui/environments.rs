//! The page with the environments: those of a collection, and those for all collections.

use std::path::{Path, PathBuf};

use bruno_engine::collection::inherit_environment;
use bruno_lang::js;
use eframe::egui::{self, vec2, Align, Id, Label, Layout, Margin, RichText, ScrollArea, Sense, Ui};
use serde_json::{json, Value};

use super::parts;
use super::table::{text_cell, value_cell, variable_type, Cell, Table};
use super::widgets::{
    button, button_with, caption, checkbox, chip, choice, empty, hint, icon_at, icon_button, icon_button_in, notice,
    rule, HEIGHT,
};
use super::{keys_of, SAVE};
use crate::app::{Action, App, Place};
use crate::icons;
use crate::model::environment::Environment;
use crate::model::json::{is_on, put, remove, rows, rows_mut, shown, text};
use crate::model::variables::Variables;
use crate::theme::{plain, strong, theme, BASE};
use crate::ui::dialogs::{Dialog, NameEnvironment};

pub fn show(app: &mut App, ui: &mut Ui, place: &Place) {
    let whole = ui.available_rect_before_wrap();
    let (left, right) = whole.split_left_right_at_x(whole.left() + 230.0);
    ui.painter().vline(left.right(), whole.y_range(), egui::Stroke::new(1.0, theme(ui).line));
    let chosen = chosen(app, place);
    super::widgets::within(ui, "list", left, |ui| list(app, ui, place, chosen.as_deref()));
    super::widgets::within(ui, "environment", right, |ui| match chosen {
        Some(path) => ui.push_id(&path, |ui| environment(app, ui, place, &path)).inner,
        None => {
            empty(ui, icons::DATABASE, "No environments yet", "They keep values like addresses and tokens apart.");
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                if button_with(ui, icons::PLUS, "New environment").clicked() {
                    let form = NameEnvironment::new(place, Some(place.collection.clone()));
                    app.dialog = Some(Dialog::NameEnvironment(form));
                }
            });
        }
    });
}

/// The environment that the page shows: the one that somebody has clicked on, the one in use, or the first.
fn chosen(app: &App, place: &Place) -> Option<PathBuf> {
    let collection = app.collection(&place.collection)?;
    let all = || collection.environments.iter().chain(&app.globals);
    let clicked = app.shown_environments.get(&place.collection);
    let clicked = clicked.and_then(|path| all().find(|environment| environment.path == *path));
    let used = || collection.environment().or_else(|| app.global_environment());
    clicked.or_else(used).or_else(|| all().next()).map(|environment| environment.path.clone())
}

fn list(app: &mut App, ui: &mut Ui, place: &Place, chosen: Option<&Path>) {
    let Some(collection) = app.collection(&place.collection) else { return };
    let now = collection.environment().map(|environment| environment.path.clone());
    let global = app.global_environment().map(|environment| environment.path.clone());
    let mut wanted = None;
    let mut dialog = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (title, whose, all, used) in [
            ("This collection", Some(place.collection.clone()), &collection.environments, &now),
            ("All collections", None, &app.globals, &global),
        ] {
            egui::Frame::new().inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 2 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    caption(ui, title);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let color = theme(ui).soft;
                        let label = format!("New environment for {}", title.to_lowercase());
                        if icon_button_in(ui, icons::PLUS, &label, color, 22.0).clicked() {
                            dialog = Some(NameEnvironment::new(place, whose));
                        }
                    });
                });
            });
            for environment in all {
                let is_chosen = chosen == Some(&environment.path);
                if line(ui, environment, is_chosen, used.as_ref() == Some(&environment.path)) {
                    wanted = Some(environment.path.clone());
                }
            }
            if all.is_empty() {
                egui::Frame::new().inner_margin(Margin::symmetric(14, 2)).show(ui, |ui| hint(ui, "None"));
            }
        }
    });
    if let Some(path) = wanted {
        app.shown_environments.insert(place.collection.clone(), path);
    }
    if let Some(form) = dialog {
        app.dialog = Some(Dialog::NameEnvironment(form));
    }
}

/// One environment in the list. Returns whether somebody has clicked on it.
fn line(ui: &mut Ui, environment: &Environment, is_chosen: bool, is_used: bool) -> bool {
    let theme = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
    let name = &environment.name;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_chosen, name));
    let ground = rect.shrink2(vec2(6.0, 0.0));
    if is_chosen || response.hovered() {
        ui.painter().rect_filled(ground, 5, if is_chosen { theme.selected } else { theme.hover });
    }
    let color = if environment.error.is_some() { theme.red } else { theme.text };
    let galley = ui.painter().layout_no_wrap(name.clone(), plain(BASE), color);
    let clip = ui.painter().with_clip_rect(ground.with_max_x(ground.right() - 26.0).intersect(ui.clip_rect()));
    clip.galley(ground.left_center() + vec2(8.0, -galley.size().y / 2.0), galley, color);
    let end = ground.right_center() - vec2(13.0, 0.0);
    if environment.draft.is_some() {
        ui.painter().circle_filled(end, 3.5, theme.accent);
    } else if is_used {
        icon_at(ui, end, icons::CHECK, theme.accent, 14.0);
    }
    response.clicked()
}

fn environment(app: &mut App, ui: &mut Ui, place: &Place, path: &Path) {
    let Some(collection) = app.collection(&place.collection) else { return };
    let is_own = collection.environments.iter().any(|environment| environment.path == path);
    let siblings = if is_own { &collection.environments } else { &app.globals };
    let Some(environment) = siblings.iter().find(|environment| environment.path == path) else { return };
    let used = if is_own { &collection.environment } else { &app.global };
    let is_used = used.as_ref() == Some(&environment.name);
    let known = app.variables(place);
    let mut value = environment.now().clone();
    let mut actions = Vec::new();
    top(app, ui, place, environment, is_own, is_used, &mut actions);
    rule(ui);
    if let Some(error) = &environment.error {
        egui::Frame::new().inner_margin(14).show(ui, |ui| notice(ui, icons::FILE_ALERT, theme(ui).red, error));
        app.actions.extend(actions);
        return;
    }
    egui::Frame::new().inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 4 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let id = ui.scope_id().with("rows");
        parts::scroll(ui, id, |ui| {
            let mut list = rows(&value, "variables").to_vec();
            if variables(ui, id, &mut list, &known) {
                *rows_mut(&mut value, "variables") = list;
            }
            ui.add_space(4.0);
            hint(ui, "Secret values stay on this computer. The file only has their names.");
            parent(ui, &mut value, environment, siblings);
        });
    });
    let is_same = value == *environment.now();
    app.actions.extend(actions);
    if is_same {
        return;
    }
    let list = match app.collections.iter_mut().find(|collection| collection.path == place.collection) {
        Some(collection) if is_own => &mut collection.environments,
        _ => &mut app.globals,
    };
    if let Some(environment) = list.iter_mut().find(|environment| environment.path == path) {
        environment.edit(|old| *old = value);
    }
    app.keep(place);
}

/// The name of the environment, and what somebody can do with it.
fn top(
    app: &App,
    ui: &mut Ui,
    place: &Place,
    environment: &Environment,
    is_own: bool,
    is_used: bool,
    actions: &mut Vec<Action>,
) {
    let whose = is_own.then(|| place.collection.clone());
    egui::Frame::new().inner_margin(Margin { left: 14, right: 12, top: 8, bottom: 8 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(HEIGHT);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let theme = theme(ui);
                let name = Some(environment.name.clone());
                let choose = |name| match &whose {
                    Some(collection) => Action::Use(collection.clone(), name),
                    None => Action::UseGlobal(name),
                };
                if is_used {
                    if button(ui, "Stop using it").clicked() {
                        actions.push(choose(None));
                    }
                } else if button(ui, "Use it").clicked() {
                    actions.push(choose(name));
                }
                if icon_button(ui, icons::TRASH, "Delete the environment").clicked() {
                    let form = Dialog::DeleteEnvironment(whose.clone(), environment.path.clone());
                    actions.push(Action::Show(form));
                }
                if icon_button(ui, icons::COPY, "Duplicate the environment").clicked() {
                    let form = NameEnvironment::copy(place, whose.clone(), environment);
                    actions.push(Action::Show(Dialog::NameEnvironment(form)));
                }
                if icon_button(ui, icons::PENCIL, "Rename the environment").clicked() {
                    let form = NameEnvironment::rename(place, whose.clone(), environment);
                    actions.push(Action::Show(Dialog::NameEnvironment(form)));
                }
                let color = if app.is_changed(place) { theme.accent } else { theme.faint };
                let keys = keys_of(ui, &SAVE);
                if icon_button_in(ui, icons::DEVICE_FLOPPY, &format!("Save  {keys}"), color, HEIGHT).clicked() {
                    actions.push(Action::Save(place.clone()));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(&environment.name).font(strong(15.0))).truncate());
                    if is_used {
                        chip(ui, "In use", theme.green);
                    }
                });
            });
        });
    });
}

/// The variables of an environment. Those that are secret show dots.
fn variables(ui: &mut Ui, id: Id, list: &mut Vec<Value>, known: &Variables) -> bool {
    let blank = json!({"name": "", "value": "", "enabled": true, "secret": false, "type": "text"});
    let columns = [("Name", 0.4), ("Value", 0.6), ("Type", 92.0), ("Secret", 62.0)];
    let table = Table { id, columns: &columns, blank: Some(blank), has_switches: true };
    table.show(ui, list, |ui, Cell { id, column, .. }, row| {
        let is_secret = row.get("secret").is_some_and(js::truthy);
        match column {
            0 => drop(text_cell(ui, id, row, "name", "", known, &[])),
            1 => secret_value(ui, id, row, known, is_secret),
            2 => variable_type(ui, row),
            _ => {
                ui.horizontal_centered(|ui| {
                    ui.add_space(20.0);
                    let mut is_on = is_secret;
                    let response = checkbox(ui, &mut is_on, "");
                    let name = format!("Keep {} secret", text(row, "name"));
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, is_secret, &name));
                    if response.changed() {
                        row["secret"] = is_on.into();
                    }
                });
            }
        }
    })
}

/// A value with an eye for those that are secret.
fn secret_value(ui: &mut Ui, id: Id, row: &mut Value, known: &Variables, is_secret: bool) {
    if !is_secret {
        value_cell(ui, id, row, known, false);
        return;
    }
    let eye = id.with("eye");
    let is_open: bool = ui.data(|data| data.get_temp(eye)).unwrap_or(false);
    let rect = ui.max_rect();
    let button = egui::Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(22.0, 22.0));
    super::widgets::within(ui, id.with("field"), rect.with_max_x(button.left() - 2.0), |ui| {
        value_cell(ui, id, row, known, !is_open);
    });
    let (icon, label) = if is_open { (icons::EYE_OFF, "Hide the value") } else { (icons::EYE, "Show the value") };
    if super::widgets::icon_button_at(ui, button, eye, icon, label).clicked() {
        ui.data_mut(|data| data.insert_temp(eye, !is_open));
    }
}

/// Lets an environment take over the variables of another one, and shows them.
fn parent(ui: &mut Ui, value: &mut Value, environment: &Environment, siblings: &[Environment]) {
    let mut now = text(value, "extends").to_string();
    let others: Vec<&Environment> = siblings.iter().filter(|other| other.path != environment.path).collect();
    if others.is_empty() && now.is_empty() {
        return;
    }
    ui.add_space(12.0);
    caption(ui, "Builds on");
    let mut all = vec![(String::new(), "No other one")];
    all.extend(others.iter().map(|other| (other.name.clone(), other.name.as_str())));
    let is_missing = !now.is_empty() && !others.iter().any(|other| other.name == now);
    let missing = format!("{now} (missing)");
    if is_missing {
        all.push((now.clone(), &missing));
    }
    if choice(ui, &mut now, &all, Some(220.0)) {
        match now.is_empty() {
            true => remove(value, "extends"),
            false => put(value, "extends", now),
        }
    }
    let named: Vec<(String, Value)> = siblings.iter().map(|other| (other.name.clone(), other.now().clone())).collect();
    let found = inherit_environment(value, &environment.name, &named);
    let theme = theme(ui);
    if let Some(cycle) = found.cycle {
        notice(ui, icons::ALERT_TRIANGLE, theme.amber, &format!("They build on each other: {}", cycle.join(" → ")));
    } else if let Some(missing) = found.missing {
        notice(ui, icons::ALERT_TRIANGLE, theme.amber, &format!("There is no environment “{missing}”."));
    }
    let taken: Vec<&Value> = found.variables.iter().filter(|row| is_on(row)).collect();
    if taken.is_empty() {
        return;
    }
    hint(ui, "It also has these variables, until it has some with the same names:");
    for row in taken {
        ui.horizontal(|ui| {
            let secret = row.get("secret").is_some_and(js::truthy);
            let content = if secret { "••••".into() } else { row.get("value").map(shown).unwrap_or_default() };
            let name = RichText::new(text(row, "name")).size(12.5);
            ui.add_sized(vec2(180.0, 18.0), Label::new(name).truncate().halign(Align::Min));
            ui.add(Label::new(RichText::new(content).size(12.5).color(theme.soft)).truncate().selectable(true));
        });
    }
}
