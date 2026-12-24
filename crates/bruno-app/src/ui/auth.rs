//! The forms for every way to sign in.

use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};
use bruno_core::filestore::Format;
use bruno_lang::js;
use eframe::egui::{self, vec2, Align2, Id, Rect, Response, RichText, Role, Sense, Ui, WidgetInfo};
use serde_json::{json, Value};

use super::fields::{Editor, Line};
use super::table::{choice_cell, text_cell, Cell, Table};
use super::widgets::{
    button, button_with, caption, checkbox, chip, choice, hint, icon_button, icon_button_at, notice, HEIGHT,
};
use crate::icons;
use crate::model::json::{put, rows, rows_mut, shown, text};
use crate::model::variables::Variables;
use crate::syntax::Language;
use crate::theme::{plain, theme, BASE};

pub const MODES: [(&str, &str); 12] = [
    ("none", "None"),
    ("inherit", "Same as above"),
    ("basic", "Basic"),
    ("bearer", "Bearer token"),
    ("apikey", "API key"),
    ("oauth2", "OAuth 2"),
    ("oauth1", "OAuth 1"),
    ("digest", "Digest"),
    ("ntlm", "NTLM"),
    ("awsv4", "AWS Signature 4"),
    ("wsse", "WSSE"),
    ("akamai-edgegrid", "Akamai EdgeGrid"),
];

/// What a mode is called.
pub fn mode_name(mode: &str) -> &str {
    MODES.iter().find(|(name, _)| *name == mode).map_or(mode, |(_, label)| label)
}

/// What somebody wants besides typing.
pub enum Event {
    /// Get a token now.
    Fetch,
    /// Forget the one with this name.
    Forget(String),
    /// Choose a file for this field.
    File(String),
}

pub struct Auth<'a> {
    pub id: Id,
    pub variables: &'a Variables,
    /// The name of what a request or folder takes its settings from, and the mode there. A collection has nothing above.
    pub above: Option<(String, String)>,
    pub format: Format,
    /// The token that there is for these settings.
    pub token: Option<&'a Value>,
    /// Only a request can get a token. This tells whether it is about to.
    pub fetching: Option<bool>,
}

impl Auth<'_> {
    pub fn show(self, ui: &mut Ui, auth: &mut Value) -> Vec<Event> {
        let mut events = Vec::new();
        let now = Some(text(auth, "mode")).filter(|mode| !mode.is_empty()).unwrap_or("none").to_string();
        let mut mode = MODES.iter().map(|(name, _)| *name).find(|name| *name == now).unwrap_or("none");
        let modes: Vec<_> = MODES.into_iter().filter(|(name, _)| self.above.is_some() || *name != "inherit").collect();
        ui.horizontal(|ui| {
            label(ui, "Sign in with");
            if choice(ui, &mut mode, &modes, Some(190.0)) {
                begin(auth, mode);
            }
        });
        ui.add_space(6.0);
        let mut form = Form { id: self.id.with(mode), variables: self.variables, config: auth, at: String::new() };
        match mode {
            "inherit" => self.inherited(ui),
            "basic" | "digest" | "wsse" => {
                form.at = mode.into();
                form.line(ui, "User name", "username", "");
                form.secret(ui, "Password", "password");
            }
            "ntlm" => {
                form.at = mode.into();
                form.line(ui, "User name", "username", "");
                form.secret(ui, "Password", "password");
                form.line(ui, "Domain", "domain", "");
            }
            "bearer" => {
                form.at = mode.into();
                form.secret(ui, "Token", "token");
            }
            "apikey" => {
                form.at = mode.into();
                form.line(ui, "Name", "key", "X-API-Key");
                form.secret(ui, "Value", "value");
                form.pick(ui, "Goes into", "placement", &[("header", "Headers"), ("queryparams", "Address")]);
            }
            "awsv4" => {
                form.at = mode.into();
                form.line(ui, "Access key", "accessKeyId", "");
                form.secret(ui, "Secret key", "secretAccessKey");
                form.secret(ui, "Session token", "sessionToken");
                form.line(ui, "Service", "service", "execute-api");
                form.line(ui, "Region", "region", "eu-central-1");
                form.line(ui, "Profile", "profileName", "Instead of the keys");
            }
            "akamai-edgegrid" => {
                form.at = "akamaiEdgegrid".into();
                form.secret(ui, "Access token", "accessToken");
                form.secret(ui, "Client token", "clientToken");
                form.secret(ui, "Client secret", "clientSecret");
                form.line(ui, "Base address", "baseURL", "The one of the request");
                form.line(ui, "Nonce", "nonce", "Made up when empty");
                form.line(ui, "Timestamp", "timestamp", "Now when empty");
                form.line(ui, "Headers to sign", "headersToSign", "Accept, X-Custom");
                form.number(ui, "Most bytes to sign", "maxBodySize", "131072");
            }
            "oauth1" => {
                form.at = mode.into();
                oauth1(ui, &mut form, &mut events);
            }
            "oauth2" => {
                form.at = mode.into();
                self.oauth2(ui, &mut form, &mut events);
            }
            _ => drop(hint(ui, "The request is sent as it is, without anybody's name.")),
        }
        events
    }

    fn inherited(&self, ui: &mut Ui) {
        let Some((name, mode)) = &self.above else { return };
        let text = match mode.as_str() {
            "none" | "" => format!("“{name}” does not sign in, so this does not either."),
            mode => format!("“{name}” signs in with: {}.", mode_name(mode)),
        };
        hint(ui, &text);
    }

    fn oauth2(&self, ui: &mut Ui, form: &mut Form, events: &mut Vec<Event>) {
        const GRANTS: [(&str, &str); 4] = [
            ("client_credentials", "Client credentials"),
            ("password", "Password"),
            ("authorization_code", "Authorization code"),
            ("implicit", "Implicit"),
        ];
        form.pick(ui, "Way to get a token", "grantType", &GRANTS);
        let grant = form.get("grantType");
        let has_page = matches!(grant.as_str(), "authorization_code" | "implicit");
        if has_page {
            let text =
                "This needs a sign-in page, which this app cannot show yet. The settings are kept for other programs.";
            notice(ui, icons::ALERT_TRIANGLE, theme(ui).amber, text);
        }
        section(ui, "Server");
        if has_page {
            form.line(ui, "Sign-in page", "authorizationUrl", "https://");
            form.line(ui, "Comes back to", "callbackUrl", "https://");
        }
        if grant != "implicit" {
            form.line(ui, "Token address", "accessTokenUrl", "https://");
            form.line(ui, "Address for new ones", "refreshTokenUrl", "The same when empty");
        }
        section(ui, "Client");
        form.line(ui, "Client ID", "clientId", "");
        if grant != "implicit" {
            form.secret(ui, "Client secret", "clientSecret");
            let places = [("basic_auth_header", "Header"), ("body", "Body")];
            form.pick(ui, "Goes into", "credentialsPlacement", &places);
        }
        if grant == "password" {
            form.line(ui, "User name", "username", "");
            form.secret(ui, "Password", "password");
        }
        form.line(ui, "Scope", "scope", "");
        if has_page {
            form.line(ui, "State", "state", "");
        }
        if grant == "authorization_code" {
            form.flag(ui, "Use PKCE", "pkce");
        }
        section(ui, "Token");
        form.line(ui, "Name of the token", "credentialsId", "credentials");
        form.pick(ui, "Send the", "tokenSource", &[("access_token", "Access token"), ("id_token", "ID token")]);
        form.pick(ui, "Goes into", "tokenPlacement", &[("header", "Header"), ("url", "Address")]);
        if form.get("tokenPlacement") == "url" {
            form.line(ui, "Parameter", "tokenQueryKey", "access_token");
        } else {
            form.line(ui, "Prefix", "tokenHeaderPrefix", "Bearer");
        }
        form.flag(ui, "Get one when there is none", "autoFetchToken");
        if grant != "implicit" {
            form.flag(ui, "Get a new one when it is too old", "autoRefreshToken");
        }
        self.more_parameters(ui, form, &grant);
        if self.fetching.is_some() && !has_page {
            self.token(ui, &form.get("credentialsId"), events);
        }
    }

    /// Parameters that go along when a token is asked for.
    fn more_parameters(&self, ui: &mut Ui, form: &mut Form, grant: &str) {
        let steps = [("authorization", "Sign-in page"), ("token", "Getting a token"), ("refresh", "Getting a new one")];
        let is_used = |step: &str| match grant {
            "authorization_code" => true,
            "implicit" => step == "authorization",
            _ => step != "authorization",
        };
        let id = form.id.with("more");
        let count: usize =
            steps.iter().map(|(step, _)| rows(form.settings(), &format!("additionalParameters.{step}")).len()).sum();
        let title = if count > 0 { format!("More parameters ({count})") } else { "More parameters".into() };
        fold(ui, id, &title, |ui| {
            for (step, title) in steps.into_iter().filter(|(step, _)| is_used(step)) {
                caption(ui, title);
                let path = format!("{}.additionalParameters.{step}", form.at);
                let mut list = rows(form.config, &path).to_vec();
                let blank = json!({"name": "", "value": "", "sendIn": "headers", "enabled": true});
                let places = [("headers", "Headers"), ("queryparams", "Address"), ("body", "Body")];
                let places = if step == "authorization" { &places[..2] } else { &places[..] };
                let table = Table {
                    id: id.with(step),
                    columns: &[("Name", 0.4), ("Value", 0.6), ("Goes into", 96.0)],
                    blank: Some(blank),
                    // The files of this format cannot say that one is off.
                    has_switches: self.format == Format::Bru,
                };
                let is_new = table.show(ui, &mut list, |ui, Cell { id, column, .. }, row| match column {
                    0 => drop(text_cell(ui, id, row, "name", "", self.variables, &[])),
                    1 => drop(text_cell(ui, id, row, "value", "", self.variables, &[])),
                    _ => {
                        let mut place = text(row, "sendIn").to_string();
                        let all: Vec<_> = places.iter().map(|(name, label)| (name.to_string(), *label)).collect();
                        if choice_cell(ui, row, &mut place, &all) {
                            row["sendIn"] = place.into();
                        }
                    }
                });
                if is_new {
                    *rows_mut(form.config, &path) = list;
                }
                ui.add_space(6.0);
            }
        });
    }

    /// What is known about the token, and the buttons for it.
    fn token(&self, ui: &mut Ui, name: &str, events: &mut Vec<Event>) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let is_busy = self.fetching == Some(true);
            ui.add_enabled_ui(!is_busy, |ui| {
                let title = if self.token.is_some() { "Get another token" } else { "Get a token" };
                if button_with(ui, icons::KEY, title).clicked() {
                    events.push(Event::Fetch);
                }
            });
            if is_busy {
                ui.spinner();
            }
            if self.token.is_some() && button(ui, "Forget it").clicked() {
                events.push(Event::Forget(name.into()));
            }
        });
        let Some(token) = self.token else { return };
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let theme = theme(ui);
            let (words, color) = match time_left(token) {
                Some(left) if left <= 0 => ("Too old".to_string(), theme.red),
                Some(left) => (format!("Good for {}", span(left)), theme.green),
                None => ("Good".to_string(), theme.green),
            };
            chip(ui, &words, color);
            ui.ctx().request_repaint_after_secs(1.0);
            for key in ["token_type", "scope"] {
                let value = token.get(key).map(shown).unwrap_or_default();
                if !value.is_empty() {
                    chip(ui, &value, theme.soft);
                }
            }
        });
        for (key, title) in
            [("access_token", "Access token"), ("id_token", "ID token"), ("refresh_token", "Refresh token")]
        {
            let value = token.get(key).map(shown).unwrap_or_default();
            if value.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                label(ui, title);
                let width = (ui.available_width() - 34.0).clamp(80.0, 430.0);
                let text = RichText::new(&value).monospace().size(12.0);
                ui.add_sized(vec2(width, 20.0), egui::Label::new(text).truncate());
                if icon_button(ui, icons::COPY, "Copy").clicked() {
                    ui.ctx().copy_text(value.clone());
                }
            });
            if let Some(mut inside) = claims(&value) {
                fold(ui, self.id.with(key), &format!("What is in the {}", title.to_lowercase()), |ui| {
                    let height = (inside.lines().count() as f32 * 18.0 + 24.0).min(260.0);
                    let id = self.id.with((key, "claims"));
                    let language = Language::Json;
                    let editor = Editor { id, label: "Inside", language, variables: None, hint: "", height };
                    editor.show(ui, &mut inside);
                });
            }
        }
    }
}

/// Puts the settings in place that a mode starts with.
fn begin(auth: &mut Value, mode: &str) {
    put(auth, "mode", mode);
    // All fields are there from the start, as they are when a file is read.
    let start = match mode {
        "basic" | "digest" | "wsse" => json!({"username": "", "password": ""}),
        "ntlm" => json!({"username": "", "password": "", "domain": ""}),
        "bearer" => json!({"token": ""}),
        "awsv4" => json!({
            "accessKeyId": "", "secretAccessKey": "", "sessionToken": "", "service": "", "region": "",
            "profileName": "",
        }),
        "akamai-edgegrid" => json!({
            "accessToken": "", "clientToken": "", "clientSecret": "", "nonce": "", "timestamp": "", "baseURL": "",
            "headersToSign": "", "maxBodySize": null,
        }),
        "apikey" => json!({"key": "", "value": "", "placement": "header"}),
        "oauth1" => json!({
            "consumerKey": "", "consumerSecret": "", "accessToken": "", "accessTokenSecret": "", "callbackUrl": "",
            "verifier": "", "signatureMethod": "HMAC-SHA1", "privateKey": "", "privateKeyType": "text",
            "timestamp": "", "nonce": "", "version": "1.0", "realm": "", "placement": "header",
            "includeBodyHash": false,
        }),
        "oauth2" => json!({
            "grantType": "client_credentials", "accessTokenUrl": "", "refreshTokenUrl": "", "clientId": "",
            "clientSecret": "", "scope": "", "credentialsPlacement": "basic_auth_header",
            "credentialsId": "credentials", "tokenSource": "access_token", "tokenPlacement": "header",
            "tokenHeaderPrefix": "Bearer", "tokenQueryKey": "access_token", "autoFetchToken": true,
            "autoRefreshToken": false,
        }),
        _ => return,
    };
    let part = if mode == "akamai-edgegrid" { "akamaiEdgegrid" } else { mode };
    let has_settings = auth.get(part).and_then(Value::as_object).is_some_and(|settings| !settings.is_empty());
    if !has_settings {
        auth[part] = start;
    }
}

fn oauth1(ui: &mut Ui, form: &mut Form, events: &mut Vec<Event>) {
    const METHODS: [(&str, &str); 7] = [
        ("HMAC-SHA1", "HMAC-SHA1"),
        ("HMAC-SHA256", "HMAC-SHA256"),
        ("HMAC-SHA512", "HMAC-SHA512"),
        ("RSA-SHA1", "RSA-SHA1"),
        ("RSA-SHA256", "RSA-SHA256"),
        ("RSA-SHA512", "RSA-SHA512"),
        ("PLAINTEXT", "PLAINTEXT"),
    ];
    form.pick(ui, "Signature", "signatureMethod", &METHODS);
    form.line(ui, "Consumer key", "consumerKey", "");
    if form.get("signatureMethod").starts_with("RSA") {
        form.pick(ui, "Private key", "privateKeyType", &[("text", "Typed in"), ("file", "From a file")]);
        if form.get("privateKeyType") == "file" {
            ui.horizontal(|ui| {
                label(ui, "");
                let mut path = form.get("privateKey");
                let width = (ui.available_width() - 96.0).clamp(80.0, 340.0);
                let field = Line::new(form.id.with("key file"), form.variables).width(width).called("File of the key");
                if field.show(ui, &mut path).changed() {
                    form.set("privateKey", path);
                }
                if button(ui, "Browse").clicked() {
                    events.push(Event::File("auth.oauth1.privateKey".into()));
                }
            });
        } else {
            let mut key = form.get("privateKey");
            let id = form.id.with("key");
            let hint = "-----BEGIN PRIVATE KEY-----";
            let (language, variables) = (Language::Text, Some(form.variables));
            let editor = Editor { id, label: "Private key", language, variables, hint, height: 130.0 };
            if editor.show(ui, &mut key).changed() {
                form.set("privateKey", key);
            }
        }
    } else {
        form.secret(ui, "Consumer secret", "consumerSecret");
    }
    form.secret(ui, "Token", "accessToken");
    form.secret(ui, "Token secret", "accessTokenSecret");
    form.pick(ui, "Goes into", "placement", &[("header", "Header"), ("query", "Address"), ("body", "Body")]);
    let id = form.id.with("more");
    fold(ui, id, "More", |ui| {
        form.line(ui, "Callback address", "callbackUrl", "");
        form.line(ui, "Verifier", "verifier", "");
        form.line(ui, "Realm", "realm", "");
        form.line(ui, "Version", "version", "1.0");
        form.line(ui, "Timestamp", "timestamp", "Now when empty");
        form.line(ui, "Nonce", "nonce", "Made up when empty");
        form.flag(ui, "Sign the body too", "includeBodyHash");
    });
}

/// The name of a field, in a column of its own.
pub fn label(ui: &mut Ui, words: &str) {
    let color = theme(ui).soft;
    let (rect, response) = ui.allocate_exact_size(vec2(142.0, HEIGHT), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, words, plain(BASE), color);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    caption(ui, title);
}

/// A part that somebody can open.
pub fn fold(ui: &mut Ui, id: Id, title: &str, content: impl FnOnce(&mut Ui)) {
    let mut is_open = ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let theme = theme(ui);
    let icon = if is_open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
    let words = RichText::new(format!("{icon}  {title}")).size(12.0).color(theme.soft);
    let response = ui.add(egui::Label::new(words).sense(Sense::click()));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, title));
    if response.clicked() {
        is_open = !is_open;
        ui.data_mut(|data| data.insert_temp(id, is_open));
    }
    if is_open {
        content(ui);
    }
}

/// The settings of one mode. `at` is the name of its part.
struct Form<'a> {
    id: Id,
    variables: &'a Variables,
    config: &'a mut Value,
    at: String,
}

impl Form<'_> {
    fn settings(&self) -> &Value {
        self.config.get(&self.at).unwrap_or(&Value::Null)
    }

    fn get(&self, key: &str) -> String {
        self.settings().get(key).map(shown).unwrap_or_default()
    }

    fn set(&mut self, key: &str, value: impl Into<Value>) {
        put(self.config, &format!("{}.{key}", self.at), value);
    }

    fn line(&mut self, ui: &mut Ui, name: &str, key: &str, hint: &str) {
        self.field(ui, name, key, hint, false);
    }

    fn secret(&mut self, ui: &mut Ui, name: &str, key: &str) {
        self.field(ui, name, key, "", true);
    }

    fn field(&mut self, ui: &mut Ui, name: &str, key: &str, hint: &str, is_secret: bool) {
        let mut content = self.get(key);
        let id = self.id.with(key);
        ui.horizontal(|ui| {
            label(ui, name);
            let width = ui.available_width().clamp(80.0, 430.0);
            let response = secret_line(ui, id, &mut content, hint, self.variables, width, is_secret);
            response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, name));
            if response.changed() {
                self.set(key, content);
            }
        });
    }

    fn number(&mut self, ui: &mut Ui, name: &str, key: &str, hint: &str) {
        let mut content = self.get(key);
        ui.horizontal(|ui| {
            label(ui, name);
            let field = Line::new(self.id.with(key), self.variables).width(130.0).hint(hint).called(name);
            if field.show(ui, &mut content).changed() {
                let digits: String = content.chars().filter(char::is_ascii_digit).collect();
                self.set(key, digits.parse::<u64>().map_or(Value::Null, Value::from));
            }
        });
    }

    fn pick(&mut self, ui: &mut Ui, name: &str, key: &str, all: &[(&str, &str)]) {
        let now = self.get(key);
        let mut value = all.iter().map(|(value, _)| *value).find(|value| *value == now).unwrap_or(all[0].0);
        ui.horizontal(|ui| {
            label(ui, name);
            if choice(ui, &mut value, all, Some(190.0)) {
                self.set(key, value);
            }
        });
    }

    fn flag(&mut self, ui: &mut Ui, name: &str, key: &str) {
        let mut is_on = self.settings().get(key).is_some_and(js::truthy);
        ui.horizontal(|ui| {
            label(ui, "");
            if checkbox(ui, &mut is_on, name).changed() {
                self.set(key, is_on);
            }
        });
    }
}

/// A field that hides what is in it, unless it holds variables or somebody wants to see it.
pub fn secret_line(
    ui: &mut Ui,
    id: Id,
    content: &mut String,
    hint: &str,
    variables: &Variables,
    width: f32,
    is_secret: bool,
) -> Response {
    let is_shown = ui.data(|data| data.get_temp::<bool>(id.with("shown"))).unwrap_or(false);
    let can_hide = is_secret && !content.contains("{{");
    let line = Line::new(id, variables).width(width).hint(hint).secret(can_hide && !is_shown);
    let response = line.show(ui, content);
    if can_hide && !content.is_empty() {
        let at = Rect::from_center_size(response.rect.right_center() - vec2(16.0, 0.0), vec2(22.0, 22.0));
        let (icon, words) = if is_shown { (icons::EYE_OFF, "Hide") } else { (icons::EYE, "Show") };
        if icon_button_at(ui, at, id.with("eye"), icon, words).clicked() {
            ui.data_mut(|data| data.insert_temp(id.with("shown"), !is_shown));
        }
    }
    response
}

/// How many seconds a token is still good for.
fn time_left(token: &Value) -> Option<i64> {
    let life = token.get("expires_in").and_then(Value::as_f64).filter(|life| *life > 0.0)?;
    let made = token.get("created_at").and_then(Value::as_f64)?;
    Some(((made + life * 1000.0 - bruno_core::time::now_ms() as f64) / 1000.0) as i64)
}

fn span(seconds: i64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
    }
}

/// What a token says about itself, if it is one that can be read.
fn claims(token: &str) -> Option<String> {
    let mut parts = token.split('.');
    let (_, inside, _) = (parts.next()?, parts.next()?, parts.next()?);
    let bytes = BASE64_URL_SAFE_NO_PAD.decode(inside.trim_end_matches('=')).ok()?;
    crate::work::document::pretty_json(std::str::from_utf8(&bytes).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bruno_core::filestore::{parse_request, stringify_request};

    #[test]
    fn a_token_tells_what_is_in_it() {
        let inside = BASE64_URL_SAFE_NO_PAD.encode(r#"{"sub":"1"}"#);
        assert_eq!(claims(&format!("a.{inside}.c")).unwrap(), "{\n  \"sub\": \"1\"\n}");
        assert_eq!(claims("a.b"), None);
        assert_eq!(claims("a.b.c"), None);
    }

    #[test]
    fn every_mode_survives_a_file() {
        for format in [Format::Bru, Format::Yml] {
            for (mode, _) in MODES {
                let mut request = crate::model::request::blank("http-request");
                request["name"] = "a".into();
                let auth = &mut request["request"]["auth"];
                begin(auth, mode);
                let part = if mode == "akamai-edgegrid" { "akamaiEdgegrid" } else { mode };
                for (_, value) in auth.get_mut(part).and_then(Value::as_object_mut).into_iter().flatten() {
                    if *value == "" {
                        *value = "x y".into();
                    }
                }
                let auth = auth.clone();
                let written = stringify_request(&request, format).unwrap();
                let again = parse_request(&written, format).unwrap();
                assert_eq!(text(&again, "request.auth.mode"), mode, "{written}");
                let fields = auth.get(part).and_then(Value::as_object).into_iter().flatten();
                // The name of the parameter is only written when the token goes into the address.
                for (name, value) in fields.filter(|(name, _)| *name != "tokenQueryKey") {
                    let kept = &again["request"]["auth"][part][name];
                    assert_eq!(shown(kept), shown(value), "{mode} {name}\n{written}");
                }
                assert_eq!(stringify_request(&again, format).unwrap(), written, "{mode}");
            }
        }
    }
}
