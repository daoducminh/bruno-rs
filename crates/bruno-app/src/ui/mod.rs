//! Draws the window. The pages read the app and leave actions for it.

pub mod auth;
pub mod body;
pub mod calls;
pub mod code;
pub mod console;
pub mod cookies;
pub mod dialogs;
pub mod environments;
pub mod fields;
pub mod home;
pub mod markdown;
pub mod parts;
pub mod preferences;
pub mod request;
pub mod response;
pub mod runner;
pub mod search;
pub mod settings;
pub mod sidebar;
pub mod suggest;
pub mod table;
pub mod tabs;
pub mod viewer;
pub mod widgets;

use eframe::egui::{
    self, vec2, Align, CentralPanel, Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, Panel, Ui,
};

use crate::app::{Action, App, Page, Place};
use crate::icons;
use crate::model::preferences::Look;
use crate::theme::{plain, theme, BASE, SMALL};
use dialogs::Dialog;
use widgets::{icon_button_in, quiet};

/// The key that programs use for commands: Ctrl, or Command on a Mac.
const fn command(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, key)
}

pub const SEND: KeyboardShortcut = command(Key::Enter);
pub const SAVE: KeyboardShortcut = command(Key::S);
pub const SAVE_ALL: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::S);
pub const NEW: KeyboardShortcut = command(Key::N);
pub const CLOSE: KeyboardShortcut = command(Key::W);
pub const SEARCH: KeyboardShortcut = command(Key::K);
pub const ENVIRONMENTS: KeyboardShortcut = command(Key::E);
pub const SIDEBAR: KeyboardShortcut = command(Key::B);
pub const LAYOUT: KeyboardShortcut = command(Key::J);
pub const CONSOLE: KeyboardShortcut = command(Key::Backtick);
pub const PREFERENCES: KeyboardShortcut = command(Key::Comma);
pub const FIND: KeyboardShortcut = command(Key::F);
const NEXT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::CTRL, Key::Tab);
const BACK: KeyboardShortcut = KeyboardShortcut::new(Modifiers::CTRL.plus(Modifiers::SHIFT), Key::Tab);

/// All shortcuts with what they do.
pub const SHORTCUTS: [(KeyboardShortcut, &str); 15] = [
    (SEND, "Send the request, or stop it"),
    (SAVE, "Save"),
    (SAVE_ALL, "Save everything"),
    (NEW, "New request"),
    (CLOSE, "Close the tab"),
    (NEXT, "Next tab"),
    (BACK, "Previous tab"),
    (SEARCH, "Go to a request or folder"),
    (FIND, "Find in the answer"),
    (ENVIRONMENTS, "Environments"),
    (SIDEBAR, "Show or hide the list of collections"),
    (LAYOUT, "Put the answer next to the request or under it"),
    (CONSOLE, "Console"),
    (PREFERENCES, "Preferences"),
    (KeyboardShortcut::new(Modifiers::COMMAND, Key::Plus), "Everything larger, and smaller with −"),
];

/// How a shortcut is written on this system.
pub fn keys_of(ui: &Ui, shortcut: &KeyboardShortcut) -> String {
    ui.ctx().format_shortcut(shortcut).replace("Comma", ",")
}

pub fn show(app: &mut App, ui: &mut Ui) {
    if app.dialog.is_none() {
        shortcuts(app, ui);
    }
    let theme = theme(ui);
    let bar = Frame::new().fill(theme.side).inner_margin(Margin::symmetric(6, 0));
    Panel::bottom("status").exact_size(28.0).resizable(false).frame(bar).show(ui, |ui| status_bar(app, ui));
    if !app.is_sidebar_hidden {
        let side = Panel::left("sidebar").resizable(true).size_range(180.0..=700.0).default_size(app.sizes.sidebar);
        let shown = side.frame(Frame::new().fill(theme.side)).show(ui, |ui| sidebar::show(app, ui));
        app.sizes.sidebar = shown.response.rect.width().round();
    }
    if app.console.is_open {
        let panel = Panel::bottom("console").resizable(true).size_range(90.0..=700.0).default_size(app.sizes.console);
        let shown = panel.frame(Frame::new().fill(theme.page)).show(ui, |ui| console::show(app, ui));
        app.sizes.console = shown.response.rect.height().round();
    }
    CentralPanel::no_frame().frame(Frame::new().fill(theme.page)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if app.tabs.is_empty() {
            home::show(app, ui);
        } else {
            tabs::show(app, ui);
            page(app, ui);
        }
    });
    drops(app, ui);
    dialogs::show(app, ui);
    toasts(app, ui);
}

fn page(app: &mut App, ui: &mut Ui) {
    let Some(place) = app.active.clone() else { return };
    if app.collection(&place.collection).is_none() {
        let is_loading = app.loading.contains(&place.collection);
        let title = if is_loading { "Reading the collection…" } else { "The collection could not be read" };
        let missing = app.missing.iter().find(|(path, _)| *path == place.collection);
        let text = missing.map(|(_, message)| message.clone()).unwrap_or_default();
        widgets::empty(ui, icons::BOX, title, &text);
        return;
    }
    // What belongs to one page must not be mixed up with the next one.
    ui.push_id(&place, |ui| match &place.page {
        Page::Request(_) => request::show(app, ui, &place),
        Page::Folder(_) | Page::Settings => settings::show(app, ui, &place),
        Page::Environments => environments::show(app, ui, &place),
        Page::Runner(_) => runner::show(app, ui, &place),
    });
}

fn shortcuts(app: &mut App, ui: &Ui) {
    let pressed = |shortcut: &KeyboardShortcut| ui.input_mut(|input| input.consume_shortcut(shortcut));
    // The longer ones come first, because the others would match them too.
    if pressed(&SAVE_ALL) {
        app.actions.push(Action::SaveAll);
    }
    if pressed(&BACK) {
        step(app, -1);
    }
    if pressed(&NEXT) {
        step(app, 1);
    }
    if let Some(place) = app.active.clone() {
        if pressed(&SEND) {
            let is_running = app.is_running(place.path());
            app.actions.push(match &place.page {
                Page::Request(_) if is_running => Action::Stop(place.clone()),
                Page::Runner(_) => Action::Run(place.clone()),
                _ => Action::Send(place.clone()),
            });
        }
        if pressed(&SAVE) {
            app.actions.push(Action::Save(place.clone()));
        }
        if pressed(&CLOSE) {
            app.actions.push(Action::Close(vec![place.clone()]));
        }
    }
    if pressed(&NEW) || pressed(&command(Key::T)) {
        app.new_request();
    }
    if pressed(&ENVIRONMENTS) {
        if let Some(path) = app.current().map(|collection| collection.path.clone()) {
            app.actions.push(Action::Open(Place::new(&path, Page::Environments)));
        }
    }
    if pressed(&SIDEBAR) {
        app.is_sidebar_hidden = !app.is_sidebar_hidden;
    }
    if pressed(&LAYOUT) {
        app.preferences.is_stacked = !app.preferences.is_stacked;
    }
    if pressed(&CONSOLE) {
        app.console.is_open = !app.console.is_open;
    }
    if pressed(&SEARCH) {
        app.dialog = Some(Dialog::Search(Default::default()));
    }
    if pressed(&PREFERENCES) {
        app.dialog = Some(Dialog::Preferences(Default::default()));
    }
}

/// Goes to a tab further on.
fn step(app: &mut App, by: isize) {
    let places: Vec<Place> = app.shown_tabs().map(|tab| tab.place.clone()).collect();
    let Some(at) = places.iter().position(|place| Some(place) == app.active.as_ref()) else { return };
    let next = (at as isize + by).rem_euclid(places.len() as isize) as usize;
    app.active = Some(places[next].clone());
}

fn status_bar(app: &mut App, ui: &mut Ui) {
    let theme = theme(ui);
    let top = ui.max_rect();
    ui.painter().hline(top.x_range().expand(8.0), top.top(), egui::Stroke::new(1.0, theme.line));
    ui.spacing_mut().item_spacing.x = 2.0;
    let with_keys = |ui: &Ui, text: &str, keys: &KeyboardShortcut| format!("{text}  {}", keys_of(ui, keys));
    ui.horizontal_centered(|ui| {
        let hint = with_keys(ui, "Show or hide the list", &SIDEBAR);
        if icon_button_in(ui, icons::LAYOUT_SIDEBAR, &hint, theme.soft, 24.0).clicked() {
            app.is_sidebar_hidden = !app.is_sidebar_hidden;
        }
        let hint = with_keys(ui, "Preferences", &PREFERENCES);
        if icon_button_in(ui, icons::SETTINGS, &hint, theme.soft, 24.0).clicked() {
            app.dialog = Some(Dialog::Preferences(Default::default()));
        }
        if icon_button_in(ui, icons::COOKIE, "Cookies", theme.soft, 24.0).clicked() {
            app.dialog = Some(Dialog::Cookies(Default::default()));
        }
        let hint = with_keys(ui, "Go to a request or folder", &SEARCH);
        if icon_button_in(ui, icons::SEARCH, &hint, theme.soft, 24.0).clicked() {
            app.dialog = Some(Dialog::Search(Default::default()));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let is_dark = ui.visuals().dark_mode;
            let (icon, hint) = if is_dark { (icons::SUN, "Light colours") } else { (icons::MOON, "Dark colours") };
            if icon_button_in(ui, icon, hint, theme.soft, 24.0).clicked() {
                app.preferences.look = if is_dark { Look::Light } else { Look::Dark };
                app.apply_preferences();
            }
            let is_stacked = app.preferences.is_stacked;
            let icon = if is_stacked { icons::LAYOUT_COLUMNS } else { icons::LAYOUT_ROWS };
            let text = if is_stacked { "Answer next to the request" } else { "Answer under the request" };
            let hint = with_keys(ui, text, &LAYOUT);
            if icon_button_in(ui, icon, &hint, theme.soft, 24.0).clicked() {
                app.preferences.is_stacked = !is_stacked;
            }
            let errors = app.console.lines.iter().filter(|line| line.level == "error").count();
            let label = if errors > 0 { format!("Console ({errors})") } else { "Console".into() };
            if status_button(ui, icons::TERMINAL_2, &label, app.console.is_open).clicked() {
                app.console.is_open = !app.console.is_open;
            }
        });
    });
}

fn status_button(ui: &mut Ui, icon: &str, label: &str, is_on: bool) -> egui::Response {
    let theme = theme(ui);
    let color = if is_on { theme.accent } else { theme.soft };
    let galley = ui.painter().layout_no_wrap(format!("{icon}  {label}"), plain(SMALL), color);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(14.0, 8.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.hovered() {
        ui.painter().rect_filled(rect, 5, theme.hover);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
    response
}

/// Opens folders that somebody drops on the window.
fn drops(app: &mut App, ui: &Ui) {
    let theme = theme(ui);
    let (is_over, files) = ui.input(|input| (!input.raw.hovered_files.is_empty(), input.raw.dropped_files.clone()));
    if is_over {
        let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("drop"));
        let painter = ui.ctx().layer_painter(layer);
        let rect = ui.ctx().content_rect();
        painter.rect_filled(rect, 0, theme.page.gamma_multiply(0.85));
        let line = egui::Stroke::new(2.0, theme.accent);
        painter.rect_stroke(rect.shrink(14.0), 12, line, egui::StrokeKind::Inside);
        let center = egui::Align2::CENTER_CENTER;
        painter.text(rect.center(), center, "Drop a folder to open it", plain(18.0), theme.accent);
    }
    for file in files.iter().filter(|file| !file.path().as_os_str().is_empty()) {
        app.actions.push(Action::OpenCollection(file.path().into()));
    }
}

fn toasts(app: &mut App, ui: &Ui) {
    if app.toasts.is_empty() {
        return;
    }
    let theme = theme(ui);
    let mut closed = None;
    let area = egui::Area::new(Id::unique("toasts"))
        .order(egui::Order::Tooltip)
        .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -44.0]);
    area.show(ui.ctx(), |ui| {
        ui.set_max_width(420.0);
        for (at, toast) in app.toasts.iter().enumerate() {
            let (icon, color) =
                if toast.is_error { (icons::ALERT_CIRCLE, theme.red) } else { (icons::CHECK, theme.green) };
            let frame = Frame::popup(ui.style()).inner_margin(Margin::symmetric(12, 9));
            frame.show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    widgets::icon(ui, icon, color, 14.0);
                    let text = egui::RichText::new(&toast.text).size(BASE);
                    ui.add(egui::Label::new(text).wrap().selectable(true));
                    if toast.is_error && icon_button_in(ui, icons::X, "Close", theme.soft, 18.0).clicked() {
                        closed = Some(at);
                    }
                });
            });
            ui.add_space(6.0);
        }
    });
    if let Some(at) = closed {
        app.toasts.remove(at);
    }
}

/// The buttons for a new collection, which stand in several places.
fn start_buttons(app: &mut App, ui: &mut Ui) {
    if quiet(ui, icons::FOLDER_OPEN, "Open collection").clicked() {
        app.dialog = Some(Dialog::OpenCollection(Default::default()));
    }
    if quiet(ui, icons::PLUS, "New collection").clicked() {
        app.dialog = Some(Dialog::NewCollection(dialogs::NewCollection::new(app)));
    }
}
