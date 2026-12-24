//! The panel at the bottom: what scripts have written, and every call that went over the network.

use eframe::egui::{Align, Id, Label, Layout, Margin, RichText, ScrollArea, Sense, Ui, Vec2};

use super::calls::{call_details, call_line, clock};
use super::widgets::{empty, icon_button_in, input, splitter, tab_bar, within, Badge};
use crate::app::{App, Console};
use crate::icons;
use crate::theme::{plain, theme, SMALL};
use crate::work::follow::Line;

const BAR: f32 = 38.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let id = Id::unique("console");
    bar(&mut app.console, ui, id);
    if app.console.shows_calls {
        calls(&mut app.console, ui, id.with("calls"));
    } else {
        lines(&app.console, ui);
    }
}

fn bar(console: &mut Console, ui: &mut Ui, id: Id) {
    let theme = theme(ui);
    let rect = ui.available_rect_before_wrap();
    let rect = rect.with_max_y(rect.top() + BAR);
    ui.painter().hline(rect.x_range(), rect.bottom(), (1.0, theme.line));
    within(ui, "bar", rect.shrink2(Vec2::new(12.0, 4.0)), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_button_in(ui, icons::X, "Close", theme.soft, 26.0).clicked() {
                console.is_open = false;
            }
            if icon_button_in(ui, icons::TRASH, "Empty this list", theme.soft, 26.0).clicked() {
                match console.shows_calls {
                    true => console.calls.clear(),
                    false => console.lines.clear(),
                }
                console.chosen = None;
            }
            if input(ui, &mut console.filter, "Filter", 180.0).changed() {
                console.chosen = None;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let tabs = [
                    (false, "Console", Badge::Count(console.lines.len())),
                    (true, "Network", Badge::Count(console.calls.len())),
                ];
                let room = ui.available_width();
                tab_bar(ui, id.with("tabs"), &mut console.shows_calls, &tabs, room);
            });
        });
    });
    ui.allocate_rect(rect, Sense::hover());
}

/// Whether every word is somewhere in one of the texts.
fn fits(filter: &str, texts: &[&str]) -> bool {
    let texts = texts.iter().map(|text| text.to_lowercase()).collect::<Vec<_>>();
    filter.to_lowercase().split_whitespace().all(|word| texts.iter().any(|text| text.contains(word)))
}

fn lines(console: &Console, ui: &mut Ui) {
    let lines: Vec<&Line> =
        console.lines.iter().filter(|line| fits(&console.filter, &[&line.text, &line.source])).collect();
    if lines.is_empty() {
        let hint = "What scripts write with console.log will be here.";
        empty(ui, icons::TERMINAL_2, "No lines", hint);
        return;
    }
    let theme = theme(ui);
    ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for line in lines {
            let (icon, color, ground) = match line.level.as_str() {
                "error" => (icons::ALERT_CIRCLE, theme.red, theme.red.gamma_multiply(0.07)),
                "warn" => (icons::ALERT_TRIANGLE, theme.amber, theme.amber.gamma_multiply(0.07)),
                "info" => (icons::INFO_CIRCLE, theme.blue, Default::default()),
                _ => (icons::CHEVRON_RIGHT, theme.faint, Default::default()),
            };
            let margin = Margin { left: 12, right: 12, top: 4, bottom: 4 };
            eframe::egui::Frame::new().fill(ground).inner_margin(margin).show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new(clock(line.at)).font(plain(SMALL)).color(theme.faint));
                    ui.label(RichText::new(icon).size(13.0).color(color));
                    let source = RichText::new(&line.source).font(plain(SMALL)).color(theme.faint);
                    // The source stands on the right, so the text knows how much room there is.
                    let width = ui.available_width();
                    let taken = ui.painter().layout_no_wrap(line.source.clone(), plain(SMALL), theme.faint).size().x;
                    ui.allocate_ui(Vec2::new((width - taken - 14.0).max(80.0), 0.0), |ui| {
                        ui.set_width((width - taken - 14.0).max(80.0));
                        let text = RichText::new(&line.text).monospace().color(match line.level.as_str() {
                            "error" => theme.red,
                            _ => theme.text,
                        });
                        ui.add(Label::new(text).wrap().selectable(true));
                    });
                    ui.label(source);
                });
            });
            let line = ui.min_rect();
            ui.painter().hline(line.x_range(), line.bottom(), (1.0, theme.line));
        }
    });
}

fn calls(console: &mut Console, ui: &mut Ui, id: Id) {
    let numbers: Vec<usize> = (0..console.calls.len())
        .filter(|number| {
            let (source, call) = &console.calls[*number];
            fits(&console.filter, &[source, &call.method, &call.url])
        })
        .collect();
    if numbers.is_empty() {
        empty(ui, icons::NETWORK, "No calls", "Everything that requests and scripts send will be here.");
        return;
    }
    let whole = ui.available_rect_before_wrap();
    let chosen = console.chosen.filter(|number| numbers.contains(number));
    let (list, details) = if chosen.is_some() {
        let share: f32 = ui.data(|data| data.get_temp(id.with("share"))).unwrap_or(0.5);
        let (left, right, moved) = splitter(ui, id.with("bar"), whole, share, true, 220.0);
        if let Some(share) = moved {
            ui.data_mut(|data| data.insert_temp(id.with("share"), share));
        }
        (left, Some(right))
    } else {
        (whole, None)
    };
    within(ui, "list", list, |ui| {
        ScrollArea::vertical().auto_shrink(false).stick_to_bottom(true).show_rows(
            ui,
            30.0,
            numbers.len(),
            |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for number in &numbers[range] {
                    let (source, call) = &console.calls[*number];
                    let is_open = chosen == Some(*number);
                    if call_line(ui, id.with(number), call, source, is_open) {
                        console.chosen = (!is_open).then_some(*number);
                    }
                }
            },
        );
    });
    if let (Some(number), Some(rect)) = (chosen, details) {
        within(ui, "details", rect.shrink2(Vec2::new(12.0, 4.0)), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                call_details(ui, id.with(("call", number)), &console.calls[number].1);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_of_the_filter_has_to_be_somewhere() {
        assert!(fits("", &["a"]));
        assert!(fits("get USERS", &["GET", "http://localhost/users"]));
        assert!(!fits("get orders", &["GET", "http://localhost/users"]));
    }
}
