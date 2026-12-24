//! What the window shows while no page is open.

use eframe::egui::{self, vec2, Align, Layout, RichText, Sense, Ui};

use super::dialogs::{Dialog, NewCollection};
use super::widgets::{button_with, caption, primary};
use super::{keys_of, NEW, SEARCH};
use crate::app::{Action, App};
use crate::icons;
use crate::theme::{paint_mark, plain, strong, theme, BASE, SMALL};

pub fn show(app: &mut App, ui: &mut Ui) {
    let theme = theme(ui);
    let width = ui.available_width().min(520.0);
    let height = ui.available_height();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.add_space((height * 0.16).max(24.0));
            ui.set_max_width(width);
            let (mark, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            paint_mark(ui.painter(), mark, theme);
            ui.add_space(14.0);
            ui.label(RichText::new("bruno-rs").font(strong(22.0)));
            ui.add_space(4.0);
            ui.label(RichText::new("Send requests, check the answers, and keep them all as files.").color(theme.soft));
            ui.add_space(20.0);
            ui.allocate_ui_with_layout(vec2(292.0, 32.0), Layout::left_to_right(Align::Center), |ui| {
                if primary(ui, "Open a collection").clicked() {
                    app.dialog = Some(Dialog::OpenCollection(Default::default()));
                }
                if button_with(ui, icons::PLUS, "New collection").clicked() {
                    app.dialog = Some(Dialog::NewCollection(NewCollection::new(app)));
                }
            });
            ui.add_space(26.0);
            if app.collections.is_empty() {
                recent(app, ui, width);
            } else {
                let [new, search] = [NEW, SEARCH].map(|shortcut| keys_of(ui, &shortcut));
                let text = format!("{new} starts a request, {search} finds one.");
                ui.label(RichText::new(text).size(12.0).color(theme.faint));
            }
        });
    });
}

/// Collections that were open some time ago.
fn recent(app: &mut App, ui: &mut Ui, width: f32) {
    let theme = theme(ui);
    if app.recent.is_empty() {
        return;
    }
    ui.allocate_ui_with_layout(vec2(width.min(440.0), 0.0), Layout::top_down(Align::Min), |ui| {
        caption(ui, "Recently open");
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for path in app.recent.iter().take(8) {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &*name));
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, 6, theme.hover);
            }
            let painter = ui.painter_at(rect);
            let left = rect.left_top() + vec2(10.0, 0.0);
            painter.text(left + vec2(0.0, 13.0), egui::Align2::LEFT_CENTER, &name, plain(BASE), theme.text);
            let place = path.parent().unwrap_or(path).to_string_lossy();
            painter.text(left + vec2(0.0, 30.0), egui::Align2::LEFT_CENTER, place, plain(SMALL), theme.faint);
            if response.clicked() {
                app.actions.push(Action::OpenCollection(path.clone()));
            }
        }
    });
}
