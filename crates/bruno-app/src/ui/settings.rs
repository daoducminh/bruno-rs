//! The pages with the settings of folders and collections. The requests in them take these over.

use bruno_core::filestore::Format;
use bruno_lang::js;
use eframe::egui::{self, Align, Id, Label, Layout, Margin, RichText, Ui};
use serde_json::{json, Value};

use super::auth::{Auth, Event};
use super::fields::Line;
use super::parts::{self, count, has_text};
use super::request::{above, tags};
use super::widgets::{
    button, button_with, caption, checkbox, choice, heading, hint, icon_button, icon_button_in, input, labelled, link,
    notice, radio, rule, tab_bar, Badge, HEIGHT,
};
use super::{keys_of, SAVE};
use crate::app::{Action, App, Page, Place};
use crate::icons;
use crate::model::collection::{Collection, Settings};
use crate::model::json::{put, remove, rows, rows_mut, shown, text};
use crate::model::preferences::empty_proxy;
use crate::model::variables::Variables;
use crate::theme::theme;
use crate::ui::dialogs::{Dialog, NewItem};
use crate::work::Wish;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub enum Part {
    #[default]
    About,
    Headers,
    Vars,
    Auth,
    Script,
    Tests,
    Docs,
    Network,
}

/// What somebody looks at on the page of a folder or a collection.
#[derive(Default)]
pub struct View {
    pub part: Part,
    pub is_after: bool,
    pub is_writing: bool,
}

/// Width of the names in front of fields.
const NAMES: f32 = 150.0;

pub fn show(app: &mut App, ui: &mut Ui, place: &Place) {
    let is_folder = matches!(place.page, Page::Folder(_));
    let Some(collection) = app.collection(&place.collection) else { return };
    let before = if is_folder {
        let Some(folder) = collection.find(place.path()) else { return };
        Settings { config: Value::Null, root: folder.now().get("root").cloned().unwrap_or_default() }
    } else {
        collection.now().clone()
    };
    let mut settings = before.clone();
    let variables = app.variables(place);
    let mut view = app.views.remove(place.path()).unwrap_or_default();
    let mut actions = Vec::new();

    top(app, ui, place, &mut actions);
    tabs(ui, is_folder, &settings, &mut view);
    rule(ui);
    let id = ui.scope_id().with(("settings part", view.part));
    egui::Frame::new().inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 4 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        page(app, ui, id, place, &mut settings, &variables, &mut view, &mut actions);
    });

    app.views.insert(place.path().into(), view);
    app.actions.extend(actions);
    if settings == before {
        return;
    }
    let Some(collection) = app.collection_mut(&place.collection) else { return };
    if is_folder {
        if let Some(folder) = collection.find_mut(place.path()) {
            folder.edit(|value| value["root"] = settings.root);
        }
    } else {
        collection.edit(|old| *old = settings);
    }
    app.keep(place);
}

/// The name of the folder or collection, and what somebody can do with all of it.
fn top(app: &App, ui: &mut Ui, place: &Place, actions: &mut Vec<Action>) {
    let is_folder = matches!(place.page, Page::Folder(_));
    let name = match app.item(place) {
        Some(item) if is_folder => item.name().to_string(),
        _ => app.collection(&place.collection).map(|c| c.name().to_string()).unwrap_or_default(),
    };
    egui::Frame::new().inner_margin(Margin { left: 14, right: 12, top: 10, bottom: 6 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_height(HEIGHT);
            let theme = theme(ui);
            let icon = if is_folder { icons::FOLDER } else { icons::BOX };
            ui.label(RichText::new(icon).size(17.0).color(theme.accent));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button_with(ui, icons::RUN, "Run").on_hover_text("Run all requests in here").clicked() {
                    actions.push(Action::Open(Place::new(&place.collection, Page::Runner(place.path().into()))));
                }
                let color = if app.is_changed(place) { theme.accent } else { theme.faint };
                let keys = keys_of(ui, &SAVE);
                if icon_button_in(ui, icons::DEVICE_FLOPPY, &format!("Save  {keys}"), color, HEIGHT).clicked() {
                    actions.push(Action::Save(place.clone()));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(name).font(crate::theme::strong(15.0))).truncate());
                });
            });
        });
    });
}

fn tabs(ui: &mut Ui, is_folder: bool, settings: &Settings, view: &mut View) {
    let none = Value::Null;
    let request = settings.root.get("request").unwrap_or(&none);
    let auth = text(request, "auth.mode");
    let variables = count(request, "vars.req") + count(request, "vars.res");
    let has_script = has_text(request, "script.req") || has_text(request, "script.res");
    let has_network = proxy_mode(&settings.config) != ProxyMode::Same || !certificates(&settings.config).is_empty();
    let mut tabs = vec![
        (Part::About, "Overview", Badge::None),
        (Part::Headers, "Headers", Badge::Count(count(request, "headers"))),
        (Part::Auth, "Sign-in", Badge::dot(!matches!(auth, "" | "none" | "inherit"))),
        (Part::Vars, "Variables", Badge::Count(variables)),
        (Part::Script, "Scripts", Badge::dot(has_script)),
        (Part::Tests, "Tests", Badge::dot(has_text(request, "tests"))),
        (Part::Docs, "Docs", Badge::dot(has_text(&settings.root, "docs"))),
    ];
    if !is_folder {
        tabs.push((Part::Network, "Network", Badge::dot(has_network)));
    }
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.add_space(14.0);
        let room = ui.available_width() - 12.0;
        let id = ui.scope_id().with("tabs");
        tab_bar(ui, id, &mut view.part, &tabs, room);
    });
}

#[allow(clippy::too_many_arguments)]
fn page(
    app: &App,
    ui: &mut Ui,
    id: Id,
    place: &Place,
    settings: &mut Settings,
    variables: &Variables,
    view: &mut View,
    actions: &mut Vec<Action>,
) {
    let is_folder = matches!(place.page, Page::Folder(_));
    let whom = if is_folder { "All requests in this folder" } else { "All requests in this collection" };
    let root = &mut settings.root;
    match view.part {
        Part::About if is_folder => parts::scroll(ui, id, |ui| about_folder(app, ui, id, place, root, actions)),
        Part::About => parts::scroll(ui, id, |ui| about_collection(app, ui, id, place, settings, actions)),
        Part::Headers => parts::edit_part(root, "request", |request| {
            let note = format!("{whom} send these headers, unless they have one with the same name.");
            parts::headers(ui, id, request, variables, &note);
        }),
        Part::Vars => parts::edit_part(root, "request", |request| parts::variables(ui, id, request, variables)),
        Part::Auth => parts::scroll(ui, id, |ui| sign_in(app, ui, id, place, root, variables, actions)),
        Part::Script => parts::edit_part(root, "request", |request| {
            parts::scripts(ui, id, request, variables, &mut view.is_after);
        }),
        Part::Tests => parts::edit_part(root, "request", |request| parts::tests(ui, id, request, variables)),
        Part::Docs => parts::docs(ui, id, root, "docs", &mut view.is_writing),
        Part::Network => parts::scroll(ui, id, |ui| network(ui, id, place, &mut settings.config, variables, actions)),
    }
}

/// The path of something on the disk, and a way to look at it there.
fn location(ui: &mut Ui, path: &std::path::Path, actions: &mut Vec<Action>) {
    labelled(ui, "Folder", NAMES, |ui| {
        let words = RichText::new(path.to_string_lossy()).monospace().size(12.0);
        let shown = ui.add(Label::new(words).truncate().selectable(true));
        if icon_button(ui, icons::FOLDER_OPEN, "Show in the file manager").clicked() {
            actions.push(Action::Reveal(path.into()));
        }
        shown
    });
}

/// How many requests there are, in words.
pub fn in_words(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

fn about_folder(app: &App, ui: &mut Ui, id: Id, place: &Place, root: &mut Value, actions: &mut Vec<Action>) {
    let (Some(collection), Some(folder)) = (app.collection(&place.collection), app.item(place)) else { return };
    let mut requests = 0;
    folder.walk(&mut |item| requests += usize::from(!item.is_folder));
    labelled(ui, "Name", NAMES, |ui| {
        let shown = ui.label(folder.name());
        if link(ui, "Rename").clicked() {
            let form = NewItem::rename(app, place).map(|form| Dialog::NewItem(Box::new(form)));
            actions.extend(form.map(Action::Show));
        }
        shown
    });
    location(ui, place.path(), actions);
    labelled(ui, "Holds", NAMES, |ui| ui.label(in_words(requests, "request", "requests")));
    ui.add_space(12.0);
    caption(ui, "Tags");
    tags(ui, id.with("tags"), root, "meta.tags", &collection.all_tags());
    hint(ui, "All requests in this folder have these tags too. A run can leave requests out by their tags.");
}

fn about_collection(app: &App, ui: &mut Ui, id: Id, place: &Place, settings: &mut Settings, actions: &mut Vec<Action>) {
    let Some(collection) = app.collection(&place.collection) else { return };
    let config = &mut settings.config;
    labelled(ui, "Name", NAMES, |ui| {
        let mut name = text(config, "name").to_string();
        let field = input(ui, &mut name, "", ui.available_width().min(360.0));
        if field.changed() {
            put(config, "name", name);
        }
        field
    });
    location(ui, &collection.path, actions);
    let format = if collection.format == Format::Yml { "OpenCollection (.yml)" } else { "Bru (.bru)" };
    labelled(ui, "Files", NAMES, |ui| ui.label(format));
    let mut folders = 0;
    collection.walk(&mut |item| folders += usize::from(item.is_folder));
    let words = [
        in_words(collection.count_requests(), "request", "requests"),
        in_words(folders, "folder", "folders"),
        in_words(collection.environments.len(), "environment", "environments"),
    ];
    labelled(ui, "Holds", NAMES, |ui| ui.label(words.join(", ")));
    unreadable(ui, collection, actions);

    ui.add_space(12.0);
    caption(ui, "New requests");
    let kinds = [("http", "HTTP"), ("graphql", "GraphQL")];
    let mut kind = if text(config, "presets.requestType") == "graphql" { "graphql" } else { "http" };
    labelled(ui, "Kind", NAMES, |ui| {
        for (name, label) in kinds {
            if radio(ui, kind == name, label).clicked() {
                kind = name;
                put(config, "presets.requestType", name);
            }
        }
        ui.label("")
    });
    let known = app.variables(place);
    labelled(ui, "Address", NAMES, |ui| {
        let mut address = text(config, "presets.requestUrl").to_string();
        let field = Line::new(id.with("address"), &known).width(ui.available_width().min(360.0)).hint("{{host}}/");
        let field = field.show(ui, &mut address);
        if field.changed() {
            put(config, "presets.requestUrl", address);
        }
        field
    });
    ui.add_space(12.0);
    caption(ui, "Environment");
    let names: Vec<String> = collection.environments.iter().map(|e| e.name.clone()).collect();
    let mut standard = text(config, "presets.defaultEnvironment").to_string();
    let mut all = vec![(String::new(), "None")];
    all.extend(names.iter().map(|name| (name.clone(), name.as_str())));
    if !standard.is_empty() && !names.contains(&standard) {
        all.push((standard.clone(), "One that is not there"));
    }
    labelled(ui, "To begin with", NAMES, |ui| {
        if choice(ui, &mut standard, &all, Some(220.0)) {
            match standard.is_empty() {
                true => remove(config, "presets.defaultEnvironment"),
                false => put(config, "presets.defaultEnvironment", standard.clone()),
            }
        }
        ui.label("")
    });
    hint(ui, "Whoever opens this collection for the first time starts with it.");
}

/// Files that the collection cannot make sense of.
fn unreadable(ui: &mut Ui, collection: &Collection, actions: &mut Vec<Action>) {
    let mut broken = Vec::new();
    collection.walk(&mut |item| broken.extend(item.error.as_ref().map(|_| item)));
    if broken.is_empty() {
        return;
    }
    ui.add_space(8.0);
    let color = theme(ui).amber;
    notice(ui, icons::ALERT_TRIANGLE, color, &in_words(broken.len(), "file cannot be read", "files cannot be read"));
    for item in broken.iter().take(20) {
        if link(ui, &collection.relative(&item.path)).clicked() {
            actions.push(Action::Open(Place::request(&collection.path, &item.path)));
        }
    }
}

fn sign_in(
    app: &App,
    ui: &mut Ui,
    id: Id,
    place: &Place,
    root: &mut Value,
    variables: &Variables,
    actions: &mut Vec<Action>,
) {
    let is_folder = matches!(place.page, Page::Folder(_));
    // Requests go past a folder that does not say how to sign in.
    let is_open = matches!(text(root, "request.auth.mode"), "" | "none");
    let config = root.pointer("/request/auth").unwrap_or(&Value::Null);
    let [name, url] = ["oauth2.credentialsId", "oauth2.accessTokenUrl"].map(|path| variables.fill(text(config, path)));
    let auth = Auth {
        id,
        variables,
        above: if is_folder { above(app, place) } else { None },
        format: app.collection(&place.collection).map_or(App::GLOBAL_FORMAT, |collection| collection.format),
        token: app.tokens.get(&place.collection).and_then(|tokens| tokens.get(&name, &url)),
        fetching: None,
    };
    let events = parts::edit_part(root, "request.auth", |config| {
        if !(is_folder && is_open) {
            return auth.show(ui, config);
        }
        let mut shown = json!({"mode": "inherit"});
        let before = shown.clone();
        let events = auth.show(ui, &mut shown);
        if shown != before {
            *config = shown;
        }
        events
    });
    for event in events {
        actions.push(match event {
            Event::Fetch => continue,
            Event::Forget(name) => Action::ForgetToken(place.collection.clone(), variables.fill(&name)),
            Event::File(field) => Action::Ask(Wish::Field(format!("{}#root.request.{field}", place.path().display()))),
        });
    }
    ui.add_space(8.0);
    hint(ui, "Requests that sign in the same way as above use this.");
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProxyMode {
    /// The one from the preferences.
    Same,
    Off,
    Own,
}

/// The proxy of a collection in the form that is written today.
fn todays_proxy(config: &Value) -> Value {
    let Some(old) = config.get("proxy").filter(|proxy| proxy.is_object()) else {
        return json!({"inherit": true, "config": empty_proxy()});
    };
    let Some(enabled) = old.get("enabled") else { return old.clone() };
    let mut fields = empty_proxy();
    for name in ["protocol", "hostname", "port", "bypassProxy", "auth.username", "auth.password"] {
        if let Some(value) = js::get(old, name).filter(|value| js::truthy(value)) {
            put(&mut fields, name, value.clone());
        }
    }
    let has_login = js::get(old, "auth.enabled") != Some(&Value::Bool(false));
    if has_login {
        remove(&mut fields, "auth.disabled");
    }
    let mut new = json!({"inherit": !enabled.is_boolean(), "config": fields});
    if *enabled == false {
        new["disabled"] = true.into();
    }
    new
}

fn proxy_mode(config: &Value) -> ProxyMode {
    let proxy = todays_proxy(config);
    if proxy.get("disabled").is_some_and(js::truthy) {
        ProxyMode::Off
    } else if proxy.get("inherit").is_none_or(js::truthy) {
        ProxyMode::Same
    } else {
        ProxyMode::Own
    }
}

fn certificates(config: &Value) -> &[Value] {
    rows(config, "clientCertificates.certs")
}

fn network(ui: &mut Ui, id: Id, place: &Place, config: &mut Value, variables: &Variables, actions: &mut Vec<Action>) {
    heading(ui, "Proxy");
    let before = proxy_mode(config);
    let mut mode = before;
    ui.horizontal_wrapped(|ui| {
        for (one, label) in [
            (ProxyMode::Same, "The one from the preferences"),
            (ProxyMode::Off, "None"),
            (ProxyMode::Own, "Another one"),
        ] {
            if radio(ui, mode == one, label).clicked() {
                mode = one;
            }
        }
    });
    let mut proxy = todays_proxy(config);
    let old = proxy.clone();
    if mode != before {
        remove(&mut proxy, "disabled");
        proxy["inherit"] = (mode == ProxyMode::Same).into();
        if mode == ProxyMode::Off {
            proxy["disabled"] = true.into();
        }
    }
    if mode == ProxyMode::Own {
        parts::edit_part(&mut proxy, "config", |fields| proxy_fields(ui, id.with("proxy"), fields, variables));
    }
    if proxy != old {
        put(config, "proxy", proxy);
    }

    ui.add_space(18.0);
    heading(ui, "Client certificates");
    hint(ui, "Some servers want to know who calls. The first certificate that fits the host is sent.");
    ui.add_space(4.0);
    let mut list = certificates(config).to_vec();
    let before = list.clone();
    let mut removed = None;
    for (number, one) in list.iter_mut().enumerate() {
        let mut ask = |name: &str| {
            let field = format!("{}#certificate.{number}.{name}", place.path().display());
            actions.push(Action::Ask(Wish::Field(field)));
        };
        if certificate(ui, id.with(("certificate", number)), one, variables, &mut ask) {
            removed = Some(number);
        }
        ui.add_space(4.0);
    }
    if let Some(number) = removed {
        list.remove(number);
    }
    if button_with(ui, icons::PLUS, "Add a certificate").clicked() {
        list.push(json!({"domain": "", "type": "cert", "certFilePath": "", "keyFilePath": "", "passphrase": ""}));
    }
    if list != before {
        *rows_mut(config, "clientCertificates.certs") = list;
    }
}

/// The address of a proxy and how to sign in there.
pub fn proxy_fields(ui: &mut Ui, id: Id, fields: &mut Value, variables: &Variables) {
    ui.add_space(4.0);
    let width = |ui: &Ui| ui.available_width().min(320.0);
    let line = |ui: &mut Ui, fields: &mut Value, label: &str, path: &str, hint: &str, is_secret: bool| {
        labelled(ui, label, NAMES, |ui| {
            let mut content = js::get(fields, path).map(shown).unwrap_or_default();
            let field = Line::new(id.with(path), variables).width(width(ui)).hint(hint).secret(is_secret);
            let response = field.show(ui, &mut content);
            if response.changed() {
                put(fields, path, content);
            }
            response
        });
    };
    labelled(ui, "Protocol", NAMES, |ui| {
        let mut protocol = text(fields, "protocol").to_string();
        let all = ["http", "https", "socks4", "socks5"].map(|name| (name.to_string(), name));
        if choice(ui, &mut protocol, &all, Some(120.0)) {
            put(fields, "protocol", protocol);
        }
        ui.label("")
    });
    line(ui, fields, "Host", "hostname", "proxy.example.com", false);
    labelled(ui, "Port", NAMES, |ui| {
        let before = js::get(fields, "port").map(shown).unwrap_or_default();
        let mut content = before.clone();
        let response = Line::new(id.with("port"), variables).width(120.0).hint("8080").show(ui, &mut content);
        if content != before {
            // A number is written as one. A variable stays a text.
            let number = content.parse::<u16>().map(Value::from);
            put(fields, "port", if content.is_empty() { Value::Null } else { number.unwrap_or(content.into()) });
        }
        response
    });
    let mut has_login = js::get(fields, "auth.disabled") != Some(&Value::Bool(true));
    labelled(ui, "", NAMES, |ui| {
        let response = checkbox(ui, &mut has_login, "Sign in at the proxy");
        if response.changed() {
            match has_login {
                true => remove(fields, "auth.disabled"),
                false => put(fields, "auth.disabled", true),
            }
        }
        response
    });
    if has_login {
        line(ui, fields, "User name", "auth.username", "", false);
        line(ui, fields, "Password", "auth.password", "", true);
    }
    line(ui, fields, "Not for these hosts", "bypassProxy", "localhost, *.example.com", false);
}

/// One client certificate. Returns whether somebody wants to remove it.
fn certificate(ui: &mut Ui, id: Id, one: &mut Value, variables: &Variables, ask: &mut dyn FnMut(&str)) -> bool {
    let theme = theme(ui);
    let mut is_removed = false;
    let frame = egui::Frame::new().stroke(egui::Stroke::new(1.0, theme.line)).corner_radius(6).inner_margin(12);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width().min(620.0));
        ui.horizontal(|ui| {
            let mut is_on = !one.get("disabled").is_some_and(js::truthy);
            if checkbox(ui, &mut is_on, "Use it").changed() {
                match is_on {
                    true => remove(one, "disabled"),
                    false => put(one, "disabled", true),
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                is_removed = icon_button(ui, icons::TRASH, "Remove the certificate").clicked();
                let mut kind = text(one, "type").to_string();
                let kinds = [("cert".to_string(), "Certificate and key"), ("pfx".to_string(), "PKCS#12 (.pfx, .p12)")];
                if choice(ui, &mut kind, &kinds, Some(190.0)) {
                    let (domain, passphrase) = (text(one, "domain").to_string(), text(one, "passphrase").to_string());
                    *one = match kind.as_str() {
                        "pfx" => json!({"domain": domain, "type": "pfx", "pfxFilePath": "", "passphrase": passphrase}),
                        _ => json!({
                            "domain": domain, "type": "cert", "certFilePath": "", "keyFilePath": "",
                            "passphrase": passphrase,
                        }),
                    };
                }
            });
        });
        let is_pfx = text(one, "type") == "pfx";
        let mut line = |ui: &mut Ui, label: &str, key: &str, hint: &str, is_file: bool| {
            labelled(ui, label, 110.0, |ui| {
                let mut content = text(one, key).to_string();
                let width = (ui.available_width() - if is_file { 96.0 } else { 0.0 }).min(380.0);
                let is_secret = key == "passphrase";
                let field = Line::new(id.with(key), variables).width(width).hint(hint).secret(is_secret);
                let response = field.show(ui, &mut content);
                if response.changed() {
                    put(one, key, content);
                }
                if is_file && button(ui, "Choose").clicked() {
                    ask(key);
                }
                response
            });
        };
        line(ui, "Host", "domain", "api.example.com or *.example.com", false);
        if is_pfx {
            line(ui, "File", "pfxFilePath", "client.p12", true);
        } else {
            line(ui, "Certificate", "certFilePath", "client.pem", true);
            line(ui, "Key", "keyFilePath", "client.key", true);
        }
        line(ui, "Passphrase", "passphrase", "", false);
    });
    is_removed
}

/// Puts the path of a file into a field: `certificate.<number>.<name>`, or a path into the settings of requests.
pub fn fill_field(settings: &mut Settings, field: &str, path: &str) {
    if let Some((number, name)) = field.strip_prefix("certificate.").and_then(|rest| rest.split_once('.')) {
        let number = number.parse::<usize>().unwrap_or(usize::MAX);
        if let Some(one) = rows_mut(&mut settings.config, "clientCertificates.certs").get_mut(number) {
            put(one, name, path);
        }
    } else if let Some(field) = field.strip_prefix("root.") {
        put(&mut settings.root, field, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_proxies_are_read_like_new_ones() {
        let old = |enabled: Value| {
            json!({"proxy": {
                "enabled": enabled, "protocol": "socks5", "hostname": "h", "port": 1080,
                "auth": {"enabled": false, "username": "u", "password": "p"}, "bypassProxy": "",
            }})
        };
        assert_eq!(proxy_mode(&json!({})), ProxyMode::Same);
        assert_eq!(proxy_mode(&old("global".into())), ProxyMode::Same);
        assert_eq!(proxy_mode(&old(false.into())), ProxyMode::Off);
        assert_eq!(proxy_mode(&old(true.into())), ProxyMode::Own);
        let fields = &todays_proxy(&old(true.into()))["config"];
        assert_eq!((text(fields, "protocol"), &fields["port"]), ("socks5", &json!(1080)));
        assert_eq!(fields["auth"], json!({"disabled": true, "username": "u", "password": "p"}));
        // One of today is left as it is.
        let new = json!({"proxy": {"inherit": false, "disabled": true, "config": {"hostname": "h"}}});
        assert_eq!(proxy_mode(&new), ProxyMode::Off);
        assert_eq!(todays_proxy(&new), new["proxy"]);
    }

    #[test]
    fn a_chosen_file_goes_into_its_field() {
        let mut settings = Settings {
            config: json!({"clientCertificates": {"certs": [{"type": "cert"}, {"type": "pfx"}]}}),
            root: json!({}),
        };
        fill_field(&mut settings, "certificate.1.pfxFilePath", "client.p12");
        fill_field(&mut settings, "certificate.9.pfxFilePath", "client.p12");
        fill_field(&mut settings, "root.request.auth.oauth1.privateKey", "key.pem");
        assert_eq!(settings.config["clientCertificates"]["certs"][1]["pfxFilePath"], "client.p12");
        assert_eq!(text(&settings.root, "request.auth.oauth1.privateKey"), "key.pem");
    }
}
