//! What people choose for the whole app, and what there is to know about it.

use eframe::egui::{self, vec2, Align, Layout, RichText, ScrollArea, Sense, Ui};

use super::dialogs::Flow;
use super::settings::proxy_fields;
use super::widgets::{
    button, caption, checkbox, hint, input, labelled, link, primary, radio, rule, stepper, tab_bar, title, Badge,
};
use super::{keys_of, SHORTCUTS};
use crate::app::{Action, App};
use crate::model::preferences::{Look, Preferences, ProxyMode};
use crate::model::variables::Variables;
use crate::theme::{paint_mark, strong, theme};
use crate::work::Wish;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Section {
    #[default]
    General,
    Network,
    Proxy,
    Shortcuts,
    About,
}

const NAMES: f32 = 170.0;

pub fn show(app: &mut App, ui: &mut Ui, section: &mut Section) -> Flow {
    title(ui, "Preferences");
    let tabs = [
        (Section::General, "General", Badge::None),
        (Section::Network, "Network", Badge::None),
        (Section::Proxy, "Proxy", Badge::None),
        (Section::Shortcuts, "Shortcuts", Badge::None),
        (Section::About, "About", Badge::None),
    ];
    let room = ui.available_width();
    let id = ui.scope_id().with("sections");
    tab_bar(ui, id, section, &tabs, room);
    rule(ui);
    let mut new = app.preferences.clone();
    // All sections have the same height, so that the window does not jump.
    let height = 360.0_f32.min(ui.ctx().content_rect().height() - 220.0).max(120.0);
    let area = ScrollArea::vertical().id_salt(*section as u8).auto_shrink(false).max_height(height);
    area.show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add_space(4.0);
        match section {
            Section::General => general(ui, &mut new),
            Section::Network => network(app, ui, &mut new),
            Section::Proxy => proxy(ui, &mut new),
            Section::Shortcuts => shortcuts(ui),
            Section::About => about(app, ui),
        }
    });
    if new != app.preferences {
        app.preferences = new;
        app.apply_preferences();
    }
    let mut flow = Flow::Stay;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if primary(ui, "Done").clicked() {
            flow = Flow::Close;
        }
    });
    flow
}

fn general(ui: &mut Ui, new: &mut Preferences) {
    labelled(ui, "Colours", NAMES, |ui| {
        for (look, label) in [(Look::System, "Like the system"), (Look::Light, "Light"), (Look::Dark, "Dark")] {
            if radio(ui, new.look == look, label).clicked() {
                new.look = look;
            }
        }
        ui.label("")
    });
    labelled(ui, "Size of code", NAMES, |ui| stepper(ui, &mut new.code_size, 9.0..=24.0));
    labelled(ui, "The answer", NAMES, |ui| {
        for (is_stacked, label) in [(false, "Next to the request"), (true, "Under it")] {
            if radio(ui, new.is_stacked == is_stacked, label).clicked() {
                new.is_stacked = is_stacked;
            }
        }
        ui.label("")
    });
    labelled(ui, "Changes", NAMES, |ui| checkbox(ui, &mut new.saves_itself, "Save them by themselves"));
    hint(ui, "Then files are written a moment after you stop typing. Environments still wait for you.");
}

fn network(app: &mut App, ui: &mut Ui, new: &mut Preferences) {
    caption(ui, "Secure connections");
    checkbox(ui, &mut new.checks_certificates, "Check the certificates of servers");
    labelled(ui, "Own authorities", NAMES, |ui| {
        let width = ui.available_width() - 90.0;
        let field = input(ui, &mut new.authorities, "A file with certificates (.pem)", width);
        if button(ui, "Choose").clicked() {
            app.actions.push(Action::Ask(Wish::Field("preferences#authorities".into())));
        }
        field
    });
    ui.add_enabled_ui(!new.authorities.trim().is_empty(), |ui| {
        checkbox(ui, &mut new.keeps_system_authorities, "Trust those of the system too");
    });
    ui.add_space(6.0);
    caption(ui, "Time");
    labelled(ui, "Wait at most (ms)", NAMES, |ui| {
        let mut content = if new.timeout == 0 { String::new() } else { new.timeout.to_string() };
        let field = input(ui, &mut content, "No limit", 130.0);
        if field.changed() {
            let digits: String = content.chars().filter(char::is_ascii_digit).take(9).collect();
            new.timeout = digits.parse().unwrap_or(0);
        }
        field
    });
    ui.add_space(6.0);
    caption(ui, "Cookies");
    checkbox(ui, &mut new.keeps_cookies, "Keep the cookies that servers set");
    checkbox(ui, &mut new.sends_cookies, "Send them along with requests");
}

fn proxy(ui: &mut Ui, new: &mut Preferences) {
    for (mode, label) in [
        (ProxyMode::System, "The one of the system, from HTTP_PROXY and HTTPS_PROXY"),
        (ProxyMode::Off, "None"),
        (ProxyMode::Own, "This one"),
    ] {
        if radio(ui, new.proxy == mode, label).clicked() {
            new.proxy = mode;
        }
    }
    if new.proxy == ProxyMode::Own {
        let id = ui.scope_id().with("proxy");
        proxy_fields(ui, id, &mut new.own_proxy, &Variables::default());
    }
    ui.add_space(4.0);
    hint(ui, "A collection can have a proxy of its own. It is on the page “Network” of its settings.");
}

fn shortcuts(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for (shortcut, words) in &SHORTCUTS {
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.label(*words);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let color = theme(ui).soft;
                ui.label(RichText::new(keys_of(ui, shortcut)).color(color));
            });
        });
        rule(ui);
    }
}

fn about(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let theme = theme(ui);
        let (mark, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        paint_mark(ui.painter(), mark, theme);
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.label(RichText::new("bruno-rs").font(strong(17.0)));
            ui.label(RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION"))).color(theme.soft));
        });
    });
    ui.add_space(6.0);
    ui.add(egui::Label::new("An app for trying out APIs. It reads and writes the same files as Bruno.").wrap());
    hint(ui, "It is not made by the people behind Bruno, and has nothing to do with them otherwise.");
    if let Some(folder) = app.store.as_ref().map(|store| store.folder.clone()) {
        ui.add_space(6.0);
        caption(ui, "What the app remembers is in");
        if link(ui, &folder.to_string_lossy()).clicked() {
            app.actions.push(Action::Reveal(folder));
        }
    }
}
