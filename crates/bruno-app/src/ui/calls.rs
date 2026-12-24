//! What went over the network, call by call.

use bruno_engine::http::Headers;
use bruno_engine::runner::body_text;
use bruno_engine::watch::Purpose;
use chrono::{Local, TimeZone};
use eframe::egui::{self, vec2, Align, Align2, Id, Layout, Rect, RichText, Role, Sense, Stroke, Ui, WidgetInfo};

use super::widgets::{caption, chip, hint, icon_button_in, quiet, short_method, soft, tab_bar, within, Badge};
use crate::icons;
use crate::theme::{plain, theme, BASE, SMALL};
use crate::work::document::{duration, is_binary, size};
use crate::work::follow::{Call, Note};

/// Longer bodies are cut here. The page of the answer shows them whole.
const LONGEST: usize = 40_000;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum Side {
    Request,
    #[default]
    Response,
    Network,
}

/// The time of day of something, in milliseconds since 1970.
pub fn clock(at: i64) -> String {
    Local.timestamp_millis_opt(at).single().map(|time| time.format("%H:%M:%S").to_string()).unwrap_or_default()
}

/// What a call is for, if it is not the request itself.
fn role(call: &Call) -> Option<String> {
    match (&call.nested, call.purpose) {
        (_, Purpose::Token) => Some("token".into()),
        (Some(name), _) => Some(format!("script: {name}")),
        (None, Purpose::Script) => Some("script".into()),
        _ => None,
    }
}

/// One line for a call. Returns whether somebody has clicked on it.
pub fn call_line(ui: &mut Ui, id: Id, call: &Call, source: &str, is_open: bool) -> bool {
    let theme = theme(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    let name = format!("{} {}", call.method, call.url);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, is_open, &name));
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let ground = if is_open { theme.selected } else { theme.hover };
    if is_open || response.hovered() {
        ui.painter().rect_filled(rect, 5, ground);
    }
    within(ui, id.with("line"), rect.shrink2(vec2(8.0, 0.0)), |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (words, color) = match (&call.answer, &call.failure) {
                (Some(answer), _) => (answer.status.to_string(), theme.status(answer.status)),
                (None, Some(_)) => ("Error".into(), theme.red),
                (None, None) => ("…".into(), theme.faint),
            };
            let (place, _) = ui.allocate_exact_size(vec2(34.0, 18.0), Sense::hover());
            ui.painter().text(place.left_center(), Align2::LEFT_CENTER, words, plain(BASE), color);
            let (place, _) = ui.allocate_exact_size(vec2(44.0, 18.0), Sense::hover());
            let method = short_method(&call.method);
            ui.painter().text(
                place.left_center(),
                Align2::LEFT_CENTER,
                method,
                plain(SMALL),
                theme.method(&call.method),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(clock(call.at)).size(SMALL).color(theme.faint));
                if let Some(millis) = call.millis {
                    ui.label(RichText::new(duration(millis)).size(SMALL).color(theme.soft));
                }
                if let Some(role) = role(call) {
                    chip(ui, &role, theme.violet);
                }
                if !source.is_empty() {
                    ui.label(RichText::new(source).size(SMALL).color(theme.soft));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(&call.url).size(12.5)).truncate());
                });
            });
        });
    });
    response.clicked()
}

/// Everything about a call: what was sent, what came back and how the connection was made.
pub fn call_details(ui: &mut Ui, id: Id, call: &Call) {
    let mut side: Side = ui.data(|data| data.get_temp(id.with("side"))).unwrap_or_default();
    let tabs = [
        (Side::Request, "Request", Badge::None),
        (Side::Response, "Answer", Badge::None),
        (Side::Network, "Connection", Badge::Count(call.notes.len())),
    ];
    let room = ui.available_width();
    tab_bar(ui, id.with("tabs"), &mut side, &tabs, room);
    ui.data_mut(|data| data.insert_temp(id.with("side"), side));
    ui.add_space(8.0);
    match side {
        Side::Request => {
            address(ui, &format!("{} {}", call.method, call.url));
            header_list(ui, id.with("sent"), &call.headers);
            body(ui, id.with("sent body"), &call.body, content_type(&call.headers));
        }
        Side::Response => {
            if let Some(failure) = &call.failure {
                let color = theme(ui).red;
                ui.add(egui::Label::new(RichText::new(failure).color(color)).wrap().selectable(true));
            }
            match &call.answer {
                Some(answer) => {
                    address(ui, &format!("{} {} {}", answer.version, answer.status, answer.reason));
                    header_list(ui, id.with("received"), &answer.headers);
                    body(ui, id.with("received body"), &answer.body, content_type(&answer.headers));
                }
                None if call.failure.is_none() => drop(hint(ui, "There is no answer yet.")),
                None => {}
            }
        }
        Side::Network => connection(ui, call.at, &call.notes),
    }
}

fn address(ui: &mut Ui, words: &str) {
    ui.horizontal(|ui| {
        let width = ui.available_width() - 30.0;
        let text = RichText::new(words.trim()).monospace();
        ui.scope(|ui| {
            ui.set_max_width(width);
            ui.add(egui::Label::new(text).wrap().selectable(true));
        });
        let color = theme(ui).soft;
        if icon_button_in(ui, icons::COPY, "Copy", color, 22.0).clicked() {
            ui.ctx().copy_text(words.trim().to_string());
        }
    });
    ui.add_space(4.0);
}

fn content_type(headers: &Headers) -> &str {
    headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("content-type")).map_or("", |(_, value)| value)
}

fn body(ui: &mut Ui, id: Id, body: &[u8], content_type: &str) {
    if body.is_empty() {
        return;
    }
    ui.add_space(8.0);
    let is_text = !is_binary(body);
    let text = if is_text { body_text(body, content_type) } else { String::new() };
    ui.horizontal(|ui| {
        caption(ui, &format!("Body, {}", size(body.len())));
        let color = theme(ui).soft;
        if is_text && icon_button_in(ui, icons::COPY, "Copy the body", color, 22.0).clicked() {
            ui.ctx().copy_text(text.clone());
        }
    });
    if !is_text {
        hint(ui, "It is not made to be read.");
        return;
    }
    let end = (0..=LONGEST.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    let theme = theme(ui);
    let frame = egui::Frame::new().fill(theme.side).corner_radius(6).inner_margin(10);
    ui.push_id(id, |ui| {
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let words = RichText::new(&text[..end]).monospace().size(12.0);
            ui.add(egui::Label::new(words).wrap().selectable(true));
        });
    });
    if end < text.len() {
        hint(ui, &format!("The other {} are not shown here.", size(text.len() - end)));
    }
}

/// Headers as they came, one line for each.
pub fn header_list(ui: &mut Ui, id: Id, headers: &Headers) {
    let theme = theme(ui);
    let left = (ui.available_width() * 0.34).clamp(90.0, 260.0);
    for (number, (name, value)) in headers.iter().enumerate() {
        let row = ui.push_id(id.with(number), |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let width = ui.available_width();
                let cell = |ui: &mut Ui, width: f32, words: RichText| {
                    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(width);
                        let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 5));
                        frame.show(ui, |ui| ui.add(egui::Label::new(words).wrap().selectable(true)));
                    });
                };
                cell(ui, left, RichText::new(name).size(12.5).color(theme.soft));
                cell(ui, width - left, RichText::new(value).size(12.5));
            })
        });
        let rect = row.response.rect;
        let hot = Rect::from_min_max(rect.min, egui::pos2(ui.max_rect().right(), rect.bottom()));
        ui.painter().hline(hot.x_range(), rect.bottom(), Stroke::new(1.0, theme.line));
    }
    if headers.is_empty() {
        soft(ui, "No headers");
    }
}

fn connection(ui: &mut Ui, start: i64, notes: &[Note]) {
    if notes.is_empty() {
        hint(ui, "Nothing is known about the connection.");
        return;
    }
    // Lines can be older than the request, because the connection comes first.
    let first = notes.iter().map(|note| note.at).min().unwrap_or(start).min(start);
    let theme = theme(ui);
    let copy = notes.iter().map(|note| note.text.clone()).collect::<Vec<_>>().join("\n");
    egui::Frame::new().fill(theme.side).corner_radius(6).inner_margin(10).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        for note in notes {
            ui.horizontal_top(|ui| {
                let (place, _) = ui.allocate_exact_size(vec2(56.0, 16.0), Sense::hover());
                let time = format!("{} ms", note.at - first);
                ui.painter().text(
                    place.right_center() - vec2(8.0, 0.0),
                    Align2::RIGHT_CENTER,
                    time,
                    plain(SMALL),
                    theme.faint,
                );
                let words = RichText::new(&note.text).monospace().size(12.0);
                ui.add(egui::Label::new(words).wrap().selectable(true));
            });
        }
    });
    ui.add_space(4.0);
    if quiet(ui, icons::COPY, "Copy").clicked() {
        ui.ctx().copy_text(copy);
    }
}
