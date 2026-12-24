//! The list of collections with their folders and requests.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, pos2, vec2, Align, Align2, CursorIcon, DragAndDrop, Id, Key, Layout, Popup, PopupCloseBehavior, Rect,
    Response, ScrollArea, Sense, Stroke, Ui,
};

use super::dialogs::{Dialog, NewCollection, NewItem};
use super::tabs::method_of;
use super::widgets::{
    icon_at, icon_button, icon_button_at, menu, menu_danger, menu_item, menu_item_with, menu_rule, short_method,
};
use super::{keys_of, start_buttons, NEW};
use crate::app::{Action, App, Page, Place};
use crate::icons;
use crate::model::collection::{Collection, Item};
use crate::model::json::text;
use crate::model::request::blank_for;
use crate::theme::{paint_mark, plain, strong, theme, BASE, SMALL};

const ROW: f32 = 27.0;
const STEP: f32 = 14.0;

/// One line of the list.
struct Row {
    collection: PathBuf,
    /// The collection, or the item.
    path: PathBuf,
    depth: usize,
    name: String,
    kind: Kind,
}

enum Kind {
    Collection {
        is_open: bool,
        is_changed: bool,
    },
    Folder {
        is_open: bool,
        is_changed: bool,
    },
    Request {
        method: String,
        is_changed: bool,
        error: Option<String>,
    },
    Loading,
    Missing(String),
    /// Says that there is nothing.
    Note,
}

/// Something that somebody drags to another place.
struct Dragged {
    collection: PathBuf,
    path: PathBuf,
    is_folder: bool,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let theme = theme(ui);
    let edge = ui.max_rect();
    ui.painter().vline(edge.right() - 0.5, edge.y_range(), Stroke::new(1.0, theme.line));
    ui.spacing_mut().item_spacing.y = 0.0;
    head(app, ui);
    ui.add_space(6.0);

    let rows = rows(app);
    if rows.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            let text = if app.filter.is_empty() { "No collection is open" } else { "Nothing has this name" };
            ui.label(egui::RichText::new(text).color(theme.faint));
            if app.filter.is_empty() {
                ui.add_space(8.0);
                start_buttons(app, ui);
            }
        });
        return;
    }
    let area = ScrollArea::vertical().auto_shrink(false);
    area.show_rows(ui, ROW, rows.len(), |ui, range| {
        for row in &rows[range] {
            line(app, ui, row);
        }
        // The empty part below also takes a drop: to the end of the last collection.
        ui.add_space(24.0);
    });
}

fn head(app: &mut App, ui: &mut Ui) {
    let theme = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    let mark = Rect::from_center_size(rect.left_center() + vec2(22.0, 0.0), vec2(20.0, 20.0));
    paint_mark(ui.painter(), mark, theme);
    let at = rect.left_center() + vec2(40.0, 0.0);
    ui.painter().text(at, Align2::LEFT_CENTER, "bruno-rs", strong(BASE), theme.text);
    let mut end = ui.new_child(
        egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))).layout(Layout::right_to_left(Align::Center)),
    );
    let add = icon_button(&mut end, icons::PLUS, "New or open");
    menu(&add, |ui| {
        ui.set_min_width(200.0);
        ui.add_enabled_ui(!app.collections.is_empty(), |ui| {
            if menu_item_with(ui, icons::SEND, "New request", &keys_of(ui, &NEW)).clicked() {
                app.new_request();
            }
        });
        if menu_item(ui, icons::BOX, "New collection").clicked() {
            app.dialog = Some(Dialog::NewCollection(NewCollection::new(app)));
        }
        if menu_item(ui, icons::FOLDER_OPEN, "Open collection").clicked() {
            app.dialog = Some(Dialog::OpenCollection(Default::default()));
        }
    });

    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let width = ui.available_width() - 10.0;
        let field = egui::TextEdit::singleline(&mut app.filter)
            .id(Id::unique("filter"))
            .hint_text(format!("{}  Filter", icons::SEARCH))
            .margin(egui::Margin::symmetric(9, 5))
            .desired_width(width);
        let response = super::widgets::called(ui.add_sized(vec2(width, 28.0), field), "Filter");
        if !app.filter.is_empty() {
            let at = Rect::from_center_size(response.rect.right_center() - vec2(14.0, 0.0), vec2(18.0, 18.0));
            if icon_button_at(ui, at, response.id.with("clear"), icons::X, "Clear").clicked() {
                app.filter.clear();
            }
        }
        if response.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            app.filter.clear();
        }
    });
}

/// Everything that is not folded away.
fn rows(app: &App) -> Vec<Row> {
    let mut rows = Vec::new();
    let wanted = app.filter.trim().to_lowercase();
    for collection in &app.collections {
        let mut inside = Vec::new();
        for item in collection.items.iter().chain(&collection.loose) {
            add(collection, item, 1, &wanted, &mut inside);
        }
        let is_named = collection.name().to_lowercase().contains(&wanted);
        if !wanted.is_empty() && inside.is_empty() && !is_named {
            continue;
        }
        let is_open = collection.is_open || !wanted.is_empty();
        let is_changed = collection.draft.is_some();
        rows.push(row(collection, &collection.path, 0, collection.name(), Kind::Collection { is_open, is_changed }));
        if is_open && inside.is_empty() && wanted.is_empty() {
            rows.push(row(collection, &collection.path, 1, "No requests yet", Kind::Note));
        }
        if is_open {
            rows.append(&mut inside);
        }
    }
    if wanted.is_empty() {
        let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let other = |path: &PathBuf, kind| Row {
            collection: path.clone(),
            path: path.clone(),
            depth: 0,
            name: name(path),
            kind,
        };
        rows.extend(app.loading.iter().map(|path| other(path, Kind::Loading)));
        rows.extend(app.missing.iter().map(|(path, message)| other(path, Kind::Missing(message.clone()))));
    }
    rows
}

fn row(collection: &Collection, path: &Path, depth: usize, name: &str, kind: Kind) -> Row {
    Row { collection: collection.path.clone(), path: path.into(), depth, name: name.into(), kind }
}

/// Adds an item with what is in it. With a filter, only what matches and the way to it.
fn add(collection: &Collection, item: &Item, depth: usize, wanted: &str, rows: &mut Vec<Row>) {
    let name = item.name();
    let is_named = name.to_lowercase().contains(wanted);
    let is_changed = item.is_changed();
    if !item.is_folder {
        if is_named || text(item.now(), "request.url").to_lowercase().contains(wanted) {
            let method = method_of(item.now()).to_string();
            let kind = Kind::Request { method, is_changed, error: item.error.clone() };
            rows.push(row(collection, &item.path, depth, name, kind));
        }
        return;
    }
    let is_open = item.is_open || !wanted.is_empty();
    // A folder that matches shows everything in it.
    let wanted = if is_named { "" } else { wanted };
    let mut inside = Vec::new();
    if is_open {
        item.items.iter().for_each(|item| add(collection, item, depth + 1, wanted, &mut inside));
    }
    if is_named || !inside.is_empty() {
        rows.push(row(collection, &item.path, depth, name, Kind::Folder { is_open, is_changed }));
        rows.append(&mut inside);
    }
}

fn line(app: &mut App, ui: &mut Ui, row: &Row) {
    let theme = theme(ui);
    let id = ui.scope_id().with(("row", &row.path, matches!(row.kind, Kind::Note)));
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW));
    let is_item = matches!(row.kind, Kind::Folder { .. } | Kind::Request { .. });
    let sense = if is_item { Sense::click_and_drag() } else { Sense::click() };
    let response = ui.interact(rect, id, sense);
    let is_open_page = app.active.as_ref().is_some_and(|place| match &place.page {
        Page::Request(path) | Page::Folder(path) => *path == row.path,
        Page::Settings => *row.path == *place.collection,
        _ => false,
    });
    if !matches!(row.kind, Kind::Note) {
        let is_selected = is_open_page;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, is_selected, &row.name));
    }
    let is_hot = response.contains_pointer() && !matches!(row.kind, Kind::Note | Kind::Loading);
    let ground = rect.shrink2(vec2(6.0, 1.0));
    if is_open_page {
        ui.painter().rect_filled(ground, 5, theme.selected);
    } else if is_hot || response.has_focus() {
        ui.painter().rect_filled(ground, 5, theme.hover);
    }

    let left = rect.left() + 10.0 + row.depth as f32 * STEP;
    for depth in 1..row.depth {
        let x = rect.left() + 17.0 + depth as f32 * STEP;
        ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, theme.line));
    }
    let middle = rect.center().y;
    let (mut x, mut end) = (left, rect.right() - 12.0);
    let mut color = theme.text;
    let mut font = plain(BASE);
    let mut is_changed = false;
    match &row.kind {
        Kind::Collection { is_open, is_changed: changed } | Kind::Folder { is_open, is_changed: changed } => {
            let chevron = if *is_open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
            icon_at(ui, pos2(x + 7.0, middle), chevron, theme.faint, 11.0);
            x += 18.0;
            if matches!(row.kind, Kind::Collection { .. }) {
                font = strong(BASE);
            } else {
                let icon = if *is_open { icons::FOLDER_OPEN } else { icons::FOLDER };
                icon_at(ui, pos2(x + 6.0, middle), icon, theme.soft, 13.0);
                x += 18.0;
            }
            is_changed = *changed;
        }
        Kind::Request { method, is_changed: changed, error } => {
            let (text, tone) = match error {
                Some(_) => (icons::FILE_ALERT, theme.red),
                None => (short_method(method), theme.method(method)),
            };
            // The names of all requests in a folder start at the same place.
            let sign = if error.is_some() { plain(12.0) } else { strong(9.5) };
            ui.painter().text(pos2(x + 34.0, middle), Align2::RIGHT_CENTER, text, sign, tone);
            x += 41.0;
            is_changed = *changed;
        }
        Kind::Loading => {
            egui::Spinner::new()
                .size(11.0)
                .paint_at(ui, Rect::from_center_size(pos2(x + 7.0, middle), vec2(11.0, 11.0)));
            x += 18.0;
            color = theme.faint;
        }
        Kind::Missing(_) => {
            icon_at(ui, pos2(x + 7.0, middle), icons::ALERT_TRIANGLE, theme.amber, 12.0);
            x += 18.0;
            color = theme.soft;
        }
        Kind::Note => {
            x += 18.0;
            (color, font) = (theme.faint, plain(SMALL));
        }
    }

    let more = Rect::from_center_size(pos2(rect.right() - 20.0, middle), vec2(22.0, 22.0));
    let menu_id = id.with("more");
    let has_menu = is_hot || Popup::is_id_open(ui.ctx(), menu_id.with("popup"));
    if has_menu {
        end = more.left() - 4.0;
    } else if is_changed {
        ui.painter().circle_filled(pos2(rect.right() - 17.0, middle), 3.0, theme.accent);
        end = rect.right() - 26.0;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(row.name.clone(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((end - x).max(10.0));
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    ui.painter().galley(pos2(x, middle - galley.size().y / 2.0), galley, color);

    if has_menu {
        let button = icon_button_at(ui, more, menu_id, icons::DOTS, "More");
        let popup = Popup::menu(&button).id(menu_id.with("popup")).gap(2.0);
        popup.close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| items(app, ui, row));
    }
    Popup::context_menu(&response).id(id.with("context")).show(|ui| items(app, ui, row));

    if response.clicked() {
        // From now on it gets the keys.
        response.request_focus();
    }
    let place = |page| Place::new(&row.collection, page);
    match &row.kind {
        Kind::Collection { .. } | Kind::Folder { .. } if response.clicked() => {
            app.actions.push(Action::Fold(row.collection.clone(), row.path.clone()));
        }
        Kind::Request { .. } if response.double_clicked() => {
            app.actions.push(Action::Open(place(Page::Request(row.path.clone()))));
        }
        Kind::Request { .. } if response.clicked() => {
            app.actions.push(Action::Peek(place(Page::Request(row.path.clone()))));
        }
        _ => {}
    }
    if response.middle_clicked() && matches!(row.kind, Kind::Request { .. }) {
        app.actions.push(Action::Open(place(Page::Request(row.path.clone()))));
    }
    keys(app, ui, &response, row);
    if let Kind::Missing(message) = &row.kind {
        response.on_hover_text(message);
        return;
    }
    drag(app, ui, &response, row, rect);
}

/// Keys that work on the line that has the focus.
fn keys(app: &mut App, ui: &Ui, response: &Response, row: &Row) {
    if !response.has_focus() || app.dialog.is_some() {
        return;
    }
    let pressed = |key| ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key));
    let is_item = matches!(row.kind, Kind::Folder { .. } | Kind::Request { .. });
    let place = item_place(row);
    if is_item && pressed(Key::F2) {
        app.dialog = NewItem::rename(app, &place).map(|form| Dialog::NewItem(Box::new(form)));
    }
    if is_item && pressed(Key::Delete) {
        app.dialog = Some(Dialog::Delete(place));
    }
}

fn item_place(row: &Row) -> Place {
    let page = match row.kind {
        Kind::Request { .. } => Page::Request(row.path.clone()),
        Kind::Collection { .. } => Page::Settings,
        _ => Page::Folder(row.path.clone()),
    };
    Place::new(&row.collection, page)
}

/// The menu of a line.
fn items(app: &mut App, ui: &mut Ui, row: &Row) {
    ui.set_min_width(190.0);
    let place = item_place(row);
    let is_loose = app.collection(&row.collection).is_some_and(|collection| collection.is_loose(&row.path));
    match &row.kind {
        Kind::Collection { .. } | Kind::Folder { .. } => {
            let is_collection = matches!(row.kind, Kind::Collection { .. });
            if menu_item(ui, icons::SEND, "New request").clicked() {
                let form = NewItem::request(app, &row.collection, &row.path);
                app.dialog = Some(Dialog::NewItem(Box::new(form)));
            }
            if menu_item(ui, icons::FOLDER_PLUS, "New folder").clicked() {
                let form = NewItem::folder(&row.collection, &row.path);
                app.dialog = Some(Dialog::NewItem(Box::new(form)));
            }
            if is_collection && menu_item(ui, icons::BOLT, "Try something").clicked() {
                let request = app.collection(&row.collection).map(|open| blank_for(&open.now().config));
                app.actions.extend(request.map(|request| Action::NewRequest(row.collection.clone(), request)));
            }
            menu_rule(ui);
            if menu_item(ui, icons::PLAYER_PLAY, "Run").clicked() {
                app.actions.push(Action::Open(Place::new(&row.collection, Page::Runner(row.path.clone()))));
            }
            if menu_item(ui, icons::SETTINGS, "Settings").clicked() {
                app.actions.push(Action::Open(place.clone()));
            }
            if is_collection {
                if menu_item(ui, icons::DATABASE, "Environments").clicked() {
                    app.actions.push(Action::Open(Place::new(&row.collection, Page::Environments)));
                }
                if menu_item(ui, "", "Fold everything").clicked() {
                    app.actions.push(Action::FoldAll(row.collection.clone()));
                }
            }
        }
        Kind::Request { error, .. } => {
            if menu_item(ui, icons::ARROW_UP_RIGHT, "Open in a new tab").clicked() {
                app.actions.push(Action::Open(place.clone()));
            }
            if error.is_none() {
                if menu_item(ui, icons::SEND, "Send").clicked() {
                    app.actions.push(Action::Open(place.clone()));
                    app.actions.push(Action::Send(place.clone()));
                }
                if menu_item(ui, icons::CODE, "Code").clicked() {
                    app.actions.push(Action::Open(place.clone()));
                    app.dialog = Some(Dialog::Code(place.clone()));
                }
            }
        }
        Kind::Missing(_) => {
            if menu_item(ui, icons::RELOAD, "Try again").clicked() {
                app.actions.push(Action::OpenCollection(row.path.clone()));
            }
            if menu_item(ui, icons::X, "Remove from the list").clicked() {
                app.actions.push(Action::CloseCollectionNow(row.path.clone()));
            }
            return;
        }
        Kind::Loading | Kind::Note => return,
    }
    if is_loose {
        if menu_item(ui, icons::DEVICE_FLOPPY, "Save as a file").clicked() {
            app.actions.push(Action::Save(place.clone()));
        }
        if menu_danger(ui, icons::TRASH, "Throw away").clicked() {
            app.actions.push(Action::Close(vec![place]));
        }
        return;
    }
    menu_rule(ui);
    if matches!(row.kind, Kind::Collection { .. }) {
        if menu_item(ui, icons::FOLDER_OPEN, "Show in the file manager").clicked() {
            app.actions.push(Action::Reveal(row.path.clone()));
        }
        if menu_item(ui, icons::X, "Close").clicked() {
            app.actions.push(Action::CloseCollection(row.collection.clone()));
        }
        return;
    }
    if menu_item_with(ui, icons::PENCIL, "Rename", "F2").clicked() {
        app.dialog = NewItem::rename(app, &place).map(|form| Dialog::NewItem(Box::new(form)));
    }
    if menu_item(ui, icons::COPY, "Duplicate").clicked() {
        app.dialog = NewItem::duplicate(app, &place).map(|form| Dialog::NewItem(Box::new(form)));
    }
    if menu_item(ui, icons::FOLDER_OPEN, "Show in the file manager").clicked() {
        app.actions.push(Action::Reveal(row.path.clone()));
    }
    if menu_danger(ui, icons::TRASH, "Delete").clicked() {
        app.dialog = Some(Dialog::Delete(place));
    }
}

/// Lets somebody drag a line to another place in the same collection.
fn drag(app: &mut App, ui: &Ui, response: &Response, row: &Row, rect: Rect) {
    let theme = theme(ui);
    let is_folder = !matches!(row.kind, Kind::Request { .. });
    let is_item = matches!(row.kind, Kind::Folder { .. } | Kind::Request { .. });
    if is_item && app.filter.is_empty() {
        response.dnd_set_drag_payload(Dragged {
            collection: row.collection.clone(),
            path: row.path.clone(),
            is_folder,
        });
        if response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                let layer = egui::LayerId::new(egui::Order::Tooltip, response.id);
                let painter = ui.ctx().layer_painter(layer);
                let galley = painter.layout_no_wrap(row.name.clone(), plain(BASE), theme.text);
                let ground = Rect::from_min_size(pointer + vec2(12.0, 6.0), galley.size() + vec2(16.0, 8.0));
                let line = Stroke::new(1.0, theme.edge);
                painter.rect(ground, 5, theme.raised, line, egui::StrokeKind::Inside);
                painter.galley(ground.min + vec2(8.0, 4.0), galley, theme.text);
            }
        }
    }
    let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else { return };
    let Some(pointer) = ui.ctx().pointer_interact_pos().filter(|pointer| rect.contains(*pointer)) else { return };
    if dragged.collection != row.collection || dragged.path == row.path || row.path.starts_with(&dragged.path) {
        return;
    }
    // On a folder it goes into it. Next to one of the same kind it goes between them.
    let share = (pointer.y - rect.top()) / rect.height();
    let is_same_kind = is_item && dragged.is_folder == is_folder;
    let parent = row.path.parent().unwrap_or(&row.collection).to_path_buf();
    let (folder, before, line) = if is_same_kind && (share < 0.3 || !is_folder && share < 0.5) {
        (parent, Some(row.path.clone()), Some(rect.top()))
    } else if is_same_kind && !is_folder {
        (parent.clone(), after(app, row, &parent), Some(rect.bottom()))
    } else if is_folder {
        (row.path.clone(), None, None)
    } else {
        return;
    };
    match line {
        Some(y) => {
            let from = rect.left() + 10.0 + row.depth as f32 * STEP;
            ui.painter().hline(from..=rect.right() - 8.0, y, Stroke::new(2.0, theme.accent));
        }
        None => {
            let line = Stroke::new(1.5, theme.accent);
            ui.painter().rect_stroke(rect.shrink2(vec2(6.0, 1.0)), 5, line, egui::StrokeKind::Inside);
        }
    }
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        app.actions.push(Action::Move {
            collection: row.collection.clone(),
            path: dragged.path.clone(),
            folder,
            before,
        });
    }
}

/// The next item of the same kind in a folder.
fn after(app: &App, row: &Row, folder: &Path) -> Option<PathBuf> {
    let items = app.collection(&row.collection)?.items_in(folder);
    let requests: Vec<&Item> = items.iter().filter(|item| !item.is_folder).collect();
    let at = requests.iter().position(|item| item.path == row.path)?;
    requests.get(at + 1).map(|item| item.path.clone())
}
