//! The cookies that servers have set, and those that somebody adds.

use chrono::{DateTime, Local, TimeZone, Utc};
use eframe::egui::{self, vec2, Align, Label, Layout, RichText, ScrollArea, Sense, Ui};
use serde_json::{json, Value};

use super::dialogs::{complaint, Flow};
use super::widgets::{
    button, button_with, checkbox, choice, empty, hint, icon_button_in, input, labelled, primary, rule, title,
};
use crate::app::App;
use crate::icons;
use crate::model::json::{is_set, shown, text};
use crate::theme::{plain, strong, theme, BASE};

/// How a date is written in the form.
const DATE: &str = "%Y-%m-%d %H:%M";

#[derive(Default)]
pub struct Cookies {
    filter: String,
    form: Option<Form>,
}

/// The fields of one cookie.
struct Form {
    /// The cookie that gives way to this one.
    old: Option<Value>,
    name: String,
    value: String,
    domain: String,
    path: String,
    expires: String,
    is_secure: bool,
    is_http_only: bool,
    same_site: String,
    trouble: Option<&'static str>,
}

impl Form {
    fn new(domain: &str) -> Self {
        Form {
            old: None,
            name: String::new(),
            value: String::new(),
            domain: domain.into(),
            path: "/".into(),
            expires: String::new(),
            is_secure: false,
            is_http_only: false,
            same_site: String::new(),
            trouble: None,
        }
    }

    fn of(cookie: &Value) -> Self {
        let date = DateTime::parse_from_rfc3339(text(cookie, "expires")).ok();
        Form {
            old: Some(cookie.clone()),
            name: text(cookie, "key").into(),
            value: cookie.get("value").map(shown).unwrap_or_default(),
            domain: text(cookie, "domain").into(),
            path: text(cookie, "path").into(),
            expires: date.map(|date| date.with_timezone(&Local).format(DATE).to_string()).unwrap_or_default(),
            is_secure: is_set(cookie, "secure"),
            is_http_only: is_set(cookie, "httpOnly"),
            same_site: text(cookie, "sameSite").to_lowercase(),
            trouble: None,
        }
    }

    /// The cookie as the store takes it.
    fn cookie(&self) -> Result<Value, &'static str> {
        let given = self.domain.trim().to_lowercase();
        let domain = given.trim_start_matches('.');
        if self.name.trim().is_empty() || domain.is_empty() {
            return Err("A cookie needs a name and a host");
        }
        if self.name.contains([';', '=']) || self.value.contains(';') {
            return Err("A name has no “;” or “=”, and a value has no “;”");
        }
        let mut cookie = json!({
            "key": self.name.trim(), "value": self.value, "domain": domain,
            "path": if self.path.trim().starts_with('/') { self.path.trim() } else { "/" },
        });
        if !self.expires.trim().is_empty() {
            let date = chrono::NaiveDateTime::parse_from_str(self.expires.trim(), DATE).ok();
            let date = date.and_then(|date| Local.from_local_datetime(&date).earliest());
            let date = date.ok_or("A date looks like 2030-12-31 23:59")?;
            cookie["expires"] = date.with_timezone(&Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true).into();
        }
        // With a dot in front, all hosts below get the cookie too.
        let was_for_one = self.old.as_ref().is_none_or(|old| is_set(old, "hostOnly") || text(old, "domain") != domain);
        cookie["hostOnly"] = (was_for_one && !given.starts_with('.')).into();
        for (name, is_on) in [("secure", self.is_secure), ("httpOnly", self.is_http_only)] {
            if is_on {
                cookie[name] = true.into();
            }
        }
        if !self.same_site.is_empty() {
            cookie["sameSite"] = self.same_site.clone().into();
        }
        Ok(cookie)
    }

    /// Returns whether the form is done.
    fn show(&mut self, app: &App, ui: &mut Ui) -> bool {
        title(ui, if self.old.is_some() { "Change the cookie" } else { "New cookie" });
        let line = |ui: &mut Ui, label: &str, content: &mut String, hint: &str| {
            labelled(ui, label, 130.0, |ui| input(ui, content, hint, ui.available_width().min(420.0)));
        };
        line(ui, "Name", &mut self.name, "session");
        line(ui, "Value", &mut self.value, "");
        line(ui, "Host", &mut self.domain, "example.com, or .example.com with all below");
        line(ui, "Path", &mut self.path, "/");
        line(ui, "Until", &mut self.expires, "2030-12-31 23:59, or empty for no end");
        labelled(ui, "Other sites", 130.0, |ui| {
            let all = [("", "Not said"), ("strict", "Strict"), ("lax", "Lax"), ("none", "None")];
            choice(ui, &mut self.same_site, &all.map(|(name, label)| (name.to_string(), label)), Some(130.0));
            ui.label("")
        });
        labelled(ui, "", 130.0, |ui| {
            checkbox(ui, &mut self.is_secure, "Only over secure connections");
            checkbox(ui, &mut self.is_http_only, "Hidden from pages")
        });
        complaint(ui, self.trouble);
        let mut is_done = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary(ui, "Save").clicked() {
                match self.cookie() {
                    Ok(cookie) => {
                        let mut jar = app.cookies.lock();
                        if let Some(old) = &self.old {
                            jar.remove(text(old, "domain"), Some((text(old, "path"), text(old, "key"))));
                        }
                        jar.put(&cookie);
                        is_done = true;
                    }
                    Err(trouble) => self.trouble = Some(trouble),
                }
            }
            is_done |= button(ui, "Cancel").clicked();
        });
        is_done
    }
}

impl Cookies {
    pub fn show(&mut self, app: &mut App, ui: &mut Ui) -> Flow {
        if let Some(form) = &mut self.form {
            if form.show(app, ui) {
                self.form = None;
            }
            return Flow::Stay;
        }
        title(ui, "Cookies");
        let all = app.cookies.lock().all();
        ui.horizontal(|ui| {
            super::widgets::called(input(ui, &mut self.filter, "Filter", 260.0), "Filter cookies");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button_with(ui, icons::PLUS, "New cookie").clicked() {
                    self.form = Some(Form::new(""));
                }
            });
        });
        let needle = self.filter.trim().to_lowercase();
        let is_wanted = |cookie: &&Value| {
            ["key", "domain", "value"]
                .iter()
                .any(|name| cookie.get(*name).map(shown).unwrap_or_default().to_lowercase().contains(&needle))
        };
        let mut found: Vec<&Value> = all.iter().filter(is_wanted).collect();
        // Hosts below another one come right after it.
        let place = |cookie: &&Value| text(cookie, "domain").split('.').rev().map(str::to_string).collect::<Vec<_>>();
        found.sort_by_cached_key(place);
        let height = 380.0_f32.min(ui.ctx().content_rect().height() - 230.0).max(120.0);
        ScrollArea::vertical().auto_shrink(false).max_height(height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_max_width(ui.available_width() - 8.0);
            if found.is_empty() {
                let words = if all.is_empty() { "No server has set any yet" } else { "None of them fits" };
                empty(ui, icons::COOKIE, words, "");
            }
            for group in found.chunk_by(|a, b| text(a, "domain") == text(b, "domain")) {
                self.group(app, ui, group);
            }
        });
        if !app.preferences.sends_cookies {
            hint(ui, "Requests do not send cookies at the moment. The preferences can change that.");
        }
        let mut flow = Flow::Stay;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary(ui, "Done").clicked() {
                flow = Flow::Close;
            }
        });
        flow
    }

    /// The cookies of one host.
    fn group(&mut self, app: &App, ui: &mut Ui, cookies: &[&Value]) {
        let theme = theme(ui);
        let domain = cookies.first().map_or("", |cookie| text(cookie, "domain"));
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            ui.label(RichText::new(domain).font(strong(BASE)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = format!("Delete all cookies of {domain}");
                if icon_button_in(ui, icons::TRASH, &label, theme.soft, 24.0).clicked() {
                    app.cookies.lock().remove(domain, None);
                }
                if icon_button_in(ui, icons::PLUS, &format!("New cookie for {domain}"), theme.soft, 24.0).clicked() {
                    self.form = Some(Form::new(domain));
                }
            });
        });
        rule(ui);
        for cookie in cookies {
            ui.horizontal(|ui| {
                ui.set_height(30.0);
                ui.spacing_mut().item_spacing.x = 10.0;
                let cell = |ui: &mut Ui, width: f32, words: String, color: egui::Color32| {
                    let label = Label::new(RichText::new(words).font(plain(12.5)).color(color));
                    let label = label.truncate().halign(Align::Min);
                    ui.allocate_ui_with_layout(vec2(width, 20.0), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(width);
                        ui.add(label);
                    });
                };
                let room = ui.available_width() - 90.0;
                cell(ui, room * 0.26, text(cookie, "key").into(), theme.text);
                cell(ui, room * 0.36, cookie.get("value").map(shown).unwrap_or_default(), theme.soft);
                cell(ui, room * 0.12, text(cookie, "path").into(), theme.faint);
                cell(ui, room * 0.22, ending(cookie), theme.faint);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let name = text(cookie, "key");
                    if icon_button_in(ui, icons::TRASH, &format!("Delete {name}"), theme.soft, 24.0).clicked() {
                        app.cookies.lock().remove(domain, Some((text(cookie, "path"), name)));
                    }
                    if icon_button_in(ui, icons::PENCIL, &format!("Change {name}"), theme.soft, 24.0).clicked() {
                        self.form = Some(Form::of(cookie));
                    }
                });
            });
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0, theme.line);
        }
        ui.add_space(12.0);
    }
}

/// How long a cookie lasts.
fn ending(cookie: &Value) -> String {
    match DateTime::parse_from_rfc3339(text(cookie, "expires")) {
        Ok(date) => format!("until {}", date.with_timezone(&Local).format(DATE)),
        Err(_) if cookie.get("maxAge").is_some_and(Value::is_number) => "for some time".into(),
        Err(_) => "until you quit".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bruno_core::cookies::SharedJar;

    #[test]
    fn a_cookie_survives_its_form() {
        let mut form = Form::new("Example.com");
        assert!(form.cookie().is_err());
        (form.name, form.value) = ("session".into(), "a=b".into());
        form.expires = "2999-01-02 03:04".into();
        (form.is_secure, form.same_site) = (true, "lax".into());
        let cookie = form.cookie().unwrap();
        assert_eq!((text(&cookie, "domain"), is_set(&cookie, "hostOnly")), ("example.com", true));
        let jar = SharedJar::default();
        jar.lock().put(&cookie);
        let kept = jar.lock().all();
        assert_eq!(kept.len(), 1);
        let again = Form::of(&kept[0]);
        assert_eq!((again.name.as_str(), again.value.as_str()), ("session", "a=b"));
        assert_eq!((again.expires.as_str(), again.same_site.as_str()), ("2999-01-02 03:04", "lax"));
        assert!(again.is_secure && !again.is_http_only);
        assert_eq!(again.cookie().unwrap(), cookie);
    }

    #[test]
    fn a_dot_means_all_hosts_below() {
        let mut form = Form::new(".example.com");
        form.name = "a".into();
        let cookie = form.cookie().unwrap();
        assert_eq!((text(&cookie, "domain"), is_set(&cookie, "hostOnly")), ("example.com", false));
        // It stays that way when somebody changes something else.
        let mut again = Form::of(&cookie);
        again.value = "2".into();
        assert!(!is_set(&again.cookie().unwrap(), "hostOnly"));
        form.expires = "tomorrow".into();
        assert!(form.cookie().is_err());
    }
}
