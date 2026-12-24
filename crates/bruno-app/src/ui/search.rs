//! Finds a request or a folder in all open collections by a few letters.

use eframe::egui::{self, vec2, Align2, Key, Modifiers, ScrollArea, Sense, Ui};

use super::dialogs::{focus_once, Flow};
use super::tabs::method_of;
use super::widgets::{hint, input, short_method};
use crate::app::{Action, App, Page, Place};
use crate::icons;
use crate::theme::{plain, strong, theme, BASE, SMALL};

/// How many lines the list has at most.
const MOST: usize = 60;
const ROW: f32 = 34.0;

#[derive(Default)]
pub struct Search {
    needle: String,
    chosen: usize,
}

struct Found {
    place: Place,
    name: String,
    /// The collection and the folders above.
    trail: String,
    method: String,
    /// Lower ones are better.
    rank: usize,
}

/// How well a text fits the letters: they have to be in it, in this order. Lower is better.
fn rank(text: &str, needle: &str) -> Option<usize> {
    if let Some(at) = text.find(needle) {
        // The start of a word is what people mean most often.
        let is_start = at == 0 || !text[..at].ends_with(char::is_alphanumeric);
        return Some(if at == 0 {
            0
        } else if is_start {
            1
        } else {
            2 + at.min(50)
        });
    }
    let mut rest = text.char_indices();
    let (mut first, mut last) = (None, 0);
    for wanted in needle.chars().filter(|c| !c.is_whitespace()) {
        let (at, _) = rest.find(|(_, c)| *c == wanted)?;
        first.get_or_insert(at);
        last = at;
    }
    Some(100 + last - first.unwrap_or(0))
}

fn find(app: &App, needle: &str) -> Vec<Found> {
    let needle = needle.trim().to_lowercase();
    let mut found = Vec::new();
    for collection in &app.collections {
        collection.walk(&mut |item| {
            let trail = collection.trail(&item.path);
            let above = trail.iter().filter(|other| other.path != item.path).map(|other| other.name());
            let trail = std::iter::once(collection.name()).chain(above).collect::<Vec<_>>().join(" / ");
            let url = crate::model::json::text(item.now(), "request.url");
            let by_name = rank(&item.name().to_lowercase(), &needle);
            let by_url = || (needle.len() > 2 && url.to_lowercase().contains(&needle)).then_some(300);
            let by_trail = || trail.to_lowercase().contains(&needle).then_some(400);
            let Some(rank) = by_name.or_else(by_url).or_else(by_trail) else { return };
            let page = if item.is_folder { Page::Folder(item.path.clone()) } else { Page::Request(item.path.clone()) };
            found.push(Found {
                place: Place::new(&collection.path, page),
                name: item.name().into(),
                trail,
                method: if item.is_folder { String::new() } else { method_of(item.now()).into() },
                rank,
            });
        });
    }
    found.sort_by_key(|found| found.rank);
    found.truncate(MOST);
    found
}

impl Search {
    pub fn show(&mut self, app: &mut App, ui: &mut Ui) -> Flow {
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let (down, up, enter) = (pressed(Key::ArrowDown), pressed(Key::ArrowUp), pressed(Key::Enter));
        let words = "Go to a request or folder";
        let field = super::widgets::called(input(ui, &mut self.needle, words, f32::INFINITY), words);
        focus_once(ui, &field);
        // The list keeps going while somebody uses the arrows.
        if !field.has_focus() {
            field.request_focus();
        }
        if field.changed() {
            self.chosen = 0;
        }
        let found = find(app, &self.needle);
        let last = found.len().saturating_sub(1);
        self.chosen = self.chosen.min(last);
        if down {
            self.chosen = if self.chosen == last { 0 } else { self.chosen + 1 };
        }
        if up {
            self.chosen = if self.chosen == 0 { last } else { self.chosen - 1 };
        }
        let mut opened = found.get(self.chosen).filter(|_| enter);
        let height = 380.0_f32.min(ui.ctx().content_rect().height() - 160.0).max(100.0);
        ScrollArea::vertical().auto_shrink([false, true]).max_height(height).min_scrolled_height(height).show(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (number, one) in found.iter().enumerate() {
                    let is_chosen = number == self.chosen;
                    let response = line(ui, one, is_chosen);
                    if is_chosen && (up || down) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        opened = Some(one);
                    }
                }
            },
        );
        if found.is_empty() {
            hint(ui, if app.collections.is_empty() { "No collection is open." } else { "Nothing fits." });
        }
        let Some(one) = opened else { return Flow::Stay };
        let place = one.place.clone();
        app.unfold(&place.collection, place.path());
        app.is_sidebar_hidden &= matches!(place.page, Page::Request(_));
        app.actions.push(Action::Open(place));
        Flow::Close
    }
}

fn line(ui: &mut Ui, one: &Found, is_chosen: bool) -> egui::Response {
    let theme = theme(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is_chosen, &one.name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if is_chosen || response.hovered() {
        ui.painter().rect_filled(rect, 5, if is_chosen { theme.selected } else { theme.hover });
    }
    let painter = ui.painter_at(rect);
    let sign = rect.left_center() + vec2(26.0, 0.0);
    if one.method.is_empty() {
        painter.text(sign, Align2::CENTER_CENTER, icons::FOLDER, plain(15.0), theme.soft);
    } else {
        let method = short_method(&one.method);
        painter.text(sign, Align2::CENTER_CENTER, method, strong(10.5), theme.method(&one.method));
    }
    let name =
        painter.text(rect.left_center() + vec2(56.0, 0.0), Align2::LEFT_CENTER, &one.name, plain(BASE), theme.text);
    let trail = painter.layout_no_wrap(one.trail.clone(), plain(SMALL), theme.faint);
    let left = (rect.right() - 10.0 - trail.size().x).max(name.right() + 14.0);
    painter.galley(egui::pos2(left, rect.center().y - trail.size().y / 2.0), trail, theme.faint);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn better_names_come_first() {
        let order = ["users", "list users", "abusers", "u-s-e-r-s", "u s of e r and s"];
        let ranks: Vec<usize> = order.iter().map(|text| rank(text, "users").unwrap()).collect();
        assert!(ranks.is_sorted(), "{ranks:?}");
        assert_eq!(rank("user", "users"), None);
        assert_eq!(rank("anything", ""), Some(0));
        assert!(rank("größe", "öß").is_some());
    }
}
