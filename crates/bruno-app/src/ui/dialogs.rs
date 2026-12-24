//! The windows in front of the window: for new things, for questions, and for what concerns the whole app.

use std::path::{Path, PathBuf};

use bruno_core::filestore::Format;
use bruno_core::interpolate::Vars;
use eframe::egui::{self, vec2, Align, Frame, Id, Key, Layout, Modal, RichText, Ui};
use serde_json::{json, Value};

use super::widgets::{button, called, caption, choice, danger, hint, input, input_as, primary, radio, title};
use super::{code, cookies, preferences, search};
use crate::app::{Action, App, Page, Place};
use crate::icons;
use crate::model::address::follow_url;
use crate::model::collection::{suggested_file, Collection, Item};
use crate::model::environment::Environment;
use crate::model::json::{put, text};
use crate::model::names::trouble;
use crate::model::request::{blank, METHODS};
use crate::theme::theme;
use crate::work::Wish;

pub enum Dialog {
    OpenCollection(String),
    NewCollection(NewCollection),
    NewItem(Box<NewItem>),
    Delete(Place),
    /// These have changes, and something is about to lose them.
    Unsaved {
        changed: Vec<Place>,
        then: Box<Action>,
    },
    Leave(Vec<Place>),
    Prompts(Prompts),
    NameEnvironment(NameEnvironment),
    /// The collection of an environment, or nothing if it is for all of them, and its file.
    DeleteEnvironment(Option<PathBuf>, PathBuf),
    Preferences(preferences::Section),
    Cookies(cookies::Cookies),
    Search(search::Search),
    Code(Place),
}

/// What a dialog wants to happen after a frame.
#[derive(PartialEq)]
pub enum Flow {
    Stay,
    Close,
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let had_focus = Id::unique("focus before the dialog");
    let Some(mut dialog) = app.dialog.take() else {
        // The next one gets the cursor again, also when it is the same one.
        ui.data_mut(|data| data.remove::<Id>(focused()));
        // The keys go back to where they went before, unless something new wants them.
        let before = ui.data_mut(|data| data.remove_temp::<Option<Id>>(had_focus)).flatten();
        if let Some(before) = before.filter(|_| ui.memory(|memory| memory.focused().is_none())) {
            ui.memory_mut(|memory| memory.request_focus(before));
        }
        return;
    };
    if ui.data(|data| data.get_temp::<Option<Id>>(had_focus)).is_none() {
        let now = ui.memory(|memory| memory.focused());
        ui.data_mut(|data| data.insert_temp(had_focus, now));
    }
    let room = ui.ctx().content_rect().width() - 60.0;
    let width: f32 = match &dialog {
        Dialog::Code(_) | Dialog::Cookies(_) => 780.0,
        Dialog::Preferences(_) => 620.0,
        Dialog::Search(_) => 560.0,
        Dialog::Delete(_) | Dialog::Unsaved { .. } | Dialog::Leave(_) | Dialog::DeleteEnvironment(..) => 420.0,
        _ => 480.0,
    };
    let frame = Frame::popup(ui.style()).inner_margin(20).corner_radius(10);
    let modal = Modal::new(Id::unique("dialog")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(90));
    let shown = modal.show(ui.ctx(), |ui| {
        ui.set_width(width.min(room));
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let kind = std::mem::discriminant(&dialog);
        let content = |ui: &mut Ui| match &mut dialog {
            Dialog::OpenCollection(path) => open_collection(app, ui, path),
            Dialog::NewCollection(form) => form.show(app, ui),
            Dialog::NewItem(form) => form.show(app, ui),
            Dialog::Delete(place) => delete(app, ui, place),
            Dialog::Unsaved { changed, then } => unsaved(app, ui, changed, Some(then)),
            Dialog::Leave(changed) => unsaved(app, ui, changed, None),
            Dialog::Prompts(form) => form.show(app, ui),
            Dialog::NameEnvironment(form) => form.show(app, ui),
            Dialog::DeleteEnvironment(whose, path) => delete_environment(app, ui, whose.as_deref(), path),
            Dialog::Preferences(section) => preferences::show(app, ui, section),
            Dialog::Cookies(form) => form.show(app, ui),
            Dialog::Search(form) => form.show(app, ui),
            Dialog::Code(place) => code::show(app, ui, place),
        };
        ui.push_id(kind, content).inner
    });
    // Something in the dialog may have opened another one.
    if !shown.should_close() && shown.inner == Flow::Stay && app.dialog.is_none() {
        app.dialog = Some(dialog);
    }
    if app.dialog.is_none() {
        ui.ctx().request_repaint();
    }
}

/// The buttons at the end of a dialog. Returns whether the main one was pressed, or Enter, and whether to close.
pub fn buttons(ui: &mut Ui, label: &str, is_ready: bool) -> (bool, Flow) {
    ui.add_space(8.0);
    let mut is_done = is_ready && ui.input(|input| input.key_pressed(Key::Enter) && input.modifiers.is_none());
    let mut flow = Flow::Stay;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_enabled_ui(is_ready, |ui| is_done |= primary(ui, label).clicked());
        if button(ui, "Cancel").clicked() {
            flow = Flow::Close;
        }
    });
    (is_done, flow)
}

pub fn complaint(ui: &mut Ui, text: Option<&str>) {
    let Some(text) = text else { return };
    let red = theme(ui).red;
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(red)).wrap().selectable(true));
}

/// Where the app remembers which part of a dialog has had the cursor.
fn focused() -> Id {
    Id::unique("dialog focus")
}

/// Puts the cursor into a field when a dialog has just opened.
pub fn focus_once(ui: &Ui, response: &egui::Response) {
    let id = focused();
    let is_new = ui.data(|data| data.get_temp::<Id>(id)) != Some(response.id);
    if is_new {
        response.request_focus();
        ui.data_mut(|data| data.insert_temp(id, response.id));
    }
}

fn open_collection(app: &mut App, ui: &mut Ui, path: &mut String) -> Flow {
    title(ui, "Open a collection");
    hint(ui, "The folder with a bruno.json or an opencollection.yml. A folder that holds several is fine too.");
    let mut flow = Flow::Stay;
    ui.horizontal(|ui| {
        let width = ui.available_width() - 110.0;
        let field = called(input(ui, path, "Path of the folder", width), "Path of the folder");
        focus_once(ui, &field);
        if button(ui, "Browse").clicked() {
            app.actions.push(Action::Ask(Wish::OpenCollection));
        }
    });
    let is_open = |path: &PathBuf| app.collection(path).is_some();
    let recent: Vec<PathBuf> = app.recent.iter().filter(|path| !is_open(path)).take(6).cloned().collect();
    if !recent.is_empty() {
        ui.add_space(4.0);
        caption(ui, "Recently open");
        for recent in recent {
            let name = recent.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let response = super::widgets::menu_line(ui, icons::BOX, &name, "", theme(ui).text, false);
            if response.on_hover_text(recent.to_string_lossy()).clicked() {
                app.actions.push(Action::OpenCollection(recent));
                flow = Flow::Close;
            }
        }
    }
    let (is_done, next) = buttons(ui, "Open", !path.trim().is_empty());
    if is_done {
        app.actions.push(Action::OpenCollection(PathBuf::from(path.trim())));
        return Flow::Close;
    }
    if next == Flow::Close {
        next
    } else {
        flow
    }
}

pub struct NewCollection {
    pub name: String,
    pub folder: String,
    pub is_folder_own: bool,
    pub parent: String,
    pub format: Format,
    pub trouble: Option<String>,
}

impl NewCollection {
    pub fn new(app: &App) -> Self {
        let near = app.recent.first().and_then(|path| path.parent()).map(Path::to_path_buf);
        let parent = near.or_else(std::env::home_dir).unwrap_or_default();
        NewCollection {
            name: String::new(),
            folder: String::new(),
            is_folder_own: false,
            parent: parent.to_string_lossy().into_owned(),
            format: Format::Yml,
            trouble: None,
        }
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> Flow {
        title(ui, "New collection");
        caption(ui, "Name");
        let name = called(input(ui, &mut self.name, "My API", f32::INFINITY), "Name");
        focus_once(ui, &name);
        if name.changed() && !self.is_folder_own {
            self.folder = suggested_file(&self.name);
        }
        caption(ui, "In this folder");
        ui.horizontal(|ui| {
            called(input(ui, &mut self.parent, "", ui.available_width() - 110.0), "In this folder");
            if button(ui, "Browse").clicked() {
                app.actions.push(Action::Ask(Wish::CollectionFolder));
            }
        });
        caption(ui, "Name of its own folder");
        let folder = called(input(ui, &mut self.folder, "", f32::INFINITY), "Name of its own folder");
        self.is_folder_own |= folder.changed();
        caption(ui, "Files");
        ui.horizontal(|ui| {
            for (format, label) in [(Format::Yml, "OpenCollection (.yml)"), (Format::Bru, "Bru (.bru)")] {
                if radio(ui, self.format == format, label).clicked() {
                    self.format = format;
                }
            }
        });
        let wrong = if self.folder.is_empty() { None } else { trouble(&self.folder) };
        complaint(ui, wrong.or(self.trouble.as_deref()));
        let is_ready = !self.name.trim().is_empty() && trouble(&self.folder).is_none() && !self.parent.is_empty();
        let (is_done, flow) = buttons(ui, "Create", is_ready);
        if is_done {
            let parent = PathBuf::from(self.parent.trim());
            match app.create_collection(&parent, &self.folder, self.name.trim(), self.format) {
                Ok(()) => return Flow::Close,
                Err(message) => self.trouble = Some(message),
            }
        }
        flow
    }
}

#[derive(PartialEq, Clone, Debug)]
enum Task {
    Request,
    Folder,
    /// Gives a request without a file its place.
    SaveAs(PathBuf),
    Rename(Place),
    Duplicate(Place),
}

#[derive(PartialEq, Clone, Copy)]
enum From {
    Http,
    GraphQl,
}

/// The form for a new request or folder, and for a new name.
pub struct NewItem {
    task: Task,
    collection: PathBuf,
    folder: PathBuf,
    name: String,
    file: String,
    is_file_own: bool,
    shows_file: bool,
    from: From,
    method: String,
    url: String,
    trouble: Option<String>,
}

impl NewItem {
    fn new(task: Task, collection: &Path, folder: &Path) -> Self {
        NewItem {
            task,
            collection: collection.into(),
            folder: folder.into(),
            name: String::new(),
            file: String::new(),
            is_file_own: false,
            shows_file: false,
            from: From::Http,
            method: "GET".into(),
            url: String::new(),
            trouble: None,
        }
    }

    pub fn request(app: &App, collection: &Path, folder: &Path) -> Self {
        let mut form = Self::new(Task::Request, collection, folder);
        if let Some(config) = app.collection(collection).map(|open| &open.now().config) {
            form.url = text(config, "presets.requestUrl").into();
            if text(config, "presets.requestType") == "graphql" {
                (form.from, form.method) = (From::GraphQl, "POST".into());
            }
        }
        form
    }

    pub fn folder(collection: &Path, folder: &Path) -> Self {
        Self::new(Task::Folder, collection, folder)
    }

    pub fn save_as(collection: &Collection, path: &Path) -> Option<Self> {
        let item = collection.find(path)?;
        let mut form = Self::new(Task::SaveAs(path.into()), &collection.path, &collection.path);
        form.named(item.name());
        Some(form)
    }

    fn of(app: &App, task: Task, place: &Place) -> Option<(Self, Item)> {
        let item = app.item(place)?.clone();
        let folder = place.path().parent().unwrap_or(&place.collection);
        Some((Self::new(task, &place.collection, folder), item))
    }

    pub fn rename(app: &App, place: &Place) -> Option<Self> {
        let (mut form, item) = Self::of(app, Task::Rename(place.clone()), place)?;
        form.name = item.name().into();
        let file = if item.is_folder { item.path.file_name() } else { item.path.file_stem() };
        form.file = file.unwrap_or_default().to_string_lossy().into_owned();
        // A file with another name than its request keeps it.
        form.is_file_own = form.file != suggested_file(&form.name);
        form.shows_file = form.is_file_own;
        Some(form)
    }

    pub fn duplicate(app: &App, place: &Place) -> Option<Self> {
        let (mut form, item) = Self::of(app, Task::Duplicate(place.clone()), place)?;
        form.named(&format!("{} copy", item.name()));
        Some(form)
    }

    fn named(&mut self, name: &str) {
        self.name = name.into();
        self.file = suggested_file(name);
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> Flow {
        let (heading, action) = match &self.task {
            Task::Request => ("New request", "Create"),
            Task::Folder => ("New folder", "Create"),
            Task::SaveAs(_) => ("Save the request", "Save"),
            Task::Rename(_) => ("Rename", "Rename"),
            Task::Duplicate(_) => ("Duplicate", "Create"),
        };
        title(ui, heading);
        if self.task == Task::Request {
            ui.horizontal(|ui| {
                for (from, label) in [(From::Http, "HTTP"), (From::GraphQl, "GraphQL")] {
                    if radio(ui, self.from == from, label).clicked() {
                        self.from = from;
                        self.method = if from == From::GraphQl { "POST".into() } else { "GET".into() };
                    }
                }
            });
        }
        caption(ui, "Name");
        let name = called(input(ui, &mut self.name, "", f32::INFINITY), "Name");
        focus_once(ui, &name);
        if name.changed() && !self.is_file_own {
            self.file = suggested_file(&self.name);
        }
        if self.task == Task::Request {
            caption(ui, "Address");
            ui.horizontal(|ui| {
                let all = METHODS.map(|method| (method.to_string(), method));
                choice(ui, &mut self.method, &all, Some(100.0));
                called(input(ui, &mut self.url, "https://", f32::INFINITY), "Address");
            });
        }
        if matches!(self.task, Task::SaveAs(_)) {
            caption(ui, "Folder");
            self.choose_folder(app, ui);
        }
        let is_folder = match &self.task {
            Task::Folder => true,
            Task::Rename(place) | Task::Duplicate(place) => matches!(place.page, Page::Folder(_)),
            Task::Request | Task::SaveAs(_) => false,
        };
        let what = if is_folder { "folder" } else { "file" };
        if self.shows_file {
            let label = format!("Name of the {what} on the disk");
            caption(ui, &label);
            let file = called(input(ui, &mut self.file, "", f32::INFINITY), &label);
            self.is_file_own |= file.changed();
        } else if !self.file.is_empty() {
            let response = super::widgets::link(ui, &format!("The {what} on the disk is called “{}”", self.file));
            self.shows_file = response.clicked();
        }
        let wrong = if self.name.trim().is_empty() { None } else { trouble(&self.file) };
        complaint(ui, wrong.or(self.trouble.as_deref()));
        let is_ready = !self.name.trim().is_empty() && trouble(&self.file).is_none();
        let (is_done, flow) = buttons(ui, action, is_ready);
        if is_done {
            match self.finish(app) {
                Ok(()) => return Flow::Close,
                Err(message) => self.trouble = Some(message),
            }
        }
        flow
    }

    fn choose_folder(&mut self, app: &App, ui: &mut Ui) {
        let Some(collection) = app.collection(&self.collection) else { return };
        let mut folders = vec![(collection.path.clone(), collection.name().to_string())];
        collection.walk(&mut |item| {
            if item.is_folder {
                let trail = collection.trail(&item.path);
                let names: Vec<&str> = trail.iter().map(|item| item.name()).collect();
                folders.push((item.path.clone(), names.join(" / ")));
            }
        });
        let all: Vec<(PathBuf, &str)> = folders.iter().map(|(path, name)| (path.clone(), name.as_str())).collect();
        choice(ui, &mut self.folder, &all, Some(ui.available_width()));
    }

    fn finish(&self, app: &mut App) -> Result<(), String> {
        let (name, file) = (self.name.trim(), &self.file);
        match &self.task {
            Task::Request => {
                let kind = if self.from == From::GraphQl { "graphql-request" } else { "http-request" };
                let mut request = blank(kind);
                request["name"] = name.into();
                put(&mut request, "request.method", self.method.as_str());
                put(&mut request, "request.url", self.url.trim());
                follow_url(&mut request["request"]);
                app.create_request(&self.collection, &self.folder, file, request)
            }
            Task::Folder => app.create_folder(&self.collection, &self.folder, name, file),
            Task::SaveAs(path) => app.save_loose(&self.collection, path, &self.folder, name, file),
            Task::Rename(place) => app.rename(place, name, file),
            Task::Duplicate(place) => app.duplicate(place, name, file),
        }
    }
}

/// Asks before something is gone for good. Returns whether somebody wants that.
fn ask_to_delete(ui: &mut Ui, text: String) -> (bool, Flow) {
    title(ui, "Delete");
    ui.add(egui::Label::new(text).wrap());
    hint(ui, "This cannot be undone.");
    let (mut is_wanted, mut flow) = (false, Flow::Stay);
    ui.add_space(8.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let button_response = danger(ui, "Delete");
        focus_once(ui, &button_response);
        is_wanted = button_response.clicked();
        if is_wanted || button(ui, "Cancel").clicked() {
            flow = Flow::Close;
        }
    });
    (is_wanted, flow)
}

fn delete(app: &mut App, ui: &mut Ui, place: &Place) -> Flow {
    let Some(item) = app.item(place) else { return Flow::Close };
    let mut count = 0;
    item.walk(&mut |inside| count += usize::from(!inside.is_folder));
    let text = match (item.is_folder, count) {
        (false, _) => format!("“{}” and its file will be deleted.", item.name()),
        (true, 0) => format!("The folder “{}” will be deleted.", item.name()),
        (true, 1) => format!("The folder “{}” will be deleted with the request in it.", item.name()),
        (true, count) => format!("The folder “{}” will be deleted with its {count} requests.", item.name()),
    };
    let (is_wanted, flow) = ask_to_delete(ui, text);
    if is_wanted {
        app.delete(place).unwrap_or_else(|message| app.complain(message));
    }
    flow
}

fn delete_environment(app: &mut App, ui: &mut Ui, whose: Option<&Path>, path: &Path) -> Flow {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let (is_wanted, flow) = ask_to_delete(ui, format!("The environment “{name}” and its file will be deleted."));
    if is_wanted {
        app.delete_environment(whose, path).unwrap_or_else(|message| app.complain(message));
    }
    flow
}

enum Naming {
    New,
    /// What the new one starts with.
    Copy(Value),
    Rename(PathBuf),
}

/// The form for the name of an environment.
pub struct NameEnvironment {
    /// The collection whose page shows it afterwards.
    shown_in: PathBuf,
    /// The collection that it belongs to, or nothing if it is for all of them.
    whose: Option<PathBuf>,
    naming: Naming,
    name: String,
    trouble: Option<String>,
}

impl NameEnvironment {
    pub fn new(place: &Place, whose: Option<PathBuf>) -> Self {
        let shown_in = place.collection.clone();
        NameEnvironment { shown_in, whose, naming: Naming::New, name: String::new(), trouble: None }
    }

    pub fn copy(place: &Place, whose: Option<PathBuf>, environment: &Environment) -> Self {
        let name = format!("{} copy", environment.name);
        NameEnvironment { naming: Naming::Copy(environment.now().clone()), name, ..Self::new(place, whose) }
    }

    pub fn rename(place: &Place, whose: Option<PathBuf>, environment: &Environment) -> Self {
        let naming = Naming::Rename(environment.path.clone());
        NameEnvironment { naming, name: environment.name.clone(), ..Self::new(place, whose) }
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> Flow {
        let (heading, action) = match self.naming {
            Naming::New => ("New environment", "Create"),
            Naming::Copy(_) => ("Duplicate the environment", "Create"),
            Naming::Rename(_) => ("Rename the environment", "Rename"),
        };
        title(ui, heading);
        let whose = match self.whose.as_ref().and_then(|path| app.collection(path)) {
            Some(collection) => format!("For the collection “{}”", collection.name()),
            None => "For all collections".into(),
        };
        hint(ui, &whose);
        caption(ui, "Name");
        let field = called(input(ui, &mut self.name, "Local", f32::INFINITY), "Name");
        focus_once(ui, &field);
        let wrong = if self.name.trim().is_empty() { None } else { trouble(self.name.trim()) };
        complaint(ui, wrong.or(self.trouble.as_deref()));
        let (is_done, flow) = buttons(ui, action, !self.name.trim().is_empty() && wrong.is_none());
        if is_done {
            let (whose, name) = (self.whose.as_deref(), self.name.trim());
            let result = match &self.naming {
                Naming::New => app.create_environment(whose, name, json!({"variables": []})),
                Naming::Copy(value) => app.create_environment(whose, name, value.clone()),
                Naming::Rename(path) => app.rename_environment(whose, path, name),
            };
            match result {
                Ok(path) => {
                    app.shown_environments.insert(self.shown_in.clone(), path);
                    return Flow::Close;
                }
                Err(message) => self.trouble = Some(message),
            }
        }
        flow
    }
}

/// Asks what to do with changes. Without `then`, the app is about to close.
fn unsaved(app: &mut App, ui: &mut Ui, changed: &[Place], mut then: Option<&mut Box<Action>>) -> Flow {
    title(ui, "Save the changes?");
    let text = match changed {
        [one] => format!("“{}” has changes that are not saved.", app.title(one)),
        _ => format!("{} pages have changes that are not saved:", changed.len()),
    };
    ui.label(text);
    if changed.len() > 1 {
        for place in changed.iter().take(6) {
            let name = app.collection(&place.collection).map(|c| c.name().to_string()).unwrap_or_default();
            hint(ui, &format!("•  {}  ({name})", app.title(place)));
        }
        if changed.len() > 6 {
            hint(ui, &format!("and {} more", changed.len() - 6));
        }
    }
    let mut next = || then.as_mut().map_or(Action::Leave, |then| std::mem::replace(&mut ***then, Action::Leave));
    let mut flow = Flow::Stay;
    ui.add_space(8.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let label = if changed.len() > 1 { "Save all" } else { "Save" };
        let save = primary(ui, label);
        focus_once(ui, &save);
        if save.clicked() {
            app.actions.push(Action::SaveThen(changed.to_vec(), Box::new(next())));
            flow = Flow::Close;
        }
        if button(ui, "Discard").clicked() {
            app.actions.push(Action::Discard(changed.to_vec()));
            app.actions.push(next());
            flow = Flow::Close;
        }
        if button(ui, "Cancel").clicked() {
            flow = Flow::Close;
        }
    });
    flow
}

/// Asks for the values that a request needs.
pub struct Prompts {
    place: Place,
    values: Vec<(String, String)>,
    then: fn(Place, Vars) -> Action,
}

impl Prompts {
    pub fn new(place: Place, names: Vec<String>, then: fn(Place, Vars) -> Action) -> Self {
        Prompts { place, values: names.into_iter().map(|name| (name, String::new())).collect(), then }
    }

    fn show(&mut self, app: &mut App, ui: &mut Ui) -> Flow {
        title(ui, "The request asks for");
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for (at, (name, value)) in self.values.iter_mut().enumerate() {
                caption(ui, name);
                let is_secret = ["password", "secret"].iter().any(|word| name.to_lowercase().contains(word));
                let field = called(input_as(ui, value, "", f32::INFINITY, is_secret), name);
                if at == 0 {
                    focus_once(ui, &field);
                }
            }
        });
        let (is_done, flow) = buttons(ui, "Send", true);
        if is_done {
            let values = self.values.iter().map(|(name, value)| (format!("?{name}"), value.clone().into()));
            app.actions.push((self.then)(self.place.clone(), values.collect()));
            return Flow::Close;
        }
        flow
    }
}
